//! A single forward pass. Only the requested receipts survive in the reply.
//! Failed plans never execute the remaining steps or roll back earlier files.
mod reservation;
use super::logical::Logical;
use super::plan::{Action, Comparison, Count, Guard, Other, Plan, Reference, Step, Version};
use crate::{
    budget::{Budget, Reply},
    contract::Op,
    error::{Fault, Result},
    receipt::{self, Execution, FileFacts},
    scope::Scope,
    source::{Input, Resource, Scan, BLOCK, SCAN_BLOCK},
    spans::{Reopen, SpanSet},
    transfer,
};
use serde_json::{json, Value};
use std::{
    borrow::Cow,
    collections::{BTreeMap, VecDeque},
};

/// Facts for dependent steps stay typed. Never retain an earlier step's JSON
/// reply to answer a count, validate a version or read the original ranges.
#[derive(Default)]
struct Completed {
    file: FileFacts,
    count: Option<u64>,
    spans: Option<SpanSet>,
    reopen: Option<Reopen>,
}

impl Reference {
    fn resolve(self, done: &[Completed]) -> Result<&SpanSet> {
        done.get(self.step)
            .and_then(|step| step.spans.as_ref())
            .ok_or_else(Fault::conflict)
    }
}

impl Version {
    fn resolve<'a>(&'a self, done: &'a [Completed]) -> Result<&'a str> {
        match self {
            Self::Literal(token) => Some(token.as_str()),
            Self::Step(i) => done[*i].file.version.as_deref(),
            Self::Backup(i) => done[*i].file.backup_version.as_deref(),
        }
        .ok_or_else(Fault::conflict)
    }

    fn projected<'a>(&self, index: usize, receipt: &'a Value) -> Option<&'a str> {
        match self {
            Self::Step(i) if *i == index => receipt["version"].as_str(),
            Self::Backup(i) if *i == index => receipt["backup_version"].as_str(),
            _ => None,
        }
    }
}

struct Outcome {
    summary: Value,
    facts: Completed,
}

impl Outcome {
    // The shared write/edit engine produces a publication receipt, including
    // on preview or a no-op. Extract the small dependency once at its boundary.
    fn publication(summary: Value, mut reopen: Option<Reopen>) -> Self {
        if let Some(layout) = &mut reopen {
            layout.starts_in_data |= summary["bom_as_data"] == true;
        }
        let file = FileFacts::capture(&summary);
        Self {
            summary,
            facts: Completed {
                file,
                reopen,
                ..Default::default()
            },
        }
    }

    fn count(step: &Step, version: String, count: u64, mut coverage: Value) -> Self {
        Self {
            summary: if step.selected {
                coverage["count"] = count.into();
                coverage["exact"] = true.into();
                coverage["version"] = version.clone().into();
                coverage
            } else {
                Value::Null
            },
            facts: Completed {
                file: FileFacts::read(version),
                count: Some(count),
                ..Default::default()
            },
        }
    }

    fn file(step: &Step, input: &Input, summary: impl FnOnce(&str) -> Value) -> Result<Self> {
        let stamp = version(input)?;
        Ok(Self {
            summary: if step.selected {
                summary(stamp)
            } else {
                Value::Null
            },
            facts: Completed {
                file: FileFacts::read(stamp.to_owned()),
                ..Default::default()
            },
        })
    }
}

fn version(input: &Input) -> Result<&str> {
    input.version.as_deref().ok_or_else(Fault::denied)
}

fn compare(
    step: &Step,
    left: &mut Input,
    comparison: &Comparison,
    plan: &PlanState<'_>,
    scope: &Scope,
) -> Result<Outcome> {
    let scan = plan.scan.clone();
    let remaining = scan.remaining();
    let (mut right, selection) = match &comparison.other {
        Other::Ref(source) => {
            let set = source.resolve(&plan.done)?;
            (set.open(scope, scan)?, Some((set, source.header)))
        }
        Other::File { name, version } => {
            let expected = version
                .as_ref()
                .map(|link| link.resolve(&plan.done))
                .transpose()?;
            let file = Input::open(scope, name, scan, None)?;
            if expected.is_some_and(|v| file.version.as_deref() != Some(v)) {
                return Err(Fault::conflict());
            }
            (file, None)
        }
    };
    let size = match selection {
        Some((set, header)) => set.size(header)?,
        None => right.len.ok_or_else(Fault::denied)?,
    };
    let mut equal = left.len == Some(size);
    if equal {
        if let Some((set, header)) = selection {
            equal = set.visit(
                &mut right,
                header,
                remaining.saturating_sub(size),
                |mut bytes| {
                    while !bytes.is_empty() {
                        let data = left.fill()?;
                        let n = data.len().min(bytes.len());
                        if n == 0 || data[..n] != bytes[..n] {
                            return Ok(false);
                        }
                        left.advance(n);
                        bytes = &bytes[n..];
                    }
                    Ok(true)
                },
            )?;
        } else {
            while !left.finished() {
                let (a, b) = left.comparison(&mut right, BLOCK)?;
                if a != b {
                    equal = false;
                    break;
                }
                let n = a.len();
                left.advance(n);
                right.advance(n);
            }
        }
    }
    if let Some((source, _)) = selection {
        source.verify(&right, scope)?;
    } else {
        right.verify(scope)?;
    }
    left.verify(scope)?;
    if comparison.equal.is_some_and(|v| v != equal) {
        return Err(Fault::new(
            "CONTENT_MISMATCH",
            "Byte comparison did not match expect_equal.",
            4,
        ));
    }
    let other = version(&right)?;
    Outcome::file(
        step,
        left,
        |stamp| json!({"version":stamp,"other_version":other,"equal":equal}),
    )
}

fn check_count(step: &Step, done: &[Completed], count: u64) -> Result<()> {
    if let Action::Count {
        expected: Some(expected),
        ..
    }
    | Action::Select {
        expected: Some(expected),
        ..
    } = step.action
    {
        let n = match expected {
            Count::Literal(n) => n,
            Count::Step(i) => done[i].count.ok_or_else(Fault::conflict)?,
        };
        if count != n {
            return Err(Fault::new(
                "MATCH_COUNT",
                format!("Expected {n} matches, found {}.", count),
                4,
            ));
        }
    }
    Ok(())
}

fn logical_count(
    step: &Step,
    mode: Logical,
    input: &mut Input,
    plan: &PlanState<'_>,
    scope: &Scope,
    budget: Budget,
) -> Result<Outcome> {
    use crate::{contract::Span, document::DocumentReply};
    let req = &step.req;
    if !input.can_scan_all() {
        return Err(Fault::scan());
    }
    let changed = input.file().and_then(crate::scope::change_time);
    if step.member().is_some() {
        if input.member_bytes().is_none() {
            crate::archive::select_metered(req, input, &plan.scan)?;
        }
        if let Some(Guard::Member(guard)) = &step.guard {
            let expected = guard.resolve(&plan.done)?;
            if version(input)? != expected {
                return Err(Fault::conflict());
            }
        }
    }
    let (total, mut coverage) = match mode {
        Logical::Worksheet => {
            let counts = crate::office::sheet_counts(&[req], input)?;
            (
                counts.totals.into_iter().next().expect("one count")?,
                counts.coverage,
            )
        }
        Logical::Member => {
            let set = SpanSet::select(req, input, None, None, None)?;
            let view = if req.op == Op::Query {
                "records"
            } else {
                "lines"
            };
            (set.count, json!({"view":view}))
        }
        Logical::Entries | Logical::Sections(_) => {
            let reply = match mode {
                Logical::Sections(view) => {
                    let reader = if view == "slides" {
                        crate::office::read
                    } else {
                        crate::document::read
                    };
                    reader(
                        &scope.caches.extraction,
                        req,
                        input,
                        budget,
                        view,
                        Span::ALL,
                    )?
                }
                _ => crate::archive::list(req, input, budget)?,
            };
            let DocumentReply::Count {
                page,
                total,
                exact: true,
            } = reply
            else {
                // A known omission is not evidence for a successful zero-count assertion.
                return Err(Fault::new("INCOMPLETE_EXTRACTION",
                    "Extraction is incomplete. Check standalone search for omissions or inferred archive names.",5));
            };
            (
                total,
                if step.selected {
                    page.into_coverage()
                } else {
                    Value::Null
                },
            )
        }
    };
    input.verify(scope)?;
    if step.member().is_none() && changed != input.file().and_then(crate::scope::change_time) {
        return Err(Fault::conflict());
    }
    check_count(step, &plan.done, total)?;
    if step.selected {
        req.describe_member(&mut coverage);
    }
    Ok(Outcome::count(
        step,
        version(input)?.to_owned(),
        total,
        coverage,
    ))
}

fn execute(
    rest: &[Step],
    plan: &mut PlanState<'_>,
    sheets: &reservation::Sheets,
    scope: &Scope,
    budget: Budget,
    accept: &dyn Fn(&Value) -> Result<()>,
) -> Result<Outcome> {
    let step = &rest[0];
    // A hidden receipt is not a transport message. Only the enclosing
    // envelope must fit the caller's caps. Keep preview trimming enabled.
    let budget = if step.publishes() {
        Budget {
            bytes: crate::budget::MAX_BYTES,
            tokens: None,
        }
    } else {
        budget
    };
    let mut inherited;
    let (req, starts_in_data) = if let Some(i) =
        step.layout_from.as_ref().and_then(Version::producer)
    {
        let layout = plan.done[i].reopen.ok_or_else(Fault::conflict)?;
        inherited = step.req.clone();
        layout.apply(&mut inherited, step.explicit_header);
        // An edit's original backup can share the encoding, but the
        // new leading bytes only belong to the published result.
        let literal = layout.starts_in_data && matches!(step.layout_from, Some(Version::Step(_)));
        (&inherited, step.starts_in_data(literal))
    } else {
        (&step.req, false)
    };
    if let Action::Write(source) = step.action {
        let set = source.resolve(&plan.done)?;
        let writer = plan
            .pending
            .pop_front()
            .unwrap_or_else(|| transfer::SpanWrite::new(req, scope, source.header));
        let summary = writer.finish(set, plan.scan.clone(), budget, accept)?;
        return Ok(Outcome::publication(
            summary,
            Some(set.reopen(source.header)),
        ));
    }
    if let Action::Edit { scan: cost, .. } = step.action {
        // Charge the same live handle used to locate or apply the edit.
        return transfer::edit::run_checked(
            req,
            scope,
            budget,
            Some(transfer::edit::Pipeline {
                scan: &plan.scan,
                cost,
                group: plan.group.as_deref_mut(),
            }),
            accept,
        )
        .map(|receipt| Outcome::publication(receipt, step.edited_layout()));
    }
    if let Some((stamp, count)) = plan.counts.independent(rest, scope, &plan.scan)? {
        return Ok(Outcome::count(step, stamp, count, Value::Null));
    }
    // Pipeline queries always run to EOF. Ranged reads and early-exit
    // comparisons keep the smaller block to avoid speculative I/O.
    let capacity = if req.op == Op::Query {
        SCAN_BLOCK
    } else {
        BLOCK
    };
    let mut input = Resource::resolve(scope, req.resource())?.buffered(
        plan.scan.clone(),
        req.encoding,
        capacity,
    )?;
    if let Some(origin) = &step.layout_from {
        if version(&input)? != origin.resolve(&plan.done)? {
            return Err(Fault::conflict());
        }
        input.starts_in_data = starts_in_data;
    }
    if let Some(Guard::File(expected)) = &step.guard {
        let target = expected.resolve(&plan.done)?;
        if version(&input)? != target {
            return Err(Fault::conflict());
        }
    }
    if matches!(step.action, Action::Inspect) {
        input.verify(scope)?;
        return Outcome::file(
            step,
            &input,
            |stamp| json!({"version":stamp,"size_bytes":input.len}),
        );
    }
    if let Action::Diff(comparison) = &step.action {
        return compare(step, &mut input, comparison, plan, scope);
    }
    if let Some(mode) = step.logical() {
        sheets.restore(step, &mut input, scope)?;
        // Non-member worksheet requests can share one physical XML pass.
        if mode != Logical::Worksheet || step.member().is_some() {
            return logical_count(step, mode, &mut input, plan, scope, budget);
        }
    }
    if let Some((count, coverage)) =
        plan.counts
            .shared(plan.done.len(), rest, &mut input, scope, &plan.scan)?
    {
        check_count(step, &plan.done, count)?;
        return Ok(Outcome::count(
            step,
            version(&input)?.to_owned(),
            count,
            coverage,
        ));
    }

    // Do not spool more data than the remaining scan allowance can pay
    // for after the selection. If necessary, return to ordinary range reads.
    let mut spare = plan.scan.remaining().saturating_sub(input.len.unwrap_or(0));
    let pending = &mut plan.pending;
    let adjacent = !pending.is_empty() && spare > 0;
    let mut forward = |data: &[u8], header: usize| {
        for (i, writer) in pending.iter_mut().enumerate() {
            if writer.failed() {
                break;
            }
            if !writer.append(data, header, &mut spare) {
                pending.clear();
                return false;
            }
            // Defer the error to its write step. Earlier writers still need
            // the rest of the selection, later ones will never be reached.
            if writer.failed() {
                pending.truncate(i + 1);
                return i != 0;
            }
        }
        true
    };
    let keep = step.keeps_ref();
    let set = SpanSet::select(
        req,
        &mut input,
        keep.then_some(&mut plan.slots),
        step.for_copy().then_some(&mut plan.copy_left),
        adjacent.then_some(&mut forward),
    )?;
    set.verify(&input, scope)?;
    check_count(step, &plan.done, set.count)?;
    if let Action::Select {
        same_ranges: Some(i),
        ..
    } = step.action
    {
        set.require_same_ranges(plan.done[i].spans.as_ref().ok_or_else(Fault::conflict)?)?;
    }
    Ok(Outcome {
        summary: if step.selected {
            set.summary(keep)
        } else {
            Value::Null
        },
        facts: Completed {
            count: Some(set.count),
            file: FileFacts::read(set.version.clone()),
            spans: keep.then_some(set),
            reopen: None,
        },
    })
}

struct PlanState<'a> {
    group: Option<Box<transfer::edit::Group>>,
    counts: super::counts::Counts,
    pending: VecDeque<transfer::SpanWrite<'a>>,
    scan: Scan,
    slots: usize,
    copy_left: usize,
    done: Vec<Completed>,
}

impl PlanState<'_> {
    /// A later comparison still needs positions, but always reopens the source.
    /// Reuse the 1 MiB copy allowance as soon as the last writer is done. The
    /// plan-wide range limit stays cumulative even after dropping the ranges.
    fn retire(&mut self, source: usize, remaining: &[Step]) {
        let spans = &mut self.done[source].spans;
        if let Some(set) = spans {
            let mut keep = false;
            for step in remaining.iter().filter(|s| s.span_input() == Some(source)) {
                if matches!(step.action, Action::Write(_)) {
                    return;
                }
                keep = true;
            }
            self.copy_left += set.release_copy();
            if !keep {
                *spans = None;
            }
        }
    }
}

// Keep the same key order as the canonical JSON object, including when
// a caller lists the selected steps in reverse. Serialize by reference.
#[derive(serde::Serialize)]
struct Report<'a> {
    committed: Vec<&'a str>,
    completed: usize,
    op: &'static str,
    results: BTreeMap<&'a str, Cow<'a, Value>>,
    state: &'static str,
    v: u8,
}
impl<'a> Report<'a> {
    /// Only shrink the reply. Dependency facts and assertion checks use
    /// full values regardless of return order, grouping or worker scheduling.
    fn compact_count(&self, prior: &[Step], step: &Step, summary: &mut Value) {
        if !step.selected || !matches!(step.action, Action::Count { .. }) {
            return;
        }
        let metadata = summary.as_object().expect("selected count");
        for origin in prior {
            if !origin.selected
                || !matches!(origin.action, Action::Count { .. })
                || origin.req.op != step.req.op
                || origin.logical() != step.logical()
                || origin.req.encoding != step.req.encoding
                || !super::plan::same_path(step.req.resource(), origin.req.resource())
            {
                continue;
            }
            let Some(source) = self
                .results
                .get(origin.id.as_str())
                .and_then(|s| s.as_object())
            else {
                continue;
            };
            // A full source always has a version. Never chain references,
            // merge distinct sheets or suppress a different extraction scope.
            if source.len() != metadata.len()
                || !source.contains_key("version")
                || metadata
                    .iter()
                    .any(|(k, v)| k != "count" && source.get(k) != Some(v))
            {
                continue;
            }
            // For ordinary counts only the 22-byte version would disappear.
            // "source_ref" costs three bytes more than "version".
            if metadata.len() == 3 && origin.id.len() + 3 >= 22 {
                continue;
            }
            *summary = json!({"count":summary["count"],"exact":true,"source_ref":origin.id});
            break;
        }
    }

    fn record(&mut self, step: &'a Step, mut summary: Value, published: bool) {
        if published {
            self.committed.push(&step.id);
        }
        if step.selected {
            let map = summary.as_object_mut().expect("step receipt");
            for key in ["v", "op", "state"] {
                map.remove(key);
            }
            if let Action::Edit { detail, .. } = &step.action {
                detail.project(map);
            }
            self.results.insert(&step.id, Cow::Owned(summary));
        }
        self.completed += 1;
    }
    fn borrowed(&self) -> Report<'_> {
        // Earlier previews may contain many changes. A projection only needs
        // to borrow those values until the pre-publication check completes.
        Report {
            committed: self.committed.clone(),
            completed: self.completed,
            results: self
                .results
                .iter()
                .map(|(&k, v)| (k, Cow::Borrowed(v.as_ref())))
                .collect(),
            op: self.op,
            state: self.state,
            v: self.v,
        }
    }

    // Size both pre-publication projections and actual replies the same way.
    // Never change the full metadata used to deduplicate later counts.
    fn pack(&self, budget: Budget) -> Result<crate::budget::Payload> {
        budget.pack_done(self).or_else(|err| {
            if !self.results.values().any(|v| v["names_only"] == true) {
                return Err(err);
            }
            let mut lean = self.borrowed();
            for item in lean
                .results
                .values_mut()
                .filter(|v| v["names_only"] == true)
            {
                crate::archive::omit_listing_details(item.to_mut());
            }
            budget.pack_done(&lean)
        })
    }

    /// Size the requested success envelope before publishing. Future read
    /// steps may not have run yet. A version is always 22 base64url bytes;
    /// alternating digits and letters also budget for single-byte tokens.
    /// Use known versions for a pinned verification of this exact export.
    fn projected<'b>(&'b self, steps: &'b [Step], receipt: &Value) -> Report<'b> {
        const STAMP: &str = "X0X0X0X0X0X0X0X0X0X0X0";
        let mut pending = self.borrowed();
        let current = pending.completed;
        let step = &steps[current];
        let source = step.write_source().map(|r| r.step);
        if step.selected {
            pending.record(step, receipt.clone(), receipt["committed"] == true);
        } else {
            if receipt["committed"] == true {
                pending.committed.push(&step.id);
            }
            pending.completed += 1;
        }
        for next in &steps[current + 1..] {
            if !next.selected {
                if next.publishes() {
                    pending.committed.push(&next.id);
                }
                pending.completed += 1;
                continue;
            }
            // An archive pins the bytes but its member has a distinct
            // version with an unknown token cost.
            let ver = match &next.guard {
                Some(Guard::File(link)) if next.member().is_none() => {
                    link.projected(current, receipt)
                }
                _ => None,
            }
            .unwrap_or(STAMP);
            let mut summary = match &next.action {
                Action::Inspect => json!({"version":ver,"size_bytes":u64::MAX}),
                Action::Diff(Comparison { other, equal }) => {
                    let other = match other {
                        Other::File {
                            version: Some(link),
                            ..
                        } => link.projected(current, receipt),
                        Other::Ref(r) if Some(r.step) == source => {
                            receipt["source"]["version"].as_str()
                        }
                        _ => None,
                    }
                    .unwrap_or(STAMP);
                    json!({"version":ver,"other_version":other,"equal":equal.unwrap_or(false)})
                }
                Action::Count { expected, .. } | Action::Select { expected, .. } => {
                    let count = match *expected {
                        Some(Count::Literal(n)) => n,
                        Some(Count::Step(i)) if Some(i) == source => {
                            receipt["matches"].as_u64().unwrap_or(super::plan::MAX_SCAN)
                        }
                        _ => super::plan::MAX_SCAN,
                    };
                    let mut v = json!({"count":count,"version":ver,"exact":true});
                    if let Some(mode) = next.logical() {
                        mode.project(&next.req, &mut v);
                    }
                    if next.keeps_ref() {
                        v["ranges"] = super::plan::MAX_RANGES.into();
                        v["bytes"] = u64::MAX.into();
                        if next.req.op == Op::Query || next.req.s("rows").is_some() {
                            v["header_bytes"] = crate::source::MAX_RECORD.into();
                        }
                    }
                    v
                }
                Action::Write(reference) => {
                    json!({"mode":"create","committed":true,"version":ver,"resource":next.req.resource(),
                   "bytes_written":u64::MAX,"matches":super::plan::MAX_SCAN,
                   "encoding":"windows-1252","format":"tsv","delimiter":"\t","header":false,
                   "source":{"resource":steps[reference.step].req.resource(),"version":STAMP}})
                }
                Action::Edit { .. } => {
                    json!({"mode":"records","committed":true,"version":ver,"resource":next.req.resource(),
                    "change_count":4096,"bytes_written":u64::MAX,"previous_bytes":u64::MAX,"previous_version":STAMP,
                    "changed":true,"encoding":"windows-1252","format":"jsonl","delimiter":"\t","header":false})
                }
            };
            // A later headerless export may need a BOM disambiguation hint.
            if matches!(next.action, Action::Write(_)) && next.headerless_table() {
                summary["bom_as_data"] = true.into();
            }
            if let Some(name) = next.req.s("backup") {
                summary["backup"] = name.into();
                summary["backup_version"] = STAMP.into();
            }
            if next.req.args.contains_key("verify") {
                summary["verified"] = true.into();
            }
            pending.record(next, summary, next.publishes());
        }
        pending
    }
    fn failure(&self, id: &str, err: &Fault, budget: Budget) -> Execution {
        let exit = if err.exit == 6 {
            6
        } else if !self.committed.is_empty() || err.backup.is_some() {
            5
        } else {
            err.exit
        };
        let mut v = err.response("pipeline");
        if exit == 5 {
            v["state"] = "partial".into();
        }
        // A failed readback is a known publication. Keep that step in the
        // committed prefix even when the failure needs a minimal envelope.
        let mut committed = self.committed.clone();
        if err.code == "VERIFY_FAILED" {
            committed.push(id);
        }
        v["committed"] = json!(committed);
        v["completed"] = self.completed.into();
        v["failed"] = id.into();
        let outcome =
            receipt::Outcome::failed_plan(err, exit, self.completed, &committed, Some(id));
        outcome.with_reply(self.pack_failure(id, err, budget, exit, v))
    }

    fn pack_failure(&self, id: &str, err: &Fault, budget: Budget, exit: u8, mut v: Value) -> Reply {
        // Preserve the read settings of selected outputs on partial success.
        // Under a tight budget, give versions and verification priority.
        let mut has_settings = false;
        for &step in &self.committed {
            let Some(result) = self.results.get(step) else {
                continue;
            };
            if let Some(version) = result["version"].as_str() {
                let settings = crate::receipt::reopen_settings(result);
                has_settings |= !settings.is_empty();
                let mut facts = Value::Object(settings);
                facts["version"] = version.into();
                if let Some(verified) = result["verified"].as_bool() {
                    facts["verified"] = verified.into();
                }
                v["steps"][step] = facts;
            }
        }
        if has_settings {
            v = match budget.try_pack(v) {
                Ok(payload) => return (Some(payload), exit),
                Err(mut full) => {
                    for step in full["steps"].as_object_mut().unwrap().values_mut() {
                        step.as_object_mut()
                            .unwrap()
                            .retain(|k, _| matches!(k.as_str(), "version" | "verified"));
                    }
                    full
                }
            };
        }
        if v.get("steps").is_some() {
            v = match budget.try_pack(v) {
                Ok(payload) => return (Some(payload), exit),
                Err(mut full) => {
                    full.as_object_mut().unwrap().remove("steps");
                    full
                }
            };
        }
        if let Some(payload) = super::pack_failure(budget, v, err, None) {
            return (Some(payload), exit);
        }
        if err.code == "VERIFY_FAILED" {
            return (
                budget
                    .pack(verification_failure(
                        &self.committed,
                        id,
                        err.backup.as_deref(),
                    ))
                    .ok(),
                exit,
            );
        }
        if !self.committed.is_empty() || exit == 6 || err.backup.is_some() {
            // Even an unusually long error code must not hide a previous
            // publication. reserve() checked this exact fallback in advance.
            return (
                budget
                    .pack(minimal(
                        &self.committed,
                        id,
                        exit == 6,
                        err.backup.as_deref(),
                    ))
                    .ok(),
                exit,
            );
        }
        budget.finish("pipeline", Err(Fault::budget()))
    }
}

fn verification_failure(committed: &[&str], failed: &str, backup: Option<&str>) -> Value {
    let mut prefix = committed.to_vec();
    prefix.push(failed);
    let mut v = minimal(&prefix, failed, true, backup);
    v["error"]["code"] = "VERIFY_FAILED".into();
    v["verified"] = false.into();
    v
}

fn minimal(committed: &[&str], failed: &str, unknown: bool, backup: Option<&str>) -> Value {
    let mut v = json!({"v":1,"op":"pipeline","state":if unknown{"unknown"}else{"partial"},
        "failed":failed,"committed":committed,"error":{"code":if unknown{"COMMIT_UNKNOWN"}else{"STEP_FAILED"}}});
    if let Some(path) = backup {
        v["backup"] = path.into();
    }
    v
}

/// Keep the real committed prefix visible even when a later operation or
/// assertion fails. A no-op edit may omit a commit, so check the actual prefix
/// immediately before each publication and again with the next id appended.
fn reserve(budget: Budget, committed: &[&str], rest: &[Step]) -> Result<()> {
    for next in rest {
        if next.req.args.contains_key("verify")
            && !budget.fits(&verification_failure(
                committed,
                &next.id,
                next.req.s("backup"),
            ))
        {
            return Err(Fault::budget());
        }
        for unknown in [false, true] {
            if unknown && !next.publishes() {
                continue;
            }
            for backup in [None, next.req.s("backup")] {
                if !budget.fits(&minimal(committed, &next.id, unknown, backup)) {
                    return Err(Fault::budget());
                }
                if backup.is_none() && next.req.s("backup").is_none() {
                    break;
                }
            }
        }
    }
    Ok(())
}

pub(super) fn run(plan: Plan, scope: &Scope, budget: Budget) -> Execution {
    let mut report = Report {
        completed: 0,
        committed: vec![],
        op: "pipeline",
        results: BTreeMap::new(),
        state: "done",
        v: 1,
    };
    let sheets = reservation::Sheets::default();
    let scan = plan.scan.clone();
    let mut state = PlanState {
        group: plan.reviewed,
        counts: Default::default(),
        scan: plan.scan,
        slots: plan.slots,
        copy_left: 1024 * 1024,
        pending: VecDeque::new(),
        done: Vec::with_capacity(plan.steps.len()),
    };
    #[cfg(windows)]
    let mut prepared = VecDeque::new();
    for (i, step) in plan.steps.iter().enumerate() {
        // Bound open staging files independently of the number of steps.
        // Any intervening operation ends this optimization.
        if step.for_copy() {
            debug_assert!(state.pending.is_empty());
            for target in plan.steps[i + 1..].iter().take(2) {
                let Some(source) = target.write_source().filter(|r| r.step == i) else {
                    break;
                };
                state.pending.push_back(transfer::SpanWrite::new(
                    &target.req,
                    scope,
                    source.header,
                ));
            }
        }
        let accept = |receipt: &Value| {
            sheets.check(
                report.projected(&plan.steps, receipt),
                &plan.steps[i + 1..],
                scope,
                &scan,
                budget,
            )?;
            let mut prefix = report.committed.clone();
            prefix.push(&step.id);
            reserve(budget, &prefix, &plan.steps[i + 1..])
        };
        let attempt = (|| {
            if step.publishes() {
                reserve(budget, &report.committed, &plan.steps[i..=i])?;
            }
            // Only reviewed, independent edits enter this bounded window.
            // Publication and failure reporting still follow caller order.
            #[cfg(windows)]
            if let Some(group) = state.group.as_mut() {
                if prepared.is_empty() {
                    let jobs = plan.steps[i..]
                        .iter()
                        .take_while(|s| {
                            matches!(s.action, Action::Edit { .. }) && s.layout_from.is_none()
                        })
                        .map(|s| &s.req);
                    prepared = group.window(jobs, scope, &scan);
                }
                if let Some(item) = prepared.pop_front() {
                    return item?
                        .finish(&accept)
                        .map(|receipt| Outcome::publication(receipt, step.edited_layout()));
                }
            }
            execute(
                &plan.steps[i..],
                &mut state,
                &sheets,
                scope,
                budget,
                &accept,
            )
        })();
        match attempt {
            Ok(mut outcome) => {
                if plan.compact {
                    report.compact_count(&plan.steps[..i], step, &mut outcome.summary);
                }
                let published = outcome.facts.file.committed == Some(true);
                let confirmation = scope
                    .recording()
                    .filter(|_| published)
                    .map(|ticket| ticket.confirm(&step.id, &outcome.facts.file, &outcome.summary));
                // Installation succeeded even if the journal could not be
                // flushed. Report the committed step before stopping.
                report.record(step, outcome.summary, published);
                if let Some(Err(_)) = confirmation {
                    return report.failure(&step.id, &Fault::unknown(), budget);
                }
                let last = i + 1 == plan.steps.len();
                // Publications checked their full projected envelope before
                // installation. For reads keep the first overflow observable,
                // and deliver the last successful serialization directly.
                if last || step.selected && !published {
                    match report.pack(budget) {
                        Ok(body) if last => {
                            let reply = (Some(body), 0);
                            return if scope.recording().is_some() {
                                receipt::Outcome::pipeline(report.completed, &report.committed)
                                    .with_reply(reply)
                            } else {
                                Execution::plain(reply)
                            };
                        }
                        Ok(_) => {}
                        Err(err) => {
                            if !published {
                                report.completed = i;
                            }
                            return report.failure(&step.id, &err, budget);
                        }
                    }
                }
                state.done.push(outcome.facts);
                if let Some(source) = step.span_input() {
                    state.retire(source, &plan.steps[i + 1..]);
                }
                if step.keeps_ref() && !step.for_copy() {
                    state.retire(i, &plan.steps[i + 1..]);
                }
            }
            Err(err) => return report.failure(&step.id, &err, budget),
        }
    }
    unreachable!("validated nonempty plan")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{contract::OPS, source::LOADED};

    #[test]
    fn projected_member_version_reserves_its_own_token_budget() {
        let root = tempfile::tempdir_in(
            std::env::var_os("TEST_TMPDIR")
                .map(std::path::PathBuf::from)
                .unwrap_or_else(std::env::temp_dir),
        )
        .unwrap();
        let scope = Scope::open(root.path(), false, None).unwrap();
        std::fs::write(root.path().join("input.zip"), b"x").unwrap();
        let body = json!({"steps":[
            {"id":"a","op":"read","resource":"input.zip","bytes":"0:1","return":"ref"},
            {"id":"w","op":"write","resource":"copy.zip","from_ref":"a"},
            {"id":"outer","op":"inspect","resource":"copy.zip"},
            {"id":"inner","op":"query","resource":"copy.zip","member":"rows.jsonl","count":true}
        ],"return":["outer","inner"]});
        let plan = Plan::parse(body.as_object().unwrap().clone(), &scope, &OPS).unwrap();
        let report = Report {
            committed: vec![],
            completed: 1,
            op: "pipeline",
            results: BTreeMap::new(),
            state: "done",
            v: 1,
        };
        let receipt = json!({"committed":true,"version":"aaaaaaaaaaaaaaaaaaaaaa"});
        let pending = report.projected(&plan.steps, &receipt);
        assert_eq!(pending.results["outer"]["version"], receipt["version"]);
        let tag = pending.results["inner"]["version"].as_str().unwrap();
        assert_eq!(tag.len(), 22);
        assert_eq!(crate::tokens::measure(tag), 22);
    }

    #[test]
    fn release_budget_fallback_shares_metered_sheet_bytes_and_rejects_changes() {
        let dir = tempfile::tempdir_in(
            std::env::var_os("TEST_TMPDIR")
                .map(std::path::PathBuf::from)
                .unwrap_or_else(std::env::temp_dir),
        )
        .unwrap();
        let root = dir.path();
        let scope = Scope::open(root, false, None).unwrap();
        let file = "book.xlsx";
        let n = std::fs::copy("examples/traffic.xlsx", root.join(file)).unwrap();
        std::fs::write(root.join("a.txt"), b"x").unwrap();
        let body = json!({"steps":[
            {"id":"a","op":"read","resource":"a.txt","bytes":"0:1","return":"ref"},
            {"id":"w","op":"write","resource":"b.txt","from_ref":"a"},
            {"id":"c","op":"query","resource":file,"count":true},
            {"id":"d","op":"query","resource":file,"count":true,"if_version_ref":"c"}
        ],"return":["c","d"],"max_bytes":850,"max_scan_bytes":2*n+1});
        let args = body.as_object().unwrap();
        let plan = Plan::parse(args.clone(), &scope, &OPS).unwrap();
        let scan = plan.scan.clone();
        LOADED.set(0);
        let (reply, status) = run(plan, &scope, Budget::new(args)).reply;
        let result = reply.unwrap().into_json();
        assert_eq!(status, 0, "{result}");
        assert_eq!(scan.remaining(), 0);
        assert!(
            (n..=n + 1).contains(&LOADED.get()),
            "physical bytes: {}",
            LOADED.get()
        );
        // Rechecking the workbook must precede reuse, even if the old handle is valid.
        let body = json!({"steps":[{"id":"q","op":"query","resource":file,"count":true}]});
        let plan = Plan::parse(body.as_object().unwrap().clone(), &scope, &OPS).unwrap();
        let cache = reservation::Sheets::default();
        let step = &plan.steps[0];
        let p = Report {
            committed: vec![],
            completed: 1,
            op: "pipeline",
            state: "done",
            v: 1,
            results: BTreeMap::from([("q", Cow::Owned(json!({"sheet":"*".repeat(1100)})))]),
        };
        cache
            .check(p, &plan.steps, &scope, &plan.scan, Budget::new(args))
            .unwrap();
        std::fs::write(root.join(file), b"changed").unwrap();
        let mut fresh = Input::open(&scope, file, plan.scan.clone(), None).unwrap();
        assert_eq!(
            cache.restore(step, &mut fresh, &scope).unwrap_err().code,
            "VERSION_CONFLICT"
        );
    }

    #[test]
    fn partial_receipt_prioritizes_version_and_verification_over_read_settings() {
        let saved = json!({"resource":"private.csv","format":"csv","header":false,
            "bom_as_data":true,"version":"stamp","verified":true});
        let report = Report {
            completed: 1,
            committed: vec!["save"],
            op: "pipeline",
            results: BTreeMap::from([("save", Cow::Owned(saved))]),
            state: "done",
            v: 1,
        };
        let failure = |cap: usize| -> Value {
            let budget = Budget::new(json!({"max_bytes":cap}).as_object().unwrap());
            let (reply, exit) = report.failure("check", &Fault::conflict(), budget).reply;
            assert_eq!(exit, 5);
            serde_json::from_str(reply.unwrap().as_json()).unwrap()
        };
        let mut expected = failure(8192);
        assert_eq!(expected["committed"], json!(["save"]));
        assert_eq!(expected["steps"]["save"]["bom_as_data"], true);
        assert!(!expected.to_string().contains("private.csv"));
        expected["steps"]["save"] = json!({"version":"stamp","verified":true});
        // Fit exactly the essential facts and the trailing LF.
        assert_eq!(failure(expected.to_string().len() + 1), expected);
    }

    #[test]
    fn contract_post_commit_failure_always_includes_current_id_and_verification() {
        let report = Report {
            completed: 2,
            committed: vec!["earlier"],
            op: "pipeline",
            results: BTreeMap::from([
                (
                    "earlier",
                    Cow::Owned(json!({"version":"stamp","resource":"hidden"})),
                ),
                (
                    "read",
                    Cow::Owned(json!({"version":"other","value":"secret"})),
                ),
            ]),
            state: "done",
            v: 1,
        };
        for cap in [8192, 210] {
            let budget = Budget::new(json!({"max_bytes":cap}).as_object().unwrap());
            let (reply, exit) = report
                .failure("published", &Fault::verification(Some("safe.bak")), budget)
                .reply;
            assert_eq!(exit, 6);
            let v: Value = serde_json::from_str(reply.unwrap().as_json()).unwrap();
            assert_eq!(v["error"]["code"], "VERIFY_FAILED");
            assert_eq!(v["committed"], json!(["earlier", "published"]));
            assert_eq!(v["verified"], false);
            assert_eq!(v["backup"], "safe.bak");
            assert_eq!(v["failed"], "published");
            if cap == 8192 {
                assert_eq!(v["steps"], json!({"earlier":{"version":"stamp"}}));
            } else {
                assert!(v.get("steps").is_none());
            }
        }
    }

    #[test]
    fn adjacent_counts_share_input_but_keep_each_logical_charge() {
        let dir = tempfile::tempdir_in(
            std::env::var_os("TEST_TMPDIR")
                .map(std::path::PathBuf::from)
                .unwrap_or_else(std::env::temp_dir),
        )
        .unwrap();
        let scope = Scope::open(dir.path(), false, None).unwrap();
        for (path, data) in [
            ("rows.jsonl", "{\"a\":1,\"b\":2}\r\n{\"a\":3,\"b\":4}"),
            ("rows.json", r#"[{"a":1,"b":2},{"a":3,"b":4}]"#),
            ("rows.csv", "a,b,c\r\n1,2,\"one\r\ntwo\"\r\n3,4,last"),
            ("rows.tsv", "a\tb\n1\t2\n3\t4\n"),
        ] {
            std::fs::write(dir.path().join(path), data).unwrap();
            let len = data.len() as u64;
            let args = json!({"steps":[
                {"id":"a","op":"query","resource":path,"count":true,"where":["a >= 1"]},
                {"id":"b","op":"query","resource":path,"count":true,"if_version_ref":"a","where":["a >= 1","b < 4","a = 1"]},
                {"id":"all","op":"query","resource":path,"count":true,"if_version_ref":"b","expect_count":"a"}
            ],"return":["a","b","all"],"max_scan_bytes":len * 3});
            let args = args.as_object().unwrap();
            let plan = Plan::parse(args.clone(), &scope, &OPS).unwrap();
            let scan = plan.scan.clone();
            LOADED.set(0);
            let (out, exit) = run(plan, &scope, Budget::new(args)).reply;
            assert_eq!(exit, 0);
            let out: Value = serde_json::from_str(&out.unwrap().into_json()).unwrap();
            for (key, n) in [("a", 2), ("b", 1), ("all", 2)] {
                assert_eq!(out["results"][key]["count"], n);
            }
            assert_eq!(scan.remaining(), 0, "{path} logical allowance");
            assert_eq!(LOADED.get(), len, "{path} bytes read");
        }
    }

    #[test]
    fn worksheet_counts_share_one_file_read_per_sheet_view_and_keep_each_charge() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let scope = Scope::open(root, false, None).unwrap();
        let file = "examples/traffic.xlsx";
        let len = std::fs::metadata(root.join(file)).unwrap().len();
        let body = json!({"steps":[
            {"id":"all","op":"query","resource":file,"count":true},
            {"id":"bad","op":"query","resource":file,"where":["status >= 500"],"count":true,"if_version_ref":"all"},
            {"id":"web","op":"query","resource":file,"where":["status >= 500","service = web"],"count":true},
            {"id":"hits","op":"search","resource":file,"contains":"web","count":true},
            {"id":"code","op":"search","resource":file,"contains":"503","count":true},
            {"id":"header","op":"search","resource":file,"sheet":"Services","contains":"error_rate","count":true}
        ],"return":["web","hits","code","header"],"max_scan_bytes":len*6});
        let args = body.as_object().unwrap();
        let plan = Plan::parse(args.clone(), &scope, &OPS).unwrap();
        let scan = plan.scan.clone();
        LOADED.set(0);
        let (out, exit) = run(plan, &scope, Budget::new(args)).reply;
        assert_eq!(exit, 0);
        assert_eq!(LOADED.get(), len * 3);
        assert_eq!(scan.remaining(), 0);
        let out: Value = serde_json::from_str(out.as_ref().unwrap().as_json()).unwrap();
        for (id, n) in [("web", 1), ("hits", 4), ("code", 6), ("header", 1)] {
            assert_eq!(out["results"][id]["count"], n);
        }
    }

    #[test]
    fn repeated_searches_count_physical_lines_in_one_pass() {
        let dir = tempfile::tempdir_in(
            std::env::var_os("TEST_TMPDIR")
                .map(std::path::PathBuf::from)
                .unwrap_or_else(std::env::temp_dir),
        )
        .unwrap();
        let scope = Scope::open(dir.path(), false, None).unwrap();
        let data = format!(
            "\u{feff}ERROR ERROR\r\n{}WARN ERROR\nWARN\nERR",
            "x".repeat(BLOCK + 37)
        );
        std::fs::write(dir.path().join("app.log"), &data).unwrap();
        let terms = ["ERR", "WARN", "ERROR", "WARN", "x", "none", "\u{feff}"];
        let steps: Vec<_> = terms.iter().enumerate().map(|(i,term)| {
            json!({"id":format!("k{i}"),"op":"search","resource":"app.log","contains":term,"count":true})
        }).collect();
        let ids: Vec<_> = steps.iter().map(|v| &v["id"]).collect();
        let bytes = data.len() as u64;
        let args = json!({"steps":steps,"return":ids,"max_scan_bytes":bytes * steps.len() as u64});
        let args = args.as_object().unwrap();
        let plan = Plan::parse(args.clone(), &scope, &OPS).unwrap();
        let scan = plan.scan.clone();
        LOADED.set(0);
        let (out, exit) = run(plan, &scope, Budget::new(args)).reply;
        assert_eq!(exit, 0);
        let out: Value = serde_json::from_str(&out.unwrap().into_json()).unwrap();
        for (i, n) in [3, 2, 2, 2, 1, 0, 0].into_iter().enumerate() {
            assert_eq!(out["results"][format!("k{i}")]["count"], n);
        }
        assert_eq!(scan.remaining(), 0);
        assert_eq!(LOADED.get(), bytes);
    }

    #[test]
    fn independent_large_counts_use_workers_without_stealing_scan_allowance() {
        if std::thread::available_parallelism().map_or(true, |n| n.get() < 2) {
            return;
        }
        let dir = tempfile::tempdir_in(
            std::env::var_os("TEST_TMPDIR")
                .map(std::path::PathBuf::from)
                .unwrap_or_else(std::env::temp_dir),
        )
        .unwrap();
        let scope = Scope::open(dir.path(), false, None).unwrap();
        let data = b"ERR ERR\nOK     \n".repeat(131072);
        let steps: Vec<_> = (0..4).map(|i| {
            let name = format!("s{i}.log");
            std::fs::write(dir.path().join(&name), &data).unwrap();
            json!({"id":format!("n{i}"),"op":"search","resource":name,"contains":"ERR","count":true})
        }).collect();
        let limit = data.len() as u64 * steps.len() as u64;
        let body = json!({"steps":steps,"max_scan_bytes":limit,"return":["n0","n1","n2","n3"]});
        let args = body.as_object().unwrap();
        let plan = Plan::parse(args.clone(), &scope, &OPS).unwrap();
        let scan = plan.scan.clone();
        LOADED.set(0);
        let (out, exit) = run(plan, &scope, Budget::new(args)).reply;
        assert_eq!(exit, 0);
        let out: Value = serde_json::from_str(&out.unwrap().into_json()).unwrap();
        for step in steps {
            assert_eq!(
                out["results"][step["id"].as_str().unwrap()]["count"],
                131072
            );
        }
        assert_eq!(scan.remaining(), 0);
        assert!(LOADED.get() < limit, "all bytes read on the calling thread");
    }
}
