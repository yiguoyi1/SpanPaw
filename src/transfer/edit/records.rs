//! Select complete records with the ordinary query engine, then locate the
//! single cell or JSON token in the matching record's original source bytes.
use super::{text::preview, Patches, MAX_PATCHES};
use crate::{
    contract::{Request, Span},
    delimited::{self, Dialect},
    encoding::Encoding,
    error::{Fault, Result},
    query::{
        self,
        document::{self, Document},
        Record, Records,
    },
    scope::{self, Scope},
    source::{self, Input, Scan, MAX_RECORD},
};
use serde_json::{json, Value};
use std::fs::File;

pub(super) fn requested(req: &Request) -> Result<bool> {
    if !req.args.contains_key("where") {
        if ["field", "as", "no_header", "delimiter", "array", "pointers"]
            .iter()
            .any(|k| req.args.contains_key(*k))
        {
            return Err(Fault::arg("Use record options with a where condition."));
        }
        return Ok(false);
    }
    if req.s("field").is_some_and(|name| name.trim().is_empty()) {
        return Err(Fault::arg(
            "Use a nonblank CSV or TSV column name for field.",
        ));
    }
    if req.args["where"].as_array().is_none_or(Vec::is_empty)
        || [
            "edits", "lines", "old", "new", "bytes", "delete", "base64", "insert",
        ]
        .iter()
        .any(|k| req.args.contains_key(*k))
        || req.s("path").is_some() == req.s("field").is_some()
        || req.s("text").is_some() == req.s("json").is_some()
        || req.s("field").is_some() && req.s("text").is_none()
        || req.s("path").is_some_and(str::is_empty)
    {
        return Err(Fault::arg("Match records with where. Set one CSV/TSV field with text, or a non-root JSON path with json or text."));
    }
    Ok(true)
}

// The shared parser has already checked the quoting rules, number of fields
// and embedded newlines. Scan just the hits. A doubled quote flips twice.
fn cell(text: &str, sep: u8, index: usize) -> Result<&str> {
    let mut start = 0;
    let mut column = 0;
    let mut quoted = false;
    for i in memchr::memchr2_iter(sep, b'"', text.as_bytes()) {
        if text.as_bytes()[i] == b'"' {
            quoted = !quoted;
        } else if !quoted {
            if index == column {
                return Ok(&text[start..i]);
            }
            column += 1;
            start = i + 1;
        }
    }
    if quoted || column != index {
        return Err(Fault::data("Cannot locate the original field."));
    }
    Ok(&text[start..])
}

enum Target<'a> {
    Column {
        sep: u8,
        index: usize,
        value: &'a str,
    },
    Node {
        path: &'a str,
        value: String,
    },
}
impl Target<'_> {
    fn add(
        &self,
        patches: &mut Patches,
        enc: Encoding,
        start: u64,
        row: u64,
        mut data: Vec<u8>,
    ) -> Result<()> {
        let raw_len = data.len();
        let bom = if start == 0 {
            Encoding::marker_len(&data)
        } else {
            0
        };
        enc.decode(&mut data, start)?;
        let body = match self {
            Self::Column { .. } => delimited::strip_terminator(&data),
            Self::Node { .. } => source::strip_eol(&data),
        };
        let text = source::text(body, start)?;
        let (before, mut after) = match self {
            Self::Column { sep, index, value } => {
                let before = cell(text, *sep, *index)?;
                let needs_quotes = before.starts_with('"')
                    || value.contains([*sep as char, '\n', '\r', '"'])
                    || (value.is_empty() && text == before);
                let after = if needs_quotes {
                    format!("\"{}\"", value.replace('"', "\"\""))
                } else {
                    value.to_string()
                };
                (before, after)
            }
            Self::Node { path, value } => (document::select_text(text, path, true)?, value.clone()),
        };
        let offset = before.as_ptr() as usize - text.as_ptr() as usize;
        let from = start + bom as u64 + enc.source_len(&text[..offset]) as u64;
        let removed = enc.source_len(before);
        let end = from + removed as u64;
        if end > start + raw_len as u64 {
            return Err(Fault::conflict());
        }
        let mut replacement = enc.encode(&after)?;
        // Only at byte zero could the encoded field become a file marker.
        // A quoted field cannot start with a marker in any supported encoding.
        if from == 0
            && matches!(self, Self::Column { .. })
            && Encoding::marker(&replacement).is_some()
        {
            after = format!("\"{after}\"");
            replacement = enc.encode(&after)?;
        }
        if raw_len - removed + replacement.len() > MAX_RECORD
            || data.len() - before.len() + after.len() > MAX_RECORD
        {
            return Err(source::record_limit(start));
        }
        let mut change = if patches.show {
            preview(before, &after)
        } else {
            json!({})
        };
        change["row"] = row.into();
        patches.push(Span { start: from, end }, replacement.into(), Some(change))
    }
}

fn mismatch(count: usize) -> Fault {
    Fault::new(
        "MATCH_COUNT",
        format!("Expected exactly {count} matching records. Check the filter before editing."),
        4,
    )
}

// Share checks that depend on the chosen record format, not on a row.
pub(super) fn check_target<'a>(req: &'a Request, kind: Option<&str>) -> Result<Option<&'a str>> {
    let Some(path) = req.s("path") else {
        if matches!(kind, Some("json" | "jsonl")) {
            return Err(Fault::arg("Use path to update a JSON record."));
        }
        return Ok(None);
    };
    if kind.is_some_and(|k| !matches!(k, "json" | "jsonl")) {
        return Err(Fault::arg(
            "A relative path with where requires JSON or JSONL.",
        ));
    }
    let Some(raw) = req.s("json") else {
        return Ok(None);
    };
    let array = (kind == Some("json")).then_some(req.s("array").unwrap_or_default());
    let value = query::unique::replacement(raw, path, array)?;
    if kind == Some("jsonl") && value.contains(['\n', '\r']) {
        return Err(Fault::arg("Use a single-line JSON value for JSONL."));
    }
    Ok(Some(value))
}

pub(super) fn locate(
    req: &Request,
    scope: &Scope,
    file: &File,
    member: Option<(&str, &[u8])>,
    scan_limit: Option<u64>,
    patches: &mut Patches,
    receipt: &mut Value,
) -> Result<()> {
    let expected = req.num("expect_matches").unwrap_or(1);
    if !(1..=MAX_PATCHES as u64).contains(&expected) {
        return Err(Fault::arg("Use expect_matches between 1 and 4096."));
    }
    let expected = expected as usize;
    let value = req
        .s("text")
        .or_else(|| req.s("json"))
        .expect("validated field value");
    if scope.mcp && value.len() > super::INLINE_MAX {
        return Err(Fault::limit("Inline edits exceed 64 KiB."));
    }
    let mut input = Input::open(
        scope,
        member.map_or(req.resource(), |(path, _)| path),
        Scan::new(scan_limit),
        req.encoding,
    )?;
    if input.version.as_deref() != Some(scope::version(file)?.as_str()) {
        return Err(Fault::conflict());
    }
    if let Some((_, data)) = member {
        input.select_member(req.resource(), data.to_vec());
    }
    let kind = input.format(req.resource(), req)?;
    let enc = input.encoding()?;
    receipt["encoding"] = enc.name().into();
    receipt["format"] = kind.into();
    let json = check_target(req, Some(kind))?;
    let node = if let Some(path) = req.s("path") {
        let value = if let Some(checked) = json {
            checked.to_owned()
        } else {
            json!(value).to_string()
        };
        Some(Target::Node { path, value })
    } else {
        None
    };
    if kind == "json" {
        let target = node.ok_or_else(|| Fault::arg("Use path to update a JSON record."))?;
        let doc = Document::read(&mut input)?;
        let mut rows = doc.rows(&mut input, req)?;
        while let Some(hit) = rows.next(Span::ALL)? {
            if patches.items.len() >= expected {
                return Err(mismatch(expected));
            }
            target.add(patches, enc, hit.start, hit.row, hit.raw.to_vec())?;
        }
        rows.finish()?;
    } else {
        let mut records = Records::new(&mut input, kind, req)?;
        let target = if let Some(t) = node {
            t
        } else {
            let dialect = Dialect::for_format(kind, req)
                .ok_or_else(|| Fault::arg("Use field with CSV or TSV."))?;
            let field = req.s("field").expect("validated field");
            let index = records
                .header()
                .and_then(|h| h.iter().position(|s| s == field))
                .ok_or_else(|| dialect.missing_column(req, None))?;
            dialect.describe(receipt);
            Target::Column {
                sep: dialect.sep,
                index,
                value,
            }
        };
        let mut row = 0;
        loop {
            let start = input.position();
            row += 1;
            let (event, head, tail) =
                input.capture_record(|source| records.next(source, row, true, None))?;
            match event {
                Record::End => break,
                Record::Skip => continue,
                Record::Item(_) => {
                    if patches.items.len() >= expected {
                        return Err(mismatch(expected));
                    }
                    target.add(patches, enc, start, row, [head, tail].concat())?;
                }
            }
        }
        records.finish()?;
    }
    input.verify(scope)?;
    if patches.items.len() != expected {
        return Err(mismatch(expected));
    }
    patches.sort(input.len.ok_or_else(Fault::denied)?)
}
