//! Positional wire layout for line and record pages. Keep the value intact,
//! including sparse objects and nulls. No second JSON tree per row.
use super::{At, Item};
use crate::{
    contract::{Op, Request},
    error::{Fault, Result},
};
use serde::{Serialize, Serializer};
use serde_json::{json, Value};

/// A forward line read has no holes. Store one absolute line number per
/// page and emit strings. Searches and records may skip positions.
#[derive(Clone, Copy)]
pub(super) enum Layout<'a> {
    Objects,
    Lines,
    Rows(&'a [Value]),
}

pub(super) fn describe(req: &Request, view: &str, base: &mut Value) -> Result<bool> {
    if req.op == Op::Diff || !req.packed() {
        return Ok(false);
    }
    let reverse = req.args.contains_key("reverse");
    if req.op == Op::Read && view == "lines" && !reverse && !req.offsets() {
        base["first_line"] = req
            .selection()?
            .map_or(1, |(_, span)| span.start + 1)
            .into();
        return Ok(true);
    }
    let position = match view {
        "lines" if reverse => "from_end",
        "lines" | "tree" => "line",
        "records" => "row",
        "cells"|"sheets" => return Err(Fault::arg("Use view records (--view records) with packed for XLSX rows. Omit cells or omit packed.")),
        _ => return Err(Fault::arg("Use packed with lines or records.")),
    };
    // Reverse lines always carry byte bounds. Workbook rows have a logical
    // row number even when the caller asks for locations only.
    let workbook = view == "records" && crate::office::view(req, Some(view))?.is_some();
    let mut columns = if view == "tree" {
        vec!["path", position]
    } else {
        vec![position]
    };
    if reverse || req.offsets() && !workbook {
        columns.extend(["start", "end"]);
    }
    if !req.metadata_only() {
        columns.push("value");
    }
    base["columns"] = json!(columns);
    if let Some(selected) = req.args.get("select") {
        base["value_fields"] = selected.clone();
    }
    Ok(true)
}

/// The selected names live once in the page envelope. A sparse projection
/// keeps its keys so an absent field never becomes an explicit JSON null.
struct Projection<'a>(&'a Value, &'a [Value]);

impl Serialize for Projection<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        let Self(value, fields) = *self;
        if !fields.is_empty() {
            if let Some(obj) = value.as_object().filter(|obj| obj.len() == fields.len()) {
                // The query engine only emits names from the validated, unique
                // projection. Avoid allocating a second list of values.
                use serde::ser::SerializeSeq;
                let mut row = serializer.serialize_seq(Some(fields.len()))?;
                for field in fields {
                    let v = field
                        .as_str()
                        .and_then(|name| obj.get(name))
                        .ok_or_else(|| serde::ser::Error::custom("Invalid projection"))?;
                    row.serialize_element(v)?;
                }
                return row.end();
            }
        }
        value.serialize(serializer)
    }
}

pub(super) struct Row<'a>(pub &'a Item, pub &'a [Value]);

impl Serialize for Row<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        let (at, value) = match self.0 {
            Item::Located { at, value } => (at, Some(Projection(value, self.1))),
            Item::Position { at } => (at, None),
            Item::Other(v) if v["at"]["path"].is_string() => {
                let at = &v["at"];
                let path = &at["path"];
                let line = &at["line"];
                return match (at.get("start"), v.get("value")) {
                    (Some(start), Some(text)) => {
                        (path, line, start, &at["end"], text).serialize(serializer)
                    }
                    (Some(start), None) => (path, line, start, &at["end"]).serialize(serializer),
                    (None, Some(text)) => (path, line, text).serialize(serializer),
                    (None, None) => (path, line).serialize(serializer),
                };
            }
            _ => return Err(serde::ser::Error::custom("Expected a line or record")),
        };
        match at {
            At::Line { line: n } | At::Row { row: n } => match value {
                Some(v) => (n, v).serialize(serializer),
                None => [n].serialize(serializer),
            },
            At::LineRange {
                line: n,
                start,
                end,
            }
            | At::ReverseLine {
                from_end: n,
                start,
                end,
            }
            | At::RecordRange { row: n, start, end } => match value {
                Some(v) => (n, start, end, v).serialize(serializer),
                None => [n, start, end].serialize(serializer),
            },
        }
    }
}
