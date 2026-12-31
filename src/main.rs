mod archive;
mod batch;
mod bookmark;
mod budget;
mod checkpoints;
mod cli_help;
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
mod pipeline;
mod query;
mod read;
mod receipt;
mod scope;
mod source;
mod spans;
mod tokens;
mod transfer;

use budget::{Budget, Payload};
use clap::{Arg, ArgAction, Command};
use contract::{Op, Request, Type, OPS};
use error::{Fault, Result};
use scope::Scope;
use serde_json::{Map, Value};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

const VERSION: &str = env!("CARGO_PKG_VERSION");

// Let clap choose the subcommand and parse global arguments. Construct
// the complete argument set only for the operation actually being run.
fn operation(mut sub: Command) -> Command {
    let op = Op::find(sub.get_name()).expect("registered operation");
    sub = sub.arg(
        Arg::new("resource")
            .num_args(
                1..=if matches!(op, Op::Read | Op::Inspect | Op::Search) {
                    batch::MAX_FILES
                } else {
                    1
                },
            )
            .required(true)
            .help(match op {
                Op::Write => "New destination, guarded file to update, or '-' for raw stdout",
                Op::Inspect | Op::Read | Op::Search => {
                    "One resource or up to 64 paths with the same options"
                }
                Op::Diff => "First file",
                _ => "Path relative to --root",
            })
            .value_name(if op == Op::Write { "DEST" } else { "RESOURCE" }),
    );
    if op == Op::Diff {
        sub = sub.arg(
            Arg::new("other")
                .value_name("OTHER")
                .required(true)
                .help("Second file"),
        );
    }
    for field in op.fields(false) {
        let mut arg = Arg::new(field.key)
            .long(field.long)
            .help(field.help)
            .help_heading(cli_help::heading(field.key));
        if let Some(alias) = op.singular(field.key) {
            arg = arg.visible_alias(alias);
        }
        arg = match field.key {
            "contains" if op == Op::Search => arg.short('e').allow_negative_numbers(true),
            "glob" => arg.short('g'),
            "context" => arg.short('C'),
            _ => arg,
        };
        // Base64url identifiers can start with a dash. They are one opaque argument.
        if matches!(
            field.key,
            "cursor" | "since" | "if_version" | "if_source_version" | "if_plan"
        ) {
            arg = arg.allow_hyphen_values(true);
        }
        match field.ty {
            Type::Switch => arg = arg.action(ArgAction::SetTrue),
            Type::Number => arg = arg.value_name("N"),
            Type::Conditions => arg = arg.action(ArgAction::Append).value_name("EXPRESSION"),
            Type::Pairs => {
                arg = arg
                    .action(ArgAction::Append)
                    .num_args(2)
                    .allow_negative_numbers(true)
                    .value_names(["OLD", "NEW"])
            }
            Type::Fields => arg = arg.value_delimiter(',').value_name("COLS"),
            _ => {}
        }
        sub = sub.arg(arg);
    }
    if matches!(op, Op::Write | Op::Edit) {
        sub = receipt::arguments(sub);
    }
    sub.after_help(cli_help::operation(op))
}

fn cli() -> Command {
    let mut app=Command::new("spanpaw")
        .version(VERSION)
        .about("SpanPaw | local files, directories and standard streams for AI agents")
        .subcommand_required(true).arg_required_else_help(true)
        .color(clap::ColorChoice::Never)
        .arg(Arg::new("root").long("root").value_name("DIR").global(true)
            .help("Local root without '..' components. CLI defaults to the current directory. Required for MCP"))
        .after_help(cli_help::MAIN);
    for op in OPS {
        app = app.subcommand(
            Command::new(op.name())
                .about(op.description())
                .defer(operation),
        );
    }
    app.subcommand(bookmark::command())
        .subcommand(pipeline::command())
        .subcommand(receipt::command())
        .subcommand(
            Command::new("mcp")
                .about("Serve local tools over stdio. Requires --root. Read-only by default")
                .after_help(cli_help::MCP)
                .defer(mcp_arguments),
        )
}

fn mcp_arguments(cmd: Command) -> Command {
    cmd.arg(receipt::directory().requires("write_root")).arg(
                Arg::new("tools")
                    .long("tools")
                    .value_name("NAMES")
                    .help("Comma-separated allowlist. Opt in to plans with e.g. query,diff,write,pipeline and the required grants"),
            )
            .arg(
                Arg::new("structured_only")
                    .long("structured-only")
                    .action(ArgAction::SetTrue)
                    .help("Omit duplicate JSON text when the client reads structuredContent"),
            )
            .arg(
                Arg::new("parallel_reads")
                    .long("parallel-reads")
                    .action(ArgAction::SetTrue)
                    .conflicts_with("write_root")
                    .help("Read-only. Overlap independent short reads and inspections. Match responses by request ID"),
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
                    .help("Enable creation in an existing subdirectory of --root. Required for --allow-edit"),
            )
}

fn cli_pairs(opts: &clap::ArgMatches, key: &str) -> Option<Value> {
    opts.get_occurrences::<String>(key).map(|pairs| {
        Value::Array(
            pairs
                .map(|pair| Value::Array(pair.cloned().map(Value::String).collect()))
                .collect(),
        )
    })
}

fn collect(op: Op, opts: &clap::ArgMatches) -> Result<Map<String, Value>> {
    let mut args = Map::new();
    if matches!(op, Op::Write | Op::Edit)
        && opts.get_one::<String>("json").is_some_and(|v| v == "-")
        && ["from", "edits", "replace", "text", "base64"]
            .iter()
            .any(|k| opts.try_contains_id(k).unwrap_or(false))
    {
        return Err(Fault::arg(
            "Use one source with --json - and omit from, edits, replace, text and base64.",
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
            Type::Pairs => {
                let Some(pairs) = cli_pairs(opts, f.key) else {
                    continue;
                };
                pairs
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
                    contract::natural(s)
                        .map_err(|_| {
                            Fault::arg(format!("Expected a nonnegative integer for --{}.", f.long))
                        })?
                        .into()
                } else {
                    s.clone().into()
                }
            }
        };
        args.insert(f.key.into(), value);
    }
    if op == Op::Edit && args.contains_key("edits") {
        contract::normalize_integers(&mut args);
    }
    Ok(args)
}

// Keep the logical response identical across CLI and MCP. Only the transport adds framing.
fn dispatch(op: Op, args: Map<String, Value>, scope: &Scope) -> receipt::Execution {
    let budget = Budget::new(&args);
    let plain = receipt::Execution::plain;
    let result = (|| {
        if args.get("resource").is_some_and(Value::is_array) {
            let batch = batch::run(op, args, scope, budget)?;
            return Ok(plain(budget.finish(op.name(), Ok(Some(batch)))));
        }
        let req = Request::parse_on(op, args, scope.mcp, scope.surface)?;
        budget.validate()?;
        if let Some(dest) = req.s("save_next") {
            bookmark::check_destination(scope, &req, dest)?;
        }
        let body = match op {
            Op::Inspect => budget.pack(inspect::inspect(&req, scope, budget)?)?,
            Op::Write | Op::Edit => {
                let body = if op == Op::Edit {
                    transfer::edit::run(&req, scope, budget)?
                } else {
                    let receipt = transfer::write(&req, scope, budget)?;
                    // Pure raw mode already delivered its data without a JSON receipt.
                    if req.raw() && !req.args.contains_key("receipt") {
                        return Ok(plain((None, 0)));
                    }
                    receipt
                };
                return Ok(receipt::Execution::file(scope, budget, op.name(), body));
            }
            _ => read::read(&req, scope, budget)?,
        };
        if let Some(dest) = req.s("save_next") {
            bookmark::save(scope, &req, dest, &body)?;
        }
        Ok(plain(budget.finish(op.name(), Ok(Some(body)))))
    })();
    result.unwrap_or_else(|err| receipt::Execution::file_error(scope, budget, op.name(), err))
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
// Only an ambiguous --literal needs the full option vocabulary. Derive
// it from the canonical names. Read aliases must not reserve text in writes.
fn known_flag(tail: &str, command: &[std::ffi::OsString]) -> bool {
    let name = tail.split('=').next().unwrap_or(tail);
    static FLAGS: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    FLAGS
        .get_or_init(|| {
            let mut app = cli();
            app.build();
            let mut names = Vec::new();
            for cmd in std::iter::once(&app).chain(app.get_subcommands()) {
                names.extend(
                    cmd.get_arguments()
                        .filter_map(|a| a.get_long().map(str::to_owned)),
                );
            }
            names.sort_unstable();
            names.dedup();
            names
        })
        .binary_search_by(|flag| flag.as_str().cmp(name))
        .is_ok()
        // Keep bare aliases such as --line searchable as published.
        // An attached value like --line=4 spells a complete selector.
        || tail.contains('=') && Op::find(cli_help::error_topic(command)).is_some_and(|op| {
            op.fields(false)
                .iter()
                .any(|field| op.singular(field.key) == Some(name))
        })
}

// Treat a leading dash in a free-form value like --option=-value, but
// preserve real flags. Blindly allowing hyphens could turn a missing value
// before --dry-run into an actual write. The equals form is always literal.
fn literal_args(
    argv: impl ExactSizeIterator<Item = std::ffi::OsString>,
) -> Vec<std::ffi::OsString> {
    let mut args = argv.peekable();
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
                && !matches!(value, "--" | "-h" | "-V")
                && !value
                    .strip_prefix("--")
                    .is_some_and(|tail| known_flag(tail, result.get(1..).unwrap_or_default()))
        }) {
            key.push("=");
            key.push(args.next().expect("peeked value"));
        }
        result.push(key);
    }
    result
}
fn run() -> u8 {
    let args = literal_args(std::env::args_os());
    // The common brief skips clap entirely. Topic lookup reads the command
    // definition only and never parses a file operation or opens a root.
    let words = cli_help::command_args(args.get(1..).unwrap_or_default());
    if let [help, agent, rest @ ..] = words {
        if help == "help" && agent == "--agent" {
            let rendered;
            let bytes: &[u8] = if rest.is_empty() {
                include_bytes!("agent_help.txt")
            } else {
                rendered = match cli_help::agent_topic(cli(), rest) {
                    Ok(text) => text,
                    Err(message) => return argument_error("cli", Fault::arg(message), false),
                };
                rendered.as_bytes()
            };
            return match io::stdout().write_all(bytes) {
                Ok(()) => 0,
                Err(_) => 1,
            };
        }
    }
    let matches = match cli().try_get_matches_from(args) {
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
            let err = cli_help::correction(&e).unwrap_or_else(|| Fault::arg(msg));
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
        let parallel_reads = m.get_flag("parallel_reads");
        let server = Scope::open(&root, true, write_root).and_then(|mut scope| {
            scope.allow_edit = allow_edit;
            let store = m
                .get_one::<String>("receipt_dir")
                .map(|dir| receipt::Store::open(&scope, Path::new(dir)))
                .transpose()?;
            mcp::Session::new(scope, tools, structured_only, store)
        });
        match server {
            Ok(_) if m.get_flag("print_config") => {
                return match mcp::print_config(&root, m) {
                    Ok(()) => 0,
                    Err(e) => {
                        eprintln!("Cannot print the MCP configuration: {e}");
                        3
                    }
                };
            }
            Ok(server) => return mcp::serve(server, parallel_reads),
            Err(e) => {
                eprintln!("{}: {}", e.code, e.message);
                return e.exit;
            }
        }
    }
    let directory = root.as_deref().unwrap_or_else(|| Path::new("."));
    if name == "status" {
        let (value, exit) = receipt::status_cli(directory, m);
        return output(value, exit, false, false);
    }
    if name == "pipeline" {
        let (value, exit) = pipeline::cli(directory, m);
        return output(value, exit, false, false);
    }
    if name == "next" {
        let result = Scope::open(directory, false, None).and_then(|scope| {
            let (op, args) = bookmark::load(&scope, m)?;
            Ok(dispatch(op, args, &scope).reply)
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
        Ok(scope) if matches!(op, Op::Write | Op::Edit) => {
            receipt::cli(&scope, m, name, args, |a, s| dispatch(op, a, s))
        }
        Ok(scope) => dispatch(op, args, &scope).reply,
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
fn argument_error(op: &str, mut err: Fault, raw: bool) -> u8 {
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
    // Never trade the original error for a help hint on a capped reply.
    if op == "cli" && limits.is_empty() {
        let topic = cli_help::error_topic(&argv[1..]);
        if !err.message.ends_with(['.', '?', '!']) {
            err.message.push('.');
        }
        err.message
            .push_str(&format!(" See 'spanpaw help {topic}'."));
    }
    let (v, code) = Budget::new(&limits).finish(op, Err(err));
    output(v, code, raw, false)
}

#[cfg(test)]
fn test_workspace() -> tempfile::TempDir {
    // Scope rejects linked ancestors. The default macOS temp path can start
    // with /var, a symlink, even when the runner supplies a resolved test root.
    let root = std::env::var_os("TEST_TMPDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    #[cfg(unix)]
    let root = root.canonicalize().unwrap();
    tempfile::tempdir_in(root).unwrap()
}

#[cfg(test)]
mod command_tests {
    use super::*;
    #[test]
    fn literal_values_never_swallow_a_deferred_option() {
        let flags = OPS
            .iter()
            .flat_map(|op| op.fields(false))
            .map(|field| field.long)
            .chain([
                "help",
                "version",
                "root",
                "file",
                "from-search",
                "write-root",
                "stdin",
                "tools",
                "structured-only",
                "parallel-reads",
                "print-config",
                "client",
                "allow-edit",
                "idempotency-key",
                "receipt-dir",
                "check",
                "max-ranges",
                "max-scan-bytes",
            ]);
        for name in flags {
            for suffix in ["", "=10"] {
                let switch = format!("--{name}{suffix}");
                for flag in ["--text", "--old", "--new", "--from", "--where"] {
                    let input =
                        ["spanpaw", "write", "dest", flag, &switch].map(std::ffi::OsString::from);
                    assert_eq!(literal_args(input.clone().into_iter()), input);
                }
            }
        }
    }

    #[test]
    fn unused_subcommands_build_no_argument_tables() {
        let app = cli();
        for command in app.get_subcommands() {
            assert_eq!(command.get_arguments().count(), 0, "{}", command.get_name());
        }
        let args = app
            .try_get_matches_from(["spanpaw", "--root", ".", "read", "a.txt", "--full"])
            .unwrap();
        let command = args.subcommand_matches("read").unwrap();
        assert!(command.get_flag("full"));
        assert_eq!(command.get_one::<String>("root").unwrap(), ".");
    }
}
