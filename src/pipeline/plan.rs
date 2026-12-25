//! Validate the entire, closed set of instructions before opening a stage.
//! All references become backwards indices; no user data becomes an instruction.
use super::logical::Logical;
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
    pub reviewed: Option<Box<crate::transfer::edit::Group>>,
    pub steps: Vec<Step>,
    pub compact: bool,
    pub scan: Scan,
    pub slots: usize,
}

pub(super) struct Step {
    pub id: String,
    pub req: Request,
    pub size_hint: Option<u64>,
    pub logical: Option<Logical>,
    pub guard_member: bool,
    pub keep: bool,
    pub for_copy: bool,
    pub explicit_header: bool,
    pub layout_from: Option<Version>,
    records: Option<RecordHint>,
    pub selected: bool,
    pub review_detail: super::review::Detail,
    pub from: Option<usize>,
    pub header: Option<bool>,
    pub expected: Option<Count>,
    pub same_ranges: Option<usize>,
    pub version: Option<Version>,
    pub other_output: Option<Version>,
    pub equal: Option<bool>,
    pub edit_scan: Option<crate::transfer::edit::EditScan>,
}

// Facts available without opening a source. Actual encodings, column
// names and data validity are checked by the regular versioned reader.
#[derive(Clone, Copy)]
struct RecordHint {
    kind: &'static str,
    header: bool,
}

fn record_hint(
    req: &Request,
    source: Option<RecordHint>,
    explicit_header: bool,
) -> Result<Option<RecordHint>> {
    if !matches!(req.op, Op::Read | Op::Query | Op::Edit) {
        return Ok(None);
    }
    if req.op == Op::Read && req.s("rows").is_none() {
        return Ok(req.s("path").map(|_| RecordHint {
            kind: "json",
            header: false,
        }));
    }
    let kind = match req.s("as") {
        Some(value) => crate::source::record_extension(value),
        None => source
            .map(|s| s.kind)
            .or_else(|| crate::source::named_record_format(req.logical_name())),
    };
    crate::source::validate_table(req, kind.unwrap_or_default())?;
    let Some(kind) = kind else { return Ok(None) };
    if req.op == Op::Read && kind == "json" {
        return Err(Fault::arg(
            "Use path for a JSON node, or query with array for a count or one matching object.",
        ));
    }
    let table = matches!(kind, "csv" | "tsv");
    if table && req.args.contains_key("pointers") {
        return Err(Fault::arg("JSON Pointers require JSONL or JSON arrays."));
    }
    let inherited = source.filter(|s| s.kind == kind && !explicit_header);
    let header = table && !req.args.contains_key("no_header") && inherited.is_none_or(|s| s.header);
    Ok(Some(RecordHint { kind, header }))
}

#[derive(Clone, Copy)]
pub(super) enum Count {
    Literal(u64),
    Step(usize),
}
#[derive(Clone)]
pub(super) enum Version {
    Literal(String),
    Step(usize),
    Backup(usize),
}

impl Version {
    pub(super) fn producer(&self) -> Option<usize> {
        match self {
            Self::Step(i) | Self::Backup(i) => Some(*i),
            Self::Literal(_) => None,
        }
    }
}
impl Step {
    // A record edit leaves the table dialect and encoding intact.
    // Byte edits and arbitrary text replacements make no such promise.
    pub(super) fn edited_layout(&self) -> Option<crate::spans::Reopen> {
        if self.req.op != Op::Edit || !self.req.args.contains_key("where") {
            return None;
        }
        self.records
            .map(|r| crate::spans::Reopen::for_records(&self.req, r.kind))
    }

    // A selection can check a previous ref. A diff or write consumes one.
    // These fields are disjoint in the step contract.
    pub(super) fn span_input(&self) -> Option<usize> {
        self.from.or(self.same_ranges)
    }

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

/// Only suggest keys that are part of the public contract. Do not repeat
/// arbitrary request text in an error or suggest widening any tool grant.
fn step_options(op: Op, id: &str, args: &Args) -> Result<()> {
    let permitted = op.step_fields();
    let allowed = |key: &str| permitted.iter().any(|(k, _)| *k == key);
    for key in args.keys() {
        if key == "resource" || allowed(key) {
            continue;
        }
        if key.len() <= 64 {
            let flag = key.strip_prefix("--").unwrap_or(key);
            if let Some(field) = op
                .fields(false)
                .iter()
                .find(|f| f.key == flag || f.long == flag)
            {
                if allowed(field.key) {
                    return Err(Fault::arg(format!("Use {} in step {id}.", field.key)));
                }
                let name = op.name();
                return Err(Fault::arg(format!(
                    "Step {id}: {} is available on a standalone {name}, outside a plan.",
                    field.key
                )));
            }
        }
        return Err(Fault::arg(format!("Unexpected option in step {id}.")));
    }
    Ok(())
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
        let compact = args
            .remove("compact")
            .map(boolean)
            .transpose()?
            .unwrap_or(false);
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
        Ok(Self {
            reviewed: None,
            steps,
            scan,
            slots,
            compact,
        })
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
    step_options(op, &id, &args)?;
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
    let same_ranges = args
        .remove("expect_same_ranges")
        .map(|v| index(steps, v))
        .transpose()?;
    if let Some(i) = same_ranges {
        if !keep
            || !steps[i].keep
            || !args
                .get("resource")
                .and_then(Value::as_str)
                .is_some_and(|s| same_path(s, steps[i].req.resource()))
        {
            return Err(Fault::arg(
                "expect_same_ranges needs two return:ref selections on the same path.",
            ));
        }
    }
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
    // A literal edit guard must reach Destination and the group binding.
    // Read dependencies are resolved separately by the execution plan.
    let read_version = if op == Op::Edit {
        None
    } else {
        args.remove("if_version")
    };
    let version = match (read_version, args.remove("if_version_ref")) {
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
    // A version guard and the output that carries the format have different
    // jobs. Pinning to an intermediate inspection must not discard a header
    // choice, encoding or delimiter from the most recent copy of this path.
    let producer = output_step(steps, req.resource());
    let layout_from = producer
        .as_ref()
        .filter(|v| {
            matches!(op, Op::Read | Op::Search | Op::Query)
                && v.producer().is_some_and(|i| {
                    steps[i].req.op == Op::Write || steps[i].edited_layout().is_some()
                })
        })
        .cloned();
    let origin = layout_from.as_ref().and_then(Version::producer);
    let version = if matches!(op, Op::Write | Op::Edit) {
        None
    } else {
        version
            .or(producer)
            .or_else(|| same_ranges.map(Version::Step))
    };
    let other_output = req
        .s("other")
        .filter(|_| from.is_none())
        .and_then(|name| output_step(steps, name));
    if matches!(op, Op::Query | Op::Search) && keep == req.counting() {
        return Err(Fault::arg(
            "Use count:true or return:ref for each query or search.",
        ));
    }
    let inherited = origin.is_some_and(|i| {
        steps[i].edited_layout().is_some()
            || steps[i]
                .from
                .is_some_and(|source| steps[source].req.s("bytes").is_none())
    });
    let source = from.and_then(|i| steps[i].records);
    if header == Some(true) && !source.is_some_and(|s| s.header) {
        return Err(Fault::arg("This reference has no table header."));
    }
    let records = if op == Op::Write {
        source.map(|s| RecordHint {
            header: s.header && header != Some(false),
            ..s
        })
    } else {
        record_hint(&req, origin.and_then(|i| steps[i].records), explicit_header)?
    };
    let logical = Logical::classify(&req, keep, &id, inherited)?;
    let guard_member = Logical::guard_member(logical, &req, version.as_ref(), steps)?;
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
        req.retain_spans();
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
        logical,
        guard_member,
        keep,
        for_copy: false,
        explicit_header,
        layout_from,
        records,
        selected: false,
        review_detail: super::review::Detail::Full,
        from,
        header,
        expected,
        same_ranges,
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
