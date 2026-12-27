//! Validate the entire, closed set of instructions before opening a stage.
//! All references become backwards indices; no user data becomes an instruction.
use super::logical::Logical;
pub(super) use crate::scope::same_path;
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
    bom_as_data: Option<bool>,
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
        return Err(req.json_rows_error());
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
    pub(super) fn starts_in_data(&self, inherited: bool) -> bool {
        // A text slice may start at the signature of an embedded JSON file.
        // JSON has no unquoted first field where a literal BOM could belong.
        if self
            .records
            .is_some_and(|r| matches!(r.kind, "jsonl" | "json"))
        {
            return false;
        }
        self.bom_as_data.unwrap_or(inherited)
    }

    pub(super) fn headerless_table(&self) -> bool {
        self.records
            .is_some_and(|r| !r.header && matches!(r.kind, "csv" | "tsv"))
    }

    // A text edit preserves encoding, a record edit also preserves the
    // dialect. Byte edits make neither promise.
    pub(super) fn edited_layout(&self) -> Option<crate::spans::Reopen> {
        if matches!(self.edit_scan, Some(crate::transfer::edit::EditScan::Text)) {
            return Some(crate::spans::Reopen::for_text(self.req.encoding));
        }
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
    // An alias of an edited file can exist already. Opening it as an
    // independent input would discard its version guard and table layout.
    #[cfg(windows)]
    if !write {
        for prior in steps.iter().filter(|s| s.publishes()) {
            for output in std::iter::once(prior.req.resource()).chain(prior.req.s("backup")) {
                if paths.scope.output_conflict(output, name)? {
                    return Err(Fault::arg(
                        "Use the same path spelling as the earlier output or backup.",
                    ));
                }
            }
        }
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

// Scope step attribution to plan validation. Global options and malformed
// or duplicate ids do not identify a unique instruction.
#[derive(Debug)]
pub(super) struct Rejection {
    pub error: Box<Fault>,
    pub failed: Option<String>,
}

impl From<Fault> for Rejection {
    fn from(error: Fault) -> Self {
        Self {
            error: Box::new(error),
            failed: None,
        }
    }
}

impl Plan {
    pub fn parse(
        mut args: Args,
        scope: &Scope,
        allowed: &[Op],
    ) -> std::result::Result<Self, Rejection> {
        let raw = args
            .remove("steps")
            .ok_or_else(|| Fault::arg("Missing steps."))?;
        let Value::Array(raw) = raw else {
            return Err(Fault::arg("Expected steps array.").into());
        };
        if !(1..=MAX_STEPS).contains(&raw.len()) {
            return Err(Fault::arg("Use 1 to 16 steps.").into());
        }
        for key in ["max_bytes", "max_tokens"] {
            if args.remove(key).is_some_and(|v| !v.is_u64()) {
                return Err(Fault::arg("Expected nonnegative integer budgets.").into());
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
            return Err(Fault::arg("Unknown pipeline option.").into());
        }
        let paths = scope.preflight()?;
        let mut steps = Vec::with_capacity(raw.len());
        let mut pending = raw.into_iter();
        while let Some(raw) = pending.next() {
            let mut args = object(raw)?;
            let id = step_id(&mut args, &steps)?;
            let step = step(args, &id, &paths, allowed, &steps).map_err(|error| Rejection {
                error: Box::new(error),
                // step_id checked earlier steps. Only scan the tail on error.
                failed: (!pending.as_slice().iter().any(|s| s["id"] == id)).then_some(id),
            })?;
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
                        return Err(Fault::arg("Duplicate result id.").into());
                    }
                    steps[i].selected = true;
                }
            }
            _ => return Err(Fault::arg("return must list one or more distinct step ids.").into()),
        }
        let commits = steps.iter().any(Step::publishes);
        for step in &steps {
            if step.req.args.contains_key("dry_run") && (!step.selected || commits) {
                return Err(
                    Fault::arg("Return all previews. Submit commits in a separate plan.").into(),
                );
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

pub(super) fn valid_step_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 32
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn step_id(args: &mut Args, steps: &[Step]) -> Result<String> {
    let id = string(args.remove("id").unwrap_or_default())?;
    if !valid_step_id(&id) || steps.iter().any(|s| s.id == id) {
        return Err(Fault::arg(
            "Use distinct ids of 1 to 32 ASCII letters, digits, _ or -.",
        ));
    }
    Ok(id)
}

fn step(
    mut args: Args,
    id: &str,
    paths: &Preflight<'_>,
    allowed: &[Op],
    steps: &[Step],
) -> Result<Step> {
    let scope = paths.scope;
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
    step_options(op, id, &args)?;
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
    let invalid_count =
        || Fault::arg("expect_count needs a nonnegative integer or an earlier selection id.");
    let expected = match args.remove("expect_count") {
        None => None,
        Some(Value::Number(n)) => Some(Count::Literal(n.as_u64().ok_or_else(invalid_count)?)),
        Some(v) if v.as_str().is_some_and(|s| !s.is_empty()) => {
            let i = index(steps, v)?;
            if !matches!(steps[i].req.op, Op::Read | Op::Query | Op::Search) {
                return Err(invalid_count());
            }
            Some(Count::Step(i))
        }
        _ => return Err(invalid_count()),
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
    // Switch normalization drops false, which must still override an inherited layout.
    let explicit_header = args.contains_key("no_header");
    let bom_as_data = args.get("bom_as_data").and_then(Value::as_bool);
    let mut req = Request::parse_step(op, args, scope.mcp.then_some(scope.surface))?;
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
    // A literal edit can replace a header. Do not infer a record schema
    // or bypass normal format checks from that operation.
    let origin = layout_from
        .as_ref()
        .and_then(Version::producer)
        .filter(|&i| {
            !matches!(
                steps[i].edit_scan,
                Some(crate::transfer::edit::EditScan::Text)
            )
        });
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
    let logical = Logical::classify(&req, keep, id, inherited)?;
    let guard_member = Logical::guard_member(logical, &req, version.as_ref(), steps)?;
    if op == Op::Read {
        let Some((view, span)) = req.selection()?.filter(|_| keep) else {
            return Err(Fault::arg(
                "Read requires return:ref and one bytes, lines, rows or path selector.",
            ));
        };
        // A reference promises data. Equal offsets remain valid for edit insertions.
        if view == "bytes" && span.start == span.end {
            return Err(Fault::arg(
                "Pipeline byte references must be nonempty. Use 0:1 for the first byte.",
            ));
        }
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
    if let Some(ptr) = req.s("path") {
        crate::query::validate_pointer(ptr)?;
    }
    // A direct query accepts an empty filter. A plan, which may publish
    // the selection, requires an explicit condition or no where key.
    if req
        .args
        .get("where")
        .and_then(Value::as_array)
        .is_some_and(Vec::is_empty)
    {
        return Err(Fault::arg("Supply at least one condition with where."));
    }
    crate::query::validate_predicates(&req, records.map(|r| r.kind))?;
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
            let distinct = |other: &str| {
                if scope.output_conflict(name, other)? {
                    return Err(Fault::arg("Choose distinct create and backup paths."));
                }
                Ok(())
            };
            if op == Op::Edit {
                distinct(req.resource())?;
            }
            for prior in steps.iter().filter(|step| step.publishes()) {
                distinct(prior.req.resource())?;
                if let Some(backup) = prior.req.s("backup") {
                    distinct(backup)?;
                }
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
        id: id.to_owned(),
        req,
        size_hint,
        logical,
        guard_member,
        keep,
        for_copy: false,
        explicit_header,
        bom_as_data,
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
