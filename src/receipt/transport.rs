use super::{Args, Store};
use crate::{
    budget::{Budget, Reply},
    error::Fault,
    scope::Scope,
};
use clap::{Arg, ArgMatches, Command};
use serde_json::{json, Value};
use std::path::Path;

pub(crate) fn directory() -> Arg {
    Arg::new("receipt_dir")
        .long("receipt-dir")
        .value_name("DIR")
        .help("Existing private receipt directory outside --root. Keep it intact for retries")
}

pub(crate) fn arguments(cmd: Command) -> Command {
    cmd.arg(directory().requires("idempotency_key"))
        .arg(Arg::new("idempotency_key").long("idempotency-key").value_name("KEY")
        .requires("receipt_dir").help("Record one approved file mutation. Repeat for its historical summary. Use status KEY after a lost reply"))
}

pub(crate) fn command() -> Command {
    Command::new("status")
        .about("Look up a local operation receipt without repeating it")
        .after_help(crate::cli_help::STATUS)
        .defer(|cmd| {
            cmd.arg(Arg::new("idempotency_key").value_name("KEY").required(true))
                .arg(directory().required(true))
                .arg(Arg::new("check").long("check").value_name("DEST").help(
                    "Compare one recorded destination or backup. Use the original path spelling",
                ))
                .arg(
                    Arg::new("max_bytes")
                        .long("max-bytes")
                        .value_name("N")
                        .help("UTF-8 response cap including the final LF (default 8192)")
                        .value_parser(clap::value_parser!(u64)),
                )
                .arg(
                    Arg::new("max_tokens")
                        .long("max-tokens")
                        .value_name("N")
                        .help("Optional response token cap (o200k_base)")
                        .value_parser(clap::value_parser!(u64)),
                )
        })
}

pub(crate) fn status_cli(root: &Path, opts: &ArgMatches) -> Reply {
    let mut args = Args::new();
    for k in ["max_bytes", "max_tokens"] {
        if let Some(n) = opts.get_one::<u64>(k) {
            args.insert(k.into(), (*n).into());
        }
    }
    for k in ["idempotency_key", "check"] {
        if let Some(v) = opts.get_one::<String>(k) {
            args.insert(k.into(), v.clone().into());
        }
    }
    let dir = opts
        .get_one::<String>("receipt_dir")
        .expect("required directory");
    let result = Scope::open(root, false, None).and_then(|scope| {
        Store::open(&scope, Path::new(dir)).map(|store| store.status(&scope, &args))
    });
    result.unwrap_or_else(|err| Budget::new(&args).finish("status", Err(err)))
}

pub(crate) fn cli(
    scope: &Scope,
    opts: &ArgMatches,
    op: &str,
    args: Args,
    run: impl FnOnce(Args, &Scope) -> super::Execution,
) -> Reply {
    let Some(key) = opts.get_one::<String>("idempotency_key") else {
        return run(args, scope).reply;
    };
    let budget = Budget::new(&args);
    let result = (|| {
        let dir = opts
            .get_one::<String>("receipt_dir")
            .ok_or_else(|| Fault::arg("Use --receipt-dir."))?;
        Store::open(scope, Path::new(dir))?.execute(scope, op, key, args, run)
    })();
    result.unwrap_or_else(|err| budget.finish(op, Err(err)))
}

pub(crate) fn describe(tools: &mut Vec<Value>, status: bool) {
    let key = json!({"type":"string","pattern":"^[A-Za-z0-9][A-Za-z0-9._-]{0,95}$",
        "description":"One key per approved file mutation. Repeat for the historical result. No previews or streams."});
    for tool in tools.iter_mut() {
        if matches!(
            tool["name"].as_str(),
            Some("io_write" | "io_edit" | "io_pipeline")
        ) {
            tool["inputSchema"]["properties"]["idempotency_key"] = key.clone();
        }
    }
    if status {
        tools.push(json!({"name":"io_status","description":"Read a historical receipt. Optional check compares a recorded destination or backup. An unknown outcome never authorizes another write.",
            "inputSchema":{"type":"object","additionalProperties":false,"required":["idempotency_key"],"properties":{
                "idempotency_key":key, "check":{"type":"string","description":"Use the original path spelling."},
                "max_bytes":{"type":"integer","minimum":2,"maximum":16777216},"max_tokens":{"type":"integer","minimum":1}
            }},"annotations":{"readOnlyHint":true,"openWorldHint":false}}));
    }
}
