//! Transient selector results for one approved group. Neither a file handle
//! nor a resolved edit survives the request. The existing plan check still
//! hashes both the source and the staged output immediately before publishing.
use super::{Budget, Destination, EditScan, Fault, Request, Resolved, Result, Scan, Scope, Value};
use crate::scope::Stamp;
use std::collections::{HashMap, HashSet};

// Charge every inserted byte, even if several patches share an Rc. Keep the
// patch vector and per-allocation overhead inside the same request allowance.
const MAX_RETAINED: usize = 1024 * 1024;

#[cfg(windows)]
mod window;

struct Pending {
    #[cfg(windows)]
    small: bool,
    version: String,
    resolved: Resolved,
    receipt: Value,
}

pub(crate) struct Group {
    applying: bool,
    remaining: usize,
    identities: HashSet<[u8; 16]>,
    backups: Vec<String>,
    pending: HashMap<String, Pending>,
}

impl Group {
    pub(crate) fn new(applying: bool) -> Self {
        Self {
            applying,
            remaining: MAX_RETAINED,
            identities: HashSet::new(),
            backups: Vec::new(),
            pending: HashMap::new(),
        }
    }

    fn check(&mut self, req: &Request, scope: &Scope, stamp: &Stamp) -> Result<()> {
        if !self.identities.insert(stamp.file_id()) {
            return Err(Fault::arg(
                "Edit each original once. Combine changes to one file in edits.",
            ));
        }
        if let Some(name) = req.s("backup") {
            let path = scope.relative(&scope.resolve(name, true)?)?;
            for other in &self.backups {
                if scope.output_conflict(&path, other)? {
                    return Err(Fault::arg("Use distinct backup paths."));
                }
            }
            self.backups.push(path);
        }
        Ok(())
    }

    fn reserve(&mut self, cost: EditScan, resolved: &Resolved) -> bool {
        if matches!(cost, EditScan::ByteRanges { .. }) {
            return false;
        }
        let items = &resolved.patches.items;
        let size = items.capacity() * std::mem::size_of::<super::Patch>()
            + items
                .iter()
                .map(|p| p.data.len() + 2 * std::mem::size_of::<usize>())
                .sum::<usize>();
        let Some(rest) = self.remaining.checked_sub(size) else {
            return false;
        };
        self.remaining = rest;
        true
    }

    /// Recompute the proof on the live original even on approval. Preview
    /// accounts for exactly the same subset without retaining any edits.
    pub(crate) fn preview(
        &mut self,
        req: &Request,
        scope: &Scope,
        budget: Budget,
        scan: &Scan,
        cost: EditScan,
    ) -> Result<(Value, u64)> {
        if !req.args.contains_key("dry_run") {
            return Err(Fault::arg("Group preflight requires a preview."));
        }
        let mut dst = Destination::open(req, scope, true)?;
        let stamp = dst.original_stamp()?;
        self.check(req, scope, stamp)?;
        let len = stamp.len;
        scan.charge(cost.charge(len, false))?;
        let (mut resolved, receipt) = Resolved::locate(req, scope, &mut dst, Some(len))?;
        let reuse = self.reserve(cost, &resolved);
        let commit = cost.commit_charge(len, reuse).saturating_add(resolved.size);
        // Presentation-only samples must neither survive nor appear in the
        // eventual commit receipt. Retain the normal format/encoding facts.
        let retained = (self.applying && reuse).then(|| {
            let mut fields = receipt.as_object().expect("edit receipt").clone();
            for key in ["spans", "changes", "changes_omitted"] {
                fields.remove(key);
            }
            Value::Object(fields)
        });
        let summary = resolved.apply(req, dst, receipt, budget, &|_| Ok(()))?;
        if let Some(receipt) = retained {
            for patch in &mut resolved.patches.items {
                patch.preview = None;
            }
            let key = summary["plan"].as_str().ok_or_else(Fault::conflict)?;
            let version = summary["previous_version"]
                .as_str()
                .ok_or_else(Fault::conflict)?;
            self.pending.insert(
                key.to_owned(),
                Pending {
                    #[cfg(windows)]
                    small: summary["changed"] == true
                        && len <= window::MAX_FILE
                        && resolved.size <= window::MAX_FILE,
                    version: version.to_owned(),
                    resolved,
                    receipt,
                },
            );
        }
        Ok((summary, commit))
    }

    /// The key is the per-file proof reconstructed during this call. The
    /// caller reopens the exact target, verifies this stamp, stages, checks
    /// both content digests under if_plan, and performs the usual readback.
    pub(super) fn take(
        &mut self,
        req: &Request,
        stamp: &Stamp,
    ) -> Result<Option<(Resolved, Value)>> {
        let proof = req.s("if_plan").ok_or_else(Fault::conflict)?;
        let Some(pending) = self.pending.remove(proof) else {
            return Ok(None);
        };
        if pending.receipt["resource"] != req.resource() || pending.version != stamp.version() {
            return Err(Fault::conflict());
        }
        Ok(Some((pending.resolved, pending.receipt)))
    }
}

#[cfg(all(test, windows))]
mod window_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        contract::Op,
        scope,
        transfer::edit::{self, Pipeline},
    };
    use serde_json::json;
    use std::fs;

    #[test]
    fn same_stamp_different_content_cannot_reuse_a_reviewed_patch() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("service.cfg");
        let scope = Scope::open(d.path(), false, None).unwrap();
        fs::write(&path, "zone=before\n").unwrap();
        let args = json!({"resource":"service.cfg","old":"before","new":"after",
                          "backup":"safety.bak","dry_run":true,"show_changes":true});
        let mut req = Request::parse(Op::Edit, args.as_object().unwrap().clone(), false).unwrap();
        let cost = edit::validate_pipeline(&req, false).unwrap();
        let budget = Budget::new(&req.args);
        let scan = Scan::new(None);
        let mut group = Group::new(true);
        let (p, charge) = group.preview(&req, &scope, budget, &scan, cost).unwrap();
        let key = p["plan"].as_str().unwrap();
        assert_eq!(charge, 12 * 2 + 11);
        let entry = &group.pending[key];
        assert_eq!(entry.resolved.patches.items.len(), 1);
        assert!(entry.resolved.patches.items[0].preview.is_none());
        assert!(entry.receipt.get("changes").is_none());
        // Changing just the bytes inside the replacement would produce the
        // same staged result. The digest of the original must still reject it.
        let modified = path.metadata().unwrap().modified().unwrap();
        fs::write(&path, "zone=secret\n").unwrap();
        fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(modified)
            .unwrap();
        assert_eq!(
            scope::version(&fs::File::open(&path).unwrap()).unwrap(),
            entry.version
        );
        req.args.remove("dry_run");
        req.args.remove("show_changes");
        req.args.insert("if_plan".into(), key.into());
        req.args.insert("verify".into(), true.into());
        let error = edit::run_checked(
            &req,
            &scope,
            budget,
            Some(Pipeline {
                scan: &scan,
                cost,
                group: Some(&mut group),
            }),
            &|_| Ok(()),
        )
        .unwrap_err();
        assert_eq!(error.code, "PLAN_CONFLICT");
        assert!(group.pending.is_empty());
        assert_eq!(fs::read(&path).unwrap(), b"zone=secret\n");
        assert_eq!(fs::read_dir(d.path()).unwrap().count(), 1);
    }
}
