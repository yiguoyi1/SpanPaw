//! Bounded file operations with local, versioned references. The CLI and MCP
//! share exactly the same plan parser, grants and in-process executor.
mod counts;
mod logical;
mod plan;
mod review;
mod run;
mod selection;

use crate::{
    budget::{Budget, Payload, Reply},
    contract::{Op, OPS},
    error::{Fault, Result},
    receipt::{Execution, Outcome},
    scope::Scope,
};
use clap::{Arg, ArgAction, ArgGroup, ArgMatches, Command};
use serde_json::{json, Map, Value};
use std::{
    io::{self, Read},
    path::Path,
};

pub(crate) const MAX_REVIEW_FILES: usize = plan::MAX_STEPS;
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
        .arg(Arg::new("from_search").long("from-search").value_name("HITS.json|-").requires("replace")
            .conflicts_with_all(["lines", "all_matches"])
            .help("Edit one complete directory search page. One --replace, one OLD per line. Use - for stdin"))
        .arg(Arg::new("paths").value_name("PATH").num_args(1..=plan::MAX_STEPS).requires("replace")
            .help("1..16 files for the same replacement pairs. IDs are file1, file2, ..."))
        .arg(Arg::new("replace").long("replace").action(ArgAction::Append).num_args(2)
            .allow_negative_numbers(true).value_names(["OLD","NEW"]).requires("targets")
            .help("For paths, expect one original match per pair per file. Repeat for more pairs"))
        .arg(Arg::new("all_matches").long("all-matches").action(ArgAction::SetTrue).requires("paths")
            .help("Review every literal occurrence. Require at least one per pair in every file"))
        .arg(Arg::new("lines").long("lines").value_name("N-M").requires("paths")
            .help("Limit all replacement pairs to the same inclusive line range in each original"))
        .arg(Arg::new("show_changes").long("show-changes").action(ArgAction::SetTrue).requires("targets")
            .help("Show before/after text with --dry-run only. Omit for --if-plan. May disclose sensitive text"))
        .arg(Arg::new("summary").long("summary").action(ArgAction::SetTrue)
            .help("Group review only. Preview paths, counts and backup intent without samples. Keep checked output versions on approval"))
        .arg(Arg::new("dry_run").long("dry-run").action(ArgAction::SetTrue)
            .help("Review edits together. Omit step dry_run, if_plan and verify. Keep if_version pins"))
        .arg(Arg::new("if_plan").long("if-plan").value_name("PLAN").allow_hyphen_values(true)
            .help("Recheck all reviewed edits, then commit in order with full readback. No rollback"))
        .arg(
            Arg::new("compact")
                .long("compact")
                .action(ArgAction::SetTrue)
                .help("Reuse count sources via source_ref or trim group previews"),
        )
        .group(ArgGroup::new("targets").args(["paths","from_search"]))
        .group(
            ArgGroup::new("source")
                .args(["file", "stdin", "paths", "from_search"])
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
    let Some(pairs) = crate::cli_pairs(opts, "replace") else {
        return read_object(scope, opts.get_one::<String>("file"));
    };
    if opts.get_flag("show_changes") && !opts.get_flag("dry_run") {
        return Err(Fault::arg(
            "Use --show-changes only with --dry-run. Remove it for --if-plan.",
        ));
    }
    if !opts.get_flag("dry_run") && !opts.contains_id("if_plan") {
        return Err(Fault::arg(
            "Preview the files with --dry-run. Use --if-plan only after approval.",
        ));
    }
    let mut steps = if let Some(name) = opts.get_one::<String>("from_search") {
        let report = read_object(scope, (name != "-").then_some(name))?;
        selection::steps(&report, &pairs)?
    } else {
        let paths = opts
            .get_many::<String>("paths")
            .expect("replacement targets");
        let mut steps = Vec::with_capacity(paths.len());
        for (i, path) in paths.enumerate() {
            let mut step =
                json!({"id":format!("file{}",i+1),"op":"edit","resource":path,"replace":pairs});
            if let Some(range) = opts.get_one::<String>("lines") {
                step["lines"] = range.clone().into();
            }
            if opts.get_flag("all_matches") {
                step["all_matches"] = true.into();
            }
            steps.push(step);
        }
        steps
    };
    if opts.get_flag("show_changes") {
        for step in &mut steps {
            step["show_changes"] = true.into();
        }
    }
    let mut args = Map::new();
    args.insert("steps".into(), Value::Array(steps));
    if serde_json::to_vec(&args).expect("generated steps").len() as u64 > MAX_PLAN {
        return Err(Fault::limit("Expanded pipeline exceeds 1 MiB."));
    }
    Ok(args)
}

fn read_object(scope: &Scope, name: Option<&String>) -> Result<Map<String, Value>> {
    let mut bytes = Vec::new();
    if let Some(name) = name {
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
        return Err(Fault::limit("Pipeline input exceeds 1 MiB."));
    }
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
    if !crate::query::unique::valid(bytes) {
        return Err(Fault::arg("Use valid JSON with unique object keys."));
    }
    let Value::Object(args) = crate::query::json_value(bytes, "pipeline")? else {
        return Err(Fault::arg("Expected a JSON object."));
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
    let mut budget = Budget::new(&caps);
    let result = (|| {
        budget.validate()?;
        let scope = Scope::open(root, false, None)?;
        let mut args = load(&scope, opts)?;
        crate::contract::normalize_integers(&mut args);
        // Even errors while combining flags must fit the smaller reply cap.
        let mut invalid_budget = false;
        for (key, cap) in caps {
            match args.get(&key) {
                Some(value) if !value.is_u64() => invalid_budget = true,
                Some(value) if value.as_u64() <= cap.as_u64() => continue,
                _ => {}
            }
            args.insert(key, cap);
        }
        budget = Budget::new(&args);
        if invalid_budget {
            return Err(Fault::arg("Expected nonnegative integer budgets."));
        }
        if opts.get_flag("dry_run") && args.insert("dry_run".into(), true.into()).is_some() {
            return Err(Fault::arg(
                "Specify dry_run in the plan or on the command line once.",
            ));
        }
        if let Some(key) = opts.get_one::<String>("if_plan") {
            if args.insert("if_plan".into(), key.clone().into()).is_some() {
                return Err(Fault::arg(
                    "Specify if_plan in the plan or on the command line once.",
                ));
            }
        }
        for flag in ["compact", "summary"] {
            if opts.get_flag(flag) {
                if args.get(flag).is_some_and(|v| !v.is_boolean()) {
                    return Err(Fault::arg(format!("Expected true or false for {flag}.")));
                }
                args.insert(flag.into(), true.into());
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
    result.unwrap_or_else(|err| rejected(budget, err).reply)
}

// A planner refusal is safe to correct before retrying. Do not infer
// an empty prefix for execution errors, which have their own receipts.
pub(crate) fn rejected(budget: Budget, err: Fault) -> Execution {
    rejected_at(budget, err, None)
}

fn rejected_at(budget: Budget, err: Fault, failed: Option<&str>) -> Execution {
    let mut body = err.response("pipeline");
    body["completed"] = 0.into();
    body["committed"] = json!([]);
    if let Some(id) = failed {
        body["failed"] = id.into();
    }
    let outcome = Outcome::failed_plan(&err, err.exit, 0, &[], failed);
    let reply = match pack_failure(budget, body, &err, failed) {
        Some(payload) => (Some(payload), err.exit),
        None => budget.finish("pipeline", Err(err)),
    };
    outcome.with_reply(reply)
}

// Keep the execution prefix even for a rejected plan. Only the caller
// knows whether an empty prefix or a partial commit is safe to report.
fn pack_failure(
    budget: Budget,
    body: Value,
    err: &Fault,
    preflight_id: Option<&str>,
) -> Option<Payload> {
    let mut body = match budget.try_pack_error(body, err) {
        Ok(payload) => return Some(payload),
        Err(body) => body,
    };
    let empty = body["state"] == "error" && body["completed"] == 0;
    // Only a failure before the first completion may omit the operation.
    // Try keeping it with both the explanation and the code-only receipt.
    let fit = |v: &mut Value| {
        let encode = |v: &Value| budget.pack_encoded(v.to_string(), v, None);
        let mut payload = encode(v);
        if empty && payload.is_none() {
            let op = v.as_object_mut()?.remove("op")?;
            payload = encode(v);
            v["op"] = op;
        }
        payload
    };
    // A preflight location is advisory. Never drop the explanation or the
    // empty prefix just to fit it. Execution failures keep their step id.
    let pack = |v: &mut Value| {
        fit(v).or_else(|| {
            let id = preflight_id?;
            v.as_object_mut()?.remove("failed");
            let payload = fit(v);
            v["failed"] = id.into();
            payload
        })
    };
    if empty {
        body["error"].as_object_mut()?.remove("retryable");
        if let Some(payload) = pack(&mut body) {
            return Some(payload);
        }
    }
    body["error"] = json!({"code":err.code});
    body.as_object_mut()?.remove("next");
    pack(&mut body)
}

pub(crate) fn dispatch(mut args: Map<String, Value>, scope: &Scope, allowed: &[Op]) -> Execution {
    let budget = Budget::new(&args);
    let prepared = (|| -> std::result::Result<_, plan::Rejection> {
        budget.validate()?;
        let group = review::normalize(&mut args)?;
        let plan = plan::Plan::parse(args, scope, allowed)?;
        Ok((plan, group))
    })();
    match prepared {
        Ok((plan, Some(mode))) => review::execute(mode, plan, scope, budget),
        Ok((plan, None)) => run::run(plan, scope, budget),
        Err(err) => rejected_at(budget, *err.error, err.failed.as_deref()),
    }
}

pub(crate) fn describe(tools: &[Op], reuse: bool) -> Value {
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
                Argument(Type::Number) => crate::mcp::number_schema(op, key),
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
        help.push_str(" read requires return:'ref' and one string selector (bytes, lines, rows or JSON path).");
    }
    if tools.contains(&Op::Query) || edit {
        help.push_str(" Pass where as an array.");
    }
    let counters = Op::step_owners(tools, "count");
    if !counters.is_empty() {
        help.push_str(&format!(
            " For {}, choose count:true or return:'ref'.",
            counters.join(" or ")
        ));
        if tools.contains(&Op::Query) {
            help.push_str(" Query CSV/TSV/JSONL or JSON arrays (one object per array ref). XLSX query takes count only.");
        }
        if tools.contains(&Op::Search) {
            help.push_str(" Search lines. PDF/DOCX/PPTX/XLSX text and ZIP names take count only.");
        }
        help.push_str(" Optional XLSX sheet. ZIP content requires member. Members and gzip take count only. expect_count checks a number or earlier ID. Budget each pass even for shared scans.");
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
        if reuse {
            properties["reuse"] = json!({"type":"boolean","description":"Group preview and approval in one session. Cache 5 min. On approval repeat only id, op, resource and backup per step, in order."});
        }
        properties["summary"] = json!({"type":"boolean","description":"Group review only. Per-file counts without samples. Omit show_changes."});
        properties["dry_run"] = json!({"type":"boolean","const":true,"description":"Review edit steps together. Omit return and step dry_run/if_plan/verify."});
        properties["if_plan"] = json!({"type":"string","minLength":1,"description":"Recheck the group before committing in order with readback."});
        help.push_str(" edit takes replace pairs [old,new], edits or record filters. if_version pins the original. Top-level dry_run/if_plan reviews a group with readback. Per-step edits use separate preview and approval.");
    }
    if writes {
        help.push_str(" Reopened outputs are version-checked. Stops without rollback. Check committed before retrying.");
    }
    json!({"name":"io_pipeline","description":help,"inputSchema":{"type":"object","properties":properties,"required":["steps"],"additionalProperties":false},
      "annotations":{"readOnlyHint":!writes,"destructiveHint":edit,"openWorldHint":false}})
}
