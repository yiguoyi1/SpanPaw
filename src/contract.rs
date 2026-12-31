//! One input vocabulary for clap, JSON-RPC discovery and request validation.
use crate::{
    encoding::Encoding,
    error::{Fault, Result},
};
use serde_json::{Map, Value};
use std::sync::OnceLock;
mod hints;
mod output;
mod parse;
mod steps;
pub(crate) use steps::StepKind;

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

/// A small snapshot for discovery, including parallel batch workers.
/// Dispatch and the filesystem still enforce the original grants.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Surface {
    enabled: [bool; OPS.len()],
    pub pipeline: bool,
}

impl Surface {
    pub(crate) const CLI: Self = Self {
        enabled: [true; OPS.len()],
        pipeline: true,
    };
    pub(crate) fn mcp(tools: &[Op], pipeline: bool) -> Self {
        let mut enabled = [false; OPS.len()];
        for &op in tools {
            enabled[op as usize] = true;
        }
        Self { enabled, pipeline }
    }
    pub(crate) fn has(self, op: Op) -> bool {
        self.enabled[op as usize]
    }
}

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
    // Only explicitly marked fields are accepted in a pipeline step.
    in_steps: bool,
}

impl Field {
    fn in_steps(self) -> Self {
        self.in_steps_if(true)
    }
    fn in_steps_if(mut self, enabled: bool) -> Self {
        self.in_steps = enabled;
        self
    }
}

macro_rules! field {
    ($key:literal, $flag:literal, $ty:ident, $description:expr) => {
        Field {
            key: $key,
            long: $flag,
            ty: Type::$ty,
            help: $description,
            in_steps: false,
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
    // Read-only CLI aliases and MCP single-index inputs share the same
    // selection vocabulary. Each operation still registers its own fields.
    pub(crate) fn singular(self, key: &str) -> Option<&'static str> {
        if matches!(self, Write | Edit) {
            return None;
        }
        match key {
            "lines" => Some("line"),
            "rows" => Some("row"),
            "pages" => Some("page"),
            "paragraphs" => Some("paragraph"),
            "slides" => Some("slide"),
            "cells" => Some("cell"),
            _ => None,
        }
    }

    pub(crate) fn ordinal(self, key: &str) -> bool {
        key != "cells" && self.singular(key).is_some()
    }

    pub(crate) fn views(self) -> &'static [&'static str] {
        match self {
            Read => &[
                "lines",
                "bytes",
                "records",
                "node",
                "entries",
                "pages",
                "paragraphs",
                "slides",
                "cells",
                "sheets",
                "image",
            ],
            Search => &[
                "lines",
                "records",
                "entries",
                "pages",
                "paragraphs",
                "slides",
                "cells",
            ],
            Query => &["records"],
            Diff => &["lines", "bytes"],
            Sample => &["lines", "bytes", "records", "node", "entries"],
            Inspect | Write | Edit => &[],
        }
    }

    /// The MCP range object and its examples use the same set of views.
    pub(crate) fn range_views(self) -> &'static [&'static str] {
        match self {
            Read => &["lines", "records", "pages", "paragraphs", "slides", "bytes"],
            Search => &["lines", "records", "slides"],
            Query => &["records"],
            Diff => &["lines", "bytes"],
            Sample => &["lines", "records", "bytes"],
            Inspect | Write | Edit => &[],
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
            ).in_steps_if(matches!(self, Read | Search | Query | Edit)),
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
        if self == Write {
            v.push(field!(
                "member",
                "member",
                String,
                "Destination ZIP entry or gzip name. --from selects the source file"
            ));
        }
        if self == Edit {
            v.push(field!("member","member",String,"ZIP member or exact gzip name. Offset and record selectors apply to the unpacked data"));
            v.extend(update_fields(self));
            v.extend(edit_fields());
            v.extend(document_fields());
            v.extend([
                field!("field","field",String,"With where, replace one CSV/TSV column by exact name").in_steps(),
                field!("where","where",Conditions,"Match one record by default. Repeat for AND. Use path inside a JSONL row or JSON array element. Expressions trim outer whitespace. To preserve spaces, use a {field,op,value} object in an MCP where array.").in_steps(),
                field!("pointers","pointers",Switch,"Resolve /field paths in JSON conditions").in_steps(),
                field!("array","array",String,"JSON Pointer to an array of objects for where").in_steps(),
                field!("as","as",String,"Source format: csv, tsv, jsonl, json, docx, xlsx, pptx or pdf").in_steps(),
                field!("no_header","no-header",Switch,"CSV/TSV without a header. Address fields as col1, col2, ...").in_steps(),
                field!("delimiter","delimiter",String,"Custom CSV/TSV field separator, or tab").in_steps(),
                field!("output","output",String,"Create the edited result at an unused path. The source remains unchanged"),
                field!("replace","replace",Pairs,"Match OLD once by default. Repeat up to 64 pairs on original text. Limit matches with --lines").in_steps(),
                field!("all_matches","all-matches",Switch,"Preview every literal occurrence, at least one per pair. Commit only with --if-plan").in_steps(),
                field!("compact","compact",Switch,"Trim repeated metadata. Bare preview spans are [start,end,insert_bytes]. Keep detailed changes with --show-changes").in_steps(),
                field!("verify","verify",Switch,"With --if-plan, reopen and hash the entire result before reporting success").in_steps(),
                field!("edits","edits",Edits,r#"1..64 changes or up to 4096 byte ranges on one original. JSON array, e.g. [{"lines":"2","text":"new"}], or - for stdin"#).in_steps(),
                field!("show_changes","show-changes",Switch,"Include short before/after values with --dry-run only. May disclose sensitive text").in_steps(),
                field!("max_input_bytes","max-input-bytes",Number,"Limit the total replacement bytes after encoding"),
                field!("max_scan_bytes","max-scan-bytes",Number,"Refuse files larger than this many source bytes"),
                field!("expect_bytes","expect-bytes",Number,"Expected final file size in bytes").in_steps(),
            ]);
            return v;
        }
        if matches!(self, Read | Sample | Query | Search | Inspect) {
            v.push(field!("member","member",String,match self {
                Inspect => "Exact ZIP entry or gzip name. For .gz, --fields opens the member automatically.",
                Read => "Exact ZIP entry or gzip name. For .gz, content reads expand automatically. Add --member for expanded --full or --bytes.",
                _ => "Exact ZIP entry or gzip name. Text and record views expand .gz automatically. Member offsets refer to decompressed data.",
            }).in_steps_if(matches!(self, Search | Query)));
            v.push(
                field!(
                    "sheet",
                    "sheet",
                    String,
                    if self == Inspect {
                        "XLSX worksheet for --fields. Defaults to the first visible worksheet"
                    } else if self == Query {
                        "XLSX worksheet name. Defaults to the first visible worksheet. Use --sheet to query a single workbook in a ZIP"
                    } else {
                        "XLSX worksheet name. Defaults to the first visible worksheet"
                    }
                )
                .in_steps_if(matches!(self, Search | Query)),
            );
        }
        if matches!(self, Read | Search) {
            v.push(field!(
                "cells",
                "cells",
                String,
                "XLSX cell or range, e.g. Requests!C22 or B2:D25. Skip empty cells and retain worksheet row numbers."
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
            v.push(field!("no_header","no-header",Switch,"CSV/TSV: first row is data. Name fields col1, col2, ... instead of reading a header.").in_steps_if(matches!(self, Read | Query)));
            v.push(field!("bom_as_data","bom-as-data",Switch,if self == Read {
                "Keep a literal leading BOM with --full --as text or CSV/TSV --no-header. Use the receipt's encoding (default utf-8)."
            } else {
                "With --no-header, treat a leading BOM as first-field data. Use the export receipt's encoding (default utf-8)."
            }).in_steps_if(matches!(self, Read | Query)));
            v.push(field!("delimiter","delimiter",String,"CSV/TSV field separator: one ASCII punctuation character except double quote, or tab.").in_steps_if(matches!(self, Read | Query)));
        }
        if self == Inspect {
            v.push(field!(
                "compact",
                "compact",
                Switch,
                "Omit the operation and single input path. Keep versions, coverage and batch paths"
            ));
            v.push(field!(
                "capabilities",
                "capabilities",
                Switch,
                "Show available operations, selectors and limits for this resource. Combine with --fields on tables"
            ));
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
            v.push(
                field!(
                    "as",
                    "as",
                    String,
                    if self == Query {
                        "Override the record format with csv, tsv, jsonl or json"
                    } else {
                        "Override the format with text, binary, json, jsonl, csv or tsv"
                    }
                )
                .in_steps_if(matches!(self, Read | Query)),
            );
        }
        if matches!(self, Read | Sample | Write | Diff) {
            v.push(
                field!(
                    "bytes",
                    "bytes",
                    String,
                    "Byte range START:END (zero-based, end excluded)"
                )
                .in_steps_if(self == Read),
            );
        }
        if matches!(self, Read | Sample | Search | Write | Diff) {
            v.push(
                field!(
                    "lines",
                    "lines",
                    String,
                    "One-based inclusive line range FIRST-LAST, or a single line"
                )
                .in_steps_if(self == Read),
            );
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
                if self == Write {
                    "Copy raw CSV, TSV or JSONL rows (one-based, inclusive). CSV/TSV skip headers unless --no-header is set. Use read --rows for XLSX values."
                } else {
                    "One-based inclusive data rows. XLSX uses physical sheet rows. CSV/TSV skip the header unless --no-header is set"
                }
            ).in_steps_if(self == Read));
        }
        if matches!(self, Read | Sample | Write) {
            v.push(
                field!(
                    "path",
                    "path",
                    String,
                    "RFC 6901 JSON Pointer (empty selects the root)"
                )
                .in_steps_if(self == Read),
            );
        }
        if matches!(self, Read | Search) {
            v.push(field!("reverse","reverse",Switch,"Read physical lines newest first. at.from_end starts at 1. Combine with search --first for the latest match"));
        }
        if matches!(self, Search | Query) {
            v.push(field!("count","count",Switch,
                "Count matching rows or lines without values or pagination. A partial count is a lower bound").in_steps());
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
            v.push(field!("glob","glob",String,"Search one directory recursively for matching text files, e.g. *.rs. ? matches one byte. Skip dot paths, links and locally ignored entries"));
            v.push(field!("context","context",Number,"Include 1..50 lines around each hit in file order. context.start:end spans the block"));
            v.push(field!("snippet","snippet",Number,"For lines, keep N characters on each side of the first hit. hit is its byte range, at spans the line"));
        }
        if matches!(self, Search | Write) {
            v.push(
                field!(
                    "contains",
                    "contains",
                    String,
                    "Match a nonempty literal string"
                )
                .in_steps_if(self == Search),
            );
        }
        if matches!(self, Query | Write) {
            v.push(
                field!(
                    "array",
                    "array",
                    String,
                    if self == Write {
                        "JSON Pointer to an array of objects. Copy exactly one match"
                    } else {
                        "JSON Pointer to an array of objects (default root)"
                    }
                )
                .in_steps_if(self == Query),
            );
            v.push(field!(
                "where",
                "where",
                Conditions,
                if self == Query {
                    "AND conditions. = == != compare text. < <= > >= compare decimals. === !== compare typed JSON, JSONL or XLSX values, e.g. 'ok === false'. Expressions trim outer whitespace. To preserve spaces, use a {field,op,value} object in an MCP where array."
                } else {
                    "AND conditions. = == != compare text. < <= > >= compare decimals. === !== compare typed JSON values, e.g. 'ok === false'. Expressions trim outer whitespace. To preserve spaces, use a {field,op,value} object in an MCP where array."
                }
            ).in_steps_if(self == Query));
            v.push(field!(
                "pointers",
                "pointers",
                Switch,
                "JSON: interpret /paths as JSON Pointers, e.g. /http/status. Other names, including dots, stay literal"
            ).in_steps_if(self == Query));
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
                field!("include_header","include-header",Switch,"With where or rows, also copy the original CSV/TSV header").in_steps(),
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
                ).in_steps(),
            ]);
            v.push(field!("mode", "mode", String, "create (default), replace or append. Updates need --if-version or a preview's --if-plan"));
            v.push(field!("strategy","strategy",String,"Append defaults to staged. Use direct only for plain files with if_version and up to 64 KiB inline UTF-8 text or base64. Direct may partially write. No backup or plan."));
            v.extend(update_fields(self));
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
        field!("cells","cells",String,"Excel A1 cell or rectangle. Pass --sheet separately and --member for ZIP. Use text, json or delete"),
    ]
}

pub fn edit_fields() -> [Field; 11] {
    [
        field!(
            "old",
            "old",
            String,
            "Exact nonempty literal. Must occur once by default"
        ).in_steps(),
        field!(
            "new",
            "new",
            String,
            "Replacement for old. An empty string removes it"
        ).in_steps(),
        field!(
            "expect_matches",
            "expect-matches",
            Number,
            "Exact number of literal or record matches required (default 1)"
        ).in_steps(),
        field!(
            "lines",
            "lines",
            String,
            "One-based inclusive lines. Limit old/new or replace to this range, or edit whole lines"
        ).in_steps(),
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
        ).in_steps(),
        field!(
            "json",
            "json",
            String,
            "JSON Pointer value, XLSX scalar or matrix, or image transform object (CLI accepts - for UTF-8 stdin). Image options (crop [x,y,w,h], rotate, flip, resize [w,h], max_edge, rects, quality)"
        ).in_steps(),
        field!(
            "text",
            "text",
            String,
            "Line or paragraph body, raw UTF-8 bytes, literal cell or JSON string at path"
        ).in_steps(),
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
fn update_fields(op: Op) -> [Field; 4] {
    [
        field!("if_version","if-version",String,"Require the reviewed version of the existing file"),
        field!("dry_run","dry-run",Switch,"Validate without publishing. Returns the planned size and a content-bound plan").in_steps(),
        field!("if_plan","if-plan",String,"Only publish the same result for the same file and contents as the preview").in_steps(),
        field!("backup","backup",String,"Before changing a file, save its original bytes to an unused path under the write root").in_steps_if(op == Edit),
    ]
}

/// JSON option numbers are unsigned integers. Canonicalize their spelling
/// before budgeting, receipt fingerprinting and plan checks. Never walk
/// predicate values, JSON documents or other caller-provided data.
pub(crate) fn normalize_integers(args: &mut Map<String, Value>) {
    fn integer(v: &mut Value) {
        if !matches!(v, Value::Number(n) if !n.is_u64()) {
            return;
        }
        if let Some(i) = crate::query::exact_u64(v) {
            *v = i.into();
        }
    }
    fn options(args: &mut Map<String, Value>) {
        for v in args.values_mut() {
            integer(v);
        }
        if let Some(Value::Array(edits)) = args.get_mut("edits") {
            for count in edits.iter_mut().filter_map(|e| e.get_mut("expect_matches")) {
                integer(count);
            }
        }
    }
    options(args);
    if let Some(Value::Array(steps)) = args.get_mut("steps") {
        for step in steps.iter_mut().filter_map(Value::as_object_mut) {
            options(step);
        }
    }
}

#[derive(Debug, Clone)]
pub struct Request {
    pub op: Op,
    pub args: Map<String, Value>,
    pub encoding: Option<Encoding>,
    output: output::Output,
    /// For diagnostics only. These grants never authorize access or enter a cursor.
    pub(crate) mcp: Option<Surface>,
    /// Internal output shape only. Never accepted from the wire or bound
    /// to a cursor, since a batch member resumes as a standalone request.
    pub(crate) batch_item: bool,
    /// An XLSX package with a .zip suffix, confirmed from its own directory.
    /// The workbook is the source itself, so it keeps the outer version.
    pub(crate) zip_workbook: bool,
    /// Only an automatically selected member with an unmarked legacy name.
    pub(crate) inferred_member_name: bool,
}
impl Request {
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
    pub(crate) fn dry_run(&self) -> bool {
        self.args.contains_key("dry_run")
    }
    pub(crate) fn record_edit(&self) -> bool {
        self.op == Edit && self.args.contains_key("where")
    }
    pub fn table_options(&self) -> bool {
        self.args.contains_key("no_header") || self.args.contains_key("delimiter")
    }
    pub fn offsets(&self) -> bool {
        self.args.contains_key("offsets") || self.locations()
    }
    pub fn selected_copy(&self) -> bool {
        self.filtered_write()
            || self.op == Write && (self.s("rows").is_some() || self.s("path").is_some())
    }
    pub fn filtered_write(&self) -> bool {
        self.op == Write && (self.args.contains_key("where") || self.s("contains").is_some())
    }
    pub fn metadata_only(&self) -> bool {
        self.counting()
            || self.locations()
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
    fn contract_output_modes_reject_incompatible_combinations_identically() {
        for flags in 0..(1 << 9) {
            let mut args = serde_json::json!({"resource":"logs.jsonl"})
                .as_object()
                .unwrap()
                .clone();
            let switches = [
                "count",
                "locations",
                "offsets",
                "packed",
                "first",
                "compact",
            ];
            for (i, k) in switches.iter().enumerate() {
                args.insert((*k).into(), (flags & (1 << i) != 0).into());
            }
            if flags & 64 != 0 {
                args.insert("select".into(), serde_json::json!(["status"]));
            }
            if flags & 128 != 0 {
                args.insert("limit".into(), 1.into());
            }
            if flags & 256 != 0 {
                args.insert("count_by".into(), "status".into());
            }
            let total = flags & 1 != 0;
            let positions = flags & 2 != 0;
            let grouped = flags & 256 != 0;
            let valid = !(total && flags & (2 | 4 | 8 | 16 | 64 | 128 | 256) != 0
                || grouped && flags & (1 | 2 | 4 | 8 | 16 | 64) != 0
                || positions && flags & 64 != 0);
            for mcp in [false, true] {
                let result = Request::parse(Query, args.clone(), mcp);
                assert_eq!(result.is_ok(), valid, "{mcp:?} {args:?}");
                if let Ok(parsed) = result {
                    assert_eq!(parsed.metadata_only(), total || positions);
                    assert_eq!(parsed.offsets(), positions || flags & 4 != 0);
                    assert!(parsed.args.values().all(|v| v != false));
                }
            }
        }
    }

    #[test]
    fn contract_range_conversion_and_false_switches_have_the_same_cursor_binding() {
        for (view, key, range, cli) in [
            (
                "bytes",
                "bytes",
                serde_json::json!({"start":4,"end":16}),
                "4:16",
            ),
            (
                "lines",
                "lines",
                serde_json::json!({"first":2,"last":8}),
                "2-8",
            ),
            (
                "records",
                "rows",
                serde_json::json!({"first":2,"last":8}),
                "2-8",
            ),
        ] {
            let common = serde_json::json!({"resource":"rows.csv","view":view});
            let mut a = common.clone();
            a["range"] = range;
            a["packed"] = false.into();
            a["full"] = false.into();
            let mut b = common;
            b[key] = cli.into();
            let parse =
                |obj: &Value, mcp| Request::parse(Read, obj.as_object().unwrap().clone(), mcp);
            assert_eq!(
                parse(&a, true).unwrap().binding(),
                parse(&b, false).unwrap().binding()
            );
            a[key] = cli.into();
            assert!(parse(&a, true).is_err());
        }
        // A false value must not hide an invalid type or an unknown name.
        for item in ["select", "range", "count_by", "invented"] {
            let mut args = serde_json::json!({"resource":"rows.csv"});
            args[item] = false.into();
            assert!(Request::parse(Query, args.as_object().unwrap().clone(), true).is_err());
        }
    }

    #[test]
    fn contract_step_schema_keeps_per_operation_boundaries() {
        for (op, keys) in [
            (Inspect, "if_version if_version_ref"),
            (Read, "bytes lines rows path return as delimiter no_header bom_as_data encoding if_version if_version_ref expect_count expect_same_ranges"),
            (Search, "contains sheet member encoding return count if_version if_version_ref expect_count expect_same_ranges"),
            (Query, "where sheet member array pointers as delimiter no_header bom_as_data encoding return count if_version if_version_ref expect_count expect_same_ranges"),
            (Diff, "other from_ref include_header expect_equal if_version if_version_ref"),
            (Write, "from_ref include_header expect_bytes dry_run if_plan"),
            (Edit, "replace compact edits array old new lines expect_matches all_matches encoding where field path text json as delimiter no_header pointers backup show_changes dry_run if_plan if_version expect_bytes verify"),
        ] {
            let schema=crate::pipeline::describe(&[op], true);
            let props=schema["inputSchema"]["properties"]["steps"]["items"]["properties"].as_object().unwrap();
            let mut got=props.keys().map(String::as_str).collect::<Vec<_>>();
            let mut expected="id op resource".split_ascii_whitespace().chain(keys.split_ascii_whitespace()).collect::<Vec<_>>();
            got.sort_unstable();
            expected.sort_unstable();
            assert_eq!(got,expected,"{}",op.name());
        }
    }

    #[test]
    fn binding_bytes_match_saved_v1_pages() {
        let all = serde_json::json!({"resource":"目录/test.jsonl","view":"records",
            "select":["id","status"],"where":["name=📦","status>=400"],
            "limit":3,"cursor":"opaque","save_next":"f","max_tokens":100,
            "max_bytes":1500,"max_scan_bytes":4096,"compact":true
        });
        let req = Request::parse(Query, all.as_object().unwrap().clone(), false).unwrap();
        assert_eq!(
            String::from_utf8(req.binding()).unwrap(),
            r#"["query",{"compact":true,"resource":"目录/test.jsonl","select":["id","status"],"where":["name=📦","status>=400"]}]"#
        );
    }
}
