//! JSON document selection with byte ranges in the original encoding.
//! Keep the bounded source once. Borrow the slice for each object,
//! so paginating or filtering an array never needs a Vec of all its rows.
mod resume;
mod targets;
use super::{json_filter, json_value, validate_pointer, Records};
use crate::{
    budget::Payload,
    contract::{Op, Request, Span},
    encoding::Encoding,
    error::{Fault, Result},
    page::{At, Item, Page, Pos},
    source::{self, Input, MAX_DOCUMENT, MAX_RECORD},
};
pub(crate) use resume::ArrayCache;
use serde::{de::IgnoredAny, Deserialize};
use serde_json::{json, Value};
pub(crate) use targets::select_many;

pub(super) fn load(input: &mut Input) -> Result<(Encoding, Vec<u8>)> {
    let too_big = || Fault::limit("JSON input exceeds 32 MiB. Use bytes or lines.");
    if input.len.is_some_and(|n| n > MAX_DOCUMENT as u64) {
        return Err(too_big());
    }
    let enc = input.encoding()?;
    let bytes = input.bytes(MAX_DOCUMENT + 1)?;
    if bytes.len() > MAX_DOCUMENT {
        return Err(too_big());
    }
    Ok((enc, bytes))
}

fn text_hint(req: &Request) -> &'static str {
    match req.mcp {
        None => " Use read --lines or search.",
        Some(s) if s.has(Op::Read) => " Use io_read with lines.",
        Some(s) if s.has(Op::Search) => " Use io_search with contains.",
        Some(_) => "",
    }
}

pub(crate) fn unsupported_text(format: &str, req: &Request) -> Fault {
    Fault::unsupported(format!(
        "Structured {format} is unsupported. Document paths require strict JSON.{}",
        text_hint(req)
    ))
}

pub(super) fn syntax_error(
    error: serde_json::Error,
    hint: Option<&str>,
    req: &Request,
    bytes: &[u8],
) -> Fault {
    if matches!(req.op, Op::Read | Op::Query)
        && req.member().is_none()
        && crate::archive::looks_like_zip(req.resource(), bytes)
    {
        return Fault::data(match req.mcp {
            None => "Expected JSON. List ZIP entries with read, then select one with --member.",
            Some(s) if s.has(Op::Read) => {
                "Expected JSON. List ZIP entries with io_read, then set member."
            }
            Some(_) => "Expected JSON. Set member to the exact ZIP entry name.",
        })
        .with_brief(if req.mcp.is_some() {
            "Select a ZIP member."
        } else {
            "Select a ZIP entry with --member."
        });
    }
    // An explicit JSON selection may be valid under an unusual suffix.
    // Offer document-specific recovery only after JSON actually failed.
    if req.op == Op::Read && req.s("path").is_some() {
        let view = crate::document::view(req, None)
            .or_else(|| crate::office::view(req, None).ok().flatten());
        if let Some(view) = view {
            return Fault::data(if req.mcp.is_some() {
                format!("Expected JSON. Omit path and set view to {view}.")
            } else {
                format!("Expected JSON. Replace --path with --view {view}.")
            });
        }
    }
    if req.op == Op::Query && req.s("array").is_some() {
        if crate::office::format(req.logical_name()) == Some("xlsx") {
            return Fault::data(if req.mcp.is_some() {
                "Expected JSON. Omit array to query XLSX rows."
            } else {
                "Expected JSON. Omit --array to query XLSX rows."
            });
        }
        if let Some(help) = super::non_record_hint(req) {
            return Fault::data(help);
        }
    }
    if let Some(format) = hint {
        return unsupported_text(format, req);
    }
    let help = if req.op == Op::Query
        && req.s("array").is_some()
        && matches!(
            source::named_record_format(req.logical_name()),
            Some("csv" | "tsv" | "jsonl")
        ) {
        if req.mcp.is_some() {
            " Omit array for CSV, TSV or JSONL."
        } else {
            " Omit --array for CSV, TSV or JSONL."
        }
    } else if req.mcp.is_some() {
        text_hint(req)
    } else {
        " For comments or trailing commas, use read --lines or search."
    };
    Fault::data(format!(
        "Expected strict JSON at line {}, column {}.{help}",
        error.line(),
        error.column()
    ))
}

fn invalid(error: serde_json::Error) -> Fault {
    Fault::data(format!(
        "Malformed JSON at line {}, column {}.",
        error.line(),
        error.column()
    ))
}

fn byte_len(enc: Encoding, s: &str) -> usize {
    enc.source_len(s)
}

/// Split a single token from an already validated JSON container. Use
/// serde's stream boundary so quoted delimiters, escapes and nested values
/// cannot be mistaken for separators. This keeps literal keys intact.
pub(crate) fn token<'de, T: Deserialize<'de>>(s: &'de str) -> Result<(T, usize)> {
    let mut stream = serde_json::Deserializer::from_str(s).into_iter::<T>();
    let value = stream
        .next()
        .ok_or_else(|| Fault::data("Missing JSON token."))?
        .map_err(invalid)?;
    Ok((value, stream.byte_offset()))
}

#[derive(Deserialize)]
#[serde(transparent)]
struct Key<'a>(#[serde(borrow)] std::borrow::Cow<'a, str>);

fn decode(key: &str) -> std::borrow::Cow<'_, str> {
    if key.contains('~') {
        key.replace("~1", "/").replace("~0", "~").into()
    } else {
        key.into()
    }
}

fn ambiguous() -> Fault {
    Fault::new(
        "AMBIGUOUS_PATH",
        "A JSON Pointer key occurs more than once.",
        4,
    )
}

fn missing() -> Fault {
    Fault::new("NOT_FOUND", "JSON Pointer does not select a value.", 3)
}

/// Visit immediate children of one already validated container. Both single
/// paths and edit batches obtain their byte boundaries from serde.
fn children<'a>(
    s: &'a str,
    mut visit: impl FnMut(Option<&str>, usize, &'a str) -> bool,
) -> Result<()> {
    let object = match s.as_bytes()[0] {
        b'{' => true,
        b'[' => false,
        _ => return Ok(()),
    };
    let mut remaining = &s[1..s.len() - 1];
    let mut index = 0;
    loop {
        let mut value = remaining.trim_start_matches([' ', '\t', '\n', '\r', ',']);
        if value.is_empty() {
            break;
        }
        let name = if object {
            let (name, len) = token::<Key<'_>>(value)?;
            value = value[len..].trim_start_matches([' ', '\t', '\n', '\r', ':']);
            Some(name.0)
        } else {
            None
        };
        let (_, len) = token::<IgnoredAny>(value)?;
        if !visit(name.as_deref(), index, &value[..len]) {
            break;
        }
        index += 1;
        remaining = &value[len..];
    }
    Ok(())
}

fn child<'a>(s: &'a str, key: &str, unique: bool) -> Result<Option<&'a str>> {
    let idx = super::pointer::array_index(key);
    let mut selected = None;
    let mut duplicate = false;
    children(s, |name, index, value| {
        if name.map_or(Some(index) == idx, |n| n == key) {
            duplicate = selected.replace(value).is_some();
            // Objects can have duplicate keys. Read the last, or reject
            // ambiguity for edits. An array index has exactly one value.
            return name.is_some() && !(unique && duplicate);
        }
        true
    })?;
    if unique && duplicate {
        return Err(ambiguous());
    }
    Ok(selected)
}

/// Unescaped ordinary fields use the streaming filter's duplicate check.
/// Escaped keys, pointer predicates and other fallbacks come here. A missing
/// property may exclude a row, but ambiguity must never hide a second hit.
pub(super) fn check_filters(row: &str, filters: &[super::Condition]) -> Result<()> {
    let row = row.trim_matches([' ', '\n', '\t', '\r']);
    for test in filters {
        let field = &test.field;
        if !field.pointer {
            child(row, &field.name, true)?;
        } else if let Some(path) = field.name.strip_prefix('/') {
            let mut value = row;
            for key in path.split('/') {
                let name = decode(key);
                let Some(next) = child(value, &name, true)? else {
                    break;
                };
                value = next;
            }
        }
    }
    Ok(())
}

/// The caller validates the entire JSON document once before locating nodes.
pub(crate) fn select_text<'a>(text: &'a str, path: &str, unique: bool) -> Result<&'a str> {
    validate_pointer(path)?;
    let mut selected = text.trim_matches([' ', '\n', '\r', '\t']);
    if let Some(keys) = path.strip_prefix('/') {
        for key in keys.split('/') {
            let name = decode(key);
            selected = child(selected, &name, unique)?.ok_or_else(missing)?;
        }
    }
    Ok(selected)
}

pub struct Document {
    raw: Vec<u8>,
    wide: Option<Vec<u8>>,
    enc: Encoding,
    bom: usize,
    hint: Option<&'static str>,
}
struct Node<'a> {
    eligible: bool,
    text: &'a str,
    start: usize,
}

impl Document {
    pub fn read(input: &mut Input) -> Result<Self> {
        let (enc, raw) = load(input)?;
        let bom = Encoding::marker_len(&raw);
        let wide = if enc == Encoding::Utf8 {
            None
        } else {
            let mut buf = raw.clone();
            enc.decode(&mut buf, 0)?;
            Some(buf)
        };
        Ok(Self {
            raw,
            wide,
            enc,
            bom,
            hint: input.text_format_hint(),
        })
    }
    fn select(&self, path: &str, unique: bool, req: &Request) -> Result<Node<'_>> {
        validate_pointer(path)?;
        let bytes = self.wide.as_deref().unwrap_or(&self.raw[self.bom..]);
        // IgnoredAny skips checks such as surrogate pairing and depth.
        // Preserve the normal parser's strictness before returning any hit.
        let eligible = json_filter::eligible(bytes);
        let text = if let Some(t) = eligible {
            t
        } else {
            super::literal::parse(bytes).map_err(|err| syntax_error(err, self.hint, req, bytes))?;
            source::text(bytes, 0)?
        };
        serde_json::from_str::<IgnoredAny>(text)
            .map_err(|err| syntax_error(err, self.hint, req, bytes))?;
        let selected = select_text(text, path, unique)?;
        // Each selected value is a subslice of text. Convert the prefix once,
        // then advance through array elements without recounting previous text.
        let prefix = selected.as_ptr() as usize - text.as_ptr() as usize;
        Ok(Node {
            eligible: eligible.is_some(),
            text: selected,
            start: self.bom + byte_len(self.enc, &text[..prefix]),
        })
    }
    pub fn raw_node(&self, path: &str, req: &Request) -> Result<(usize, &[u8])> {
        let node = self.select(path, false, req)?;
        let end = node.start + byte_len(self.enc, node.text);
        Ok((node.start, &self.raw[node.start..end]))
    }
    pub fn rows<'a>(&'a self, input: &mut Input, req: &Request) -> Result<Rows<'a>> {
        let node = self
            .select(req.s("array").unwrap_or_default(), req.op == Op::Edit, req)
            .map_err(|e| req.json_lookup_error(e))?;
        if !node.text.starts_with('[') {
            return Err(req.array_required());
        }
        Ok(Rows {
            eligible: node.eligible,
            raw: &self.raw,
            remaining: &node.text[1..node.text.len() - 1],
            byte: node.start + byte_len(self.enc, "["),
            enc: self.enc,
            row: 0,
            records: Records::new(input, "jsonl", req)?,
        })
    }
}

pub fn located_node(input: &mut Input, path: &str, req: &Request) -> Result<Value> {
    let doc = Document::read(input)?;
    let node = doc.select(path, false, req)?;
    let end = node.start + byte_len(doc.enc, node.text);
    let mut item = json!({"at":{"path":path,"start":node.start,"end":end}});
    item["value"] = json_value(node.text.as_bytes(), "node")?;
    Ok(item)
}

pub struct Rows<'a> {
    eligible: bool,
    raw: &'a [u8],
    remaining: &'a str,
    byte: usize,
    enc: Encoding,
    row: u64,
    records: Records,
}
pub struct Hit<'a> {
    pub raw: &'a [u8],
    pub row: u64,
    pub start: u64,
    pub end: u64,
    pub value: Value,
}

struct Element<'a, T> {
    start: usize,
    text: &'a str,
    decoded: Option<T>,
}

impl<'a> Rows<'a> {
    pub fn finish(&self) -> Result<()> {
        self.records.finish()
    }
    /// Advance by one physical array element. Counting, grouping and
    /// projections use the same offsets, record limit and parser fallback.
    fn element<T>(
        &mut self,
        span: Span,
        mut decode: impl FnMut(&'a [u8], &mut Records) -> Option<(T, usize)>,
    ) -> Result<Option<Element<'a, T>>> {
        while self.row < span.end {
            // select() already validated commas and whitespace throughout.
            let tail = self
                .remaining
                .trim_start_matches([' ', '\n', '\r', '\t', ',']);
            if tail.is_empty() {
                break;
            }
            let skipped = self.remaining.len() - tail.len();
            let start = self.byte + byte_len(self.enc, &self.remaining[..skipped]);
            let decision = if self.eligible && self.row >= span.start {
                decode(tail.as_bytes(), &mut self.records)
            } else {
                None
            };
            let len = match &decision {
                Some((_, len)) => *len,
                None => token::<IgnoredAny>(tail)?.1,
            };
            let text = &tail[..len];
            self.remaining = &tail[text.len()..];
            self.byte = start + byte_len(self.enc, text);
            self.row += 1;
            if self.row <= span.start {
                continue;
            }
            if self.byte - start > MAX_RECORD {
                return Err(source::record_limit(start as u64));
            }
            return Ok(Some(Element {
                start,
                text,
                decoded: decision.map(|(result, _)| result),
            }));
        }
        Ok(None)
    }

    /// Reuse the validated document and element boundaries across compatible counts.
    pub(super) fn counts(mut self, requests: &[&Request]) -> Result<Vec<Result<u64>>> {
        let masks = self.records.masks(requests);
        let mut totals = vec![0; masks.len()];
        let probe = |bytes: &'a [u8], rows: &mut Records| {
            let bytes = &bytes[..bytes.len().min(MAX_RECORD)];
            if rows.pointers {
                return rows.compiled.as_ref()?.array(bytes, &mut rows.filters);
            }
            json_filter::array_mask(bytes, &mut rows.filters, false)
        };
        while let Some(element) = self.element(Span::ALL, probe)? {
            if !element.text.starts_with('{') {
                return Err(Fault::data("Query requires an array of JSON objects."));
            }
            self.records.scanned = true;
            let bits = match element.decoded {
                Some(bits) => bits,
                None if self.records.filters.is_empty() => 0,
                None => {
                    let obj = json_value(element.text.as_bytes(), "array element")?;
                    self.records.object_bits(&obj)
                }
            };
            super::counts::tally(bits, &masks, &mut totals);
        }
        Ok(self.records.finish_counts(totals, masks))
    }

    fn tally(
        &mut self,
        span: Span,
        field: &str,
        groups: &mut crate::page::Histogram,
    ) -> Result<bool> {
        let probe = |bytes: &'a [u8], rows: &mut Records| {
            if rows.pointers || rows.projection.len() != 1 {
                return None;
            }
            json_filter::array_group(
                &bytes[..bytes.len().min(MAX_RECORD)],
                field,
                &mut rows.filters,
            )
        };
        let Some(element) = self.element(span, probe)? else {
            return Ok(false);
        };
        if let Some((pass, label)) = element.decoded {
            self.records.scanned = true;
            if pass {
                self.records.matched = true;
                self.records.projection[0].seen |= label.is_some();
                json_filter::add(groups, label)?;
            }
        } else if let Some(value) = matched(&mut self.records, element.text, None)? {
            groups.add(value.get(field))?;
        }
        Ok(true)
    }

    pub fn next(&mut self, span: Span) -> Result<Option<Hit<'a>>> {
        while let Some(Element {
            start,
            text,
            decoded,
        }) = self.element(span, probe)?
        {
            if let Some(value) = matched(&mut self.records, text, decoded)? {
                return Ok(Some(Hit {
                    raw: &self.raw[start..self.byte],
                    row: self.row,
                    start: start as u64,
                    end: self.byte as u64,
                    value,
                }));
            }
        }
        Ok(None)
    }
}

enum Decision {
    Filter(bool),
    Projection(Value),
}

/// Bound speculative decoding even if the next element is oversized.
fn probe(bytes: &[u8], records: &mut Records) -> Option<(Decision, usize)> {
    let bytes = &bytes[..bytes.len().min(MAX_RECORD)];
    if records.pointers {
        let (bits, len) = records
            .compiled
            .as_ref()?
            .array(bytes, &mut records.filters)?;
        return Some((
            Decision::Filter(bits.count_ones() as usize == records.filters.len()),
            len,
        ));
    }
    if records.can_project() {
        return json_filter::project(bytes, &records.projection, true)
            .map(|(value, len)| (Decision::Projection(value), len));
    }
    json_filter::array_decision(bytes, &mut records.filters, records.editing)
        .map(|(pass, len)| (Decision::Filter(pass), len))
}

fn matched(records: &mut Records, text: &str, decision: Option<Decision>) -> Result<Option<Value>> {
    if !text.starts_with('{') {
        return Err(Fault::data("Query requires an array of JSON objects."));
    }
    records.scanned = true;
    match decision {
        Some(Decision::Projection(value)) => return Ok(Some(records.projected(value))),
        Some(Decision::Filter(false)) => return Ok(None),
        Some(Decision::Filter(true)) if records.metadata_only => return Ok(Some(Value::Null)),
        None if records.metadata_only && records.filters.is_empty() => {
            return Ok(Some(Value::Null))
        }
        _ => {}
    }
    let value = json_value(text.as_bytes(), "array element")?;
    if records.editing {
        check_filters(text, &records.filters)?;
    }
    records.apply(value)
}

fn item(req: &Request, row: u64, start: u64, end: u64, value: Value) -> (Pos, Item) {
    let pos = Pos {
        index: row - 1,
        offset: start,
        ..Default::default()
    };
    let at = if req.offsets() {
        At::RecordRange { row, start, end }
    } else {
        At::Row { row }
    };
    let item = if req.metadata_only() {
        Item::Position { at }
    } else {
        Item::Located { at, value }
    };
    (pos, item)
}

pub fn query(
    input: &mut Input,
    req: &Request,
    page: &Page,
    mut span: Span,
    visit: Option<&mut resume::Visit>,
) -> Result<Payload> {
    if let Some(pos) = page.resume {
        if pos.index < span.start || pos.index >= span.end {
            return Err(Fault::stale());
        }
        span.start = pos.index;
        if let Some(bounds) = visit.as_ref().and_then(|v| v.bounds) {
            return resume::collect(input, req, page, span, bounds);
        }
    }
    let doc = Document::read(input)?;
    let mut rows = doc.rows(input, req)?;
    if let Some(visit) = visit {
        visit.bounds = Some(resume::Bounds::validated(&rows));
    }
    if let Some(field) = req.group_field() {
        return page.grouped(|groups| {
            let more = rows.tally(span, field, groups)?;
            if !more {
                rows.finish()?;
            }
            Ok(more)
        });
    }
    let mut next = || {
        let Some(Hit {
            row,
            start,
            end,
            value,
            ..
        }) = rows.next(span)?
        else {
            if page.resume.is_none() {
                rows.finish()?;
            }
            return Ok(None);
        };
        if row == span.end && page.resume.is_none() && req.args.contains_key("first") {
            rows.finish()?;
        }
        Ok(Some(item(req, row, start, end, value)))
    };
    if req.counting() {
        page.count(|| next().map(|item| item.is_some()))
    } else {
        page.collect(next)
    }
}
