//! Independent files are opened and verified by their readers. Shared scans
//! recheck the source at each reuse. Both deliver counts in plan order.
mod parallel;

use super::plan::{same_path, Action, Guard, Step, Version};
use crate::{
    contract::Op,
    error::{Fault, Result},
    query::Records,
    scope::{change_time, Scope},
    source::{Input, Scan},
};
use serde_json::Value;
use std::collections::VecDeque;

struct Ready {
    version: String,
    changed: Option<(i64, i64)>,
    count: Result<u64>,
    coverage: Value,
}

#[derive(Default)]
pub(super) struct Counts {
    shared: VecDeque<Ready>,
    verified: VecDeque<Result<parallel::Verified>>,
}

// A count within this group can supply a version but no inherited output
// layout. Other links stay on the normal reopen path. The executor still
// checks each guard before consuming its result.
fn plain(step: &Step, base: usize, stamp: Option<&str>) -> bool {
    matches!(step.action, Action::Count { .. })
        // These requests acquire their effective dialect only in execute().
        && step.layout_from.is_none()
        && match &step.guard {
            None => true,
            Some(Guard::File(Version::Step(i))) => *i >= base,
            Some(Guard::File(Version::Literal(value))) => Some(value.as_str()) == stamp,
            Some(Guard::File(Version::Backup(_)) | Guard::Member(_)) => false,
        }
}

impl Counts {
    /// The worker already opened the path, checked the handle and verified
    /// the name after EOF. This is the completed result, never a new input.
    pub(super) fn independent(
        &mut self,
        rest: &[Step],
        scope: &Scope,
        scan: &Scan,
    ) -> Result<Option<(String, u64)>> {
        if !self.shared.is_empty() {
            return Ok(None);
        }
        if self.verified.is_empty() && rest.len() > 1 {
            parallel::prepare(rest, scope, scan, &mut self.verified);
        }
        let Some(ready) = self.verified.pop_front().transpose()? else {
            return Ok(None);
        };
        scan.charge(ready.bytes)?;
        Ok(Some((ready.version, ready.count)))
    }

    pub(super) fn shared(
        &mut self,
        base: usize,
        rest: &[Step],
        input: &mut Input,
        scope: &Scope,
        scan: &Scan,
    ) -> Result<Option<(u64, Value)>> {
        if let Some(ready) = self.shared.pop_front() {
            if input.version.as_ref() != Some(&ready.version)
                || ready.changed != input.file().and_then(change_time)
            {
                return Err(Fault::conflict());
            }
            scan.charge(input.len.ok_or_else(Fault::denied)?)?;
            input.verify(scope)?;
            // Errors such as a missing field are also facts about this version.
            return ready.count.map(|n| Some((n, ready.coverage)));
        }
        let eligible = |s: &Step| plain(s, base, input.version.as_deref());
        let worksheet = rest[0].logical() == Some(super::logical::Logical::Worksheet);
        if !worksheet && (rest.len() < 2 || !eligible(&rest[0]) || !eligible(&rest[1])) {
            return Ok(None);
        }
        let first = &rest[0].req;
        let size = input.len.ok_or_else(Fault::denied)?;
        let mut filters = 0;
        let mut requests = Vec::new();
        // A receipt reservation can already have paid for the first book.
        let allowance = scan.remaining().saturating_add(input.buffered_bytes());
        if worksheet && size > allowance {
            return Err(Fault::scan());
        }
        for step in rest {
            let req = &step.req;
            if (!eligible(step) && !requests.is_empty())
                || step.logical() != rest[0].logical()
                || step.member().is_some()
                || req.s("sheet") != first.s("sheet")
                || req.op != first.op
                || !same_path(first.resource(), req.resource())
                || first.encoding != req.encoding
                || [
                    "as",
                    "delimiter",
                    "no_header",
                    "bom_as_data",
                    "pointers",
                    "array",
                ]
                .iter()
                .any(|k| first.args.get(*k) != req.args.get(*k))
                || size.saturating_mul(requests.len() as u64 + 1) > allowance
            {
                break;
            }
            filters += req
                .args
                .get("where")
                .and_then(|v| v.as_array())
                .map_or(0, Vec::len);
            if filters > u64::BITS as usize && !requests.is_empty() {
                break;
            }
            requests.push(req);
        }
        if !worksheet && requests.len() < 2 {
            return Ok(None);
        }
        let changed = input.file().and_then(change_time);
        let mut coverage = Value::Null;
        let counts = if worksheet {
            let result = crate::office::sheet_counts(&requests, input)?;
            coverage = result.coverage;
            result.totals
        } else if first.op == Op::Search {
            let terms: Vec<_> = requests
                .iter()
                .map(|r| r.s("contains").expect("validated search"))
                .collect();
            let Some(totals) = crate::line_scan::counts(input, &terms)? else {
                return Ok(None);
            };
            totals.into_iter().map(Ok).collect()
        } else {
            let kind = input.format(first.resource(), first)?;
            if !matches!(kind, "jsonl" | "json" | "csv" | "tsv") {
                return Ok(None);
            }
            Records::counts(input, kind, &requests)?
        };
        let mut counts = counts.into_iter();
        let first_count = counts.next().expect("nonempty count group")?;
        input.verify(scope)?;
        if changed != input.file().and_then(change_time) {
            return Err(Fault::conflict());
        }
        let version = input.version.as_ref().ok_or_else(Fault::denied)?;
        self.shared
            .extend(counts.zip(&rest[1..]).map(|(count, step)| Ready {
                version: version.clone(),
                changed,
                count,
                coverage: if step.selected {
                    coverage.clone()
                } else {
                    Value::Null
                },
            }));
        Ok(Some((first_count, coverage)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{contract::OPS, pipeline::plan::Plan};
    use serde_json::json;

    #[test]
    fn recheck_the_file_before_reporting_a_deferred_field_error() {
        let tmp = tempfile::tempdir_in(
            std::env::var_os("TEST_TMPDIR")
                .map(std::path::PathBuf::from)
                .unwrap_or_else(std::env::temp_dir),
        )
        .unwrap();
        let scope = Scope::open(tmp.path(), false, None).unwrap();
        let file = tmp.path().join("rows.jsonl");
        let args = json!({"steps":[
            {"id":"all","op":"query","resource":"rows.jsonl","count":true},
            {"id":"match","op":"query","resource":"rows.jsonl","count":true,"where":["b = 1"]}
        ]});
        for changed in [false, true] {
            std::fs::write(&file, b"{\"a\":1}\n").unwrap();
            let plan = Plan::parse(args.as_object().unwrap().clone(), &scope, &OPS).unwrap();
            let mut counts = Counts::default();
            let mut step = |i| {
                let mut input = Input::open(&scope, "rows.jsonl", plan.scan.clone(), None)?;
                counts.shared(i, &plan.steps[i..], &mut input, &scope, &plan.scan)
            };
            assert_eq!(step(0).unwrap(), Some((1, Value::Null)));
            if changed {
                std::fs::write(&file, b"{\"a\":1,\"b\":1}\n").unwrap();
            }
            let expected = if changed {
                "VERSION_CONFLICT"
            } else {
                "FIELD_NOT_FOUND"
            };
            assert_eq!(step(1).unwrap_err().code, expected);
        }
    }
}
