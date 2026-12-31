mod changes;
mod context;
mod full;
mod reverse;
mod since;
mod tree;
use crate::{
    budget::{Budget, Payload},
    checkpoints::{Checkpoints, Layout},
    contract::{Op, Request, Span},
    document::DocumentReply,
    error::{Fault, Result},
    inspect,
    line_scan::LineScan,
    page::{At, Item, Page, Pos},
    query::{self, Record, Records},
    scope::Scope,
    source::{self, Input, Resource, Scan},
};
use memchr::memmem::Finder;
use serde_json::json;

pub fn read(req: &Request, scope: &Scope, budget: Budget) -> Result<Payload> {
    read_with_scan(req, scope, budget, Scan::new(req.num("max_scan_bytes")))
}

fn read_with_scan(req: &Request, scope: &Scope, budget: Budget, scan: Scan) -> Result<Payload> {
    prepare(req, scope, budget, budget, scan)?.pack()
}

pub(crate) fn prepare(
    req: &Request,
    scope: &Scope,
    budget: Budget,
    window_budget: Budget,
    scan: Scan,
) -> Result<DocumentReply> {
    let selection = req.selection()?;
    let requested = selection.map(|s| s.0).or(req.s("view"));
    let span = selection.map_or(Span::ALL, |s| s.1);
    let name = req.resource();
    let cap = req.num("max_scan_bytes");
    let resource = Resource::resolve(scope, name)?;
    if let Some(pattern) = req.s("glob") {
        let dir = resource
            .directory()
            .ok_or_else(|| Fault::arg("Use glob with one directory."))?;
        return tree::search(req, scope, dir, pattern, scan, budget).map(DocumentReply::Items);
    }
    if let Some(path) = resource.directory() {
        if req.s("since").is_some() {
            return Err(Fault::arg("Since requires a regular file."));
        }
        if req.s("member").is_some() {
            return Err(Fault::arg("A directory is not an archive."));
        }
        if req.s("sheet").is_some() || req.s("cells").is_some() {
            return Err(Fault::arg("A directory has no worksheet."));
        }
        if req.args.contains_key("ocr") {
            return Err(Fault::arg("OCR requires an image or a PDF file."));
        }
        if req.args.contains_key("full") {
            return Err(Fault::unsupported(
                "Full requires a file. Use the entries view for a directory.",
            ));
        }
        if req.table_options() {
            return Err(Fault::arg("Directories do not have delimited records."));
        }
        if req.args.contains_key("reverse") {
            return Err(Fault::arg("Reverse requires a file."));
        }
        if req.offsets() {
            return Err(Fault::arg(match (req.op, req.mcp) {
                (Op::Search, None) => "Use --glob to select text files in this directory.",
                (Op::Search, Some(_)) => "Set glob to select text files in this directory.",
                _ => "Directory entries have no source byte range.",
            }));
        }
        if !matches!(req.op, Op::Read | Op::Sample)
            || requested.is_some_and(|v| v != "entries")
            || req.s("as").is_some()
            || req.encoding.is_some()
        {
            return Err(Fault::unsupported(match req.mcp {
                None => "For recursive text search, add --glob (e.g. *.rs). Use read to list directory entries.",
                Some(s) if s.has(Op::Search) => "Use io_search with glob and contains for directory contents.",
                Some(s) if s.has(Op::Read) => "Use io_read with view entries to list this directory.",
                Some(_) => "Set resource to a file inside the directory.",
            }));
        }
        let (entries, version) = inspect::directory(scope, path, cap)?;
        let page = Page::new(req, budget, "entries", Some(&version), None)?;
        let mut i = page.resume.unwrap_or_default().index;
        if i > entries.len() as u64 {
            return Err(Fault::stale());
        }
        return page
            .collect(|| {
                let Some(item) = entries.get(i as usize) else {
                    return Ok(None);
                };
                let pos = Pos {
                    index: i,
                    ..Default::default()
                };
                i += 1;
                let relative = scope.relative(&path.join(&item.name))?;
                Ok(Some((
                    pos,
                    json!({"at":{"entry":i},"kind":item.kind,"name":item.name,"path":relative}),
                )))
            })
            .map(DocumentReply::Items);
    }
    if req.op == Op::Diff && (name == "-" || req.s("other") == Some("-")) {
        return Err(Fault::unsupported("Diff needs two seekable files."));
    }
    if req.op == Op::Search && requested == Some("entries") && req.member().is_some() {
        return Err(Fault::arg(
            "Search entry names on the archive. Omit the entries view to search a member.",
        ));
    }
    // Resolve logical views before either member lookup can spend the scan cap.
    let office = crate::office::view(req, requested)?;
    let document = crate::document::view(req, requested);
    if document.is_some() && !req.args.contains_key("full") && !req.args.contains_key("ocr") {
        crate::document::validate(req)?;
    }
    let mut input = resource.open(scan.clone(), req.encoding)?;
    let mut points = None;
    let mut visit = None;
    let counting = req.aggregate();
    let mut count_dialect = None;
    let mut selection_complete = false;
    let mut zip_lines = false;
    let outcome = (|| -> Result<DocumentReply> {
        // Both implicit and explicit member selection can exhaust the scan.
        let resolved = crate::archive::select_document(req, &mut input, requested)?;
        let req = resolved.as_ref().unwrap_or(req);
        if let Some(mark) = req.s("since") {
            return since::read(req, &mut input, budget, &scan, mark).map(DocumentReply::Items);
        }
        if req.op == Op::Query {
            query::check_source(req)
                .map_err(|err| crate::archive::member_error(req, &mut input, err))?;
        }
        if resolved.is_none() {
            crate::archive::select(req, &mut input)?;
        }
        selection_complete = true;
        if req.args.contains_key("full") {
            return full::read(req, &mut input, budget).map(DocumentReply::Items);
        }
        if req.args.contains_key("ocr") {
            return crate::ocr::read(&scope.caches.extraction, req, &mut input, span, budget)
                .map(DocumentReply::Items);
        }
        if requested == Some("image") {
            return crate::image::read(&scope.caches.extraction, req, &mut input, budget)
                .map(DocumentReply::Items);
        }
        if crate::archive::listing(req, requested) {
            return crate::archive::list(req, &mut input, window_budget);
        }
        if let Some(view) = office {
            return crate::office::read(
                &scope.caches.extraction,
                req,
                &mut input,
                window_budget,
                view,
                span,
            );
        }
        if let Some(view) = document {
            return crate::document::read(
                &scope.caches.extraction,
                req,
                &mut input,
                window_budget,
                view,
                span,
            );
        }
        if req.args.contains_key("reverse") {
            let page = Page::new(req, budget, "lines", input.version.as_deref(), None)?;
            return reverse::read(req, &page, &input).map(DocumentReply::Items);
        }
        // Remember the signature before a long first line can refill the buffer.
        // The line reader consumes this same block under the existing scan cap.
        zip_lines = requested == Some("lines")
            && matches!(req.op, Op::Read | Op::Sample | Op::Search)
            && req.member().is_none()
            && crate::archive::zip_name(name)
            && crate::archive::zip_signature(input.fill()?);
        if req.num("context").is_some() {
            let page = Page::new(req, budget, "lines", input.version.as_deref(), None)?;
            return context::forward(req, &page, &mut input).map(DocumentReply::Items);
        }
        let result = if req.op == Op::Diff {
            let mut right = Input::open(
                scope,
                req.s("other").expect("validated other"),
                scan,
                req.encoding,
            )?;
            let view = requested.unwrap_or("bytes");
            let page = Page::new(
                req,
                budget,
                view,
                input.version.as_deref(),
                right.version.as_deref(),
            )?;
            let out = diff(&page, view, span, &mut input, &mut right, req)?;
            right.verify(scope)?;
            out
        } else {
            let arrays = scope
                .caches
                .arrays
                .as_ref()
                .filter(|_| req.op == Op::Query && cap.is_none() && !counting);
            if let (Some(cache), Some(token)) = (arrays, req.s("cursor")) {
                visit = cache.resume(&input, token);
            }
            let format = if visit.is_some() {
                "json"
            } else if matches!(requested, Some("bytes" | "lines" | "node"))
                || req.op == Op::Search && requested.is_none()
            {
                req.s("as").unwrap_or("text")
            } else {
                input.format(req.logical_name(), req)?
            };
            let view = requested.unwrap_or(match req.op {
                Op::Query => "records",
                Op::Search => "lines",
                _ => match format {
                    "csv" | "tsv" | "jsonl" => "records",
                    "binary" => "bytes",
                    _ => "lines",
                },
            });
            if req.op == Op::Query && view != "records"
                || req.op == Op::Search && !matches!(view, "lines" | "records")
            {
                return Err(Fault::arg("Incompatible operation and view."));
            }
            if format == "binary" && view != "bytes" && req.s("as") == Some("binary") {
                return Err(Fault::unsupported("Binary inputs require bytes."));
            }
            let mut page = Page::new(req, budget, view, input.version.as_deref(), None)?;
            match view {
                "bytes" => read_bytes(req, &page, &mut input, budget, span)?,
                "records" if format == "json" && req.op == Op::Query => {
                    if visit.is_none() {
                        if let Some(cache) = arrays {
                            visit = cache.begin(&mut input)?;
                        }
                    }
                    query::document::query(&mut input, req, &page, span, visit.as_mut())?
                }
                "lines" | "records" => {
                    if counting && view == "records" {
                        count_dialect = crate::delimited::Dialect::for_format(format, req);
                    }
                    // Re-read and validate headers and predicates before seeking.
                    let records = (view == "records")
                        .then(|| Records::new(&mut input, format, req))
                        .transpose()?;
                    if counting {
                        if let Some(rows) = &records {
                            page.describe_count(rows);
                        }
                    }
                    if scope.mcp && !scope.is_worker() && cap.is_none() && page.resume.is_none() {
                        let layout = records.as_ref().map_or(Layout::Lines, Records::layout);
                        points = scope.caches.checkpoints.take(&mut input, layout)?;
                    }
                    let window = (view == "lines"
                        && (window_budget.bytes != budget.bytes
                            || window_budget.tokens != budget.tokens))
                        .then_some(window_budget);
                    return items(
                        req,
                        (page, window),
                        &mut input,
                        span,
                        records,
                        points.as_mut(),
                        (cap.is_none() && !scope.is_worker()).then_some(scope),
                    );
                }
                "node" => {
                    let pointer = req.s("path").unwrap_or_default();
                    let mut taken = false;
                    page.collect(|| {
                        if taken {
                            return Ok(None);
                        }
                        taken = true;
                        if req.offsets() {
                            return Ok(Some((
                                Pos::default(),
                                query::document::located_node(&mut input, pointer, req)
                                    .map_err(|e| req.json_lookup_error(e))?,
                            )));
                        }
                        let value = query::node(&mut input, pointer, req)
                            .map_err(|e| req.json_lookup_error(e))?;
                        let mut item = json!({"at":{"path":pointer}});
                        item["value"] = value;
                        Ok(Some((Pos::default(), item)))
                    })?
                }
                _ => {
                    return Err(Fault::unsupported(match req.mcp {
                        None => "Unsupported view. Inspect the available views.",
                        Some(s) if s.has(Op::Inspect) => "Unsupported view. Check io_inspect.",
                        Some(_) => "Unsupported view. Omit view to use the default.",
                    }))
                }
            }
        };
        Ok(DocumentReply::Items(result))
    })();
    let result = match outcome {
        Err(e) if zip_lines && e.code == "INVALID_DATA" => {
            return Err(Fault::data(if req.mcp.is_some() {
                "ZIP data. Omit lines for entry names or set member for file content."
            } else {
                "ZIP data. List entries with read FILE or select a file with --member."
            }));
        }
        Err(e) if selection_complete && e.code == "INVALID_DATA" => {
            return Err(req.document_view_error(requested, e));
        }
        // A format probe or a delimited header can exhaust a scan cap
        // before the page iterator ever sees a complete data row.
        Err(e) if e.code == "SCAN_LIMIT" => {
            // Only check syntax separately on an early scan failure. The
            // normal reader parses each predicate once against its records.
            if req.op == Op::Query {
                let kind = req
                    .s("as")
                    .or_else(|| source::named_record_format(req.logical_name()));
                query::validate_predicates(req, kind)?;
            }
            if !counting {
                return Err(e);
            }
            // Only report the requested scope. A ZIP entry may not yet be known.
            let view = match requested.or(office).or(document) {
                Some(view) => view,
                None if req.op == Op::Query => "records",
                None if crate::archive::listing(req, None) => "entries",
                None => "lines",
            };
            // Before member selection completes the input still carries the
            // outer version, which can guard an edit to any sibling.
            let version = input.version.as_deref().filter(|_| selection_complete);
            let mut page = Page::new(req, budget, view, version, None)?;
            if view == "entries" && req.op == Op::Search {
                page.annotate(json!({"names_only":true}));
            }
            DocumentReply::Items(page.partial_count(req.group_field(), count_dialect)?)
        }
        other => other?,
    };
    input.verify(scope)?;
    if let (Some(cache), Some(visit), DocumentReply::Items(payload)) =
        (&scope.caches.arrays, visit, &result)
    {
        cache.finish(&input, visit, payload)?;
    }
    if let Some(points) = points {
        scope.caches.checkpoints.remember(points);
    }
    Ok(result)
}

fn read_bytes(
    req: &Request,
    page: &Page,
    input: &mut Input,
    budget: Budget,
    span: Span,
) -> Result<Payload> {
    let end = span.end.min(input.len.unwrap_or(u64::MAX));
    let start = page.resume.map_or(span.start, |p| p.offset);
    if page
        .resume
        .is_some_and(|p| p.fragment != 0 || p.offset < span.start || p.offset >= end)
    {
        return Err(Fault::stale());
    }
    if start >= end {
        return page.byte_page(start, &[], 0, true, false);
    }
    input.seek(start)?;
    let cap = req.num("max_scan_bytes").unwrap_or(u64::MAX);
    let remaining = if input.is_pipe() {
        cap.saturating_sub(start)
    } else {
        cap
    };
    let count = (end - start).min(budget.bytes as u64).min(remaining);
    let wanted = (count as usize).min(budget.base64_input_limit());
    let buf = input.bytes(wanted)?;
    let complete = input.finished() || start + buf.len() as u64 == end;
    // Preserve the same search interval for seekable inputs. fit_data skips
    // impossible candidates without requesting or encoding their bytes.
    let available = if complete { buf.len() } else { count as usize };
    page.byte_page(start, &buf, available, complete, count == remaining)
}

/// Locate the first hit on a decoded physical line. Measure backward
/// from its raw end so a BOM never shifts the source match range.
fn snippet(
    raw: &[u8],
    hit: std::ops::Range<usize>,
    radius: usize,
    encoding: crate::encoding::Encoding,
    row: u64,
    at: At,
    end: u64,
) -> Result<Item> {
    let whole = source::text(raw, row)?;
    let line = &whole[..source::strip_eol(raw).len()];
    let left = line[..hit.start]
        .char_indices()
        .rev()
        .nth(radius)
        .map_or(0, |(i, ch)| i + ch.len_utf8());
    let right = line[hit.end..]
        .char_indices()
        .nth(radius)
        .map_or(line.len(), |(i, _)| hit.end + i);
    let byte_count = |s: &str| encoding.source_len(s) as u64;
    let hit_end = end - byte_count(&whole[hit.end..]);
    let hit_start = hit_end - byte_count(&whole[hit]);
    Ok(Item::Other(json!({
        "at":at,
        "hit":{"start":hit_start,"end":hit_end},
        "truncated":left>0 || right<line.len(),
        "value":&line[left..right],
    })))
}

fn items(
    req: &Request,
    (page, window): (Page, Option<Budget>),
    input: &mut Input,
    span: Span,
    mut records: Option<Records>,
    mut points: Option<&mut Checkpoints>,
    parallel: Option<&Scope>,
) -> Result<DocumentReply> {
    let mut index = 0;
    if let Some(pos) = page.resume {
        if pos.index < span.start
            || pos.index >= span.end
            || pos.offset < input.position()
            || pos.offset < pos.index
        {
            return Err(Fault::stale());
        }
        input.seek_text(pos.offset)?;
        index = pos.index;
    } else if let Some(hints) = &points {
        index = hints.seek(input, span.start)?;
    }
    if let Some(field) = req.group_field() {
        let rows = records
            .as_mut()
            .ok_or_else(|| Fault::arg("Grouping requires records."))?;
        return page
            .grouped(|groups| {
                if index == 0 && span.start == 0 && span.end == u64::MAX && parallel.is_some() {
                    index = rows.jsonl_groups(input, field, groups)?;
                }
                if index < span.end {
                    index += 1;
                    if rows.tally(input, index, index > span.start, field, groups)? {
                        if let Some(hints) = points.as_deref_mut() {
                            hints.record(index, input.position());
                        }
                        return Ok(true);
                    }
                }
                rows.finish()?;
                Ok(false)
            })
            .map(DocumentReply::Items);
    }
    let mut buf = Vec::new();
    let mut scan = None;
    let offsets = req.offsets();
    let needle = req.s("contains").map(|s| Finder::new(s.as_bytes()));
    let metadata = req.metadata_only();
    let mut counted = 0;
    if req.op == Op::Query
        && req.counting()
        && page.resume.is_none()
        && span.start == 0
        && span.end == u64::MAX
        && parallel.is_some()
    {
        if let Some(records) = records.as_mut() {
            index = records.jsonl_count(input, &mut counted)?;
        }
    } else if req.op == Op::Search
        && records.is_none()
        && req.counting()
        && page.resume.is_none()
        && span.start == 0
        && span.end == u64::MAX
        && req.num("max_scan_bytes").is_none()
    {
        let mut lines = LineScan::new(input.encoding()?, req.s("contains"), parallel);
        index = lines.count_prefix(input, points.as_deref_mut(), &mut counted)?;
        scan = Some(lines);
    }
    let initial = page.resume.is_none();
    let mut next = |input: &mut Input| {
        while index < span.end {
            if records.is_none() && (index < span.start || needle.is_some()) {
                let enc = input.encoding()?;
                let lines =
                    scan.get_or_insert_with(|| LineScan::new(enc, req.s("contains"), parallel));
                index = lines.skip(input, index, span, points.as_deref_mut())?;
                if index == span.end {
                    break;
                }
            }
            let pos = Pos {
                index,
                offset: input.position(),
                ..Default::default()
            };
            index += 1;
            if let Some(ref mut records) = records {
                let record = records.next(input, index, index > span.start, needle.as_ref())?;
                if !matches!(record, Record::End) {
                    if let Some(hints) = points.as_deref_mut() {
                        hints.record(index, input.position());
                    }
                }
                let value = match record {
                    Record::End => break,
                    Record::Skip => continue,
                    Record::Item(value) => value,
                };
                if index == span.end && initial && req.args.contains_key("first") {
                    records.finish()?;
                }
                let at = if offsets {
                    At::RecordRange {
                        row: index,
                        start: pos.offset,
                        end: input.position(),
                    }
                } else {
                    At::Row { row: index }
                };
                let item = if metadata {
                    Item::Position { at }
                } else {
                    Item::Located { at, value }
                };
                return Ok(Some((pos, item)));
            } else {
                if !input.line(&mut buf)? {
                    return Ok(None);
                }
                if let Some(hints) = points.as_deref_mut() {
                    hints.record(index, input.position());
                }
                if index <= span.start {
                    continue;
                }
                let line = source::strip_eol(&buf);
                if let Some(needle) = &needle {
                    let Some(found) = needle.find(line) else {
                        source::text(line, index)?;
                        continue;
                    };
                    if let Some(radius) = req.num("snippet") {
                        let hit = found..found + needle.needle().len();
                        let item = snippet(
                            &buf,
                            hit,
                            radius.min(line.len() as u64) as usize,
                            input.encoding()?,
                            index,
                            At::LineRange {
                                line: index,
                                start: pos.offset,
                                end: input.position(),
                            },
                            input.position(),
                        )?;
                        return Ok(Some((pos, item)));
                    }
                }
                let at = if offsets {
                    At::LineRange {
                        line: index,
                        start: pos.offset,
                        end: input.position(),
                    }
                } else {
                    At::Line { line: index }
                };
                if metadata {
                    source::text(line, index)?;
                    return Ok(Some((pos, Item::Position { at })));
                }
                let len = line.len();
                buf.truncate(len);
                let text = String::from_utf8(std::mem::take(&mut buf))
                    .map_err(|_| source::invalid_utf8(index))?;
                return Ok(Some((
                    pos,
                    Item::Located {
                        at,
                        value: text.into(),
                    },
                )));
            }
        }
        if initial {
            if let Some(records) = records.as_ref() {
                records.finish()?;
            }
        }
        Ok(None)
    };
    if req.counting() {
        return page
            .count_after(counted, || next(input).map(|item| item.is_some()))
            .map(DocumentReply::Items);
    }
    let Some(window) = window else {
        return page.collect(|| next(input)).map(DocumentReply::Items);
    };
    // The first hit can be far into a log. Only consider extra hits if
    // the remaining lines are already buffered and safe to decode.
    let mut first = Some(next(input)?);
    let page = if req.args.contains_key("first") || input.can_finish_lines() {
        page.with_budget(window)
    } else {
        page
    };
    let hits = page.gather(|| first.take().map_or_else(|| next(input), Ok))?;
    DocumentReply::window(req, page, hits, None)
}

fn diff(
    page: &Page,
    view: &str,
    span: Span,
    left: &mut Input,
    right: &mut Input,
    req: &Request,
) -> Result<Payload> {
    let packed = req.packed();
    let unbounded_scan = req.num("max_scan_bytes").is_none();
    let initial = page.resume.unwrap_or_default();
    if page.resume.is_some() && (initial.index < span.start || initial.index >= span.end) {
        return Err(Fault::stale());
    }
    if view == "bytes" {
        let mut index = span.start.max(initial.index);
        // Byte diffs use the otherwise unused offset slot for the original
        // run length. Pre-fix fragments lack this information and cannot be
        // resumed safely. Whole-item cursors need no such restriction.
        let mut pinned = if initial.fragment != 0 {
            let max_extent = if packed {
                source::BLOCK
            } else {
                changes::MAX_CHANGES
            };
            if !(1..=max_extent as u64).contains(&initial.offset)
                || initial.offset > span.end - index
            {
                return Err(Fault::stale());
            }
            Some(initial.offset as usize)
        } else {
            None
        };
        left.seek(index.min(left.len.unwrap()))?;
        right.seek(index.min(right.len.unwrap()))?;
        return page.collect(|| {
            while index < span.end {
                // Anchor blocks at the selection start, even after a seek.
                let block = source::BLOCK - ((index - span.start) % source::BLOCK as u64) as usize;
                let remaining = (span.end - index).min(block as u64) as usize;
                let (a, b) = left.comparison(right, remaining)?;
                if a.is_empty() && b.is_empty() {
                    break;
                }
                let count = if a.is_empty() || b.is_empty() {
                    a.len().max(b.len())
                } else {
                    a.len().min(b.len())
                };
                let count = match pinned.take() {
                    Some(len) if count < len => return Err(Fault::scan()),
                    Some(len) => len,
                    None => count,
                };
                let a = &a[..a.len().min(count)];
                let b = &b[..b.len().min(count)];
                let same = if a == b {
                    count
                } else {
                    a.iter().zip(b).take_while(|(x, y)| x == y).count()
                };
                let mut take = same;
                let result = if same == 0 {
                    let (length, item) = changes::changed(index, a, b, packed);
                    take = length;
                    Some((
                        Pos {
                            index,
                            ..Default::default()
                        },
                        item,
                    ))
                } else {
                    None
                };
                let n1 = take.min(a.len());
                let n2 = take.min(b.len());
                left.advance(n1);
                right.advance(n2);
                index += take as u64;
                if result.is_some() {
                    return Ok(result);
                }
            }
            Ok(None)
        });
    }
    if view != "lines" {
        return Err(Fault::unsupported("Choose lines or bytes for diff."));
    }
    left.seek_text(initial.offset)?;
    right.seek_text(initial.other)?;
    // Capped comparisons share a byte counter. Keep their original read order.
    let common = left
        .known_encoding()
        .filter(|enc| unbounded_scan && right.known_encoding() == Some(*enc));
    let mut index = initial.index;
    let mut a = Vec::new();
    let mut b = Vec::new();
    page.collect(|| {
        while index < span.end {
            if let Some(enc) = common {
                index = crate::line_scan::skip_equal(left, right, enc, index, span)?;
                if index == span.end {
                    break;
                }
            }
            let pos = Pos {
                index,
                offset: left.position(),
                other: right.position(),
                fragment: 0,
            };
            index += 1;
            let present_a = left.line(&mut a)?;
            let present_b = right.line(&mut b)?;
            if !present_a && !present_b {
                break;
            }
            if index <= span.start {
                continue;
            }
            let va = present_a
                .then(|| source::text(source::strip_eol(&a), index))
                .transpose()?;
            let vb = present_b
                .then(|| source::text(source::strip_eol(&b), index))
                .transpose()?;
            if va != vb {
                return Ok(Some((
                    pos,
                    json!({"at":{"line":index},"left":va,"right":vb}),
                )));
            }
        }
        Ok(None)
    })
}

#[cfg(test)]
mod array_tests;
