//! The selectors here are logical positions. A document edit must never pass
//! an extracted offset to the raw byte patcher, even on an error.
use super::{publish::Destination, Sink, Source, INLINE_MAX};
use crate::{
    budget::Budget,
    contract::{Request, Span},
    encoding::Encoding,
    error::{Fault, Result},
    scope::Scope,
    source::{MAX_DOCUMENT, MAX_RECORD},
};
use serde_json::{json, Map, Value};
use std::{
    io::{Read, Write},
    path::Path,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Format {
    Word,
    Book,
    Slides,
    Pdf,
}
use Format::*;
impl Format {
    fn parse(kind: &str) -> Option<Self> {
        [Word, Book, Slides, Pdf]
            .into_iter()
            .find(|f| f.name().eq_ignore_ascii_case(kind))
    }
    pub(crate) fn extension(name: &str) -> Option<Self> {
        Path::new(name).extension()?.to_str().and_then(Self::parse)
    }
    pub fn name(self) -> &'static str {
        match self {
            Word => "docx",
            Book => "xlsx",
            Slides => "pptx",
            Pdf => "pdf",
        }
    }
    pub(crate) fn key(self) -> &'static str {
        match self {
            Word => "paragraphs",
            Book => "cells",
            Slides => "slides",
            Pdf => "pages",
        }
    }
}

pub(crate) fn non_native(path: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(|s| s.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "doc"
                    | "xls"
                    | "ppt"
                    | "docm"
                    | "xlsm"
                    | "pptm"
                    | "xlsb"
                    | "odt"
                    | "ods"
                    | "odp"
                    | "dot"
                    | "dotx"
                    | "dotm"
                    | "pps"
                    | "ppsx"
                    | "ppsm"
                    | "potx"
                    | "xltx"
                    | "xltm"
                    | "jar"
                    | "epub"
                    | "whl"
            )
        })
}
fn resolve(req: &Request) -> Result<Option<Format>> {
    if non_native(req.resource()) || req.s("output").is_some_and(non_native) {
        return Err(Fault::unsupported("This container has no native editor. Use a byte-preserving copy or a DOCX, XLSX, PPTX or PDF."));
    }
    let declared = req.s("as").and_then(Format::parse);
    let inferred = Format::extension(req.resource());
    let format = declared.or(inferred);
    if inferred.zip(declared).is_some_and(|(a, b)| a != b)
        || format
            .zip(req.s("output").and_then(Format::extension))
            .is_some_and(|(a, b)| a != b)
    {
        return Err(Fault::arg(
            "Document types disagree. Keep the same format or use a raw copy.",
        ));
    }
    Ok(format)
}

pub(super) fn write_format(req: &Request) -> Result<Option<Format>> {
    // A file source is a byte-preserving copy unless conversion is explicit.
    let special = req.s("sheet").is_some() || req.s("json").is_some();
    let declared = req.s("as").and_then(Format::parse);
    if declared.is_none() && !special && req.s("text").is_none() {
        if req.s("mode") == Some("append") && Format::extension(req.resource()).is_some() {
            return Err(Fault::arg(
                "Use text or an explicit document format to append to a document.",
            ));
        }
        return Ok(None);
    }
    let fmt = resolve(req)?;
    if special && fmt != Some(Book) {
        return Err(Fault::arg("Use sheet or json with an XLSX destination."));
    }
    Ok(fmt)
}

pub(super) fn edit_format(req: &Request) -> Result<Option<Format>> {
    let special = |a: &Map<String, Value>| {
        ["pages", "paragraphs", "slides", "sheet", "cells"]
            .iter()
            .any(|k| a.contains_key(*k))
    };
    let steps = req.args.get("edits").and_then(Value::as_array);
    let logical = special(&req.args)
        || steps.is_some_and(|s| s.iter().any(|v| v.as_object().is_some_and(special)));
    let explicit = req.s("as").and_then(Format::parse);
    if !logical
        && explicit.is_none()
        && (req.s("bytes").is_some()
            || steps.is_some_and(|s| s.iter().any(|v| v.get("bytes").is_some())))
    {
        return Ok(None);
    }
    let fmt = resolve(req)?;
    if logical && fmt.is_none() {
        return Err(Fault::arg(
            "Use the document extension or specify as with the document type.",
        ));
    }
    Ok(fmt)
}

pub(crate) enum Change<'a> {
    Literal {
        old: &'a str,
        new: &'a str,
        expected: usize,
    },
    Text {
        value: &'a str,
        insert: Option<&'a str>,
    },
    Cell(Value),
    Clear,
}
pub(crate) struct Step<'a> {
    pub span: Span,
    pub sheet: Option<&'a str>,
    pub cells: Option<&'a str>,
    pub change: Change<'a>,
}
impl Step<'_> {
    pub fn check(&self, total: usize) -> Result<()> {
        if self.span.end != Span::ALL.end && self.span.end > total as u64 {
            return Err(Fault::arg("The complete document range must exist."));
        }
        Ok(())
    }
    pub fn includes(&self, n: usize) -> bool {
        n as u64 > self.span.start && n as u64 <= self.span.end
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Job<'a> {
    Make {
        body: &'a str,
        sheet: Option<&'a str>,
        typed: bool,
    },
    Edit(&'a [Step<'a>]),
}
pub(crate) fn overlap() -> Fault {
    Fault::new(
        "OVERLAP",
        "Two edits select overlapping document content.",
        4,
    )
}
pub(crate) fn mismatch() -> Fault {
    Fault::new(
        "MATCH_COUNT",
        "Document match count differs from the requested count. Review the selected area.",
        4,
    )
}

pub(crate) struct Report {
    pub show: bool,
    dry: bool,
    limit: u64,
    found: Vec<usize>,
    pub count: usize,
    changes: Vec<Value>,
    pub info: Map<String, Value>,
}
impl Report {
    fn new(req: &Request, steps: usize) -> Self {
        Self {
            show: req.args.contains_key("show_changes"),
            dry: req.args.contains_key("dry_run"),
            limit: req
                .num("max_input_bytes")
                .unwrap_or(u64::MAX)
                .min(MAX_DOCUMENT as u64),
            found: vec![0; steps],
            count: 0,
            changes: Vec::new(),
            info: Map::new(),
        }
    }
    pub fn record(
        &mut self,
        index: usize,
        size: usize,
        mut at: Value,
        before: &Value,
        after: &Value,
    ) -> Result<()> {
        self.count += 1;
        self.found[index] += 1;
        if self.count > 4096 {
            return Err(Fault::limit("Limit document changes to 4096 locations."));
        }
        self.limit = self
            .limit
            .checked_sub(size as u64)
            .ok_or_else(super::too_large)?;
        if self.dry && self.changes.len() < 8 {
            if self.show {
                for (key, value) in [("before", before), ("after", after)] {
                    if let Some(s) = value.as_str().filter(|s| s.chars().nth(96).is_some()) {
                        at[key] = s.chars().take(96).collect::<String>().into();
                        at["truncated"] = true.into();
                    } else {
                        at[key] = value.clone();
                    }
                }
            }
            self.changes.push(at);
        }
        Ok(())
    }
    pub fn literal(&mut self, index: usize, step: &Step, at: Value) -> Result<()> {
        let Change::Literal { old, new, expected } = step.change else {
            return Err(Fault::arg("Expected old and new."));
        };
        if self.found[index] >= expected {
            return Err(self.mismatch_at(index));
        }
        self.record(index, new.len(), at, &json!(old), &json!(new))
    }
    fn mismatch_at(&self, index: usize) -> Fault {
        if self.found.len() > 1 {
            mismatch().at_edit(index + 1)
        } else {
            mismatch()
        }
    }
    pub fn check(&self, steps: &[Step]) -> Result<()> {
        for (i, (s, &n)) in steps.iter().zip(&self.found).enumerate() {
            if let Change::Literal { expected, .. } = s.change {
                if n != expected {
                    return Err(self.mismatch_at(i));
                }
            } else if n == 0 {
                return Err(self.mismatch_at(i));
            }
        }
        Ok(())
    }
    pub(super) fn finish(self, receipt: &mut Value) {
        receipt.as_object_mut().expect("receipt").extend(self.info);
        if !self.found.is_empty() {
            receipt["change_count"] = self.count.into();
            if self.dry {
                if self.changes.len() < self.count {
                    receipt["changes_omitted"] = (self.count - self.changes.len()).into();
                }
                receipt["changes"] = self.changes.into();
            }
        }
    }
}
pub(crate) fn matches(text: &str, old: &str) -> Result<Vec<std::ops::Range<usize>>> {
    let mut found = Vec::new();
    let mut start = 0;
    let finder = memchr::memmem::Finder::new(old.as_bytes());
    while let Some(offset) = finder.find(&text.as_bytes()[start..]) {
        let at = start + offset;
        if found.len() >= 4096 {
            return Err(mismatch());
        }
        if found
            .last()
            .is_some_and(|r: &std::ops::Range<usize>| r.end > at)
        {
            return Err(overlap());
        }
        found.push(at..at + old.len());
        start = at + 1;
    }
    Ok(found)
}

pub(super) const COMMON: &[&str] = &[
    "resource",
    "as",
    "if_plan",
    "if_version",
    "backup",
    "dry_run",
    "verify",
    "compact",
    "max_bytes",
    "max_tokens",
    "max_input_bytes",
    "max_scan_bytes",
    "expect_bytes",
];

fn edits<'a>(req: &'a Request, fmt: Format, mcp: bool) -> Result<Vec<Step<'a>>> {
    let batch = req.args.get("edits").and_then(Value::as_array);
    let control = |k: &str| COMMON.contains(&k) || matches!(k, "output" | "show_changes" | "edits");
    if batch
        .is_some_and(|list| !(1..=64).contains(&list.len()) || req.args.keys().any(|k| !control(k)))
    {
        return Err(Fault::arg(
            "Use 1..64 document edits without additional selectors.",
        ));
    }
    let entries = if let Some(list) = batch {
        list.iter()
            .map(|v| {
                v.as_object()
                    .ok_or_else(|| Fault::arg("Expected an object for each change."))
            })
            .collect::<Result<Vec<_>>>()?
    } else {
        vec![&req.args]
    };
    let mut size = 0;
    let mut steps = Vec::new();
    for fields in entries {
        let mut n = 0;
        for (k, v) in fields {
            let key = k.as_str();
            if batch.is_none() && control(key) {
                continue;
            }
            match key {
                "expect_matches" if v.is_u64() => {}
                "delete" if v.is_boolean() => {
                    if v == false {
                        continue;
                    }
                }
                "sheet" if fmt == Book && v.as_str().is_some_and(|s| !s.is_empty()) => continue,
                name if name == fmt.key() && v.is_string() => continue,
                "old" | "new" | "text" | "json" | "insert" if v.is_string() => {
                    let bytes = v.as_str().unwrap().len();
                    if bytes > MAX_RECORD {
                        return Err(Fault::limit("A document edit exceeds 8 MiB."));
                    }
                    size += bytes;
                }
                _ => {
                    return Err(Fault::arg(
                        "Invalid selector or value type for this document.",
                    ))
                }
            }
            n += 1;
        }
        if mcp && size > INLINE_MAX {
            return Err(Fault::limit("Inline edits exceed 64 KiB."));
        }
        let get = |k: &str| fields.get(k).and_then(Value::as_str);
        let sheet = get("sheet");
        let cells = get("cells");
        let span = if fmt == Book {
            if cells.is_none() {
                return Err(Fault::arg("Use cells with an Excel address or rectangle."));
            }
            if cells.is_some_and(|s| s.contains(['!', '$'])) {
                return Err(Fault::arg(if mcp || batch.is_some() {
                    "For edits, pass sheet and cells separately. Use a plain A1 range without $."
                } else {
                    "For edits, use --sheet NAME --cells A1 with a plain range without $."
                }));
            }
            Span::ALL
        } else if let Some(value) = get(fmt.key()) {
            let range = Span::one_based(value, fmt.key())?;
            if range.end == Span::ALL.end {
                return Err(Fault::arg("Invalid document range."));
            }
            range
        } else {
            Span::ALL
        };
        let invalid = || {
            Fault::arg(
                "Use old/new, text on one paragraph or an Excel cell, or json/delete on cells.",
            )
        };
        let change = if let (Some(old), Some(new)) = (get("old"), get("new")) {
            let expected = fields
                .get("expect_matches")
                .and_then(Value::as_u64)
                .unwrap_or(1);
            if old.is_empty()
                || !(1..=4096).contains(&expected)
                || n != 2 + usize::from(fields.contains_key("expect_matches"))
            {
                return Err(invalid());
            }
            Change::Literal {
                old,
                new,
                expected: expected as usize,
            }
        } else if let Some(value) = get("text") {
            let insert = get("insert");
            if n != 1 + usize::from(insert.is_some())
                || !matches!(insert, None | Some("before" | "after"))
                || !(fmt == Book && insert.is_none() || fmt == Word && span.end == span.start + 1)
            {
                return Err(invalid());
            }
            Change::Text { value, insert }
        } else if fmt == Book && n == 1 {
            if let Some(raw) = get("json") {
                if !crate::query::unique::valid(raw.as_bytes()) {
                    return Err(invalid());
                }
                Change::Cell(crate::query::json_value(raw.as_bytes(), "Excel cell")?)
            } else if fields.get("delete") == Some(&Value::Bool(true)) {
                Change::Clear
            } else {
                return Err(invalid());
            }
        } else {
            return Err(invalid());
        };
        steps.push(Step {
            span,
            sheet,
            cells,
            change,
        });
    }
    Ok(steps)
}

pub(super) fn original(dst: &mut Destination, req: &Request) -> Result<Vec<u8>> {
    let (file, len) = dst.original()?;
    if len > MAX_DOCUMENT as u64 || req.num("max_scan_bytes").is_some_and(|n| len > n) {
        return Err(Fault::limit("Document exceeds 32 MiB or max_scan_bytes."));
    }
    let mut data = Vec::with_capacity(len as usize);
    file.take(len).read_to_end(&mut data)?;
    if data.len() as u64 != len {
        return Err(Fault::conflict());
    }
    Ok(data)
}
fn render(fmt: Format, original: Option<&[u8]>, job: Job, report: &mut Report) -> Result<Vec<u8>> {
    let data = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if fmt == Pdf {
            crate::document::pdf_write::run(original, job, report)
        } else {
            crate::office::change::run(fmt, original, job, report)
        }
    }))
    .map_err(|_| Fault::data("Cannot safely rebuild this document."))??;
    if data.len() > MAX_DOCUMENT {
        return Err(Fault::limit("The resulting document exceeds 32 MiB."));
    }
    if let Job::Edit(steps) = job {
        report.check(steps)?;
    }
    Ok(data)
}

pub(super) fn edit(req: &Request, scope: &Scope, budget: Budget, fmt: Format) -> Result<Value> {
    if req.s("as").is_some_and(|s| s != fmt.name()) {
        return Err(Fault::arg("Conflicting document types."));
    }
    let mut dst = Destination::open(req, scope, true)?;
    let raw = original(&mut dst, req)?;
    let (result, receipt) = edit_data(req, scope, fmt, &raw)?;
    let mut stage = dst.result(Some(result.len() as u64))?;
    stage.write_all(&result)?;
    dst.finish(stage, receipt, budget, || Ok(()))
}

pub(super) fn write(req: &Request, scope: &Scope, budget: Budget, fmt: Format) -> Result<Value> {
    let mode = req.s("mode").unwrap_or("create");
    let typed = req.s("json").is_some();
    if !matches!(mode, "create" | "replace" | "append")
        || req.resource() == "-"
        || req.s("as").is_some_and(|s| s != fmt.name())
        || req.s("kind").is_some_and(|kind| kind != "file")
        || req.args.keys().any(|k| {
            !COMMON.contains(&k.as_str())
                && !matches!(
                    k.as_str(),
                    "text"
                        | "from"
                        | "if_source_version"
                        | "mode"
                        | "strategy"
                        | "kind"
                        | "json"
                        | "sheet"
                )
        })
        || ["text", "from", "json"]
            .iter()
            .filter(|k| req.s(k).is_some())
            .count()
            != 1
        || (req.s("if_source_version").is_some() && req.s("from").is_none())
        || ((req.s("sheet").is_some() || typed) && fmt != Book)
    {
        return Err(Fault::arg(
            "Use text or from (UTF-8) for a local document. XLSX also accepts sheet and JSON rows.",
        ));
    }
    let mut dst = Destination::open(req, scope, mode != "create")?;
    let (src, bytes) = input(req, scope)?;
    let raw = if mode == "append" {
        Some(original(&mut dst, req)?)
    } else {
        None
    };
    let (result, report) = make_data(req, fmt, raw.as_deref(), &bytes)?;
    let mut receipt = json!({"v":1,"op":"write","state":"done","format":fmt.name(),"mode":mode,"resource":req.resource(),"committed":true,
        "input_bytes":bytes.len(),"source":src.describe(req)});
    report.finish(&mut receipt);
    let mut stage = dst.result(Some(result.len() as u64))?;
    stage.write_all(&result)?;
    dst.finish(stage, receipt, budget, || src.verify(scope))
}

pub(super) fn is_picture(req: &Request) -> bool {
    crate::image::change::supported(req.resource()) && req.s("json").is_some()
}
pub(super) fn picture_data(req: &Request, raw: Option<&[u8]>) -> Result<(Vec<u8>, Value)> {
    let edit = req.op == crate::contract::Op::Edit;
    let mode = req.s("mode").unwrap_or("create");
    if !matches!(mode, "create" | "replace")
        || req.args.keys().any(|k| {
            !COMMON.contains(&k.as_str())
                && k != "json"
                && !(edit && matches!(k.as_str(), "output" | "show_changes"))
                && !(!edit && k == "mode")
        })
        || req.s("as").is_some()
    {
        return Err(Fault::arg("Use image JSON alone with a PNG, JPEG, WebP, BMP or static GIF. Append is unsupported."));
    }
    let mut receipt = json!({"v":1,"op":req.op.name(),"mode":if edit{"image"}else{mode},"state":"done","committed":true,"resource":req.resource()});
    let data = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        crate::image::change::render(req, raw, &mut receipt)
    }))
    .map_err(|_| Fault::data("Cannot safely render this image."))??;
    Ok((data, receipt))
}
pub(super) fn picture(req: &Request, scope: &Scope, budget: Budget) -> Result<Value> {
    let edit = req.op == crate::contract::Op::Edit;
    let mut dst = Destination::open(req, scope, edit || req.s("mode") == Some("replace"))?;
    let raw = if edit {
        Some(original(&mut dst, req)?)
    } else {
        None
    };
    let (data, receipt) = picture_data(req, raw.as_deref())?;
    let mut stage = dst.result(Some(data.len() as u64))?;
    stage.write_all(&data)?;
    dst.finish(stage, receipt, budget, || Ok(()))
}

pub(super) fn edit_data(
    req: &Request,
    scope: &Scope,
    fmt: Format,
    raw: &[u8],
) -> Result<(Vec<u8>, Value)> {
    if req.s("as").is_some_and(|s| s != fmt.name()) {
        return Err(Fault::arg("Conflicting document types."));
    }
    let steps = edits(req, fmt, scope.mcp)?;
    let mut report = Report::new(req, steps.len());
    let result = render(fmt, Some(raw), Job::Edit(&steps), &mut report)?;
    let mut receipt = json!({"v":1,"op":"edit","format":fmt.name(),"mode":"document","resource":req.resource(),"state":"done","committed":true});
    report.finish(&mut receipt);
    Ok((result, receipt))
}

pub(super) fn input(req: &Request, scope: &Scope) -> Result<(Source, Vec<u8>)> {
    let mut src = if let Some(rows) = req.s("json") {
        if scope.mcp && rows.len() > INLINE_MAX {
            return Err(Fault::limit("Inline content exceeds 64 KiB."));
        }
        Source::Inline(rows.as_bytes().to_vec())
    } else {
        Source::new(req, scope, (Encoding::Utf8, false))?
    };
    let mut bytes = Vec::new();
    let max = req
        .num("max_input_bytes")
        .unwrap_or(u64::MAX)
        .min(MAX_DOCUMENT as u64);
    src.deliver(
        req,
        scope,
        &mut Sink {
            writer: &mut bytes,
            written: 0,
            max,
        },
        || Ok(()),
    )?;
    if bytes.len() as u64 > max {
        return Err(super::too_large());
    }
    Ok((src, bytes))
}

pub(super) fn make_data(
    req: &Request,
    fmt: Format,
    raw: Option<&[u8]>,
    bytes: &[u8],
) -> Result<(Vec<u8>, Report)> {
    let body = std::str::from_utf8(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes))
        .map_err(|_| Fault::data("Use UTF-8 document input."))?;
    let mut report = Report::new(req, 0);
    let result = render(
        fmt,
        raw,
        Job::Make {
            body,
            sheet: req.s("sheet"),
            typed: req.s("json").is_some(),
        },
        &mut report,
    )?;
    Ok((result, report))
}
