//! Overlap only the independent flushes. Retain the usual per-file
//! approval, receipt reservation, final locked digest, install and readback.
use super::{Budget, Destination, Fault, Group, Request, Result, Scan, Scope, Value};
use crate::transfer::publish::Stage;
use std::{collections::VecDeque, path::Path, thread};

const WIDTH: usize = 8;
pub(super) const MAX_FILE: u64 = 128 * 1024;

pub(crate) struct Prepared<'a> {
    dst: Destination<'a>,
    out: Stage,
    receipt: Value,
}

impl Prepared<'_> {
    pub(crate) fn finish(self, accept: &dyn Fn(&Value) -> Result<()>) -> Result<Value> {
        self.dst.finish_checked(
            self.out,
            self.receipt,
            Budget {
                bytes: crate::budget::MAX_BYTES,
                tokens: None,
            },
            || Ok(()),
            accept,
        )
    }
}

impl Group {
    fn eligible(&self, req: &Request) -> bool {
        req.s("backup").is_none()
            && req.s("output").is_none()
            && req.args.contains_key("verify")
            && !req.args.contains_key("dry_run")
            && req
                .s("if_plan")
                .and_then(|key| self.pending.get(key))
                .is_some_and(|p| p.small)
    }

    /// Stop collecting at the first ineligible step. A volume without
    /// cancelable delete-on-close falls back before the first content read.
    pub(crate) fn window<'a>(
        &mut self,
        jobs: impl Iterator<Item = &'a Request>,
        scope: &'a Scope,
        scan: &Scan,
    ) -> VecDeque<Result<Prepared<'a>>> {
        if !self.applying || scope.recording.is_some() {
            return VecDeque::new();
        }
        let mut jobs = jobs.take(WIDTH).take_while(|r| self.eligible(r)).peekable();
        let Some(first) = jobs.peek() else {
            return VecDeque::new();
        };
        let dir = Path::new(first.resource()).parent();
        let group: Vec<_> = jobs
            .take_while(|r| Path::new(r.resource()).parent() == dir)
            .collect();
        if group.len() < 2 {
            return VecDeque::new();
        }
        let mut ready = Vec::with_capacity(group.len());
        let mut failure = None;
        for req in group {
            let Ok(mut dst) = Destination::open(req, scope, true) else {
                break;
            };
            let Some(p) = req.s("if_plan").and_then(|k| self.pending.get(k)) else {
                break;
            };
            let Ok(mut out) = dst.guarded(p.resolved.size) else {
                break;
            };
            let item = (|| -> Result<_> {
                let stamp = dst.original_stamp()?;
                let (resolved, receipt) = self.take(req, stamp)?.ok_or_else(Fault::conflict)?;
                // As in run_checked, charge the staging pass, locked source
                // recheck and full verification of this exact output.
                scan.charge(stamp.len.saturating_mul(2).saturating_add(resolved.size))?;
                let (file, len) = dst.original()?;
                out.source_digest =
                    resolved
                        .patches
                        .apply(file, len, &mut out, Some(Stage::plan_digest))?;
                Ok(Prepared { dst, out, receipt })
            })();
            match item {
                Ok(p) => ready.push(p),
                Err(e) => {
                    failure = Some(Err(e));
                    break;
                }
            }
        }
        let mut queue = flush(ready);
        queue.extend(failure);
        queue
    }
}

fn flush(mut ready: Vec<Prepared<'_>>) -> VecDeque<Result<Prepared<'_>>> {
    let Some((first, rest)) = ready.split_first_mut() else {
        return VecDeque::new();
    };
    // Each worker owns only its stage, never the source or destination.
    // A thread creation failure moves that sync back to the calling thread.
    let results = thread::scope(|scope| {
        let workers = rest
            .iter_mut()
            .map(|item| {
                let out = &mut item.out;
                thread::Builder::new().spawn_scoped(scope, move || out.sync_guarded())
            })
            .collect::<Vec<_>>();
        let mut results = Vec::with_capacity(1 + workers.len());
        results.push(Some(first.out.sync_guarded()));
        for worker in workers {
            results.push(
                worker
                    .ok()
                    .map(|h| h.join().unwrap_or_else(|_| Err(Fault::conflict()))),
            );
        }
        results
    });
    ready
        .into_iter()
        .zip(results)
        .map(|(mut item, done)| {
            done.unwrap_or_else(|| item.out.sync_guarded())?;
            Ok(item)
        })
        .collect()
}
