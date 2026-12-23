mod archive;
mod batch;
mod bookmark;
mod budget;
mod checkpoints;
mod contract;
mod delimited;
mod document;
mod encoding;
mod error;
mod extraction;
mod image;
mod inspect;
mod line_scan;
mod mcp;
mod ocr;
mod office;
mod page;
mod query;
mod read;
mod scope;
mod source;
mod tokens;
mod transfer;

use budget::{Budget, Payload, Reply};
use clap::{Arg, ArgAction, Command};
use contract::{Op, Request, Type, OPS};
use error::{Fault, Result};
use scope::Scope;
use serde_json::{Map, Value};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

const VERSION: &str = env!("CARGO_PKG_VERSION");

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

const EXAMPLES: &str = concat!(
    "For a compact command reference, run spanpaw help --agent.\n\n",
    "Try the bundled examples from the folder containing the executable:\n",
    example!("read examples/settings.json --full"),
    example!("read examples/incident.pdf --pages 2"),
    example!("read examples/incident.docx --paragraphs 8-10"),
    example!("read examples/incident.pptx --slides 3"),
    example!("read examples/incident.zip --member reports/traffic.xlsx --cells A22:D22"),
    example!(r#"query examples/traffic.xlsx --where "service = web" --where "status >= 500" --select request,status,source_line"#),
    example!("search examples/incident.pdf examples/traffic.xlsx examples/traffic.jsonl.gz --contains web --locations --compact"),
    example!("inspect examples/traffic.jsonl --fields"),
    example!(r#"query examples/traffic.jsonl --pointers --where "/http/status >= 500" --count-by service --limit 2 --compact"#),
    example!(r#"query examples/settings.json --array /targets --where "name = server" --select features --offsets"#),
    example!("search examples/build.log --contains ERROR --reverse --first --context 1 --snippet 20 --compact"),
    "\nCreate a bookmark and a local copy (choose unused file names):\n",
    example!(r#"query examples/gallery.jsonl --where "done === false" --select en --limit 2 --compact --save-next page2.spanpaw"#),
    example!("next page2.spanpaw"),
    example!(r#"write failed.txt --from examples/jobs.csv --where "status = failed" --report-fields job,code"#),
    "\nPreview document changes without writing\n",
    example!("edit examples/incident.docx --paragraphs 14 --old web --new frontend --dry-run --show-changes"),
    example!("edit examples/incident.pptx --slides 2 --old web --new frontend --dry-run"),
    example!("edit examples/incident.pdf --pages 1 --old OVERVIEW --new REVIEWED --dry-run"),
    example!("edit examples/incident.zip --member reports/traffic.xlsx --cells C22 --json 200 --dry-run"),
    "\nPreview a single table change without writing:\n",
    example!(r#"edit examples/jobs.csv --where "job = build-cli" --field status --text reviewed --dry-run --show-changes"#),
    "\nPrint a read-only client configuration:\n",
    example!("mcp --root examples --print-config --client codex"),
    "\nUse '-' for stdin or raw output. Filtered copies save every original field. Use --locations for positions only.",
);

fn cli() -> Command {
    let mut app=Command::new("spanpaw")
        .version(VERSION)
        .about("SpanPaw | local files, directories and standard streams for AI agents")
        .subcommand_required(true).arg_required_else_help(true)
        .color(clap::ColorChoice::Never)
        .arg(Arg::new("root").long("root").value_name("DIR").global(true)
            .help("Limit access to this local root (CLI default: current directory; required for MCP)"))
        .after_help(EXAMPLES);
    for op in OPS {
        let mut sub = Command::new(op.name()).about(op.description()).arg(
            Arg::new("resource")
                .num_args(
                    1..=if matches!(op, Op::Read | Op::Inspect | Op::Search) {
                        batch::MAX_FILES
                    } else {
                        1
                    },
                )
                .required(true)
                .value_name(if op == Op::Write { "DEST" } else { "RESOURCE" }),
        );
        if op == Op::Diff {
            sub = sub.arg(Arg::new("other").value_name("OTHER").required(true));
        }
        for field in op.fields(false) {
            let mut arg = Arg::new(field.key).long(field.long).help(field.help);
            // Base64url identifiers can start with a dash. They are one opaque argument.
            if matches!(
                field.key,
                "cursor" | "if_version" | "if_source_version" | "if_plan"
            ) {
                arg = arg.allow_hyphen_values(true);
            }
            match field.ty {
                Type::Switch => arg = arg.action(ArgAction::SetTrue),
                Type::Conditions => arg = arg.action(ArgAction::Append).value_name("EXPRESSION"),
                Type::Fields => arg = arg.value_delimiter(',').value_name("COLS"),
                _ => {}
            }
            sub = sub.arg(arg);
        }
        app = app.subcommand(sub);
    }
    app.subcommand(bookmark::command()).subcommand(
        Command::new("mcp")
            .about("Serve MCP over stdio, read-only unless --write-root is given")
            .arg(
                Arg::new("tools")
                    .long("tools")
                    .value_name("NAMES")
                    .help("Only advertise and accept these tools, e.g. inspect,query. write requires --write-root"),
            )
            .arg(
                Arg::new("structured_only")
                    .long("structured-only")
                    .action(ArgAction::SetTrue)
                    .help("Skip the duplicate JSON text for clients that read structuredContent"),
            )
            .arg(
                Arg::new("print_config")
                    .long("print-config")
                    .action(ArgAction::SetTrue)
                    .help("Print settings with absolute local paths without changing any client files"),
            )
            .arg(
                Arg::new("client")
                    .long("client")
                    .value_parser(["codex","vscode","claude"])
                    .requires("print_config")
                    .help("Config format for --print-config (default mcpServers JSON)"),
            )
            .arg(Arg::new("allow_edit").long("allow-edit").action(ArgAction::SetTrue).requires("write_root")
                .help("Allow guarded changes to existing files under --write-root. Without this, writes only create new paths"))
            .arg(
                Arg::new("write_root")
                    .long("write-root")
                    .value_name("SUBDIR")
                    .help("Existing directory under --root for explicit writes"),
            ),
    )
}

fn collect(op: Op, opts: &clap::ArgMatches) -> Result<Map<String, Value>> {
    let mut args = Map::new();
    if matches!(op, Op::Write | Op::Edit)
        && opts.get_one::<String>("json").is_some_and(|v| v == "-")
        && ["from", "edits", "text", "base64"]
            .iter()
            .any(|k| opts.try_contains_id(k).unwrap_or(false))
    {
        return Err(Fault::arg(
            "Use one source with --json - and omit from, edits, text and base64.",
        ));
    }
    for k in ["resource", "other"] {
        if let Ok(Some(values)) = opts.try_get_many::<String>(k) {
            let mut paths = values.cloned().map(Value::String);
            let v = if paths.len() == 1 {
                paths.next().unwrap()
            } else {
                Value::Array(paths.collect())
            };
            args.insert(k.into(), v);
        }
    }
    for f in op.fields(false) {
        let value = match f.ty {
            Type::Switch => {
                if opts.get_flag(f.key) {
                    Value::Bool(true)
                } else {
                    continue;
                }
            }
            Type::Conditions | Type::Fields => {
                let Some(v) = opts.get_many::<String>(f.key) else {
                    continue;
                };
                Value::Array(v.cloned().map(Value::String).collect())
            }
            _ => {
                let Some(s) = opts.get_one::<String>(f.key) else {
                    continue;
                };
                if f.ty == Type::Edits {
                    transfer::edit::cli_edits(s)?
                } else if f.key == "json" && s == "-" {
                    transfer::edit::cli_json()?.into()
                } else if f.ty == Type::Number {
                    contract::natural(s)?.into()
                } else {
                    s.clone().into()
                }
            }
        };
        args.insert(f.key.into(), value);
    }
    Ok(args)
}

// Keep the logical response identical across CLI and MCP. Only the transport adds framing.
fn dispatch(op: Op, args: Map<String, Value>, scope: &Scope) -> Reply {
    let budget = Budget::new(&args);
    let silent = op == Op::Write
        && args.get("resource").is_some_and(|v| v == "-")
        && !args.contains_key("receipt");
    let result = (|| {
        if args.get("resource").is_some_and(Value::is_array) {
            return batch::run(op, args, scope, budget).map(Some);
        }
        let req = Request::parse(op, args, scope.mcp)?;
        budget.validate()?;
        if let Some(dest) = req.s("save_next") {
            bookmark::check_destination(scope, &req, dest)?;
        }
        let body = match op {
            Op::Inspect => budget.pack(inspect::inspect(&req, scope, budget)?)?,
            Op::Edit => budget.pack(transfer::edit::run(&req, scope, budget)?)?,
            Op::Write => {
                let receipt = transfer::write(&req, scope, budget)?;
                // Pure raw mode already delivered its data without a JSON receipt.
                if silent {
                    return Ok(None);
                }
                budget.pack(receipt)?
            }
            _ => read::read(&req, scope, budget)?,
        };
        if let Some(dest) = req.s("save_next") {
            bookmark::save(scope, &req, dest, &body)?;
        }
        Ok(Some(body))
    })();
    budget.finish(op.name(), result)
}

fn output(value: Option<Payload>, exit: u8, raw: bool, receipt: bool) -> u8 {
    if raw && exit == 0 && !receipt {
        return 0;
    }
    let Some(payload) = value else {
        match exit {
            5 => eprintln!("SpanPaw: partial output. Check what was delivered before retrying."),
            6 => eprintln!("SpanPaw: commit unknown. Check the destination before retrying."),
            _ => eprintln!("SpanPaw: output budget cannot fit the error. Increase --max-bytes or --max-tokens."),
        }
        return exit;
    };
    let mut bytes = payload.into_json().into_bytes();
    bytes.push(b'\n');
    let io_result = if raw {
        io::stderr().lock().write_all(&bytes)
    } else {
        io::stdout().lock().write_all(&bytes)
    };
    if io_result.is_err() {
        5
    } else {
        exit
    }
}

fn main() -> std::process::ExitCode {
    std::process::ExitCode::from(run())
}
// Treat a leading dash in a free-form value like --option=-value, but
// preserve real flags. Blindly allowing hyphens could turn a missing value
// before --dry-run into an actual write. The equals form is always literal.
fn literal_args(app: &Command) -> Vec<std::ffi::OsString> {
    let mut args = std::env::args_os().peekable();
    let mut result = Vec::with_capacity(args.len());
    while let Some(mut key) = args.next() {
        if key == "--" {
            result.push(key);
            result.extend(args);
            break;
        }
        if matches!(
            key.to_str(),
            Some(
                "--contains"
                    | "--text"
                    | "--old"
                    | "--new"
                    | "--json"
                    | "--where"
                    | "--select"
                    | "--count-by"
                    | "--report-fields"
                    | "--path"
                    | "--sheet"
                    | "--field"
                    | "--member"
                    | "--delimiter"
                    | "--from"
                    | "--output"
                    | "--backup"
                    | "--save-next"
            )
        ) && args.peek().and_then(|s| s.to_str()).is_some_and(|value| {
            value.starts_with('-')
                && value.len() > 1
                && !matches!(value, "--" | "-h" | "-V" | "--help" | "--version")
                && !value.strip_prefix("--").is_some_and(|tail| {
                    let name = tail.split('=').next().unwrap_or(tail);
                    std::iter::once(app)
                        .chain(app.get_subcommands())
                        .any(|cmd| cmd.get_arguments().any(|arg| arg.get_long() == Some(name)))
                })
        }) {
            key.push("=");
            key.push(args.next().expect("peeked value"));
        }
        result.push(key);
    }
    result
}
fn run() -> u8 {
    let app = cli();
    let args = literal_args(&app);
    // Keep clap's built-in "help COMMAND" and reject extra arguments as usual.
    if matches!(args.as_slice(), [_, help, agent] if help == "help" && agent == "--agent") {
        return match io::stdout().write_all(include_bytes!("agent_help.txt")) {
            Ok(()) => 0,
            Err(_) => 1,
        };
    }
    let matches = match app.try_get_matches_from(args) {
        Ok(m) => m,
        Err(e)
            if e.exit_code() == 0
                || e.kind() == clap::error::ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand =>
        {
            let _ = e.print();
            return 0;
        }
        Err(e) => {
            let msg = e.to_string();
            let msg = msg
                .lines()
                .next()
                .unwrap_or("Invalid options")
                .chars()
                .take(256)
                .collect::<String>();
            let err = Fault::arg(msg);
            return argument_error("cli", err, raw_hint());
        }
    };
    let root = matches.get_one::<String>("root").map(PathBuf::from);
    let Some((name, m)) = matches.subcommand() else {
        return 2;
    };
    if name == "mcp" {
        let Some(root) = root else {
            eprintln!("An explicit --root is required for MCP.");
            return 2;
        };
        let write_root = m.get_one::<String>("write_root").map(String::as_str);
        let tools = m.get_one::<String>("tools").map(String::as_str);
        let structured_only = m.get_flag("structured_only");
        let allow_edit = m.get_flag("allow_edit");
        let server = Scope::open(&root, true, write_root).and_then(|mut scope| {
            scope.allow_edit = allow_edit;
            mcp::Session::new(scope, tools, structured_only)
        });
        match server {
            Ok(_) if m.get_flag("print_config") => {
                let client = m.get_one::<String>("client").map(String::as_str);
                return match mcp::print_config(
                    &root,
                    write_root,
                    tools,
                    structured_only,
                    allow_edit,
                    client,
                ) {
                    Ok(()) => 0,
                    Err(e) => {
                        eprintln!("Cannot print the MCP configuration: {e}");
                        3
                    }
                };
            }
            Ok(server) => return mcp::serve(server),
            Err(e) => {
                eprintln!("{}: {}", e.code, e.message);
                return e.exit;
            }
        }
    }
    let directory = root.as_deref().unwrap_or_else(|| Path::new("."));
    if name == "next" {
        let result = Scope::open(directory, false, None).and_then(|scope| {
            let (op, args) = bookmark::load(&scope, m)?;
            Ok(dispatch(op, args, &scope))
        });
        return match result {
            Ok((payload, exit)) => output(payload, exit, false, false),
            Err(err) => argument_error(name, err, false),
        };
    }
    let op = Op::find(name).expect("valid subcommand");
    let raw = op == Op::Write && m.get_one::<String>("resource").is_some_and(|s| s == "-");
    let receipt = op == Op::Write && m.get_flag("receipt");
    let args = match collect(op, m) {
        Ok(a) => a,
        Err(e) => return argument_error(name, e, raw),
    };
    let (value, exit) = match Scope::open(directory, false, None) {
        Ok(scope) => dispatch(op, args, &scope),
        Err(e) => Budget::new(&args).finish(name, Err(e)),
    };
    output(value, exit, raw, receipt)
}
fn raw_hint() -> bool {
    let args: Vec<_> = std::env::args_os().collect();
    args.iter().any(|a| a == "write") && args.iter().any(|a| a == "-")
}

// Even clap errors can include a valid output cap. Honor the smallest valid
// value before returning the diagnostic, including --max-bytes=N syntax.
fn argument_error(op: &str, err: Fault, raw: bool) -> u8 {
    let argv: Vec<_> = std::env::args_os()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    let mut limits = Map::new();
    for (flag, key) in [("--max-bytes", "max_bytes"), ("--max-tokens", "max_tokens")] {
        let mut cap = None;
        for (i, arg) in argv.iter().enumerate() {
            if arg == "--" {
                break;
            }
            let n = if arg == flag {
                argv.get(i + 1).map(String::as_str)
            } else {
                arg.strip_prefix(flag).and_then(|v| v.strip_prefix('='))
            };
            if let Some(n) = n.and_then(|s| contract::natural(s).ok()) {
                cap = Some(cap.unwrap_or(u64::MAX).min(n));
            }
        }
        if let Some(n) = cap {
            limits.insert(key.into(), n.into());
        }
    }
    let (v, code) = Budget::new(&limits).finish(op, Err(err));
    output(v, code, raw, false)
}
