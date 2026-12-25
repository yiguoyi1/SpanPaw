//! CLI examples run from the portable kit root. Keep selectors and flags
//! in the shared contract. Only presentation belongs here.
use crate::contract::Op;

// Resolve the binary beside the bundled examples, even on a clean PATH.
#[cfg(windows)]
macro_rules! example {
    ($args:literal) => {
        concat!("  .\\spanpaw.exe ", $args, "\n")
    };
}

#[cfg(not(windows))]
macro_rules! example {
    ($args:literal) => {
        concat!("  ./spanpaw ", $args, "\n")
    };
}

pub const MAIN: &str = concat!(
    "Start in the kit folder. See 'spanpaw help --agent' for a short reference.\n",
    "Use one command for one task. Batch files with the same options. Use a\n",
    "pipeline when a later step needs an earlier result. Check each state.\n\n",
    "Find a failed request across files\n",
    example!("inspect examples/traffic.jsonl --fields"),
    example!("search examples/incident.pdf examples/traffic.xlsx examples/traffic.jsonl.gz --contains web --locations --compact"),
    example!(r#"query examples/traffic.jsonl --pointers --where "/http/status >= 500" --count-by service --limit 2 --compact"#),
    example!("read examples/incident.zip --member reports/traffic.xlsx --cells A22:D22"),
    example!("read examples/incident.pptx --slides 3"),
    "\nRead a whole file, find the latest error or select fields\n",
    example!("read examples/settings.json --full --compact"),
    example!("search examples/build.log --contains ERROR --reverse --first --context 1"),
    example!(r#"query examples/settings.json --array /targets --where "name = server" --select features --offsets"#),
    "\nPreview a change or print a read-only MCP config. Neither saves a file.\n",
    example!("edit examples/traffic.xlsx --cells C22 --json 200 --output review.xlsx --dry-run --show-changes"),
    example!("mcp --root examples --print-config --client codex"),
    "\nWith permission, create a bookmark and a raw copy at unused paths\n",
    example!(r#"query examples/gallery.jsonl --where "done === false" --select en --limit 2 --compact --save-next page2.spanpaw"#),
    example!("next page2.spanpaw"),
    example!(r#"write failed.txt --from examples/jobs.csv --where "status = failed" --report-fields job,code"#),
    "\nFor state=more, pass next to --cursor with the same selection. A partial\n",
    "scan cannot establish absence. Use 'spanpaw help COMMAND' for options.",
);

pub fn operation(op: Op) -> &'static str {
    match op {
        Op::Inspect => concat!(
            "Discover names and types before choosing a filter\n",
            example!("inspect examples/traffic.jsonl --fields"),
            example!("inspect examples/jobs.csv examples/traffic.xlsx --capabilities"),
            "CSV assumes a header. Use --no-header if the first row is data.\n",
            "Check coverage and truncated before assuming a field is missing.",
        ),
        Op::Read => concat!(
            "Select the position you need, or use --full on its own\n",
            example!("read examples/traffic.jsonl --lines 21 --offsets"),
            example!("read examples/build.log --lines 1-5 --packed --compact"),
            example!("read examples/incident.pdf --pages 2"),
            example!("read examples/incident.docx --paragraphs 14"),
            example!("read examples/incident.zip --member reports/traffic.xlsx --cells C22"),
            example!("read examples/settings.json --full --compact"),
            example!("read examples/build.log --since end"),
            "For an append-only log, pass checkpoint as --since on every poll.\n",
            "With --full, keep the same version. Join text or decode data_b64 per\n",
            "page until done. For normal pages pass next as --cursor.\n",
            "For stdin use - --view lines. Resume unfinished batch paths separately.",
        ),
        Op::Sample => concat!(
            "Take a sample before choosing a range\n",
            example!("sample examples/build.log --limit 2 --compact"),
            "A sample cannot establish absence. Use read --full for the whole source.",
        ),
        Op::Search => concat!(
            "Search literal text (-e) in one file, a path list or a directory (-g)\n",
            example!("search examples/build.log --contains ERROR --reverse --first --context 1"),
            example!("search examples/jobs.csv examples/traffic.jsonl --contains failed --count"),
            "A first hit does not prove uniqueness. For each count check exact.\n",
            example!(r#"search examples --glob "*.log" --contains ERROR --context 1"#),
            "Use root-relative at.path and item version for directory hits. Packed rows omit per-file versions.\n",
            "For line edits, save one complete first page for pipeline --from-search HITS.json.",
        ),
        Op::Query => concat!(
            "Filter first. Choose projected rows, a count or a ranking\n",
            example!("query examples/jobs.csv --where status=failed --select job,code --packed"),
            example!(r#"query examples/traffic.jsonl --pointers --where "/http/status >= 500" --count-by service --limit 2"#),
            "Repeat --where for AND. JSON keys are literal unless --pointers is set.\n",
            "Check exact, other and missing before reporting a ranking.",
        ),
        Op::Diff => concat!(
            "Compare text lines or original bytes\n",
            example!("diff examples/old.conf examples/new.conf --view lines"),
            example!("diff examples/old.conf examples/new.conf --view bytes --compact"),
            "Use the same files and view on each page. Empty items only prove\n",
            "equality within a completed comparison of the selected range.",
        ),
        Op::Write => concat!(
            "Preview one export. The receipt shows two fields. The copy keeps every field.\n",
            example!("write failed-copy.txt --from examples/jobs.csv --where status=failed --report-fields job,code --dry-run"),
            "By default a filter must match once. Use --all-matches for all matching\n",
            "lines or records. Use '-' as the destination for raw stdout. With a\n",
            "file destination, review the plan and check committed before retrying.\n",
            "Only for authorized direct append, use --mode append --strategy direct\n",
            "with --if-version. Check range_verified. Never replay an uncertain write.",
        ),
        Op::Edit => concat!(
            "Replace two unique literals in one original. Review before committing.\n",
            example!("edit examples/build.log --replace ERROR WARN --replace telemetry metrics --dry-run"),
            "Limit a repeated value to the canary section, or explicitly preview all occurrences\n",
            example!("edit examples/canary/routes.ini --lines 4-5 --old channel=blue --new channel=green --dry-run"),
            example!("edit examples/canary/routes.ini --replace blue green --all-matches --dry-run"),
            "Count occurrences in change_count. Search counts lines.\n",
            "Preview a numeric cell change in a new copy\n",
            example!("edit examples/traffic.xlsx --sheet Requests --cells C22 --json 200 --output review.xlsx --dry-run --show-changes"),
            "Use --text for literal strings. After authorization remove --dry-run and\n",
            "--show-changes, add --if-plan PLAN from the preview, and keep the same\n",
            "paths and edits. Add --verify for a full readback. Check committed.",
        ),
    }
}

pub const NEXT: &str = concat!(
    "After creating page2.spanpaw with the --save-next example in 'spanpaw --help'\n",
    example!("next page2.spanpaw"),
    "Bookmarks contain paths and selection details. Only use a trusted one.\n",
    "After a source change, inspect it and start a new selection.",
);

pub const MCP: &str = concat!(
    "Print a client configuration without connecting or changing settings\n",
    example!("mcp --root examples --print-config --client codex"),
    example!("mcp --root examples --tools read,search --print-config --client vscode"),
    "Only share redacted output. The executable and root paths are local.\n\n",
    "By default: inspect, read, search, query and diff. Add --write-root for\n",
    "creation, then --allow-edit for guarded updates. With --tools name every\n",
    "required operation. For plans include pipeline and the steps it may use.\n",
    "For io_edit, reuse:true on dry_run keeps arguments in memory for up to\n",
    "5 min. After approval repeat reuse and paths with if_plan, omit edits.\n",
    "For optional receipts use a private --receipt-dir outside --root. Include\n",
    "status in an explicit tool list to look up keys after reconnecting.\n",
    "Without --print-config, the process waits for JSON-RPC on stdin.",
);

pub const PIPELINE: &str = concat!(
    "Count overlapping filters without creating files. Expect 6, 2 and 1.\n",
    example!("pipeline --file examples/overlapping-counts.json"),
    "\nCheck a web failure in JSONL, gzip, XLSX and a zipped workbook.\n",
    example!("pipeline --file examples/cross-format-counts.json"),
    "\nPreview two original files. After approval repeat with --if-plan PLAN\n",
    "in place of --dry-run --show-changes. Each committed file is read back.\n",
    example!("pipeline examples/old.conf examples/new.conf --replace format=json format=text --dry-run --show-changes"),
    "\nWith --from-search HITS.json (or - for stdin), supply a trusted done\n",
    "page from search DIR -g GLOB -e TEXT --locations. No --packed or --first.\n",
    "No cursor pages. Retry with --limit 1024 --max-bytes 1048576. Up to 16 files,\n",
    "64 lines per file. Use one --replace. Each selected line must contain OLD\n",
    "exactly once. Keep the same report and --root for approval.\n",
    "\nReview INI, JSON and CSV edits together. No files are changed.\n",
    example!("--root examples/canary pipeline --file review.json --dry-run --compact"),
    "\nReview the next example first. It creates failed.jsonl and verifies\n",
    "its bytes against six selected records. All paths are relative to --root.\n",
    example!("pipeline --file examples/verified-export.json"),
    "\nUTF-8 JSON, up to 1 MiB. Use earlier step IDs only.\n",
    r#"{"steps":[
  {"id":"hits","op":"query","resource":"examples/traffic.jsonl",
   "pointers":true,"where":["/http/status >= 500"],"return":"ref"},
  {"id":"save","op":"write","resource":"failed.jsonl","from_ref":"hits"},
  {"id":"check","op":"diff","resource":"failed.jsonl",
   "from_ref":"hits","expect_equal":true}
],"return":["save","check"]}"#,
    "\n\nUse count:true or return:\"ref\" for a query or line search. A reference\n",
    "lasts one call. Top-level return selects results (default last step).\n",
    "For worksheets, document text, ZIP names or members use count:true only.\n",
    "On two refs from one file version, use expect_same_ranges with the first\n",
    "ID to check nonempty source positions before writing.\n",
    "--compact can share count metadata via source_ref in the returned results.\n",
    "Adjacent counts on one input may share a scan. Independent counts may\n",
    "overlap. Budget one full pass per count. Results follow plan order.\n",
    "Preview edits first. Send a reviewed if_plan in a separate request.\n",
    "CLI limits can only tighten a plan. On failure check failed and committed.\n",
    "Execution stops without rolling back published files.",
);

/// Group the flags of the selected command only. Avoid a second argument list.
pub fn heading(key: &str) -> &'static str {
    match key {
        "as" | "encoding" | "delimiter" | "no_header" | "member" | "sheet" | "view" => {
            "Source and format"
        }
        "lines" | "rows" | "pages" | "slides" | "paragraphs" | "cells" | "bytes" | "path"
        | "array" | "reverse" | "full" | "since" => "Selection",
        "where" | "pointers" | "contains" | "first" | "glob" | "context" | "snippet" => "Matching",
        "max_bytes" | "max_tokens" | "max_scan_bytes" | "max_input_bytes" | "limit" | "cursor"
        | "save_next" => "Limits and continuation",
        "dry_run" | "if_plan" | "if_version" | "if_source_version" | "backup" | "show_changes"
        | "verify" | "expect_bytes" | "expect_matches" | "output" | "mode" | "strategy" => {
            "Preview and publication"
        }
        "old" | "new" | "insert" | "delete" | "text" | "json" | "base64" | "field" | "edits"
        | "replace" | "bom" | "from" | "kind" | "all_matches" | "include_header" => "Content",
        _ => "Result",
    }
}

/// Give an unambiguous spelling or operation on common mistakes. Never
/// execute a correction or include a supplied value in the proposed fix.
pub fn correction(error: &clap::Error) -> Option<String> {
    use clap::error::{ContextKind, ContextValue, ErrorKind};
    if error.kind() == ErrorKind::MissingRequiredArgument {
        // clap renders names on subsequent lines. Its context contains
        // declared signatures only, so report them without argument values.
        if let Some(ContextValue::Strings(names)) = error.get(ContextKind::InvalidArg) {
            return Some(
                format!("Missing {}", names.join(", "))
                    .chars()
                    .take(256)
                    .collect(),
            );
        }
    }
    if error.kind() != ErrorKind::UnknownArgument {
        return None;
    }
    let ContextValue::String(arg) = error.get(ContextKind::InvalidArg)? else {
        return None;
    };
    let flag = arg.strip_prefix("--")?.split('=').next()?;
    let args: Vec<_> = std::env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let op = Op::find(error_topic(&args))?;
    if let Some(field) = op
        .fields(false)
        .iter()
        .find(|f| f.key == flag && f.long != flag)
    {
        return Some(format!("Use --{} with {}.", field.long, op.name()));
    }
    let use_in = match (op, flag) {
        (Op::Read | Op::Query, "contains") => "search --contains",
        (Op::Read | Op::Search, "where") => "query --where",
        _ => return None,
    };
    Some(format!("Unknown option for {}. Use {use_in}.", op.name()))
}

/// Use only known command names in diagnostics. A path or selector can
/// itself be a command name, so only consider the subcommand position.
pub fn error_topic(args: &[String]) -> &str {
    let command = match args {
        [root, _, name, ..] if root == "--root" => name,
        [root, name, ..] if root.starts_with("--root=") => name,
        [name, ..] => name,
        [] => return "--agent",
    };
    if Op::find(command).is_some()
        || matches!(command.as_str(), "mcp" | "pipeline" | "next" | "status")
    {
        command
    } else {
        "--agent"
    }
}
