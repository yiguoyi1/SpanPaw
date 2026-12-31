//! A small window of independent, read-only counts. Its total fits the
//! remaining logical scan budget before any worker starts. Workers cannot
//! publish files, follow references or consume another step's allowance.
use super::{same_path, Action, Step};
use crate::{
    contract::Op,
    error::{Fault, Result},
    scope::{change_time, Scope},
    source::{Input, Resource, Scan, BLOCK, SCAN_BLOCK},
    spans::SpanSet,
};
use std::{collections::VecDeque, thread};

// Bound speculative reads even with a generous caller-supplied scan cap.
const WINDOW: u64 = 64 << 20;

fn independent(step: &Step) -> bool {
    if !matches!(
        step.action,
        Action::Count {
            logical: None,
            expected: None
        }
    ) || step.guard.is_some()
    {
        return false;
    }
    let Some(bytes) = step.size_hint else {
        return false;
    };
    match step.req.op {
        Op::Search => bytes >= SCAN_BLOCK as u64,
        Op::Query => {
            // Avoid nested JSONL worker groups and whole JSON documents.
            let req = &step.req;
            let kind = req
                .s("as")
                .or_else(|| req.resource().rsplit_once('.').map(|p| p.1));
            bytes >= BLOCK as u64
                && req.s("array").is_none()
                && match kind {
                    Some("csv" | "tsv") => true,
                    Some("jsonl" | "ndjson") => bytes < crate::query::JSONL_WINDOW as u64,
                    _ => false,
                }
        }
        _ => false,
    }
}

fn prefix(steps: &[Step], remaining: u64) -> &[Step] {
    let mut left = remaining.min(WINDOW);
    let mut n = 0;
    for (i, step) in steps.iter().enumerate() {
        if !independent(step) {
            break;
        }
        let Some(after) = left.checked_sub(step.size_hint.unwrap()) else {
            break;
        };
        let same = |other: &Step| same_path(step.req.resource(), other.req.resource());
        // Leave a repeated input to the single-pass reader.
        if steps[..i].iter().any(same) || steps.get(i + 1).is_some_and(same) {
            break;
        }
        left = after;
        n += 1;
    }
    // With only two files a worker cannot amortize startup across a
    // second task. Keep smaller pairs on the calling thread.
    if n == 2
        && steps[..n].iter().any(|s| {
            let min = if s.req.op == Op::Search {
                1 << 20
            } else {
                SCAN_BLOCK as u64
            };
            s.size_hint.unwrap() < min
        })
    {
        return &[];
    }
    &steps[..n]
}

pub(super) struct Verified {
    pub version: String,
    pub count: u64,
    pub bytes: u64,
}

fn count(step: &Step, input: &mut Input, scope: &Scope) -> Result<Verified> {
    // Preflight metadata is only a scheduling hint. A resized file cannot
    // make a worker read more than its reserved share.
    if input.len != step.size_hint {
        return Err(Fault::conflict());
    }
    let changed = input.file().and_then(change_time);
    let set = SpanSet::select(&step.req, input, None, None, None)?;
    set.verify(input, scope)?;
    if changed != input.file().and_then(change_time) {
        return Err(Fault::conflict());
    }
    Ok(Verified {
        version: set.version,
        bytes: input.len.expect("regular file"),
        count: set.count,
    })
}

fn chunk(steps: &[Step], scope: &Scope) -> Vec<Result<Verified>> {
    let mut results = Vec::with_capacity(steps.len());
    for step in steps {
        let req = &step.req;
        let task = || {
            let cap = if req.op == Op::Search {
                BLOCK
            } else {
                SCAN_BLOCK
            };
            let mut input = Resource::resolve(scope, req.resource())?.buffered(
                Scan::new(step.size_hint),
                req.encoding,
                cap,
            )?;
            count(step, &mut input, scope)
        };
        results.push(task());
        if results.last().is_some_and(Result::is_err) {
            break;
        }
    }
    results
}

pub(super) fn prepare(
    rest: &[Step],
    scope: &Scope,
    scan: &Scan,
    pending: &mut VecDeque<Result<Verified>>,
) {
    let steps = prefix(rest, scan.remaining());
    if steps.len() < 2 || scope.is_worker() {
        return;
    }
    let cap = if steps.iter().any(|s| s.req.op == Op::Query) {
        4
    } else {
        crate::batch::count_workers(steps.len())
    };
    let workers = thread::available_parallelism().map_or(1, |n| n.get().min(cap));
    if workers < 2 {
        return;
    }
    thread::scope(|pool| {
        let mut lanes = steps.chunks(steps.len().div_ceil(workers));
        let local = lanes.next().expect("nonempty window");
        let mut jobs = Vec::with_capacity(workers - 1);
        for group in lanes {
            let isolated = scope.for_batch_worker();
            let job = thread::Builder::new().spawn_scoped(pool, move || chunk(group, &isolated));
            jobs.push((group, job));
        }
        pending.extend(chunk(local, scope));
        for (group, job) in jobs {
            // No thread was started on spawn failure. Do its work locally.
            let results = match job {
                Ok(handle) => handle.join().unwrap_or_else(|_| {
                    vec![Err(std::io::Error::other("Read worker interrupted").into())]
                }),
                Err(_) if pending.back().is_some_and(Result::is_ok) => chunk(group, scope),
                Err(_) => continue,
            };
            pending.extend(results);
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{contract::OPS, pipeline::plan::Plan, source::LOADED};
    use serde_json::json;

    #[test]
    fn parallel_window_excludes_guards_and_rechecks_preflight_sizes() {
        let tmp = tempfile::tempdir_in(
            std::env::var_os("TEST_TMPDIR")
                .map(std::path::PathBuf::from)
                .unwrap_or_else(std::env::temp_dir),
        )
        .unwrap();
        let scope = Scope::open(tmp.path(), false, None).unwrap();
        let bytes = 1 << 20;
        let steps:Vec<_> = (0..4).map(|i| {
            let name = format!("data{i}");
            std::fs::File::create(tmp.path().join(&name)).unwrap().set_len(bytes).unwrap();
            json!({"id":format!("s{i}"),"op":"search","resource":name,"count":true,"contains":"x"})
        }).collect();
        let parse = |v: serde_json::Value| {
            Plan::parse(v.as_object().unwrap().clone(), &scope, &OPS).unwrap()
        };
        let body = json!({"steps":steps});
        let plan = parse(body.clone());
        assert_eq!(prefix(&plan.steps, 4 * bytes).len(), 4);
        assert_eq!(prefix(&plan.steps, 3 * bytes - 1).len(), 2);
        for (key, value) in [("if_version", json!("pin")), ("expect_count", json!(1))] {
            let mut altered = body.clone();
            altered["steps"][2][key] = value;
            assert_eq!(prefix(&parse(altered).steps, 4 * bytes).len(), 2);
        }
        let mut repeated = body;
        repeated["steps"][3]["resource"] = json!("./data2");
        assert_eq!(prefix(&parse(repeated).steps, 4 * bytes).len(), 2);
        std::fs::File::create(tmp.path().join("data0"))
            .unwrap()
            .set_len(bytes + 1)
            .unwrap();
        LOADED.set(0);
        let results = chunk(&plan.steps, &scope);
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].as_ref().err().unwrap().code, "VERSION_CONFLICT");
        assert_eq!(LOADED.get(), 0);
    }
}
