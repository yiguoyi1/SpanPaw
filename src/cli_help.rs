//! CLI examples run from the portable kit root. Keep selectors and flags
//! in the shared contract. Only presentation belongs here.
use crate::{contract::Op, error::Fault};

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
    "Start in the kit folder. Use 'spanpaw help --agent' for a short reference.\n",
    "Focus on one command or flag with 'spanpaw help --agent query [--where]'.\n",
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
            example!("read examples/incident.zip --cells Requests!C22"),
            example!("read examples/settings.json --full --compact"),
            example!("read examples/settings.json --path /targets/0/name"),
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
            "Use search FILE -e TEXT to find a literal. For a leading dash use -e=--flag.\n",
            example!("search examples/build.log -e ERROR --first"),
            example!("search examples/incident.zip --view pages -e web --count"),
            "A ZIP search defaults to entry names (names_only). The pages view searches a unique PDF.\n",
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
            example!("query examples/settings.json --array /targets --count"),
            example!(r#"query examples/incident.zip --sheet Requests --where service=web --where "status>=500" --select request,status"#),
            "Use read --path /targets/0/name for one JSON value.\n",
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
            "Filters, --rows and --path require a local source and a new file.\n",
            "A filter must match once by default. Use --all-matches to copy every hit.\n",
            "For raw stdout, use '-' with an unfiltered copy, --lines or --bytes.\n",
            "After approval replace --dry-run with --if-plan PLAN. Keep the other arguments.\n",
            "Check committed before retrying.\n",
            "Only for authorized direct append, use --mode append --strategy direct\n",
            "with --if-version. Check range_verified. Never replay an uncertain write.",
        ),
        Op::Edit => concat!(
            "Replace two unique literals in one original. Review before committing.\n",
            example!("edit examples/build.log --replace ERROR WARN --replace telemetry metrics --dry-run"),
            "Limit a repeated value to the canary section, or explicitly preview all occurrences\n",
            example!("edit examples/canary/routes.ini --lines 4-5 --old channel=blue --new channel=green --dry-run"),
            example!("edit examples/canary/routes.ini --replace blue green --all-matches --dry-run"),
            "For leading dashes use --old=--old-name --new=--new-name.\n",
            "Count occurrences in change_count. Search counts lines.\n",
            "Preview a numeric cell change in a new copy\n",
            example!("edit examples/traffic.xlsx --sheet Requests --cells C22 --json 200 --output review.xlsx --dry-run --show-changes"),
            "Use --text for literal strings. After authorization remove --dry-run and\n",
            "--show-changes, add --if-plan PLAN from the preview, and keep the same\n",
            "paths and edits. Add --verify for a full readback. Check committed.",
        ),
    }
}

pub const STATUS: &str = concat!(
    "Use the same root, receipt directory and key as the original write.\n",
    example!("--root work status job-42 --receipt-dir receipts --check events.log"),
    "Read receipt.state and receipt.committed for the original operation.\n",
    "With --check, observed describes the file now.",
);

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
        "as" | "encoding" | "delimiter" | "no_header" | "bom_as_data" | "member" | "sheet"
        | "view" => "Source and format",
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

/// The lookup stays in sync with clap, including global options, deferred
/// commands, repeatable pairs and CLI-only flags such as --receipt-dir.
pub fn agent_topic(mut app: clap::Command, words: &[std::ffi::OsString]) -> Result<String, String> {
    let usage = || "Use help --agent COMMAND [--option].".to_owned();
    let ([topic] | [topic, _]) = words else {
        return Err(usage());
    };
    let name = topic.to_str().filter(|s| *s != "help").ok_or_else(usage)?;
    app.build();
    let cmd = app.find_subcommand_mut(name).ok_or_else(usage)?;
    let signature = |arg: &clap::Arg| match arg.get_short() {
        Some(short) => format!("-{short}, {arg}"),
        None => arg.to_string(),
    };
    if let Some(flag) = words.get(1) {
        let flag = flag.to_str().ok_or_else(usage)?;
        let long = flag.strip_prefix("--");
        let short = flag
            .strip_prefix('-')
            .filter(|s| s.len() == 1)
            .and_then(|s| s.chars().next());
        let arg = cmd
            .get_arguments()
            .filter(|a| !a.is_hide_set())
            .find(|a| {
                long.is_some_and(|s| {
                    a.get_long() == Some(s)
                        || a.get_visible_aliases()
                            .is_some_and(|names| names.contains(&s))
                }) || short.is_some_and(|s| a.get_short() == Some(s))
            })
            .ok_or_else(|| {
                Op::find(name)
                    .and_then(|op| op.option_hint(long?, None))
                    .map(|err| err.message)
                    .unwrap_or_else(|| format!("Unknown flag. Use 'spanpaw help --agent {name}'."))
            })?;
        let help = arg
            .get_long_help()
            .or_else(|| arg.get_help())
            .ok_or_else(usage)?;
        let mut text = format!("{name} {}\n{help}\n", signature(arg));
        match arg.get_long() {
            Some("where") if cfg!(windows) => text.push_str(
                "In Windows PowerShell 5.1 use 'ok === \\\"false\\\"' for the string and 'ok === false' for the boolean.\n",
            ),
            Some("from-search") => {
                text.push_str(example!(r#"search examples/canary -g "{deploy.json,workers.csv}" -e canary --locations"#));
                text.push_str("Require state=done. Omit --packed, --first and --cursor.\n");
            }
            _ => {}
        }
        return Ok(text);
    }
    let mut text = format!("{}\n", cmd.render_usage());
    if let Some(about) = cmd.get_about() {
        text.push_str(&format!("{about}\n"));
    }
    let flags = cmd
        .get_arguments()
        .filter(|arg| !arg.is_hide_set() && arg.get_long().is_some_and(|s| s != "help"))
        .map(signature);
    let mut width = 0;
    for flag in flags {
        if width > 0 {
            if width + 1 + flag.len() > 88 {
                text.push('\n');
                width = 0;
            } else {
                text.push(' ');
                width += 1;
            }
        }
        text.push_str(&flag);
        width += flag.len();
    }
    text.push('\n');
    if name == "pipeline" {
        text.push_str(concat!(
            example!("pipeline --file examples/overlapping-counts.json"),
            example!("pipeline examples/old.conf examples/new.conf --replace format=json format=text --dry-run"),
            "For steps, top-level return selects result IDs. It defaults to the last step.\n",
            "Reference earlier steps only. Review before --if-plan. Check failed and committed. No rollback.\n"
        ));
    } else if let Some(examples) = cmd.get_after_help() {
        text.push_str(&format!("{examples}\n"));
    }
    Ok(text)
}

/// Give an unambiguous spelling or operation on common mistakes. Never
/// execute a correction or include a supplied value in the proposed fix.
pub fn correction(error: &clap::Error) -> Option<Fault> {
    use clap::error::{ContextKind, ContextValue, ErrorKind};
    if error.kind() == ErrorKind::MissingRequiredArgument {
        // clap renders names on subsequent lines. Its context contains
        // declared signatures only, so report them without argument values.
        if let Some(ContextValue::Strings(names)) = error.get(ContextKind::InvalidArg) {
            return Some(Fault::arg(
                format!("Missing {}", names.join(", "))
                    .chars()
                    .take(256)
                    .collect::<String>(),
            ));
        }
    }
    if !matches!(
        error.kind(),
        ErrorKind::UnknownArgument | ErrorKind::InvalidValue | ErrorKind::ArgumentConflict
    ) {
        return None;
    }
    let ContextValue::String(arg) = error.get(ContextKind::InvalidArg)? else {
        return None;
    };
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let op = Op::find(error_topic(&args))?;
    if error.kind() == ErrorKind::ArgumentConflict {
        return (op == Op::Search && arg.starts_with("<RESOURCE>")).then(Op::search_usage);
    }
    if error.kind() == ErrorKind::InvalidValue {
        return (op == Op::Search && arg.starts_with("--contains ")).then(Op::search_usage);
    }
    let flag = arg.strip_prefix("--")?.split('=').next()?;
    if let Some(field) = op
        .fields(false)
        .iter()
        .find(|f| f.key == flag && f.long != flag)
    {
        return Some(Fault::arg(format!(
            "Use --{} with {}.",
            field.long,
            op.name()
        )));
    }
    op.option_hint(flag, None)
}

/// Locate the subcommand for help only. Leave malformed roots and all
/// actual file operations to clap with the original arguments intact.
pub fn command_args<T: AsRef<std::ffi::OsStr>>(args: &[T]) -> &[T] {
    match args {
        [root, dir, rest @ ..]
            if root.as_ref() == "--root"
                && (dir.as_ref() == "-" || !dir.as_ref().as_encoded_bytes().starts_with(b"-")) =>
        {
            rest
        }
        [root, rest @ ..] if root.as_ref().as_encoded_bytes().starts_with(b"--root=") => rest,
        _ => args,
    }
}

/// Use only known command names in diagnostics. A path or selector can
/// itself be a command name, so only consider the subcommand position.
pub fn error_topic(args: &[impl AsRef<std::ffi::OsStr>]) -> &str {
    let Some(command) = command_args(args).first() else {
        return "--agent";
    };
    let command = command.as_ref().to_str().unwrap_or_default();
    if Op::find(command).is_some() || matches!(command, "mcp" | "pipeline" | "next" | "status") {
        command
    } else {
        "--agent"
    }
}
