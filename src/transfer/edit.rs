//! Resolve all selectors against one version, then splice disjoint ranges of
//! the original bytes. Text and JSON are decoded for locating ranges only.
mod records;
mod stream;
mod text;
use super::{copy, publish::Destination, INLINE_MAX};
use crate::{
    budget::Budget,
    contract::{edit_fields, Request, Span, Type},
    error::{Fault, Result},
    scope::Scope,
    source::MAX_DOCUMENT,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::{
    io::{self, Read, Seek, SeekFrom, Write},
    rc::Rc,
};

pub(crate) const MAX_STEPS: usize = 64;
pub(crate) const MAX_PATCHES: usize = 4096;
const MAX_PREVIEWS: usize = 8;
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
        count: usize,
    },
    Lines(Span, LineChange<'a>),
    Bytes(Span, Vec<u8>),
    Json(&'a str, String),
}
fn parse(step: &Map<String, Value>, fields: usize) -> Result<Action<'_>> {
    let bad = || {
        Fault::arg("Choose old and new, lines with text or delete, bytes with base64/text/delete, or path with json/text.")
    };
    let get = |k: &str| step.get(k).and_then(Value::as_str);
    let has = |k: &str| step.contains_key(k);
    let delete = step.get("delete").and_then(Value::as_bool).unwrap_or(false);
    let n = fields - usize::from(has("delete") && !delete);
    let text = get("text");
    if let Some(old) = get("old") {
        let new = get("new").ok_or_else(bad)?;
        if old.is_empty() || n != 2 + usize::from(has("expect_matches")) {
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
            count: count as usize,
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
        return Ok(Action::Lines(Span::one_based(lines)?, change));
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
            .map(|v| {
                v.as_object()
                    .ok_or_else(|| Fault::arg("Every edit must be an object."))
            })
            .collect::<Result<Vec<_>>>()?
    } else {
        vec![&req.args]
    };
    for step in steps {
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
                return Err(Fault::arg("Unknown or invalid field in an edit."));
            }
            size += v.as_str().map_or(0, str::len);
        }
        if mcp && size > INLINE_MAX {
            return Err(Fault::limit("Inline edits exceed 64 KiB."));
        }
        result.push(parse(step, if batch { step.len() } else { single })?);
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
        let mut previous: Option<Span> = None;
        for p in &self.items {
            if p.range.end > len {
                return Err(Fault::arg("An edit extends beyond the original file."));
            }
            if previous.is_some_and(|s| s.end > p.range.start || s.start == p.range.start) {
                return Err(Fault::new(
                    "OVERLAP",
                    "Editing ranges overlap or have the same start. No changes made.",
                    4,
                ));
            }
            previous = Some(p.range);
        }
        Ok(())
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
        receipt: &mut Value,
    ) -> Result<()> {
        let mut changes = Vec::new();
        for item in self.items.iter_mut().take(MAX_PREVIEWS) {
            let Span { start, end } = item.range;
            let mut desc = item.preview.take().unwrap_or_else(|| json!({}));
            desc["start"] = start.into();
            desc["end"] = end.into();
            desc["insert_bytes"] = item.data.len().into();
            if bytes && self.show {
                file.seek(SeekFrom::Start(start))?;
                let mut sample = vec![0u8; (end - start).min(96) as usize];
                file.read_exact(&mut sample)?;
                desc["before_b64"] = STANDARD.encode(&sample).into();
                desc["after_b64"] = STANDARD
                    .encode(&item.data[..item.data.len().min(96)])
                    .into();
                if end - start > 96 || item.data.len() > 96 {
                    desc["truncated"] = true.into();
                }
            }
            changes.push(desc);
        }
        if self.items.len() > changes.len() {
            receipt["changes_omitted"] = (self.items.len() - changes.len()).into();
        }
        receipt["changes"] = changes.into();
        Ok(())
    }
    /// Sorted disjoint ranges with unchanged widths preserve every other
    /// byte. Stop on the first difference, including for binary replacements.
    fn differs(&self, file: &mut (impl Read + Seek)) -> Result<bool> {
        let mut buffer = [0u8; 8192];
        for patch in &self.items {
            file.seek(SeekFrom::Start(patch.range.start))?;
            for part in patch.data.chunks(buffer.len()) {
                let buf = &mut buffer[..part.len()];
                file.read_exact(buf).map_err(|err| match err.kind() {
                    io::ErrorKind::UnexpectedEof => Fault::conflict(),
                    _ => err.into(),
                })?;
                if buf != part {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    /// A content plan needs the original *including* the bytes removed by
    /// each splice. A plain versioned edit can seek over those bytes.
    fn apply(
        &self,
        file: &mut (impl Read + Seek),
        len: u64,
        out: &mut dyn Write,
        plan: bool,
    ) -> Result<Option<[u8; 32]>> {
        file.rewind()?;
        let mut pos = 0;
        let mut buffered = io::BufWriter::with_capacity(crate::source::BLOCK, out);
        let mut digest = plan.then(Sha256::new);
        for patch in &self.items {
            let prefix = patch.range.start - pos;
            if let Some(hash) = &mut digest {
                let mut reader = HashReader(file, hash);
                copy::exact(&mut reader, &mut buffered, prefix)?;
                copy::exact(
                    &mut reader,
                    &mut io::sink(),
                    patch.range.end - patch.range.start,
                )?;
            } else {
                copy::exact(file, &mut buffered, prefix)?;
                file.seek(SeekFrom::Start(patch.range.end))?;
            }
            buffered.write_all(&patch.data)?;
            pos = patch.range.end;
        }
        if let Some(hash) = &mut digest {
            copy::exact(&mut HashReader(file, hash), &mut buffered, len - pos)?;
        } else {
            copy::exact(file, &mut buffered, len - pos)?;
        }
        buffered.flush()?;
        Ok(digest.map(|hash| hash.finalize().into()))
    }
}

struct HashReader<'a, R>(&'a mut R, &'a mut Sha256);
impl<R: Read> Read for HashReader<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.0.read(buf)?;
        self.1.update(&buf[..n]);
        Ok(n)
    }
}

pub(crate) fn run(req: &Request, scope: &Scope, budget: Budget) -> Result<Value> {
    let dry = req.args.contains_key("dry_run");
    let show = req.args.contains_key("show_changes");
    if show && !dry {
        return Err(Fault::arg("show_changes requires dry_run."));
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
    let (file, len) = dst.original()?;
    if req.num("max_scan_bytes").is_some_and(|limit| len > limit) {
        return Err(Fault::limit("File exceeds max_scan_bytes."));
    }
    let (patches, size, receipt) = prepare(req, scope, file, len, |file, patches, receipt| {
        records::locate(req, scope, file, None, patches, receipt)
    })?;
    let plan = dst.plan();
    let change = if !plan
        && req.s("output").is_none()
        && receipt["mode"] == "bytes"
        && patches
            .items
            .iter()
            .all(|p| p.range.end - p.range.start == p.data.len() as u64)
    {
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
        out.source_digest = patches.apply(file, len, &mut out, plan)?;
    }
    dst.finish(out, receipt, budget, || Ok(()))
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
            stream::locate(file, len, req.encoding, &actions, &mut patches)?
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
        patches.describe(file, bytes, &mut receipt)?;
    }
    Ok((patches, size, receipt))
}
pub(super) fn member(
    req: &Request,
    scope: &Scope,
    container: &str,
    file: &std::fs::File,
    data: &[u8],
) -> Result<(Vec<u8>, Value)> {
    let mut reader = std::io::Cursor::new(data);
    let len = data.len() as u64;
    let (patches, size, receipt) = prepare(req, scope, &mut reader, len, |_, patches, receipt| {
        records::locate(req, scope, file, Some((container, data)), patches, receipt)
    })?;
    if size > MAX_DOCUMENT as u64 {
        return Err(Fault::limit("Resulting archive member exceeds 32 MiB."));
    }
    let mut bytes = Vec::with_capacity(size as usize);
    patches.apply(&mut reader, len, &mut bytes, false)?;
    Ok((bytes, receipt))
}
