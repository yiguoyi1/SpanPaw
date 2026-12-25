//! Normalize the transport vocabulary once, then validate independent
//! groups of constraints. Keep the raw normalized map for cursor binding.
use super::output::Output;
use super::{
    Encoding, Fault, Map,
    Op::{self, *},
    Request, Result, Type, Value,
};
type Args = Map<String, Value>;

impl Request {
    pub fn parse(op: Op, mut args: Args, mcp: bool) -> Result<Self> {
        normalize_range(op, &mut args, mcp)?;
        validate_fields(op, &args, mcp)?;
        validate_paths(op, &args, mcp)?;
        // Only Switch fields accept a top-level boolean. Validate before
        // removal so a false unknown option or a wrong type cannot disappear.
        args.retain(|_, value| !matches!(value, Value::Bool(false)));
        match op {
            Edit => normalize_edit(&mut args)?,
            Inspect => validate_inspection(&args)?,
            _ => {}
        }
        let output = Output::parse(&args)?;
        let encoding = args
            .get("encoding")
            .and_then(Value::as_str)
            .map(Encoding::parse)
            .transpose()?;
        normalize_format(&mut args)?;
        let req = Self {
            op,
            args,
            encoding,
            output,
            batch_item: false,
        };
        validate_resource(&req)?;
        req.validate_layout()?;
        if !matches!(op, Write | Edit) {
            crate::office::validate(&req)?;
        }
        validate_content(&req)?;
        validate_table(&req)?;
        validate_encoding(&req)?;
        validate_search(&req)?;
        validate_paging(&req)?;
        Ok(req)
    }
}

fn normalize_range(op: Op, args: &mut Args, mcp: bool) -> Result<()> {
    if let Some(range) = args.remove("range") {
        if !mcp || matches!(op, Inspect | Write | Edit) {
            return Err(Fault::arg("Unexpected range."));
        }
        let range = range
            .as_object()
            .ok_or_else(|| Fault::arg("Expected range object."))?;
        let (key, a, b, sep) = match args.get("view").and_then(Value::as_str) {
            Some("bytes") => ("bytes", "start", "end", ":"),
            Some("lines") => ("lines", "first", "last", "-"),
            Some("records") => ("rows", "first", "last", "-"),
            Some("slides") if matches!(op, Read | Search) => ("slides", "first", "last", "-"),
            Some("pages") if op == Read => ("pages", "first", "last", "-"),
            Some("paragraphs") if op == Read => ("paragraphs", "first", "last", "-"),
            _ => {
                return Err(Fault::arg(
                    "Use range with lines, records, pages, paragraphs, slides or bytes.",
                ))
            }
        };
        if range.len() != 2 || args.contains_key(key) {
            return Err(Fault::arg("Invalid or duplicate range."));
        }
        let endpoint = |n: &str| {
            range
                .get(n)
                .and_then(Value::as_u64)
                .ok_or_else(|| Fault::arg(format!("Missing range.{n}")))
        };
        args.insert(
            key.into(),
            format!("{}{sep}{}", endpoint(a)?, endpoint(b)?).into(),
        );
    }
    Ok(())
}

fn validate_fields(op: Op, args: &Args, mcp: bool) -> Result<()> {
    let defs = op.fields(mcp);
    for (k, v) in args {
        if k == "resource" || (op == Diff && k == "other") {
            continue;
        }
        let field = defs.iter().find(|f| f.key == k).ok_or_else(|| {
            // CLI flags pasted into MCP are common. Suggest only known
            // transport keys and never reflect a caller's arbitrary text.
            if mcp && k.len() <= 64 && k.contains('-') {
                let flag = k.strip_prefix("--").unwrap_or(k);
                if let Some(f) = defs.iter().find(|f| f.long == flag || f.key == flag) {
                    return Fault::arg(format!("Use {} in io_{}.", f.key, op.name()));
                }
            }
            if mcp && !args.contains_key("max_bytes") && !args.contains_key("max_tokens") {
                Fault::arg(format!(
                    "Unknown option. Check io_{} inputSchema in tools/list.",
                    op.name()
                ))
            } else {
                Fault::arg("Unknown option for this operation.")
            }
        })?;
        let ok = match field.ty {
            Type::String => v.is_string(),
            Type::Number => v.is_u64(),
            Type::Switch => v.is_boolean(),
            Type::Conditions | Type::Edits | Type::Pairs => v.is_array(),
            Type::Fields => v.as_array().is_some_and(|a| a.iter().all(Value::is_string)),
        };
        if !ok {
            let expected = match field.ty {
                Type::String => "a string",
                Type::Number => "a nonnegative integer",
                Type::Switch => "a boolean",
                Type::Conditions => "an array of conditions",
                Type::Edits => "an array of edits",
                Type::Pairs => "an array of [old,new] pairs",
                Type::Fields => "an array of strings",
            };
            return Err(Fault::arg(format!("Expected {expected} for {k}.")));
        }
    }
    Ok(())
}

fn validate_paths(op: Op, args: &Args, mcp: bool) -> Result<()> {
    for k in ["resource", "other", "from"] {
        if k != "resource" && !(k == "other" && op == Diff) && !args.contains_key(k) {
            continue;
        }
        let path = args
            .get(k)
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| Fault::arg(format!("A nonempty {k} path is required.")))?;
        if mcp && path == "-" {
            return Err(Fault::denied());
        }
    }
    Ok(())
}

fn normalize_edit(args: &mut Args) -> Result<()> {
    // A count discovered while executing is never approval to replace it.
    // The reviewed result must bind the original and all resulting bytes.
    if args.contains_key("all_matches") {
        let has = |k: &str| args.contains_key(k);
        if !(has("old") || has("replace"))
            || [
                "expect_matches",
                "where",
                "edits",
                "member",
                "pages",
                "paragraphs",
                "slides",
                "sheet",
                "cells",
                "as",
            ]
            .iter()
            .any(|k| has(k))
            || !has("dry_run")
                && args
                    .get("if_plan")
                    .and_then(Value::as_str)
                    .is_none_or(str::is_empty)
        {
            return Err(Fault::arg("Use all_matches with text old/new or replace and dry_run. Commit with the reviewed if_plan. Omit expect_matches."));
        }
    }
    if let Some(Value::Array(pairs)) = args.remove("replace") {
        if args.contains_key("edits") {
            return Err(Fault::arg("Use replace or edits separately."));
        }
        let lines = args.remove("lines");
        args.insert("edits".into(), crate::transfer::edit::pairs(pairs, lines)?);
    }
    if args.contains_key("verify")
        && (args.contains_key("dry_run")
            || args
                .get("if_plan")
                .and_then(Value::as_str)
                .is_none_or(str::is_empty))
    {
        return Err(Fault::arg("Use verify with a reviewed if_plan on commit."));
    }
    Ok(())
}

fn validate_inspection(args: &Args) -> Result<()> {
    if args.contains_key("edit_hints") && args.contains_key("fields") {
        return Err(Fault::arg("Use fields or edit_hints separately."));
    }
    if !args.contains_key("fields")
        && (args.contains_key("sample_rows") || args.contains_key("max_scan_bytes"))
    {
        return Err(Fault::arg(
            "Use sample_rows and max_scan_bytes with fields.",
        ));
    }
    if args
        .get("sample_rows")
        .and_then(Value::as_u64)
        .is_some_and(|n| !(1..=1000).contains(&n))
    {
        return Err(Fault::arg("sample_rows must be 1..1000."));
    }
    Ok(())
}

fn normalize_format(args: &mut Args) -> Result<()> {
    if args.contains_key("array") {
        if args.get("as").is_some_and(|v| v != "json") {
            return Err(Fault::arg("Use array with a JSON document."));
        }
        args.insert("as".into(), "json".into());
    }
    if let Some(value) = args.get_mut("delimiter") {
        match value.as_str().expect("validated string") {
            "tab" | "\\t" | "\t" => *value = "\t".into(),
            s if s.len() == 1 && s.as_bytes()[0].is_ascii_punctuation() && s != "\"" => {}
            _ => {
                return Err(Fault::arg(
                    "Use tab or one ASCII punctuation character other than double quote.",
                ));
            }
        }
    }
    if let Some(n) = args.get("max_edge").and_then(Value::as_u64) {
        if !(1..=8192).contains(&n) || args.get("view").is_some_and(|s| s != "image") {
            return Err(Fault::arg("Use max_edge 1..8192 for an image preview."));
        }
        args.insert("view".into(), "image".into());
    }
    Ok(())
}

fn validate_resource(req: &Request) -> Result<()> {
    if req.s("since").is_some()
        && (req.resource() == "-"
            || req.s("as").is_some_and(|s| !matches!(s, "text" | "binary"))
            || req.args.keys().any(|k| {
                !matches!(
                    k.as_str(),
                    "resource"
                        | "since"
                        | "as"
                        | "max_bytes"
                        | "max_tokens"
                        | "max_scan_bytes"
                        | "compact"
                )
            }))
    {
        return Err(Fault::arg("Since reads one local append-only file. Use start, end or a checkpoint, optional as binary, compact and budgets."));
    }
    if let Some(name) = req.s("member") {
        if req.resource() == "-" || !crate::archive::safe_name(name) {
            return Err(Fault::arg(
                "Use a local archive and an exact, relative member name with forward slashes.",
            ));
        }
    }
    Ok(())
}

fn validate_content(req: &Request) -> Result<()> {
    if req.args.contains_key("ocr")
        && (req.args.contains_key("full")
            || req.s("as").is_some()
            || req.encoding.is_some()
            || req.s("view").is_some_and(|v| v != "pages")
            || req.selection()?.is_some_and(|(v, _)| v != "pages")
            || req.args.contains_key("reverse")
            || req.offsets()
            || req.table_options()
            || req.resource() == "-")
    {
        return Err(Fault::arg(
            "Use OCR on a local image or PDF. Only PDF pages may be selected.",
        ));
    }
    if req.args.contains_key("full")
        && (req.selection()?.is_some()
            || req.s("view").is_some()
            || req.num("limit").is_some()
            || req.args.contains_key("reverse")
            || req.table_options()
            || req.s("as").is_some_and(|f| !matches!(f, "text" | "binary")))
    {
        return Err(Fault::arg("Full reads a whole file. Omit ranges, view, limit, reverse and record options. Only text or binary may be forced."));
    }
    Ok(())
}

fn validate_table(req: &Request) -> Result<()> {
    let op = req.op;
    if req.table_options() {
        if req.args.contains_key("no_header") && req.args.contains_key("include_header") {
            return Err(Fault::arg("Cannot include a header when no_header is set."));
        }
        if req
            .s("as")
            .is_some_and(|kind| !matches!(kind, "csv" | "tsv"))
            || req.selection()?.is_some_and(|(view, _)| view != "records")
            || req.s("view").is_some_and(|v| v != "records")
            || op == Search && req.s("view") != Some("records") && req.s("rows").is_none()
            || op == Write && req.s("rows").is_none() && !req.args.contains_key("where")
            || req.args.contains_key("reverse")
            || req.num("snippet").is_some()
            || req.num("context").is_some()
        {
            return Err(Fault::arg("Use delimiter or no_header only for CSV/TSV records. Search requires the records view."));
        }
    }
    Ok(())
}

fn validate_encoding(req: &Request) -> Result<()> {
    let op = req.op;
    if req.encoding.is_some()
        && (req.s("bytes").is_some()
            || req.s("view") == Some("bytes")
            || req.s("as") == Some("binary")
            || op == Write
                && req.s("text").is_none()
                && (req.s("from").is_none() || req.s("lines").is_none() && !req.selected_copy())
            || op == Diff && req.s("lines").is_none() && req.s("view") != Some("lines"))
    {
        return Err(Fault::arg(
            "Encoding applies only to text views, text input and line transfers.",
        ));
    }
    if let Some(kind) = req.s("as") {
        if !matches!(kind, "csv" | "tsv" | "jsonl" | "json" | "binary" | "text")
            && !(matches!(op, Write | Edit) && matches!(kind, "docx" | "xlsx" | "pptx" | "pdf"))
        {
            return Err(Fault::arg("Unknown format override."));
        }
    }
    Ok(())
}

fn validate_search(req: &Request) -> Result<()> {
    if req.s("glob").is_some()
        && (req.resource() == "-"
            || req.selection()?.is_some()
            || req.s("view").is_some_and(|v| v != "lines")
            || req.s("as").is_some_and(|s| s != "text")
            || req.table_options()
            || ["member", "sheet", "reverse", "ocr", "cells", "since"]
                .iter()
                .any(|k| req.args.contains_key(*k)))
    {
        return Err(Fault::arg("Use glob with one directory and forward text line search. Omit ranges, document and record options."));
    }
    if req.args.contains_key("reverse")
        && (req.resource() == "-"
            || req.selection()?.is_some()
            || req.s("view").is_some_and(|v| v != "lines")
            || req.s("as") == Some("binary"))
    {
        return Err(Fault::arg(
            "Reverse reads physical lines from a file. Omit ranges and non-line views.",
        ));
    }
    if let Some(n) = req.num("context") {
        if !(1..=50).contains(&n)
            || req.metadata_only()
            || req.resource() == "-"
            || req.selection()?.is_some()
            || req.s("view").is_some_and(|v| v != "lines")
            || req.s("as") == Some("binary")
        {
            return Err(Fault::arg(
                "Use context 1..50 on a local line search. Omit ranges, count and locations.",
            ));
        }
    }
    if req.num("snippet").is_some()
        && (req.metadata_only()
            || req.s("rows").is_some()
            || req.s("view").is_some_and(|v| v != "lines"))
    {
        return Err(Fault::arg(
            "Snippets require a line search without count or locations.",
        ));
    }
    if req.op == Search && req.s("contains").is_none_or(str::is_empty) {
        return Err(Fault::arg("A nonempty --contains is required."));
    }
    Ok(())
}

fn validate_paging(req: &Request) -> Result<()> {
    if !matches!(req.item_limit(), 1..=100_000) {
        return Err(Fault::arg("limit must be 1..100000."));
    }
    if req.s("cursor").is_some()
        && (req.resource() == "-" || req.op == Diff && req.s("other") == Some("-"))
    {
        return Err(Fault::arg("A stream has no resume cursor."));
    }
    Ok(())
}
