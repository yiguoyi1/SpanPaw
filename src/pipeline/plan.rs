//! Validate the entire, closed set of instructions before opening a stage.
//! All references become backwards indices; no user data becomes an instruction.
use crate::{
    contract::{Op, Request},
    error::{Fault, Result},
    scope::{Preflight, Scope},
    source::Scan,
};
use serde_json::{Map, Value};
use std::path::{Component, Path};

type Args = Map<String, Value>;
pub(super) const MAX_STEPS: usize = 16;
pub(super) const MAX_RANGES: u64 = 1_048_576;
pub(super) const DEFAULT_SCAN: u64 = 1 << 30;
pub(super) const MAX_SCAN: u64 = 1 << 34;

pub(super) struct Plan {
    pub steps: Vec<Step>,
    pub scan: Scan,
    pub slots: usize,
}

pub(super) struct Step {
    pub id: String,
    pub req: Request,
    pub size_hint: Option<u64>,
    pub keep: bool,
    pub for_copy: bool,
    pub explicit_header: bool,
    pub selected: bool,
    pub from: Option<usize>,
    pub header: Option<bool>,
    pub expected: Option<Count>,
    pub version: Option<Version>,
    pub other_output: Option<Version>,
    pub equal: Option<bool>,
    pub edit_scan: Option<crate::transfer::edit::EditScan>,
}

#[derive(Clone, Copy)]
pub(super) enum Count {
    Literal(u64),
    Step(usize),
}
pub(super) enum Version {
    Literal(String),
    Step(usize),
    Backup(usize),
}

impl Step {
    pub fn publishes(&self) -> bool {
        matches!(self.req.op, Op::Write | Op::Edit) && !self.req.args.contains_key("dry_run")
    }
}

fn object(value: Value) -> Result<Args> {
    match value {
        Value::Object(map) => Ok(map),
        _ => Err(Fault::arg("Expected a step object.")),
    }
}
fn string(v: Value) -> Result<String> {
    match v {
        Value::String(s) if !s.is_empty() => Ok(s),
        _ => Err(Fault::arg("Expected a nonempty string.")),
    }
}
fn boolean(v: Value) -> Result<bool> {
    v.as_bool()
        .ok_or_else(|| Fault::arg("Expected true or false."))
}
fn index(steps: &[Step], name: Value) -> Result<usize> {
    let name = string(name)?;
    steps
        .iter()
        .position(|s| s.id == name)
        .ok_or_else(|| Fault::arg("Unknown, self or forward step reference."))
}
fn limit(args: &mut Args, key: &str, default: u64, max: u64) -> Result<u64> {
    let Some(value) = args.remove(key) else {
        return Ok(default);
    };
    value
        .as_u64()
        .filter(|v| (1..=max).contains(v))
        .ok_or_else(|| Fault::arg(format!("Use {key} between 1 and {max}.")))
}
// Match the lexical paths used by Scope. A leading ./ must not break
// version pinning. Keep case and leave all authorization to Scope.
pub(super) fn same_path(a: &str, b: &str) -> bool {
    fn parts(s: &str) -> impl Iterator<Item = Component<'_>> {
        Path::new(s)
            .components()
            .filter(|c| *c != Component::CurDir)
    }
    parts(a).eq(parts(b))
}

fn version_for(index: usize, step: &Step, name: &str) -> Option<Version> {
    if same_path(step.req.resource(), name) {
        Some(Version::Step(index))
    } else if step.req.s("backup").is_some_and(|p| same_path(p, name)) {
        Some(Version::Backup(index))
    } else {
        None
    }
}

fn output_step(steps: &[Step], name: &str) -> Option<Version> {
    steps
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, s)| s.publishes())
        .find_map(|(index, step)| version_for(index, step, name))
}

fn path(paths: &Preflight<'_>, name: &str, write: bool, steps: &[Step]) -> Result<Option<u64>> {
    if name == "-"
        || Path::new(name)
            .components()
            .any(|c| !matches!(c, Component::Normal(_) | Component::CurDir))
    {
        return Err(Fault::denied());
    }
    if !write && output_step(steps, name).is_some() {
        // A previous create may not exist yet. The executor still checks
        // the actual name and open handle for each use.
        return Ok(None);
    }
    paths.check(name, write)
}

/// Shared with MCP discovery. Only selectors with deterministic, complete
/// results belong here; paging and response caps are plan-level concerns.
pub(super) fn keys(op: Op) -> &'static [&'static str] {
    match op {
        Op::Inspect => &["if_version", "if_version_ref"],
        Op::Read => &[
            "bytes",
            "lines",
            "rows",
            "path",
            "return",
            "as",
            "delimiter",
            "no_header",
            "encoding",
            "if_version",
            "if_version_ref",
            "expect_count",
        ],
        Op::Search => &[
            "contains",
            "encoding",
            "return",
            "count",
            "if_version",
            "if_version_ref",
            "expect_count",
        ],
        Op::Query => &[
            "where",
            "array",
            "pointers",
            "as",
            "delimiter",
            "no_header",
            "encoding",
            "return",
            "count",
            "if_version",
            "if_version_ref",
            "expect_count",
        ],
        Op::Diff => &[
            "other",
            "from_ref",
            "include_header",
            "expect_equal",
            "if_version",
            "if_version_ref",
        ],
        Op::Write => &[
            "from_ref",
            "include_header",
            "expect_bytes",
            "dry_run",
            "if_plan",
        ],
        Op::Edit => &[
            "replace",
            "compact",
            "edits",
            "array",
            "old",
            "new",
            "expect_matches",
            "encoding",
            "where",
            "field",
            "path",
            "text",
            "json",
            "as",
            "delimiter",
            "no_header",
            "pointers",
            "backup",
            "show_changes",
            "dry_run",
            "if_plan",
            "expect_bytes",
        ],
        Op::Sample => &[],
    }
}

impl Plan {
    pub fn parse(mut args: Args, scope: &Scope, allowed: &[Op]) -> Result<Self> {
        let raw = args
            .remove("steps")
            .ok_or_else(|| Fault::arg("Missing steps."))?;
        let Value::Array(raw) = raw else {
            return Err(Fault::arg("Expected steps array."));
        };
        if !(1..=MAX_STEPS).contains(&raw.len()) {
            return Err(Fault::arg("Use 1 to 16 steps."));
        }
        for key in ["max_bytes", "max_tokens"] {
            if args.remove(key).is_some_and(|v| !v.is_u64()) {
                return Err(Fault::arg("Expected nonnegative integer budgets."));
            }
        }
        let scan = Scan::new(Some(limit(
            &mut args,
            "max_scan_bytes",
            DEFAULT_SCAN,
            MAX_SCAN,
        )?));
        let slots = limit(&mut args, "max_ranges", 262_144, MAX_RANGES)? as usize;
        let returned = args.remove("return");
        if !args.is_empty() {
            return Err(Fault::arg("Unknown pipeline option."));
        }
        let paths = scope.preflight()?;
        let mut steps = Vec::with_capacity(raw.len());
        for raw in raw {
            let step = step(object(raw)?, &paths, allowed, &steps)?;
            if step.req.op == Op::Write {
                steps[step.from.expect("validated write reference")].for_copy = true;
            }
            steps.push(step);
        }
        match returned {
            None => steps.last_mut().expect("nonempty").selected = true,
            Some(Value::Array(ids)) if !ids.is_empty() && ids.len() <= steps.len() => {
                for id in ids {
                    let i = index(&steps, id)?;
                    if steps[i].selected {
                        return Err(Fault::arg("Duplicate result id."));
                    }
                    steps[i].selected = true;
                }
            }
            _ => {
                return Err(Fault::arg(
                    "return must list one or more distinct step ids.",
                ))
            }
        }
        let commits = steps.iter().any(Step::publishes);
        for step in &steps {
            if step.req.args.contains_key("dry_run") && (!step.selected || commits) {
                return Err(Fault::arg(
                    "Return all previews. Submit commits in a separate plan.",
                ));
            }
        }
        Ok(Self { steps, scan, slots })
    }
}

fn step(mut args: Args, paths: &Preflight<'_>, allowed: &[Op], steps: &[Step]) -> Result<Step> {
    let scope = paths.scope;
    let id = string(args.remove("id").unwrap_or_default())?;
    if id.len() > 32
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        || steps.iter().any(|s| s.id == id)
    {
        return Err(Fault::arg(
            "Use distinct ids of 1 to 32 ASCII letters, digits, _ or -.",
        ));
    }
    let op = args
        .remove("op")
        .as_ref()
        .and_then(Value::as_str)
        .and_then(Op::find)
        .filter(|&op| op != Op::Sample)
        .ok_or_else(|| Fault::arg("Unknown pipeline operation."))?;
    if !allowed.contains(&op)
        || matches!(op, Op::Write | Op::Edit) && !scope.allows_write()
        || op == Op::Edit && !scope.allow_edit
    {
        return Err(Fault::denied());
    }
    if args
        .keys()
        .any(|key| key != "resource" && !keys(op).contains(&key.as_str()))
    {
        return Err(Fault::arg(format!("Unexpected option in step {id}.")));
    }
    let keep = match args.remove("return") {
        None => false,
        Some(v) if v == "ref" => true,
        _ => return Err(Fault::arg("The only step return mode is ref.")),
    };
    let from = args
        .remove("from_ref")
        .map(|v| index(steps, v))
        .transpose()?;
    if from.is_some_and(|i| !steps[i].keep) || op == Op::Write && from.is_none() {
        return Err(Fault::arg("Use from_ref with an earlier span reference."));
    }
    let header = args.remove("include_header").map(boolean).transpose()?;
    if op == Op::Diff {
        if let Some(i) = from {
            if args
                .insert("other".into(), steps[i].req.resource().into())
                .is_some()
            {
                return Err(Fault::arg("Choose other or from_ref, not both."));
            }
        } else if header.is_some() {
            return Err(Fault::arg("include_header requires from_ref."));
        }
    }
    let equal = args.remove("expect_equal").map(boolean).transpose()?;
    let expected = match args.remove("expect_count") {
        None => None,
        Some(v) if v.is_u64() => Some(Count::Literal(v.as_u64().unwrap())),
        Some(v) => {
            let i = index(steps, v)?;
            if !matches!(steps[i].req.op, Op::Read | Op::Query | Op::Search) {
                return Err(Fault::arg(
                    "expect_count needs an integer or an earlier selection id.",
                ));
            }
            Some(Count::Step(i))
        }
    };
    let version = match (args.remove("if_version"), args.remove("if_version_ref")) {
        (None, None) => None,
        (Some(v), None) => Some(Version::Literal(string(v)?)),
        (None, Some(v)) => {
            let i = index(steps, v)?;
            let link = args
                .get("resource")
                .and_then(Value::as_str)
                .and_then(|name| version_for(i, &steps[i], name));
            if steps[i].req.args.contains_key("dry_run") || link.is_none() {
                return Err(Fault::arg(
                    "if_version_ref requires the same path and a real version.",
                ));
            }
            link
        }
        _ => return Err(Fault::arg("Choose one version guard.")),
    };
    let explicit_header = args.contains_key("no_header");
    let mut req = Request::parse(op, args, scope.mcp)?;
    // Automatically verify a previous output when a later step reopens
    // the same path. Never turn a preceding read into an edit credential.
    let version = if matches!(op, Op::Write | Op::Edit) {
        None
    } else {
        version.or_else(|| output_step(steps, req.resource()))
    };
    let other_output = req
        .s("other")
        .filter(|_| from.is_none())
        .and_then(|name| output_step(steps, name));
    if matches!(op, Op::Query | Op::Search) && keep == req.args.contains_key("count") {
        return Err(Fault::arg(
            "Use count:true or return:ref for each query or search.",
        ));
    }
    if op == Op::Read && (!keep || req.selection()?.is_none()) {
        return Err(Fault::arg(
            "Read requires return:ref and one bytes, lines, rows or path selector.",
        ));
    }
    if let Some(kind) = req.s("as") {
        let valid = match op {
            Op::Read if req.s("path").is_some() => kind == "json",
            Op::Read => req.s("rows").is_some() && matches!(kind, "csv" | "tsv" | "jsonl"),
            Op::Query | Op::Edit => matches!(kind, "csv" | "tsv" | "jsonl" | "json"),
            _ => false,
        };
        if !valid {
            return Err(Fault::arg(
                "Use as only with compatible CSV, TSV, JSONL or JSON selectors.",
            ));
        }
    }
    for selector in ["array", "path"] {
        if let Some(ptr) = req.s(selector) {
            crate::query::validate_pointer(ptr)?;
        }
    }
    crate::query::validate_predicates(&req)?;
    if keep {
        req.args.insert("count".into(), true.into());
    }
    let dry = req.args.contains_key("dry_run");
    if dry && req.s("if_plan").is_some()
        || req.s("if_plan") == Some("")
        || op == Op::Edit && !dry && req.s("if_plan").is_none()
    {
        return Err(Fault::arg(
            "Preview with dry_run. Supply the reviewed if_plan separately for edits.",
        ));
    }
    // A second create at a planned destination cannot succeed. Catch this
    // before writing the first file, including collisions with backups.
    if !dry {
        let created = if op == Op::Write {
            Some(req.resource())
        } else {
            req.s("backup")
        };
        if let Some(name) = created {
            if (op == Op::Edit && same_path(name, req.resource()))
                || steps.iter().any(|prior| {
                    prior.publishes()
                        && (same_path(name, prior.req.resource())
                            || prior
                                .req
                                .s("backup")
                                .is_some_and(|old| same_path(name, old)))
                })
            {
                return Err(Fault::arg("Choose distinct create and backup paths."));
            }
        }
    }
    let edit_scan = if op == Op::Edit {
        let scan = crate::transfer::edit::validate_pipeline(&req, scope.mcp)?;
        if let Some(name) = req.s("backup") {
            path(paths, name, true, steps)?;
        }
        Some(scan)
    } else {
        None
    };
    let size_hint = path(
        paths,
        req.resource(),
        matches!(op, Op::Write | Op::Edit),
        steps,
    )?;
    if let Some(other) = req.s("other") {
        path(paths, other, false, steps)?;
    }
    Ok(Step {
        id,
        req,
        size_hint,
        keep,
        for_copy: false,
        explicit_header,
        selected: false,
        from,
        header,
        expected,
        version,
        other_output,
        equal,
        edit_scan,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contract::OPS;
    use serde_json::json;

    #[test]
    fn resolving_output_paths_pins_both_sides_without_granting_edit() {
        let root = tempfile::tempdir_in(
            std::env::var_os("TEST_TMPDIR")
                .map(std::path::PathBuf::from)
                .unwrap_or_else(std::env::temp_dir),
        )
        .unwrap();
        let scope = Scope::open(root.path(), false, None).unwrap();
        std::fs::write(root.path().join("data.log"), b"ERROR\n").unwrap();
        let body = json!({"steps":[
            {"id":"hits","op":"search","resource":"data.log","return":"ref","contains":"ERROR"},
            {"id":"a","op":"write","resource":"a.log","from_ref":"hits"},
            {"id":"b","op":"write","resource":"b.log","from_ref":"hits"},
            {"id":"verified","op":"diff","resource":"a.log","other":"b.log","expect_equal":true}
        ]});
        let plan = Plan::parse(object(body).unwrap(), &scope, &OPS).unwrap();
        assert!(matches!(plan.steps[3].version, Some(Version::Step(1))));
        assert!(matches!(plan.steps[3].other_output, Some(Version::Step(2))));
        assert!(plan.steps[1].version.is_none());
    }
}
