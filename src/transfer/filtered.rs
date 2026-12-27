//! Copy whole records or nodes by position or predicate into a staged file.
use super::Sink;
use crate::{
    contract::{Request, Span},
    delimited::RecordJoins,
    error::{Fault, Result},
    line_scan::LineScan,
    query::{Record, Records},
    scope::Scope,
    source::{self, Input},
    spans::Reopen,
};
use memchr::memmem::Finder;
use serde_json::{json, Value};

pub(super) fn validate(req: &Request) -> Result<()> {
    if !req.selected_copy() {
        if [
            "array",
            "expect_matches",
            "all_matches",
            "report_fields",
            "include_header",
            "pointers",
            "as",
            "max_scan_bytes",
        ]
        .iter()
        .any(|key| req.args.contains_key(*key))
        {
            return Err(Fault::arg(
                "Use filters with where or contains. Rows and path also support scan limits.",
            ));
        }
        return Ok(());
    }
    if req.raw()
        || matches!(req.s("from"), None | Some("-"))
        || req.s("mode").is_some_and(|m| m != "create")
    {
        return Err(Fault::arg(
            "Selected copies require a local file source and a new file destination.",
        ));
    }
    if let Some((view, _)) = req.selection()? {
        if req.filtered_write()
            || [
                "array",
                "pointers",
                "report_fields",
                "all_matches",
                "expect_matches",
            ]
            .iter()
            .any(|key| req.args.contains_key(*key))
        {
            return Err(Fault::arg(
                "Choose one range or a filter, without mixing them.",
            ));
        }
        if view == "node"
            && (req.args.contains_key("include_header") || req.s("as").is_some_and(|v| v != "json"))
        {
            return Err(Fault::arg(
                "A JSON path requires a document without a header.",
            ));
        }
        return Ok(());
    }
    if let Some(conditions) = req.args.get("where") {
        if req.s("contains").is_some() || conditions.as_array().is_none_or(Vec::is_empty) {
            return Err(Fault::arg(
                "Use nonempty where conditions or contains, separately.",
            ));
        }
        if req
            .s("as")
            .is_some_and(|kind| !matches!(kind, "csv" | "tsv" | "jsonl" | "json"))
        {
            return Err(Fault::arg(
                "Filtered records require CSV, TSV, JSONL or a JSON array.",
            ));
        }
    } else if req.s("contains").is_none_or(str::is_empty)
        || ["report_fields", "include_header", "pointers", "as"]
            .iter()
            .any(|key| req.args.contains_key(*key))
    {
        return Err(Fault::arg(
            "Use contains for nonempty literal line matches. Record options require where.",
        ));
    }
    if req.num("expect_matches") == Some(0)
        || req.args.contains_key("all_matches") && req.num("expect_matches").is_some()
    {
        return Err(Fault::arg(
            "Choose a positive expect_matches or all_matches.",
        ));
    }
    if req.args.contains_key("report_fields")
        && (req.args.contains_key("all_matches") || req.num("expect_matches").unwrap_or(1) != 1)
    {
        return Err(Fault::arg("report_fields requires one matching record."));
    }
    Ok(())
}

fn mismatch(expected: Option<u64>, found: u64) -> Fault {
    let msg = match expected {
        Some(n) if found > n => format!("More than {n} matches. No file created."),
        Some(n) => format!("Expected {n} matches, found {found}. No file created."),
        None => "No matches. No file created.".to_owned(),
    };
    Fault::new("MATCH_COUNT", msg, 4)
}

pub(super) fn deliver(
    req: &Request,
    scope: &Scope,
    input: &mut Input,
    sink: &mut Sink<'_>,
    receipt: &mut Value,
) -> Result<()> {
    if let Some(path) = req.s("path") {
        let doc = crate::query::document::Document::read(input)?;
        let (start, raw) = doc.raw_node(path, req)?;
        sink.send(raw)?;
        receipt["at"] = json!({"path":path,"start":start,"end":start+raw.len()});
        return Ok(());
    }
    let rows = req.selection()?.map(|(_, span)| span);
    let expected =
        (!req.args.contains_key("all_matches")).then(|| req.num("expect_matches").unwrap_or(1));
    let include_header = req.args.contains_key("include_header");
    let mut layout = Reopen::default();
    let mut joins = RecordJoins::default();
    let mut records = if req.args.contains_key("where") || rows.is_some() {
        let source = req.s("from").expect("validated source");
        if req.s("as").is_none() && crate::office::format(source) == Some("xlsx") {
            return Err(Fault::unsupported(match req.mcp {
                None => "Cannot copy XLSX rows as raw records. Use read --rows or query for values, or omit the selector to copy the workbook.",
                Some(s) if s.has(crate::contract::Op::Read) => {
                    "Cannot copy XLSX rows as raw records. Use io_read with rows for values."
                }
                Some(s) if s.has(crate::contract::Op::Query) => {
                    "Cannot copy XLSX rows as raw records. Use io_query for values."
                }
                _ => "Cannot copy XLSX rows as raw records. Omit the selector to copy the workbook.",
            }));
        }
        let kind = input.format(source, req)?;
        if include_header && !matches!(kind, "csv" | "tsv") {
            return Err(Fault::arg("include_header requires CSV or TSV."));
        }
        if rows.is_some() && kind == "json" {
            return Err(Fault::arg(
                "Use path for a JSON document, e.g. /items/0. Rows require CSV, TSV or JSONL.",
            ));
        }
        if kind == "json" {
            if expected != Some(1) {
                return Err(Fault::arg("JSON array copies require exactly one object."));
            }
            let doc = crate::query::document::Document::read(input)?;
            let mut rows = doc.rows(input, req)?;
            let Some(hit) = rows.next(Span::ALL)? else {
                rows.finish()?;
                return Err(mismatch(expected, 0));
            };
            if rows.next(Span::ALL)?.is_some() {
                return Err(mismatch(expected, 2));
            }
            rows.finish()?;
            sink.send(hit.raw)?;
            receipt["at"] = json!({"row":hit.row,"start":hit.start,"end":hit.end});
            receipt["matches"] = 1.into();
            if req.args.contains_key("report_fields") {
                receipt["value"] = hit.value;
            }
            return Ok(());
        }
        layout = Reopen::for_records(req, kind);
        let records = if include_header {
            let enc = input.encoding()?;
            let (records, prefix, tail) =
                input.capture_record(|source| Records::new(source, kind, req))?;
            joins.push(enc, prefix, tail, false);
            sink.send(prefix)?;
            sink.send(tail)?;
            receipt["include_header"] = true.into();
            records
        } else {
            Records::new(input, kind, req)?
        };
        if let Some(span) = rows {
            return range(input, records, span, sink, receipt, layout, joins);
        }
        Some(records)
    } else {
        None
    };
    // An empty physical line can only be a complete record in a one-column table.
    let single_column = records
        .as_ref()
        .and_then(Records::header)
        .is_some_and(|h| h.len() == 1);
    let data_start = input.starts_in_data;
    let enc = input.encoding()?;
    let parallel = req.num("max_scan_bytes").is_none().then_some(scope);
    let mut scan = req
        .s("contains")
        .map(|s| LineScan::new(enc, Some(s), parallel));
    let needle = req.s("contains").map(|s| Finder::new(s.as_bytes()));
    let mut line = Vec::new();
    let mut index = 0;
    let mut matches = 0;
    if expected.is_none() && parallel.is_some() {
        let unit = if records.is_some() { "row" } else { "line" };
        let mut hit = |start: u64, data: &[u8], row: u64, n: u64| {
            sink.send(data)?;
            let previous = matches;
            if previous == 0 {
                layout.describe_export(enc, data_start || start != 0, data, &[], receipt);
            }
            matches += n;
            if matches == 1 {
                receipt["at"] = json!({(unit):row,"start":start,"end":start+data.len() as u64});
            } else if previous == 1 {
                receipt.as_object_mut().expect("receipt").remove("at");
            }
            Ok(())
        };
        if let Some(records) = &mut records {
            index = records.jsonl_prefix(input, hit)?;
        } else if let Some(scan) = &mut scan {
            index = scan.matching_prefix(input, None, &mut hit)?;
        }
    }
    loop {
        if let Some(scan) = &mut scan {
            index = scan.skip(input, index, Span::ALL, None)?;
        }
        let start = input.position();
        index += 1;
        let (event, prefix, tail) = input.capture_record(|source| {
            if let Some(records) = &mut records {
                return records.next(source, index, true, None);
            }
            if !source.line(&mut line)? {
                return Ok(Record::End);
            }
            let text = source::strip_eol(&line);
            source::text(text, index)?;
            if needle.as_ref().is_some_and(|n| n.find(text).is_some()) {
                Ok(Record::Item(Value::Null))
            } else {
                Ok(Record::Skip)
            }
        })?;
        let value = match event {
            Record::End => break,
            Record::Skip => continue,
            Record::Item(value) => value,
        };
        matches += 1;
        if expected.is_some_and(|n| matches > n) {
            return Err(mismatch(expected, matches));
        }
        if single_column {
            joins.push(enc, prefix, tail, matches == 1);
            joins.check(include_header)?;
        }
        if matches == 1 {
            layout.describe_export(enc, data_start || start != 0, prefix, tail, receipt);
        }
        sink.send(prefix)?;
        sink.send(tail)?;
        if matches == 1 {
            let end = input.position();
            receipt["at"] = if records.is_some() {
                json!({"row":index,"start":start,"end":end})
            } else {
                json!({"line":index,"start":start,"end":end})
            };
            if req.args.contains_key("report_fields") {
                receipt["value"] = value;
            }
        } else if matches == 2 {
            // One start:end span would incorrectly include the gaps.
            receipt.as_object_mut().expect("receipt").remove("at");
        }
    }
    if let Some(records) = records {
        records.finish()?;
    }
    if matches == 0 || expected.is_some_and(|n| matches != n) {
        return Err(mismatch(expected, matches));
    }
    receipt["matches"] = matches.into();
    Ok(())
}

/// Validating a record with projection disabled still checks field counts,
/// quoting, text encoding and JSON syntax. Only the selected bytes are retained.
fn range(
    input: &mut Input,
    mut records: Records,
    span: Span,
    sink: &mut Sink<'_>,
    receipt: &mut Value,
    layout: Reopen,
    mut joins: RecordJoins,
) -> Result<()> {
    let enc = input.encoding()?;
    for row in 0..span.start {
        if matches!(records.next(input, row + 1, false, None)?, Record::End) {
            return Err(super::short());
        }
    }
    let start = input.position();
    let data_start = input.starts_in_data || start != 0;
    for row in span.start..span.end {
        let (event, prefix, tail) =
            input.capture_record(|i| records.next(i, row + 1, false, None))?;
        if matches!(event, Record::End) {
            return Err(super::short());
        }
        if row == span.start {
            // All subsequent rows are contiguous in the original.
            joins.push(enc, prefix, tail, true);
            joins.check(true)?;
            layout.describe_export(enc, data_start, prefix, tail, receipt);
        }
        sink.send(prefix)?;
        sink.send(tail)?;
    }
    let end = input.position();
    receipt["at"] = if span.start + 1 == span.end {
        json!({"row":span.end,"start":start,"end":end})
    } else {
        json!({"first":span.start+1,"last":span.end,"start":start,"end":end})
    };
    Ok(())
}
