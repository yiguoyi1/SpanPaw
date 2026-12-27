//! Resolve all selectors against one version, then splice disjoint ranges of
//! the original bytes. Text and JSON are decoded for locating ranges only.
mod group;
mod records;
pub(crate) use group::Group;
mod stream;
mod text;
use super::{
    publish::{Destination, Stage},
    INLINE_MAX,
};
use crate::{
    budget::Budget,
    contract::{edit_fields, Request, Span, Type},
    error::{Fault, Result},
    scope::Scope,
    source::{Scan, MAX_DOCUMENT},
};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::{
    io::{self, BufRead, Read, Seek, SeekFrom, Write},
    rc::Rc,
};

pub(crate) const MAX_STEPS: usize = 64;
pub(crate) const MAX_PATCHES: usize = 4096;
const MAX_PREVIEWS: usize = 8;
const SAMPLE_BYTES: usize = 96;
const MAX_SCRIPT: usize = 1024 * 1024;

/// Keep numbers and escapes in the original JSON source. A shell's final
/// newline and an optional leading UTF-8 BOM are transport framing.
pub(crate) fn cli_json() -> Result<String> {
    let cap = crate::source::MAX_RECORD;
    let mut bytes = Vec::new();
    io::stdin()
        .lock()
        .take(cap as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > cap {
        return Err(Fault::limit("JSON stdin exceeds 8 MiB."));
    }
    let raw = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
    let text = std::str::from_utf8(raw).map_err(|_| Fault::arg("Use UTF-8 JSON on stdin."))?;
    let trimmed = text.trim_matches([' ', '\t', '\n', '\r']);
    if trimmed.is_empty() {
        return Err(Fault::arg("Expected JSON input."));
    }
    Ok(trimmed.to_owned())
}

pub(crate) fn cli_edits(s: &str) -> Result<Value> {
    let mut buf = Vec::new();
    let raw = if s == "-" {
        io::stdin()
            .lock()
            .take(MAX_SCRIPT as u64 + 1)
            .read_to_end(&mut buf)?;
        buf.as_slice()
    } else {
        s.as_bytes()
    };
    if raw.len() > MAX_SCRIPT {
        return Err(Fault::limit("The edit list exceeds 1 MiB."));
    }
    let raw = raw.strip_prefix(b"\xef\xbb\xbf").unwrap_or(raw);
    if !crate::query::unique::valid(raw) {
        return Err(Fault::arg("Expected valid JSON edits with unique keys."));
    }
    serde_json::from_slice(raw)
        .map_err(|_| Fault::arg("Expected a JSON array of edits, or - for stdin."))
}

#[derive(Clone, Copy)]
enum LineChange<'a> {
    Replace(Option<&'a str>),
    Before(&'a str),
    After(&'a str),
}

enum Action<'a> {
    Literal {
        old: &'a str,
        new: &'a str,
        count: Option<usize>,
        lines: Option<Span>,
    },
    Lines(Span, LineChange<'a>),
    Bytes(Span, Vec<u8>),
    Json(&'a str, String),
}
fn parse(step: &Map<String, Value>, fields: usize, all: bool) -> Result<Action<'_>> {
    let bad = || {
        Fault::arg("Choose old and new (optionally within lines), lines with text or delete, bytes with base64/text/delete, or path with json/text.")
    };
    let get = |k: &str| step.get(k).and_then(Value::as_str);
    let has = |k: &str| step.contains_key(k);
    let delete = step.get("delete").and_then(Value::as_bool).unwrap_or(false);
    let n = fields - usize::from(has("delete") && !delete);
    let text = get("text");
    if let Some(old) = get("old") {
        let new = get("new").ok_or_else(bad)?;
        let lines = get("lines")
            .map(|s| Span::one_based(s, "lines"))
            .transpose()?;
        if old.is_empty()
            || n != 2 + usize::from(has("expect_matches")) + usize::from(lines.is_some())
        {
            return Err(bad());
        }
        let count = step
            .get("expect_matches")
            .map_or(1, |v| v.as_u64().unwrap_or(0));
        if !(1..=MAX_PATCHES as u64).contains(&count) {
            return Err(Fault::arg("Use expect_matches between 1 and 4096."));
        }
        return Ok(Action::Literal {
            old,
            new,
            count: (!all).then_some(count as usize),
            lines,
        });
    }
    if let Some(lines) = get("lines") {
        let change = match (get("insert"), text, delete, n) {
            (None, Some(s), false, 2) => LineChange::Replace(Some(s)),
            (None, None, true, 2) => LineChange::Replace(None),
            (Some("before"), Some(s), false, 3) => LineChange::Before(s),
            (Some("after"), Some(s), false, 3) => LineChange::After(s),
            _ => {
                return Err(Fault::arg(
                    "With lines, use text or delete. With text you may insert before or after.",
                ))
            }
        };
        return Ok(Action::Lines(Span::one_based(lines, "lines")?, change));
    }
    if n != 2 {
        return Err(bad());
    }
    if let Some(bytes) = get("bytes") {
        let span = Span::bytes(bytes)?;
        let replacement = if let Some(v) = get("base64") {
            STANDARD
                .decode(v)
                .map_err(|_| Fault::arg("Expected standard padded Base64."))?
        } else if let Some(t) = text {
            t.as_bytes().to_vec()
        } else if delete {
            Vec::new()
        } else {
            return Err(bad());
        };
        if span.start == span.end && replacement.is_empty() {
            return Err(bad());
        }
        return Ok(Action::Bytes(span, replacement));
    }
    if let Some(path) = get("path") {
        let value = if let Some(value) = get("json") {
            crate::query::unique::replacement(value, path, None)?.to_owned()
        } else if let Some(v) = text {
            json!(v).to_string()
        } else {
            return Err(bad());
        };
        return Ok(Action::Json(path, value));
    }
    Err(bad())
}

/// Expand the short spelling once so every transport uses the normal
/// selector checks, encoding limits, overlap detection and plan binding.
pub(crate) fn pairs(mut pairs: Vec<Value>, lines: Option<Value>) -> Result<Value> {
    if !(1..=MAX_STEPS).contains(&pairs.len()) {
        return Err(Fault::arg("Use 1..64 replace pairs."));
    }
    // Validate before expanding. Never multiply an unbounded string of leading zeroes.
    if let Some(value) = &lines {
        let raw = value
            .as_str()
            .filter(|s| s.len() <= 41)
            .ok_or_else(|| Fault::arg("Use lines 1 or 1-3."))?;
        Span::one_based(raw, "lines")?;
    }
    for (i, pair) in pairs.iter_mut().enumerate() {
        let bad = || Fault::arg("Use [old, new] strings with a nonempty old.").at_edit(i + 1);
        let parts = pair.as_array_mut().ok_or_else(bad)?;
        if parts.len() != 2 || parts[0].as_str().is_none_or(str::is_empty) || !parts[1].is_string()
        {
            return Err(bad());
        }
        let mut step = Map::new();
        step.insert("old".into(), parts[0].take());
        step.insert("new".into(), parts[1].take());
        if let Some(scope) = &lines {
            step.insert("lines".into(), scope.clone());
        }
        *pair = Value::Object(step);
    }
    Ok(Value::Array(pairs))
}

fn actions(req: &Request, mcp: bool) -> Result<Vec<Action<'_>>> {
    let defs = edit_fields();
    let keys = |k: &str| defs.iter().any(|f| f.key == k);
    let single = req.args.keys().filter(|k| keys(k)).count();
    let batch = req.args.contains_key("edits");
    let mut size = 0usize;
    let mut result = Vec::new();
    let steps = if let Some(list) = req.args.get("edits").and_then(Value::as_array) {
        // Explicit byte offsets require one sort and one splice pass. Other
        // selectors can trigger another search for each step.
        if single != 0
            || list.is_empty()
            || list.len() > MAX_PATCHES
            || (list.len() > MAX_STEPS
                && !list
                    .iter()
                    .all(|step| step.get("bytes").is_some_and(Value::is_string)))
        {
            return Err(Fault::arg(
                "Use 1..64 edits or 1..4096 byte ranges without single-edit selectors.",
            ));
        }
        list.iter()
            .enumerate()
            .map(|(i, v)| {
                v.as_object()
                    .ok_or_else(|| Fault::arg("Every edit must be an object.").at_edit(i + 1))
            })
            .collect::<Result<Vec<_>>>()?
    } else {
        vec![&req.args]
    };
    for (i, step) in steps.into_iter().enumerate() {
        let indexed = |e: Fault| if batch { e.at_edit(i + 1) } else { e };
        for (k, v) in step {
            if !batch && !keys(k) {
                continue;
            }
            if !defs.iter().any(|f| {
                f.key == k
                    && match f.ty {
                        Type::String => v.is_string(),
                        Type::Number => v.is_u64(),
                        Type::Switch => v.is_boolean(),
                        _ => false,
                    }
            }) {
                return Err(indexed(Fault::arg("Unknown or invalid field in an edit.")));
            }
            size += v.as_str().map_or(0, str::len);
        }
        if mcp && size > INLINE_MAX {
            return Err(Fault::limit("Inline edits exceed 64 KiB."));
        }
        result.push(
            parse(
                step,
                if batch { step.len() } else { single },
                req.args.contains_key("all_matches"),
            )
            .map_err(indexed)?,
        );
    }
    Ok(result)
}

struct Patch {
    range: Span,
    data: Rc<[u8]>,
    preview: Option<Value>,
}
struct Patches {
    items: Vec<Patch>,
    remaining: u64,
    show: bool,
}
fn validate_ranges(ranges: impl IntoIterator<Item = Span>, len: u64) -> Result<()> {
    let mut previous: Option<Span> = None;
    for range in ranges {
        if range.end > len {
            return Err(Fault::arg("An edit extends beyond the original file."));
        }
        if previous.is_some_and(|s| s.end > range.start || s.start == range.start) {
            return Err(Fault::new(
                "OVERLAP",
                "Editing ranges overlap or have the same start. No changes made.",
                4,
            ));
        }
        previous = Some(range);
    }
    Ok(())
}

impl Patches {
    fn push(&mut self, range: Span, data: Rc<[u8]>, preview: Option<Value>) -> Result<()> {
        if self.items.len() == MAX_PATCHES {
            return Err(Fault::limit(
                "Too many changes. Limit the request to 4096 ranges.",
            ));
        }
        self.remaining = self
            .remaining
            .checked_sub(data.len() as u64)
            .ok_or_else(|| Fault::limit("Replacement bytes exceed max_input_bytes or 32 MiB."))?;
        self.items.push(Patch {
            range,
            data,
            preview,
        });
        Ok(())
    }
    fn sort(&mut self, len: u64) -> Result<()> {
        self.items.sort_unstable_by_key(|p| p.range.start);
        validate_ranges(self.items.iter().map(|p| p.range), len)
    }
    // Ranges have already been sorted, bounded and checked for overlap.
    fn result_len(&self, len: u64) -> Result<u64> {
        let removed: u64 = self.items.iter().map(|p| p.range.end - p.range.start).sum();
        let inserted: u64 = self.items.iter().map(|p| p.data.len() as u64).sum();
        len.checked_sub(removed)
            .and_then(|n| n.checked_add(inserted))
            .ok_or_else(|| Fault::limit("Invalid edited file size."))
    }
    fn describe(
        &mut self,
        file: &mut (impl Read + Seek),
        bytes: bool,
        compact: bool,
        receipt: &mut Value,
    ) -> Result<()> {
        // Omit repeated keys only if *all* we have are byte spans. Never
        // discard row numbers, line ranges, insert directions or snippets.
        let spans = compact && !self.show && self.items.iter().all(|p| p.preview.is_none());
        let mut changes = Vec::new();
        for item in self.items.iter_mut().take(MAX_PREVIEWS) {
            let Span { start, end } = item.range;
            if spans {
                changes.push(json!([start, end, item.data.len()]));
                continue;
            }
            let mut desc = item.preview.take().unwrap_or_else(|| json!({}));
            desc["start"] = start.into();
            desc["end"] = end.into();
            desc["insert_bytes"] = item.data.len().into();
            if bytes && self.show {
                file.seek(SeekFrom::Start(start))?;
                let mut sample = vec![0u8; (end - start).min(SAMPLE_BYTES as u64) as usize];
                file.read_exact(&mut sample)?;
                desc["before_b64"] = STANDARD.encode(&sample).into();
                desc["after_b64"] = STANDARD
                    .encode(&item.data[..item.data.len().min(SAMPLE_BYTES)])
                    .into();
                if end - start > SAMPLE_BYTES as u64 || item.data.len() > SAMPLE_BYTES {
                    desc["truncated"] = true.into();
                }
            }
            changes.push(desc);
        }
        if self.items.len() > changes.len() {
            receipt["changes_omitted"] = (self.items.len() - changes.len()).into();
        }
        receipt[if spans { "spans" } else { "changes" }] = changes.into();
        Ok(())
    }
    fn patch_clone(&self, dst: &mut (impl Write + Seek)) -> Result<()> {
        if !self.preserves_widths() {
            return Err(Fault::conflict());
        }
        for patch in &self.items {
            dst.seek(SeekFrom::Start(patch.range.start))?;
            dst.write_all(&patch.data)?;
        }
        Ok(())
    }

    fn preserves_widths(&self) -> bool {
        self.items
            .iter()
            .all(|p| p.range.end - p.range.start == p.data.len() as u64)
    }

    /// Only the owned *expanded member* may be changed here. Its compressed
    /// source remains intact for a no-op, and publication still uses a stage.
    fn apply_member(&self, mut buf: Vec<u8>, size: usize) -> Option<Vec<u8>> {
        if self.preserves_widths() {
            let mut changed = false;
            for p in &self.items {
                let dest = &mut buf[p.range.start as usize..p.range.end as usize];
                if dest != &*p.data {
                    dest.copy_from_slice(&p.data);
                    changed = true;
                }
            }
            return changed.then_some(buf);
        }
        if let [p] = self.items.as_slice() {
            // One resizing splice can shift the tail once. Its length already
            // proves a change, even for an insertion at the very end.
            buf.reserve_exact(size.saturating_sub(buf.len()));
            buf.splice(
                p.range.start as usize..p.range.end as usize,
                p.data.iter().copied(),
            );
            return Some(buf);
        }
        // Repeated shifts can become quadratic. Reconstruct mixed-width
        // batches in a single pass and recognize cancelling adjacent edits.
        let mut out = Vec::with_capacity(size);
        let mut pos = 0;
        for p in &self.items {
            out.extend_from_slice(&buf[pos..p.range.start as usize]);
            out.extend_from_slice(&p.data);
            pos = p.range.end as usize;
        }
        out.extend_from_slice(&buf[pos..]);
        (out != buf).then_some(out)
    }

    /// Sorted disjoint ranges with unchanged widths preserve every other
    /// byte. Stop on the first difference, including for binary replacements.
    fn differs(&self, file: &mut (impl Read + Seek)) -> Result<bool> {
        let mut buf = [0u8; 8192];
        let mut base = 0;
        let mut end = 0;
        for (i, patch) in self.items.iter().enumerate() {
            let mut pos = patch.range.start;
            let mut data = &*patch.data;
            while !data.is_empty() {
                if pos >= end {
                    // Most real edits differ immediately. Read just the
                    // first range, then group nearby no-op checks within a
                    // single window. Never bridge large sparse gaps.
                    if end == 0 || pos != end {
                        file.seek(SeekFrom::Start(pos))?;
                    }
                    base = pos;
                    let limit = base.saturating_add(buf.len() as u64);
                    end = patch.range.end.min(limit);
                    if i != 0 {
                        for next in &self.items[i + 1..] {
                            if end == limit
                                || next.range.start - end >= 4096
                                || next.range.start >= limit
                            {
                                break;
                            }
                            end = next.range.end.min(limit);
                        }
                    }
                    file.read_exact(&mut buf[..(end - base) as usize])
                        .map_err(|err| match err.kind() {
                            io::ErrorKind::UnexpectedEof => Fault::conflict(),
                            _ => err.into(),
                        })?;
                }
                let n = ((end - pos) as usize).min(data.len());
                let off = (pos - base) as usize;
                if buf[off..off + n] != data[..n] {
                    return Ok(true);
                }
                pos += n as u64;
                data = &data[n..];
            }
        }
        Ok(false)
    }

    /// A content plan needs the original *including* the bytes removed by
    /// each splice. A plain versioned edit can seek over those bytes.
    fn apply<W: Write>(
        &self,
        file: &mut (impl Read + Seek),
        len: u64,
        out: &mut W,
        snapshot: Option<fn(&W) -> Sha256>,
    ) -> Result<Option<[u8; 32]>> {
        file.rewind()?;
        let mut pos = 0;
        let cap = len.min(crate::source::SCAN_BLOCK as u64) as usize;
        // One bounded reader survives all splices. Small adjacent intervals
        // share the same read, including original bytes required by a plan.
        let mut source = io::BufReader::with_capacity(cap, file.take(len));
        let mut buffered = io::BufWriter::with_capacity(crate::source::BLOCK, out);
        let mut digest = None;
        let mut shared = snapshot;
        for patch in &self.items {
            let start = patch.range.start;
            let end = patch.range.end;
            forward(&mut source, &mut buffered, start - pos, &mut digest)?;
            let mut remove = end - start;
            let mut replace = &*patch.data;
            if let Some(fork) = shared {
                // An earlier request may already have its desired value.
                // Share the digest through equal chunks, even across reads.
                if remove == replace.len() as u64 {
                    while !replace.is_empty() {
                        let buf = match source.fill_buf() {
                            Ok([]) => return Err(Fault::conflict()),
                            Ok(bytes) => bytes,
                            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                            Err(e) => return Err(e.into()),
                        };
                        let n = buf.len().min(replace.len());
                        if buf[..n] != replace[..n] {
                            break;
                        }
                        buffered.write_all(&buf[..n])?;
                        source.consume(n);
                        replace = &replace[n..];
                        remove -= n as u64;
                    }
                    if remove == 0 {
                        pos = end;
                        continue;
                    }
                }
                buffered.flush()?;
                digest = Some(fork(buffered.get_ref()));
                shared = None;
            }
            if digest.is_some() {
                forward(&mut source, &mut io::sink(), remove, &mut digest)?;
            } else if end - start <= source.buffer().len() as u64 {
                source.consume((end - start) as usize);
            } else {
                // The entire buffer is discarded before repositioning the
                // underlying file. Reset Take to the original snapshot end.
                source.consume(source.buffer().len());
                let raw = source.get_mut();
                raw.get_mut().seek(SeekFrom::Start(end))?;
                raw.set_limit(len - end);
            }
            buffered.write_all(replace)?;
            pos = end;
        }
        forward(&mut source, &mut buffered, len - pos, &mut digest)?;
        buffered.flush()?;
        if let Some(fork) = shared {
            digest = Some(fork(buffered.get_ref()));
        }
        Ok(digest.map(|hash| hash.finalize().into()))
    }
}

fn forward(
    source: &mut impl BufRead,
    out: &mut impl Write,
    mut len: u64,
    digest: &mut Option<Sha256>,
) -> Result<()> {
    while len != 0 {
        let buf = match source.fill_buf() {
            Ok([]) => return Err(Fault::conflict()),
            Ok(bytes) => bytes,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(err.into()),
        };
        let n = len.min(buf.len() as u64) as usize;
        if let Some(hash) = digest {
            hash.update(&buf[..n]);
        }
        out.write_all(&buf[..n])?;
        source.consume(n);
        len -= n as u64;
    }
    Ok(())
}

fn validate_modes(req: &Request, actions: &[Action<'_>]) -> Result<(bool, bool)> {
    let bytes = matches!(actions.first(), Some(Action::Bytes(..)));
    let json_mode = matches!(actions.first(), Some(Action::Json(..)));
    if bytes && req.encoding.is_some()
        || actions.iter().any(|a| {
            matches!(a, Action::Bytes(..)) != bytes || matches!(a, Action::Json(..)) != json_mode
        })
    {
        return Err(Fault::arg(
            "Keep byte, JSON and text edits separate. Byte edits have no encoding.",
        ));
    }
    Ok((bytes, json_mode))
}

/// Upper bound for reads of the original. Plans hash the complete staging
/// pass and recheck the original on commit (while copying any backup).
#[derive(Clone, Copy)]
pub(crate) enum EditScan {
    ByteRanges { samples: u64 },
    Text,
    Structured,
}
impl EditScan {
    fn commit_charge(self, len: u64, reuse: bool) -> u64 {
        if reuse {
            // Still hash the complete source during staging and recheck it
            // under the publication lock. Readback is charged separately.
            len.saturating_mul(2)
        } else {
            self.charge(len, true)
        }
    }
    pub(crate) fn charge(self, len: u64, commit: bool) -> u64 {
        let selector = match self {
            Self::ByteRanges { samples } => samples,
            Self::Text => len.saturating_add(len.min(3)),
            Self::Structured => len,
        };
        len.saturating_mul(1 + u64::from(commit))
            .saturating_add(selector)
    }
}

/// The pipeline accepts edits on a single original file per step. Never
/// interpret an extracted document position as a physical file offset.
pub(crate) fn validate_pipeline(req: &Request, mcp: bool) -> Result<EditScan> {
    if super::container::selected(req)?.is_some()
        || super::structured::is_picture(req)
        || super::structured::edit_format(req)?.is_some()
    {
        return Err(Fault::unsupported(
            "Use a separate edit for documents, images and archives.",
        ));
    }
    if req.args.contains_key("show_changes") && !req.args.contains_key("dry_run") {
        return Err(Fault::arg("show_changes requires dry_run."));
    }
    if records::requested(req)? {
        if !(1..=MAX_PATCHES as u64).contains(&req.num("expect_matches").unwrap_or(1)) {
            return Err(Fault::arg("Use expect_matches between 1 and 4096."));
        }
        if mcp
            && req
                .s("text")
                .or_else(|| req.s("json"))
                .is_some_and(|s| s.len() > INLINE_MAX)
        {
            return Err(Fault::limit("Inline edits exceed 64 KiB."));
        }
        let kind = req
            .s("as")
            .or_else(|| crate::source::named_record_format(req.logical_name()));
        records::check_target(req, kind)?;
    } else {
        let edits = actions(req, mcp)?;
        let (bytes, json_mode) = validate_modes(req, &edits)?;
        // Reject overlaps that can be proved without opening a file. A
        // later bad selector must not leave an earlier output behind.
        if bytes {
            let mut ranges = edits
                .into_iter()
                .map(|action| {
                    let Action::Bytes(span, _) = action else {
                        unreachable!()
                    };
                    span
                })
                .collect::<Vec<_>>();
            ranges.sort_unstable_by_key(|s| s.start);
            validate_ranges(ranges.iter().copied(), u64::MAX)?;
            let samples = if req.args.contains_key("show_changes") {
                ranges
                    .iter()
                    .take(MAX_PREVIEWS)
                    .map(|span| (span.end - span.start).min(SAMPLE_BYTES as u64))
                    .sum()
            } else {
                0
            };
            return Ok(EditScan::ByteRanges { samples });
        } else if json_mode {
            let mut paths: Vec<&str> = Vec::new();
            let covers = |a: &str, b: &str| {
                b.strip_prefix(a)
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
            };
            for action in edits {
                let Action::Json(path, _) = action else {
                    unreachable!()
                };
                crate::query::validate_pointer(path)?;
                if paths.iter().any(|p| covers(p, path) || covers(path, p)) {
                    return Err(Fault::new("OVERLAP", "JSON edit paths overlap.", 4));
                }
                paths.push(path);
            }
        } else {
            if edits.len() > 1 {
                stream::line_selections(&edits)?;
            }
            return Ok(EditScan::Text);
        }
    }
    Ok(EditScan::Structured)
}

pub(crate) fn run(req: &Request, scope: &Scope, budget: Budget) -> Result<Value> {
    run_checked(req, scope, budget, None, &|_| Ok(()))
}

pub(crate) struct Pipeline<'a> {
    pub scan: &'a Scan,
    pub cost: EditScan,
    pub group: Option<&'a mut Group>,
}

pub(crate) fn run_checked(
    req: &Request,
    scope: &Scope,
    budget: Budget,
    pipeline: Option<Pipeline<'_>>,
    accept: &dyn Fn(&Value) -> Result<()>,
) -> Result<Value> {
    let dry = req.args.contains_key("dry_run");
    let show = req.args.contains_key("show_changes");
    if show && !dry {
        return Err(Fault::arg("show_changes requires dry_run."));
    }
    if req.args.contains_key("all_matches")
        && (super::container::selected(req)?.is_some()
            || super::structured::is_picture(req)
            || super::structured::edit_format(req)?.is_some())
    {
        return Err(Fault::arg(
            "Use all_matches only with literal edits on a text file.",
        ));
    }
    if let Some(name) = super::container::selected(req)? {
        return super::container::edit(req, scope, budget, name);
    }
    if super::structured::is_picture(req) {
        return super::structured::picture(req, scope, budget);
    }
    if let Some(format) = super::structured::edit_format(req)? {
        return super::structured::edit(req, scope, budget, format);
    }
    let mut dst = Destination::open(req, scope, true)?;
    let stamp = dst.original_stamp()?;
    let len = stamp.len;
    let (ready, limit, meter) = if let Some(pipeline) = pipeline {
        let saved = match pipeline.group {
            Some(group) => group.take(req, stamp)?,
            None => None,
        };
        let charge = if dry {
            pipeline.cost.charge(len, false)
        } else {
            pipeline.cost.commit_charge(len, saved.is_some())
        };
        pipeline.scan.charge(charge)?;
        (saved, Some(len), Some(pipeline.scan))
    } else {
        (None, req.num("max_scan_bytes"), None)
    };
    let (resolved, receipt) = match ready {
        Some(changes) => changes,
        None => Resolved::locate(req, scope, &mut dst, limit)?,
    };
    if let Some(scan) = meter {
        if req.args.contains_key("verify") {
            scan.charge(resolved.size)?;
        }
    }
    resolved.apply(req, dst, receipt, budget, accept)
}

struct Resolved {
    patches: Patches,
    size: u64,
}

impl Resolved {
    fn locate(
        req: &Request,
        scope: &Scope,
        dst: &mut Destination<'_>,
        scan_limit: Option<u64>,
    ) -> Result<(Self, Value)> {
        let (file, len) = dst.original()?;
        if scan_limit.is_some_and(|limit| len > limit) {
            return Err(Fault::limit("File exceeds max_scan_bytes."));
        }
        let (patches, size, receipt) = prepare(req, scope, file, len, |file, patches, receipt| {
            records::locate(req, scope, file, None, scan_limit, patches, receipt)
        })?;
        Ok((Self { patches, size }, receipt))
    }

    fn apply(
        &self,
        req: &Request,
        mut dst: Destination<'_>,
        receipt: Value,
        budget: Budget,
        accept: &dyn Fn(&Value) -> Result<()>,
    ) -> Result<Value> {
        let patches = &self.patches;
        let size = self.size;
        let plan = dst.plan();
        // All selectors have been reduced to sorted, disjoint physical ranges.
        // When every replacement preserves its own width, unchanged intervals
        // are identical by construction, regardless of the original selector.
        let change = if !plan && req.s("output").is_none() && patches.preserves_widths() {
            Some(patches.differs(dst.original()?.0)?)
        } else {
            None
        };
        let mut out = match change {
            Some(changed) => dst.compared(size, changed)?,
            None => dst.result(Some(size))?,
        };
        if change != Some(false) {
            let (file, len) = dst.original()?;
            if let Some(clone) = out.clone_for_patch(file, len)? {
                patches.patch_clone(clone)?;
            } else {
                out.source_digest =
                    patches.apply(file, len, &mut out, plan.then_some(Stage::plan_digest))?;
            }
        }
        dst.finish_checked(out, receipt, budget, || Ok(()), accept)
    }
}

fn prepare<T: Read + Seek>(
    req: &Request,
    scope: &Scope,
    file: &mut T,
    len: u64,
    locate_records: impl FnOnce(&T, &mut Patches, &mut Value) -> Result<()>,
) -> Result<(Patches, u64, Value)> {
    let records = records::requested(req)?;
    let actions = if records {
        Vec::new()
    } else {
        actions(req, scope.mcp)?
    };
    let (bytes, json_mode) = validate_modes(req, &actions)?;
    let mode = if records {
        "records"
    } else if bytes {
        "bytes"
    } else if json_mode {
        "json"
    } else {
        "text"
    };
    let mut receipt = json!({"v":1,"op":"edit","state":"done","mode":mode,"resource":req.resource(),"committed":true});
    let mut patches = Patches {
        items: Vec::new(),
        remaining: req
            .num("max_input_bytes")
            .unwrap_or(u64::MAX)
            .min(MAX_DOCUMENT as u64),
        show: req.args.contains_key("show_changes"),
    };
    if records {
        locate_records(file, &mut patches, &mut receipt)?;
    } else if bytes {
        for action in actions {
            let Action::Bytes(span, data) = action else {
                unreachable!()
            };
            patches.push(span, data.into(), None)?;
        }
        patches.sort(len)?;
    } else {
        let enc = if json_mode {
            text::locate(file, len, req.encoding, &actions, &mut patches)?
        } else {
            let (encoding, literal) =
                stream::locate(file, len, req.encoding, &actions, &mut patches)?;
            if literal {
                receipt["bom_as_data"] = true.into();
            }
            encoding
        };
        receipt["encoding"] = enc.name().into();
    }
    let size = patches.result_len(len)?;
    if (json_mode || receipt["format"] == "json") && size > MAX_DOCUMENT as u64 {
        return Err(Fault::limit(
            "The edited JSON document exceeds the 32 MiB reader limit.",
        ));
    }
    receipt["change_count"] = patches.items.len().into();
    if req.args.contains_key("dry_run") {
        patches.describe(file, bytes, req.args.contains_key("compact"), &mut receipt)?;
    }
    Ok((patches, size, receipt))
}
pub(super) fn member(
    req: &Request,
    scope: &Scope,
    container: &str,
    file: &std::fs::File,
    data: Vec<u8>,
) -> Result<(Option<Vec<u8>>, Value)> {
    let mut reader = std::io::Cursor::new(data.as_slice());
    let len = data.len() as u64;
    let (patches, size, receipt) = prepare(req, scope, &mut reader, len, |_, patches, receipt| {
        records::locate(
            req,
            scope,
            file,
            Some((container, &data)),
            req.num("max_scan_bytes"),
            patches,
            receipt,
        )
    })?;
    if size > MAX_DOCUMENT as u64 {
        return Err(Fault::limit("Resulting archive member exceeds 32 MiB."));
    }
    Ok((patches.apply_member(data, size as usize), receipt))
}

#[cfg(test)]
mod splice_tests {
    use super::*;
    use std::io::Cursor;

    struct Metered {
        data: Cursor<Vec<u8>>,
        reads: usize,
        bytes: u64,
        seeks: usize,
    }
    impl Read for Metered {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.reads += 1;
            let size = self.data.read(buf)?;
            self.bytes += size as u64;
            Ok(size)
        }
    }
    impl Seek for Metered {
        fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
            self.seeks += 1;
            self.data.seek(from)
        }
    }

    #[test]
    fn literal_prefix_stays_within_the_pipeline_scan_charge() {
        for original in ["x\u{feff}data", "x\u{feff}", "x", "\u{feff}x\u{feff}"] {
            let mut input = Metered {
                data: Cursor::new(original.as_bytes().to_vec()),
                reads: 0,
                bytes: 0,
                seeks: 0,
            };
            let action = Action::Literal {
                old: "x",
                new: "",
                count: Some(1),
                lines: None,
            };
            let mut patches = Patches {
                items: vec![],
                remaining: 32,
                show: false,
            };
            let len = original.len() as u64;
            let (_, literal) =
                stream::locate(&mut input, len, None, &[action], &mut patches).unwrap();
            assert_eq!(literal, original.starts_with("x\u{feff}"));
            assert!(
                input.bytes + len <= EditScan::Text.charge(len, false),
                "read {} bytes to locate edits in {len} bytes",
                input.bytes
            );
        }
    }

    #[test]
    fn owned_member_preserves_noops_and_reuses_the_expanded_bytes() {
        let edited = |steps: &[(u64, u64, &[u8])], reuse: bool| -> Option<Vec<u8>> {
            let mut patches = Patches {
                items: vec![],
                remaining: 100,
                show: false,
            };
            let mut buf = Vec::with_capacity(32);
            buf.extend_from_slice(b"abcdefghij");
            let address = buf.as_ptr();
            for &(start, end, data) in steps {
                patches
                    .push(Span { start, end }, data.into(), None)
                    .unwrap();
            }
            let len = buf.len() as u64;
            patches.sort(len).unwrap();
            let size = patches.result_len(len).unwrap() as usize;
            let result = patches.apply_member(buf, size);
            if let Some(content) = &result {
                if reuse {
                    assert_eq!(address, content.as_ptr());
                }
                assert_eq!(content.len(), size);
            }
            result
        };
        assert_eq!(edited(&[], true), None);
        assert_eq!(edited(&[(1, 3, b"bc"), (6, 7, b"g")], true), None);
        assert_eq!(
            edited(&[(3, 4, b"X"), (0, 1, b"a"), (8, 10, b"YZ")], true).unwrap(),
            b"abcXefghYZ"
        );
        assert_eq!(edited(&[(1, 3, b"")], true).unwrap(), b"adefghij");
        assert_eq!(edited(&[(10, 10, b"klm")], true).unwrap(), b"abcdefghijklm");
        // Changing two adjacent widths can still produce the original bytes.
        assert_eq!(edited(&[(1, 2, b"bc"), (2, 3, b"")], false), None);
        assert_eq!(
            edited(&[(1, 2, b"xy"), (4, 5, b"")], false).unwrap(),
            b"axycdfghij"
        );
    }

    #[test]
    fn reviewed_splice_forks_the_original_digest_at_the_first_change() {
        const FIRST: usize = crate::source::SCAN_BLOCK + 37;
        let original: Vec<u8> = (0..FIRST + 40).map(|n| (n % 251) as u8).collect();
        let mut patches = Patches {
            items: vec![],
            remaining: 32,
            show: false,
        };
        patches
            .push(
                Span {
                    start: FIRST as u64,
                    end: FIRST as u64 + 9,
                },
                b"edit".to_vec().into(),
                None,
            )
            .unwrap();
        patches.sort(original.len() as u64).unwrap();
        let mut out = Vec::new();
        let digest = patches
            .apply(
                &mut Cursor::new(&original),
                original.len() as u64,
                &mut out,
                Some(|prefix: &Vec<u8>| {
                    assert_eq!(prefix.len(), FIRST);
                    Sha256::new().chain_update(prefix)
                }),
            )
            .unwrap();
        assert_eq!(digest, Some(Sha256::digest(&original).into()));
        assert_eq!(
            out,
            [&original[..FIRST], b"edit", &original[FIRST + 9..]].concat()
        );
    }

    #[test]
    fn disjoint_ranges_only_touch_selected_bytes_of_a_staged_clone() {
        let mut patches = Patches {
            items: vec![],
            remaining: 20,
            show: false,
        };
        for start in [0, 6, 19] {
            patches
                .push(
                    Span {
                        start,
                        end: start + 1,
                    },
                    vec![b'X'].into(),
                    None,
                )
                .unwrap();
        }
        let mut copy = Cursor::new(b"01234567890123456789".to_vec());
        patches.patch_clone(&mut copy).unwrap();
        assert_eq!(copy.get_ref(), b"X12345X789012345678X");
        patches.items[2].range.start -= 1;
        assert!(patches.patch_clone(&mut copy).is_err());
    }

    #[test]
    fn reviewed_ranges_share_digest_until_bytes_actually_differ() {
        const BLOCK: usize = crate::source::SCAN_BLOCK;
        let data = vec![b'x'; 6 * BLOCK + 30];
        for change in [false, true] {
            let mut patches = Patches {
                items: vec![],
                remaining: 1024,
                show: false,
            };
            for pos in [0, BLOCK - 3, 2 * BLOCK, 5 * BLOCK] {
                let start = pos as u64;
                let byte = if change && pos == 5 * BLOCK {
                    b'y'
                } else {
                    b'x'
                };
                patches
                    .push(
                        Span {
                            start,
                            end: start + 10,
                        },
                        vec![byte; 10].into(),
                        None,
                    )
                    .unwrap();
            }
            patches.sort(data.len() as u64).unwrap();
            let mut out = Vec::new();
            let before = patches
                .apply(
                    &mut Cursor::new(&data),
                    data.len() as u64,
                    &mut out,
                    Some(|prefix: &Vec<u8>| {
                        assert!(prefix.len() >= 5 * BLOCK);
                        Sha256::new().chain_update(prefix)
                    }),
                )
                .unwrap();
            assert_eq!(before, Some(Sha256::digest(&data).into()));
            let mut expected = data.clone();
            if change {
                expected[5 * BLOCK..5 * BLOCK + 10].fill(b'y');
            }
            assert_eq!(out, expected);
        }
    }

    #[test]
    fn dense_splices_share_reads_without_crossing_the_original_end() {
        let len: usize = 1024 * 1024;
        let original = (0..len).map(|i| (i % 251) as u8).collect::<Vec<_>>();
        let mut patches = Patches {
            items: Vec::new(),
            remaining: 1 << 20,
            show: false,
        };
        let mut expected = original.clone();
        for i in (0..4096).rev() {
            let offset = i * 256 + 42;
            let data = [(i % 193) as u8, 0xff];
            expected[offset..offset + 2].copy_from_slice(&data);
            patches
                .push(
                    Span {
                        start: offset as u64,
                        end: offset as u64 + 2,
                    },
                    data.to_vec().into(),
                    None,
                )
                .unwrap();
        }
        patches.sort(len as u64).unwrap();
        for plan in [true, false] {
            let mut file = Metered {
                data: Cursor::new([original.as_slice(), b"later append"].concat()),
                reads: 0,
                bytes: 0,
                seeks: 0,
            };
            let mut out = Vec::new();
            let digest = patches
                .apply(
                    &mut file,
                    len as u64,
                    &mut out,
                    plan.then_some(|bytes| Sha256::new().chain_update(bytes)),
                )
                .unwrap();
            assert_eq!(out, expected);
            assert_eq!(digest, plan.then(|| Sha256::digest(&original).into()));
            assert_eq!(file.bytes, len as u64);
            assert_eq!(file.reads, len.div_ceil(crate::source::SCAN_BLOCK));
            assert_eq!(file.seeks, 1);
        }
    }

    #[test]
    fn equal_ranges_group_local_lookups_and_skip_unrelated_bytes() {
        let mut patches = Patches {
            items: Vec::new(),
            remaining: 1 << 16,
            show: false,
        };
        let len = 1 << 20;
        for n in 0..4096 {
            let start = n * 128 + 8;
            patches
                .push(
                    Span {
                        start,
                        end: start + 1,
                    },
                    vec![0].into(),
                    None,
                )
                .unwrap();
        }
        let mut file = Metered {
            data: Cursor::new(vec![0; len]),
            reads: 0,
            bytes: 0,
            seeks: 0,
        };
        assert!(!patches.differs(&mut file).unwrap());
        assert!(
            file.reads <= 70 && file.seeks <= 70,
            "{} reads, {} seeks",
            file.reads,
            file.seeks
        );
        assert!(file.bytes <= 1 << 19);
        // A distant update should not fetch the intervening gap.
        patches.items.truncate(2);
        patches.items[1].range = Span {
            start: 700000,
            end: 700001,
        };
        patches
            .push(
                Span {
                    start: 900000,
                    end: 920000,
                },
                vec![0; 20000].into(),
                None,
            )
            .unwrap();
        file.bytes = 0;
        assert!(!patches.differs(&mut file).unwrap());
        assert_eq!(file.bytes, 20002);
        file.data.get_mut()[919999] = 1;
        assert!(patches.differs(&mut file).unwrap());
        file.data.get_mut().truncate(919999);
        assert_eq!(
            patches.differs(&mut file).unwrap_err().code,
            "VERSION_CONFLICT"
        );
        file.data.get_mut()[8] = 2;
        file.bytes = 0;
        assert!(patches.differs(&mut file).unwrap());
        assert_eq!(file.bytes, 1);
    }

    #[test]
    fn inserts_deletes_and_boundary_crossing_ranges_preserve_the_snapshot() {
        let size = crate::source::SCAN_BLOCK;
        let original = vec![b'z'; 4 * size + 17];
        let mut patches = Patches {
            items: Vec::new(),
            remaining: 32,
            show: false,
        };
        for (a, b, s) in [
            (0, 0, "START"),
            (size - 2, size + 4, "X"),
            (size + 4, size * 3 + 9, ""),
            (original.len(), original.len(), "END"),
        ] {
            patches
                .push(
                    Span {
                        start: a as u64,
                        end: b as u64,
                    },
                    s.as_bytes().into(),
                    None,
                )
                .unwrap();
        }
        let len = original.len() as u64;
        patches.sort(len).unwrap();
        let expected = [
            b"START".as_slice(),
            &original[..size - 2],
            b"X",
            &original[size * 3 + 9..],
            b"END",
        ]
        .concat();
        for plan in [true, false] {
            let mut out = Vec::new();
            let digest = patches
                .apply(
                    &mut Cursor::new(&original),
                    len,
                    &mut out,
                    plan.then_some(|bytes| Sha256::new().chain_update(bytes)),
                )
                .unwrap();
            assert_eq!(out, expected);
            assert_eq!(digest, plan.then(|| Sha256::digest(&original).into()));
        }
        let mut truncated = Cursor::new(&original[..size + 1]);
        assert_eq!(
            patches
                .apply(
                    &mut truncated,
                    len,
                    &mut io::sink(),
                    Some(|_| Sha256::new())
                )
                .unwrap_err()
                .code,
            "VERSION_CONFLICT"
        );
    }
}
