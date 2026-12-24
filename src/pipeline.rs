//! Bounded file operations with local, versioned references. The CLI and MCP
//! share exactly the same plan parser, grants and in-process executor.
mod counts;
mod logical;
mod plan;
mod run;

use crate::{
    budget::{Budget, Reply},
    contract::{Op, OPS},
    error::{Fault, Result},
    scope::Scope,
};
use clap::{Arg, ArgAction, ArgGroup, ArgMatches, Command};
use serde_json::{json, Map, Value};
use std::{
    io::{self, Read},
    path::Path,
};

const MAX_PLAN: u64 = 1024 * 1024;
const LIMITS: [(&str, &str, &str); 4] = [
    (
        "max_bytes",
        "max-bytes",
        "Whole reply in bytes, including LF",
    ),
    (
        "max_tokens",
        "max-tokens",
        "Whole reply in o200k_base tokens",
    ),
    (
        "max_scan_bytes",
        "max-scan-bytes",
        "Combined input scan cap (default 1 GiB, max 16 GiB)",
    ),
    (
        "max_ranges",
        "max-ranges",
        "Combined disjoint ranges (default 262144, max 1048576)",
    ),
];

pub(crate) fn command() -> Command {
    Command::new("pipeline")
        .about("Reuse selected bytes across up to 16 ordered steps. Stops on error")
        .defer(arguments)
}

fn arguments(cmd: Command) -> Command {
    let mut cmd = crate::receipt::arguments(cmd)
        .arg(
            Arg::new("file")
                .long("file")
                .value_name("PLAN.json")
                .help("Read a trusted JSON plan under --root"),
        )
        .arg(
            Arg::new("stdin")
                .long("stdin")
                .action(ArgAction::SetTrue)
                .help("Read the JSON plan from stdin"),
        )
        .arg(
            Arg::new("compact")
                .long("compact")
                .action(ArgAction::SetTrue)
                .help("Reuse an earlier returned count's source metadata via source_ref"),
        )
        .group(
            ArgGroup::new("source")
                .args(["file", "stdin"])
                .required(true),
        )
        .after_help(crate::cli_help::PIPELINE);
    for (key, flag, help) in LIMITS {
        cmd = cmd.arg(
            Arg::new(key)
                .long(flag)
                .value_name("N")
                .value_parser(clap::value_parser!(u64))
                .help(help),
        );
    }
    cmd
}

fn load(scope: &Scope, opts: &ArgMatches) -> Result<Map<String, Value>> {
    let mut bytes = Vec::new();
    if let Some(name) = opts.get_one::<String>("file") {
        let path = scope.resolve(name, false)?;
        let (file, stamp) = scope.open_stamped(&path)?;
        let mut reader = file.take(MAX_PLAN + 1);
        reader.read_to_end(&mut bytes)?;
        if !stamp.matches(reader.get_ref())? || scope.open_stamped(&path)?.1 != stamp {
            return Err(Fault::conflict());
        }
    } else {
        io::stdin()
            .lock()
            .take(MAX_PLAN + 1)
            .read_to_end(&mut bytes)?;
    }
    if bytes.len() as u64 > MAX_PLAN {
        return Err(Fault::limit("Pipeline plan exceeds 1 MiB."));
    }
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
    if !crate::query::unique::valid(bytes) {
        return Err(Fault::arg("Use valid JSON with unique object keys."));
    }
    let Value::Object(args) = crate::query::json_value(bytes, "pipeline")? else {
        return Err(Fault::arg("Expected a pipeline object."));
    };
    Ok(args)
}

pub(crate) fn cli(root: &Path, opts: &ArgMatches) -> Reply {
    let mut caps = Map::new();
    for (key, _, _) in LIMITS {
        if let Some(n) = opts.get_one::<u64>(key) {
            caps.insert(key.into(), (*n).into());
        }
    }
    let budget = Budget::new(&caps);
    let result = (|| {
        budget.validate()?;
        let scope = Scope::open(root, false, None)?;
        let mut args = load(&scope, opts)?;
        if opts.get_flag("compact") {
            if args.get("compact").is_some_and(|v| !v.is_boolean()) {
                return Err(Fault::arg("Expected true or false for compact."));
            }
            args.insert("compact".into(), true.into());
        }
        for (k, v) in caps {
            if args.get(&k).is_some_and(|n| !n.is_u64()) {
                return Err(Fault::arg("Expected nonnegative integer budgets."));
            }
            if args.get(&k).is_none_or(|n| n.as_u64() > v.as_u64()) {
                args.insert(k, v);
            }
        }
        Ok(crate::receipt::cli(
            &scope,
            opts,
            "pipeline",
            args,
            |a, s| dispatch(a, s, &OPS),
        ))
    })();
    result.unwrap_or_else(|err| rejected(budget, err))
}

// A planner refusal is safe to correct before retrying. Do not infer
// an empty prefix for execution errors, which have their own receipts.
fn rejected(budget: Budget, err: Fault) -> Reply {
    let mut body = err.response("pipeline");
    body["completed"] = 0.into();
    body["committed"] = json!([]);
    match budget.pack(body) {
        Ok(payload) => (Some(payload), err.exit),
        Err(_) => budget.finish("pipeline", Err(err)),
    }
}

pub(crate) fn dispatch(args: Map<String, Value>, scope: &Scope, allowed: &[Op]) -> Reply {
    let budget = Budget::new(&args);
    match budget
        .validate()
        .and_then(|()| plan::Plan::parse(args, scope, allowed))
    {
        Ok(plan) => run::run(plan, scope, budget),
        Err(err) => rejected(budget, err),
    }
}

pub(crate) fn describe(tools: &[Op]) -> Value {
    let operations: Vec<_> = tools.iter().map(|op| op.name()).collect();
    let id = json!({"type":"string","pattern":"^[A-Za-z0-9_-]{1,32}$"});
    let mut fields = json!({"id":id,"op":{"type":"string","enum":operations},"resource":{"type":"string","minLength":1}});
    use crate::contract::{StepKind::*, Type};
    for &op in tools {
        for &(key, kind) in op.step_fields() {
            fields[key] = match kind {
                Argument(Type::Edits) => crate::mcp::edits_schema(false),
                Argument(Type::Pairs) => crate::mcp::pairs_schema(),
                Argument(Type::Switch) => json!({"type":"boolean"}),
                Argument(Type::Number) => json!({"type":"integer","minimum":0}),
                Argument(Type::Conditions) => {
                    json!({"type":"array","minItems":1,"items":{"type":["string","object"]}})
                }
                Argument(Type::Fields) => json!({"type":"array","items":{"type":"string"}}),
                Argument(Type::String) => json!({"type":"string"}),
                CountOrId => json!({"oneOf":[id,{"type":"integer","minimum":0}]}),
                Ref => json!({"const":"ref"}),
                SourceId => id.clone(),
            };
        }
    }
    let mut properties = json!({
        "steps":{"type":"array","minItems":1,"maxItems":plan::MAX_STEPS,"items":{
            "type":"object","required":["id","op","resource"],"properties":fields,"additionalProperties":false}},
        "return":{"type":"array","minItems":1,"maxItems":plan::MAX_STEPS,"uniqueItems":true,"items":id},
        "compact":{"type":"boolean","description":"Counts can reuse a returned ID's version and coverage via source_ref."}
    });
    for (key, _, _) in LIMITS {
        properties[key] = json!({"type":"integer","minimum":1});
    }
    properties["max_ranges"]["maximum"] = plan::MAX_RANGES.into();
    properties["max_scan_bytes"]["maximum"] = plan::MAX_SCAN.into();
    properties["max_bytes"]["minimum"] = 2.into();
    properties["max_bytes"]["maximum"] = crate::budget::MAX_BYTES.into();
    let edit = tools.contains(&Op::Edit);
    let writes = edit || tools.contains(&Op::Write);
    let mut help = String::from(
        "Ordered steps. Reference earlier IDs only. Top-level return selects IDs (default last).",
    );
    if tools.contains(&Op::Inspect) {
        help.push_str(" inspect returns size and version.");
    }
    if tools.contains(&Op::Read) {
        help.push_str(" read selects bytes, lines, rows or JSON path with return:'ref'.");
    }
    if tools.contains(&Op::Query) || tools.contains(&Op::Search) {
        help.push_str(" Choose count:true or return:'ref'.");
        if tools.contains(&Op::Query) {
            help.push_str(" Query CSV/TSV/JSONL or JSON arrays (one object per array ref). XLSX query takes count only.");
        }
        if tools.contains(&Op::Search) {
            help.push_str(" Search lines. PDF/DOCX/PPTX/XLSX text and ZIP names take count only.");
        }
        help.push_str(" Optional XLSX sheet. ZIP member and gzip take count only. expect_count checks a number or earlier ID. Budget each pass even for shared scans.");
    }
    if tools
        .iter()
        .any(|op| matches!(op, Op::Read | Op::Query | Op::Search))
    {
        help.push_str(" On refs, expect_same_ranges checks identical nonempty data positions in one file version.");
    }
    if tools.contains(&Op::Diff) {
        help.push_str(" diff checks bytes against other or from_ref.");
    }
    if tools.contains(&Op::Write) {
        help.push_str(" write from_ref creates files with table headers by default.");
    }
    if edit {
        help.push_str(" edit takes replace pairs [old,new], edits or record filters. Preview with dry_run. Apply separately with if_plan. Add verify for full readback.");
    }
    if writes {
        help.push_str(" Reopened outputs are version-checked. Stops without rollback. Check committed before retrying.");
    }
    json!({"name":"io_pipeline","description":help,"inputSchema":{"type":"object","properties":properties,"required":["steps"],"additionalProperties":false},
      "annotations":{"readOnlyHint":!writes,"destructiveHint":edit,"openWorldHint":false}})
}
