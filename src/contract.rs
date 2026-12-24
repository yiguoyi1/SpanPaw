//! One input vocabulary for clap, JSON-RPC discovery and request validation.
use crate::{
    encoding::Encoding,
    error::{Fault, Result},
};
use serde_json::{Map, Value};
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Inspect,
    Read,
    Sample,
    Search,
    Query,
    Diff,
    Write,
    Edit,
}
use Op::*;

pub const OPS: [Op; 8] = [Inspect, Read, Sample, Search, Query, Diff, Write, Edit];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Type {
    String,
    Number,
    Switch,
    Conditions,
    Fields,
    Edits,
    Pairs,
}
pub struct Field {
    pub key: &'static str,
    pub long: &'static str,
    pub ty: Type,
    pub help: &'static str,
}

macro_rules! field {
    ($key:literal, $flag:literal, $ty:ident, $description:expr) => {
        Field {
            key: $key,
            long: $flag,
            ty: Type::$ty,
            help: $description,
        }
    };
}

impl Op {
    pub fn name(self) -> &'static str {
        match self {
            Inspect => "inspect",
            Read => "read",
            Sample => "sample",
            Search => "search",
            Query => "query",
            Diff => "diff",
            Write => "write",
            Edit => "edit",
        }
    }
    pub fn description(self) -> &'static str {
        match self {
            Inspect => "Identify format, encoding, version or available fields",
            Read => "Read a range, a document position, a directory or a whole file",
            Sample => "Preview the first items without claiming full coverage",
            Search => "Locate literal text or count matching lines, records or document positions",
            Query => "Filter, rank or count CSV, TSV, JSONL, JSON array or XLSX rows",
            Diff => "Compare files by byte or line and return the differences",
            Write => "Create a file or directory, copy original data, append or replace",
            Edit => "Preview and apply targeted changes to files, documents or archive members",
        }
    }
    pub fn find(name: &str) -> Option<Op> {
        OPS.into_iter().find(|o| o.name() == name)
    }
    /// Definitions are immutable and transport-specific. CLI construction,
    /// MCP discovery and request validation borrow the same table.
    pub fn fields(self, mcp: bool) -> &'static [Field] {
        static FIELDS: [[OnceLock<Vec<Field>>; OPS.len()]; 2] =
            [const { [const { OnceLock::new() }; OPS.len()] }; 2];
        FIELDS[usize::from(mcp)][self as usize].get_or_init(|| self.build_fields(mcp))
    }

    fn build_fields(self, mcp: bool) -> Vec<Field> {
        let mut v = vec![
            field!(
                "encoding",
                "encoding",
                String,
                "Text encoding. BOM detection is automatic. Supports utf-8, utf-16le, utf-16be, gbk, gb18030 and windows-1252"
            ),
            field!(
                "max_bytes",
                "max-bytes",
                Number,
                if self == Read {
                    "JSON bytes including LF (default 8192, --full or multiple files 32768, image 4 MiB)"
                } else if matches!(self, Inspect | Search) {
                    "UTF-8 bytes including LF (default 8192, shared 32768 for multiple files)"
                } else {
                    "UTF-8 response cap including the final LF (default 8192)"
                }
            ),
            field!(
                "max_tokens",
                "max-tokens",
                Number,
                "Optional per-reply cap (o200k_base). Small pages can increase total tokens"
            ),
        ];
        if matches!(self, Edit | Write) {
            v.push(field!("member","member",String,"ZIP member or exact gzip name. Offset and record selectors apply to the unpacked data"));
        }
        if self == Edit {
            v.extend(update_fields());
            v.extend(edit_fields());
            v.extend(document_fields());
            v.extend([
                field!("field","field",String,"With where, replace one CSV/TSV column by exact name"),
                field!("where","where",Conditions,"Match one record by default. Repeat for AND. Use path inside a JSONL row or JSON array element"),
                field!("pointers","pointers",Switch,"Resolve /field paths in JSON conditions"),
                field!("array","array",String,"JSON Pointer to an array of objects for where"),
                field!("as","as",String,"Source format: csv, tsv, jsonl, json, docx, xlsx, pptx or pdf"),
                field!("no_header","no-header",Switch,"CSV/TSV without a header. Address fields as col1, col2, ..."),
                field!("delimiter","delimiter",String,"Custom CSV/TSV field separator, or tab"),
                field!("output","output",String,"Create the edited result at an unused path. The source remains unchanged"),
                field!("replace","replace",Pairs,"Replace OLD exactly once. Repeat up to 64 times on the original text. For flags or complex values use --edits -"),
                field!("compact","compact",Switch,"Trim repeated metadata. Bare preview spans are [start,end,insert_bytes]. Keep detailed changes with --show-changes"),
                field!("verify","verify",Switch,"With --if-plan, reopen and hash the entire result before reporting success"),
                field!("edits","edits",Edits,"1..64 changes or up to 4096 byte ranges on one original. CLI accepts JSON or - for stdin"),
                field!("show_changes","show-changes",Switch,"Include short before/after values with --dry-run only. May disclose sensitive text"),
                field!("max_input_bytes","max-input-bytes",Number,"Limit the total replacement bytes after encoding"),
                field!("max_scan_bytes","max-scan-bytes",Number,"Refuse files larger than this many source bytes"),
                field!("expect_bytes","expect-bytes",Number,"Expected final file size in bytes"),
            ]);
            return v;
        }
        if matches!(self, Read | Sample | Query | Search | Inspect) {
            v.push(field!("member","member",String,"Exact ZIP entry name, or the gzip name returned by inspect. Offsets refer to the decompressed file."));
            v.push(field!(
                "sheet",
                "sheet",
                String,
                if self == Inspect {
                    "XLSX worksheet for --fields. Defaults to the first visible worksheet"
                } else {
                    "XLSX worksheet name. Defaults to the first visible worksheet"
                }
            ));
        }
        if matches!(self, Read | Search) {
            v.push(field!(
                "cells",
                "cells",
                String,
                "XLSX A1 range such as B2:D25. Skip empty cells, retain worksheet row numbers."
            ));
            v.push(field!(
                "slides",
                "slides",
                String,
                "PPTX slide number or inclusive range such as 2-4, in presentation order."
            ));
        }
        if self == Read {
            v.push(field!("max_edge","max-edge",Number,"Deliver an oriented, metadata-free image preview. Longest edge 1..8192 px, smaller if needed to fit."));
            v.push(field!(
                "ocr",
                "ocr",
                Switch,
                "Local image or PDF OCR. Up to 8 pages per call. Use --pages or follow next."
            ));
            v.push(field!(
                "pages",
                "pages",
                String,
                "PDF text layer. One-based page or inclusive range, e.g. 2-4"
            ));
            v.push(field!(
                "paragraphs",
                "paragraphs",
                String,
                "DOCX body, including table cells. One-based paragraph or inclusive range"
            ));
            v.push(field!("since","since",String,"Poll an append-only file from start, end or a returned checkpoint. UTF-8 chunks, or --as binary. Repeat with --since on more."));
            v.push(field!(
                "full",
                "full",
                Switch,
                "Whole file as text or Base64, preserving whitespace. 32 KiB per reply by default. Join pages until done. No item limit or selectors."
            ));
        }
        if matches!(self, Read | Search | Query) {
            v.push(field!("packed","packed",Switch,if self == Query {
                "Records as arrays in columns order. With --select, value arrays follow value_fields. Sparse values stay objects"
            } else if self == Read {
                "Forward lines as strings starting at first_line. Records, reverse or offsets use arrays in columns order"
            } else {
                "Hits as arrays in columns order, e.g. [line,value]. Omit count, context and snippet"
            }));
        }
        if self == Diff {
            v.push(field!("packed","packed",Switch,"Group scattered byte differences by absolute zero-based offsets. Decode left_b64 and right_b64 in that order."));
        } else {
            v.push(field!("no_header","no-header",Switch,"CSV/TSV: first row is data. Name fields col1, col2, ... instead of reading a header."));
            v.push(field!("delimiter","delimiter",String,"CSV/TSV field separator: one ASCII punctuation character except double quote, or tab."));
        }
        if self == Inspect {
            v.push(field!(
                "edit_hints",
                "edit-hints",
                Switch,
                "Include a format-specific dry-run template for a local file or member"
            ));
            v.extend([
                field!(
                    "fields",
                    "fields",
                    Switch,
                    "List table fields or JSON paths and types. Use --no-header if CSV/TSV starts with data"
                ),
                field!(
                    "sample_rows",
                    "sample-rows",
                    Number,
                    "JSONL fields only. Inspect the first 1..1000 rows (default 32)"
                ),
                field!(
                    "max_scan_bytes",
                    "max-scan-bytes",
                    Number,
                    "Limit source bytes during field discovery"
                ),
            ]);
        }
        if !matches!(self, Inspect | Write) {
            if !mcp {
                v.push(field!(
                    "save_next",
                    "save-next",
                    String,
                    "On more, create a new file with request arguments and cursor for 'spanpaw next FILE'"
                ));
            }
            v.extend([
                field!(
                    "compact",
                    "compact",
                    Switch,
                    "Omit operation, path and view echoes. Join fragment.text chunks as UTF-8 JSON. Binary data stays Base64"
                ),
                field!(
                    "view",
                    "view",
                    String,
                    match self {
                        Read => "View: bytes, lines, entries, node, records, pages (PDF), paragraphs (DOCX), slides (PPTX), sheets or cells (XLSX), image (original with metadata)",
                        Sample => "View: bytes, lines, entries, node, records, pages, paragraphs, slides, sheets or cells",
                        Search => "View: lines, records, entries (ZIP names), pages, paragraphs, slides or cells",
                        Diff => "View: lines or bytes",
                        _ => "View: records",
                    }
                ),
                field!(
                    "limit",
                    "limit",
                    Number,
                    "Maximum items per page (default 50)"
                ),
                field!(
                    "cursor",
                    "cursor",
                    String,
                    "Resume this exact selection with its previous next token"
                ),
                field!(
                    "max_scan_bytes",
                    "max-scan-bytes",
                    Number,
                    "Stop early and mark a partial result at the scan cap"
                ),
            ]);
        }
        if matches!(self, Read | Sample | Search | Query | Inspect) {
            v.push(field!(
                "as",
                "as",
                String,
                if self == Query {
                    "Override the record format with csv, tsv, jsonl or json"
                } else {
                    "Override the format with text, binary, json, jsonl, csv or tsv"
                }
            ));
        }
        if matches!(self, Read | Sample | Write | Diff) {
            v.push(field!(
                "bytes",
                "bytes",
                String,
                "Byte range START:END (zero-based, end excluded)"
            ));
        }
        if matches!(self, Read | Sample | Search | Write | Diff) {
            v.push(field!(
                "lines",
                "lines",
                String,
                "One-based inclusive line range FIRST-LAST, or a single line"
            ));
        }
        if matches!(self, Read | Sample | Query | Search) {
            v.push(field!(
                "offsets",
                "offsets",
                Switch,
                "Return [start,end) source bytes. Lines and records include terminators. JSON nodes exclude surrounding whitespace."
            ));
        }
        if matches!(self, Read | Sample | Query | Search | Write) {
            v.push(field!(
                "rows",
                "rows",
                String,
                "One-based inclusive data rows. XLSX uses physical sheet rows. CSV/TSV skip the header unless --no-header is set"
            ));
        }
        if matches!(self, Read | Sample | Write) {
            v.push(field!(
                "path",
                "path",
                String,
                "RFC 6901 JSON Pointer (empty selects the root)"
            ));
        }
        if matches!(self, Read | Search) {
            v.push(field!("reverse","reverse",Switch,"Read physical lines newest first. at.from_end starts at 1. Combine with search --first for the latest match"));
        }
        if matches!(self, Search | Query) {
            v.push(field!("count","count",Switch,
                "Count matching rows or lines without values or pagination. A partial count is a lower bound"));
            v.push(field!(
                "locations",
                "locations",
                Switch,
                "Return positions without values. Raw byte ranges are available for source lines and records"
            ));
            v.push(field!(
                "first",
                "first",
                Switch,
                "Stop at the first match. A complete result says nothing about later matches."
            ));
        }
        if self == Search {
            v.push(field!("context","context",Number,"With --first, include 1..50 lines on either side in file order. context.start:end spans the block"));
            v.push(field!("snippet","snippet",Number,"For lines, keep N characters on each side of the first hit. hit is its byte range, at spans the line"));
        }
        if matches!(self, Search | Write) {
            v.push(field!(
                "contains",
                "contains",
                String,
                "Match a nonempty literal string"
            ));
        }
        if matches!(self, Query | Write) {
            v.push(field!(
                "array",
                "array",
                String,
                if self == Write {
                    "JSON Pointer to an array of objects. Copy exactly one match"
                } else {
                    "JSON Pointer to an array of objects (default root)"
                }
            ));
            v.push(field!(
                "where",
                "where",
                Conditions,
                "AND conditions. = == != compare text. < <= > >= compare decimals. JSON: === !== compare JSON scalars by type, e.g. 'ok === false'"
            ));
            v.push(field!(
                "pointers",
                "pointers",
                Switch,
                "JSON: interpret /paths as JSON Pointers, e.g. /http/status. Other names, including dots, stay literal"
            ));
        }
        if self == Query {
            v.push(field!("count_by","count-by",String,"Rank scalar field values by frequency. Limit caps displayed groups. other and missing count remaining rows."));
            v.push(field!(
                "select",
                "select",
                Fields,
                "Comma-separated fields to return. JSON keys are literal by default"
            ));
        }
        if self == Write {
            v.extend([
                field!("from", "from", String, "File to copy. With where or contains, copy exactly one full matching record or line by default"),
                field!("as","as",String,"Record source or document to generate. Use docx, xlsx, pptx or pdf with text or a UTF-8 file source"),
                field!("json","json",String,"XLSX rows as a JSON matrix. CLI accepts - for UTF-8 stdin. For static images use an object with size [w,h], optional background #RRGGBB and rects"),
                field!("sheet","sheet",String,"Name the worksheet to create or append to"),
                field!("expect_matches","expect-matches",Number,"Require this many matches before creating the file (default 1)"),
                field!("all_matches","all-matches",Switch,"Save every matching range in source order. At least one is required"),
                field!("report_fields","report-fields",Fields,"With one where match, return only these fields in the receipt. The saved file retains ALL fields"),
                field!("include_header","include-header",Switch,"With where or rows, also copy the original CSV/TSV header"),
                field!("max_scan_bytes","max-scan-bytes",Number,"For filters, rows or path, stop before creating the file if scanning exceeds this limit"),
                field!(
                    "text",
                    "text",
                    String,
                    "Text, DOCX paragraphs, PPTX slides or PDF pages (form feed separates slides/pages), or literal XLSX TSV"
                ),
                field!("bom","bom",Switch,"With text, add a UTF-8 or UTF-16 byte order mark when creating or replacing"),
                field!("base64", "base64", String, "Write decoded Base64 bytes"),
                field!(
                    "kind",
                    "kind",
                    String,
                    "Target kind: file (default) or directory"
                ),
                field!(
                    "if_source_version",
                    "if-source-version",
                    String,
                    "Only commit if the file source still matches this version"
                ),
                field!(
                    "max_input_bytes",
                    "max-input-bytes",
                    Number,
                    "Cap incoming payload bytes. Stdin defaults to 64 MiB"
                ),
                field!(
                    "expect_bytes",
                    "expect-bytes",
                    Number,
                    "Require this exact output file size before publication"
                ),
            ]);
            v.push(field!("mode", "mode", String, "create (default), replace or append. Updates need --if-version or a preview's --if-plan"));
            v.push(field!("strategy","strategy",String,"Append: staged (default), or direct with if_version and up to 64 KiB inline UTF-8 text or base64. Direct may partially write. No backup or plan."));
            v.extend(update_fields());
            if !mcp {
                v.push(field!(
                    "receipt",
                    "receipt",
                    Switch,
                    "For raw stdout, send a success receipt to stderr"
                ));
            }
        }
        v
    }
}

pub fn document_fields() -> [Field; 5] {
    [
        field!("paragraphs","paragraphs",String,"Word paragraph number or range. Use text for one paragraph, or old and new for literal replacement"),
        field!("slides","slides",String,"PowerPoint slide number or range for old and new"),
        field!("pages","pages",String,"PDF page number or range for a text-layer replacement"),
        field!("sheet","sheet",String,"Excel worksheet, first visible by default"),
        field!("cells","cells",String,"Excel A1 address or rectangle. Use text, json or delete"),
    ]
}

pub fn edit_fields() -> [Field; 11] {
    [
        field!(
            "old",
            "old",
            String,
            "Exact nonempty literal. Must occur once unless expect_matches is set"
        ),
        field!(
            "new",
            "new",
            String,
            "Replacement for old. An empty string removes it"
        ),
        field!(
            "expect_matches",
            "expect-matches",
            Number,
            "Exact number of literal or record matches required (default 1)"
        ),
        field!(
            "lines",
            "lines",
            String,
            "One-based inclusive line range. Keep the BOM and the last selected line ending"
        ),
        field!(
            "insert",
            "insert",
            String,
            "Insert text before or after a line range or one Word paragraph"
        ),
        field!(
            "bytes",
            "bytes",
            String,
            "Zero-based START:END, end excluded. Equal offsets insert bytes"
        ),
        field!(
            "path",
            "path",
            String,
            "Existing RFC 6901 JSON Pointer. Replace its value only"
        ),
        field!(
            "json",
            "json",
            String,
            "JSON Pointer value, XLSX scalar or matrix, or image transform object (CLI accepts - for UTF-8 stdin). Image options (crop [x,y,w,h], rotate, flip, resize [w,h], max_edge, rects, quality)"
        ),
        field!(
            "text",
            "text",
            String,
            "Line or paragraph body, raw UTF-8 bytes, literal cell or JSON string at path"
        ),
        field!(
            "base64",
            "base64",
            String,
            "Replacement bytes in standard padded Base64"
        ),
        field!(
            "delete",
            "delete",
            Switch,
            "Remove lines including terminators, remove bytes or clear XLSX cells"
        ),
    ]
}
fn update_fields() -> [Field; 4] {
    [
        field!("if_version","if-version",String,"Require the reviewed version of the existing file"),
        field!("dry_run","dry-run",Switch,"Validate without publishing. Returns the planned size and a content-bound plan"),
        field!("if_plan","if-plan",String,"Only publish the same result for the same file and contents as the preview"),
        field!("backup","backup",String,"Before changing a file, save its original bytes to an unused path under the write root"),
    ]
}

#[derive(Debug, Clone)]
pub struct Request {
    pub op: Op,
    pub args: Map<String, Value>,
    pub encoding: Option<Encoding>,
    /// Internal output shape only. Never accepted from the wire or bound
    /// to a cursor, since a batch member resumes as a standalone request.
    pub(crate) batch_item: bool,
}
impl Request {
    pub fn parse(op: Op, mut args: Map<String, Value>, mcp: bool) -> Result<Self> {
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
        let defs = op.fields(mcp);
        for (k, v) in &args {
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
        for key in [
            "dry_run",
            "show_changes",
            "verify",
            "bom",
            "delete",
            "all_matches",
            "reverse",
            "full",
            "ocr",
            "include_header",
            "no_header",
            "fields",
            "edit_hints",
            "offsets",
            "first",
            "pointers",
            "compact",
            "packed",
            "count",
            "locations",
        ] {
            if args.get(key).and_then(Value::as_bool) == Some(false) {
                args.remove(key);
            }
        }
        if op == Edit {
            if let Some(Value::Array(pairs)) = args.remove("replace") {
                if args.contains_key("edits") {
                    return Err(Fault::arg("Use replace or edits separately."));
                }
                args.insert("edits".into(), crate::transfer::edit::pairs(pairs)?);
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
        }
        if op == Inspect {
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
        }
        if let Some(field) = args.get("count_by") {
            if field.as_str().is_none_or(|s| s.trim().is_empty())
                || [
                    "count",
                    "first",
                    "locations",
                    "offsets",
                    "select",
                    "cursor",
                    "save_next",
                ]
                .iter()
                .any(|k| args.contains_key(*k))
            {
                return Err(Fault::arg("Use count_by with a scalar field, filters and an optional limit. Omit paging and row options."));
            }
        }
        if args.contains_key("count")
            && [
                "locations",
                "first",
                "offsets",
                "limit",
                "cursor",
                "save_next",
                "select",
            ]
            .iter()
            .any(|key| args.contains_key(*key))
        {
            return Err(Fault::arg("Count returns one total. Omit locations, offsets, select, first and paging options."));
        }
        if args.contains_key("locations") && args.contains_key("select") {
            return Err(Fault::arg("Locations omit all values. Omit select."));
        }
        let encoding = args
            .get("encoding")
            .and_then(Value::as_str)
            .map(Encoding::parse)
            .transpose()?;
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
        let req = Self {
            op,
            args,
            encoding,
            batch_item: false,
        };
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
        if req.args.contains_key("packed") {
            if op == Diff {
                if req.s("lines").is_some() || req.s("view").is_some_and(|s| s != "bytes") {
                    return Err(Fault::arg("Use packed only with byte differences."));
                }
            } else if [
                "full", "ocr", "count", "count_by", "snippet", "context", "cells",
            ]
            .iter()
            .any(|&key| req.args.contains_key(key))
                || req
                    .s("view")
                    .is_some_and(|v| !matches!(v, "lines" | "records"))
                || req
                    .selection()?
                    .is_some_and(|(v, _)| !matches!(v, "lines" | "records"))
            {
                return Err(Fault::arg(
                    "Use packed for lines or records without counts, snippets or context.",
                ));
            }
        }
        if !matches!(op, Write | Edit) {
            crate::office::validate(&req)?;
        }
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
        if encoding.is_some()
            && (req.s("bytes").is_some()
                || req.s("view") == Some("bytes")
                || req.s("as") == Some("binary")
                || op == Write
                    && req.s("text").is_none()
                    && (req.s("from").is_none()
                        || req.s("lines").is_none() && !req.selected_copy())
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
                || !req.args.contains_key("first")
                || req.metadata_only()
                || req.resource() == "-"
                || req.selection()?.is_some()
                || req.s("view").is_some_and(|v| v != "lines")
                || req.s("as") == Some("binary")
            {
                return Err(Fault::arg("Use context 1..50 with first on a local line search. Omit ranges, count and locations."));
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
        if op == Search && req.s("contains").is_none_or(str::is_empty) {
            return Err(Fault::arg("A nonempty --contains is required."));
        }
        if !matches!(req.item_limit(), 1..=100_000) {
            return Err(Fault::arg("limit must be 1..100000."));
        }
        if req.s("cursor").is_some()
            && (req.resource() == "-" || op == Diff && req.s("other") == Some("-"))
        {
            return Err(Fault::arg("A stream has no resume cursor."));
        }
        Ok(req)
    }
    pub fn s(&self, k: &str) -> Option<&str> {
        self.args.get(k).and_then(Value::as_str)
    }
    pub fn num(&self, k: &str) -> Option<u64> {
        self.args.get(k).and_then(Value::as_u64)
    }
    pub fn item_limit(&self) -> u64 {
        self.num("limit").unwrap_or(50)
    }
    pub fn resource(&self) -> &str {
        self.s("resource").expect("validated resource")
    }
    pub fn member(&self) -> Option<&str> {
        self.s("member")
            .or_else(|| crate::archive::implicit_member(self))
    }
    pub fn logical_name(&self) -> &str {
        self.member().unwrap_or_else(|| self.resource())
    }
    pub fn describe_member(&self, out: &mut Value) {
        if let Some(name) = self.member() {
            out["member"] = name.into();
        }
    }
    pub fn table_options(&self) -> bool {
        self.args.contains_key("no_header") || self.args.contains_key("delimiter")
    }
    pub fn offsets(&self) -> bool {
        self.args.contains_key("offsets") || self.args.contains_key("locations")
    }
    pub fn selected_copy(&self) -> bool {
        self.filtered_write()
            || self.op == Write && (self.s("rows").is_some() || self.s("path").is_some())
    }
    pub fn filtered_write(&self) -> bool {
        self.op == Write && (self.args.contains_key("where") || self.s("contains").is_some())
    }
    pub fn metadata_only(&self) -> bool {
        self.args.contains_key("count")
            || self.args.contains_key("locations")
            || self.filtered_write() && !self.args.contains_key("report_fields")
    }
    pub fn raw(&self) -> bool {
        self.op == Write && self.resource() == "-"
    }
    pub fn selection(&self) -> Result<Option<(&'static str, Span)>> {
        let mut selected = None;
        for (key, view) in [
            ("lines", "lines"),
            ("bytes", "bytes"),
            ("rows", "records"),
            ("path", "node"),
            ("pages", "pages"),
            ("paragraphs", "paragraphs"),
            ("slides", "slides"),
        ] {
            if let Some(s) = self.s(key) {
                if selected.is_some() || self.s("view").is_some_and(|v| v != view) {
                    return Err(Fault::arg("Conflicting selectors."));
                }
                selected = Some((
                    view,
                    match key {
                        "bytes" => Span::bytes(s)?,
                        "path" => Span::ALL,
                        _ => Span::one_based(s, key)?,
                    },
                ));
            }
        }
        Ok(selected)
    }

    /// The cursor binds the semantic request; changing a budget must not invalidate it.
    pub fn binding(&self) -> Vec<u8> {
        // Serialize directly in the map's existing order. In particular, a
        // cursor need not clone every condition or the previous token.
        struct Semantic<'a>(&'a Map<String, Value>);
        impl serde::Serialize for Semantic<'_> {
            fn serialize<S: serde::Serializer>(
                &self,
                serializer: S,
            ) -> std::result::Result<S::Ok, S::Error> {
                // Page binds the effective view, including implied ranges.
                serializer.collect_map(self.0.iter().filter(|(k, _)| {
                    !matches!(
                        k.as_str(),
                        "view"
                            | "limit"
                            | "save_next"
                            | "cursor"
                            | "max_bytes"
                            | "max_tokens"
                            | "max_scan_bytes"
                    )
                }))
            }
        }
        serde_json::to_vec(&(self.op.name(), Semantic(&self.args))).expect("JSON request binding")
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Span {
    pub start: u64,
    pub end: u64,
}
impl Span {
    pub const ALL: Self = Self {
        start: 0,
        end: u64::MAX,
    };
    pub(crate) fn bytes(s: &str) -> Result<Self> {
        let invalid = || Fault::arg("Use bytes 0:8 for the first 8 bytes. End is exclusive.");
        let (a, b) = s.split_once(':').ok_or_else(invalid)?;
        let start = natural(a).map_err(|_| invalid())?;
        let end = natural(b).map_err(|_| invalid())?;
        if end < start {
            return Err(invalid());
        }
        Ok(Self { start, end })
    }
    pub(crate) fn one_based(s: &str, key: &'static str) -> Result<Self> {
        let invalid = || {
            Fault::arg(format!(
                "Use {key} 1 or 1-3. Both ends are one-based and inclusive."
            ))
        };
        let (a, b) = s.split_once('-').unwrap_or((s, s));
        let first = natural(a).map_err(|_| invalid())?;
        let end = natural(b).map_err(|_| invalid())?;
        if first == 0 || first > end {
            return Err(invalid());
        }
        Ok(Self {
            start: first - 1,
            end,
        })
    }
}
pub fn natural(s: &str) -> Result<u64> {
    if s.bytes().all(|c| c.is_ascii_digit()) {
        if let Ok(n) = s.parse() {
            return Ok(n);
        }
    }
    Err(Fault::arg("Expected a nonnegative integer."))
}

#[cfg(test)]
mod contract_tests {
    use super::*;
    #[test]
    fn transports_share_static_definitions_but_do_not_share_permissions() {
        for op in OPS {
            for mcp in [true, false] {
                let one = op.fields(mcp);
                let two = op.fields(mcp);
                assert_eq!(one.as_ptr(), two.as_ptr(), "{}", op.name());
            }
        }
        assert!(Read.fields(false).iter().any(|f| f.key == "save_next"));
        assert!(!Read.fields(true).iter().any(|f| f.key == "save_next"));
    }

    #[test]
    fn binding_bytes_match_saved_v1_pages() {
        let all = serde_json::json!({"resource":"目录/test.jsonl","view":"records",
            "select":["id","status"],"where":["name=📦","status>=400"],
            "limit":3,"cursor":"opaque","save_next":"f","max_tokens":100,
            "max_bytes":1500,"max_scan_bytes":4096,"compact":true
        });
        let req = Request {
            op: Query,
            args: all.as_object().unwrap().clone(),
            encoding: None,
            batch_item: false,
        };
        assert_eq!(
            String::from_utf8(req.binding()).unwrap(),
            r#"["query",{"compact":true,"resource":"目录/test.jsonl","select":["id","status"],"where":["name=📦","status>=400"]}]"#
        );
    }
}
