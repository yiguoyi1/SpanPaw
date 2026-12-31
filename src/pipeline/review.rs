//! One review for independent edits. Recompute every content-bound plan
//! before the first write. Installation still uses the ordinary step guards,
//! journal, receipt reservation and full readback, in caller order.
use super::{
    plan::{self, Action, Plan},
    rejected, rejected_at, run,
};
use crate::{
    budget::{Budget, MAX_BYTES},
    error::Fault,
    receipt::Execution,
    scope::{self, Scope},
    transfer::edit,
};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

pub(super) struct Review {
    key: Option<String>,
    summary: bool,
}

pub(super) enum Detail {
    Full,
    Compact { keep_encoding: bool },
    Summary,
}

impl Detail {
    /// Apply exactly the same projection to budget reservations and replies.
    /// The journal always records the original facts before this projection.
    pub(super) fn project(&self, fields: &mut Map<String, Value>) {
        match self {
            Self::Full => {}
            Self::Compact { keep_encoding } => {
                if !keep_encoding {
                    fields.remove("encoding");
                }
                for key in ["mode", "previous_bytes", "previous_version"] {
                    fields.remove(key);
                }
            }
            Self::Summary => fields.retain(|k, _| {
                matches!(
                    k.as_str(),
                    "resource"
                        | "change_count"
                        | "version"
                        | "verified"
                        | "backup"
                        | "backup_version"
                )
            }),
        }
    }
}

pub(super) fn normalize(args: &mut Map<String, Value>) -> Result<Option<Review>, plan::Rejection> {
    let key = match (args.remove("dry_run"), args.remove("if_plan")) {
        (None, None) => return Ok(None),
        (Some(Value::Bool(true)), None) => None,
        (None, Some(Value::String(s))) if !s.is_empty() => Some(s),
        _ => {
            return Err(
                Fault::arg("Choose top-level dry_run:true or the reviewed group if_plan.").into(),
            )
        }
    };
    let summary = match args.remove("summary") {
        None => false,
        Some(Value::Bool(value)) => value,
        _ => return Err(Fault::arg("Expected true or false for summary.").into()),
    };
    if args.contains_key("return") {
        return Err(Fault::arg("Group review returns every edit. Omit return.").into());
    }
    let raw = args
        .get_mut("steps")
        .and_then(Value::as_array_mut)
        .filter(|v| (1..=plan::MAX_STEPS).contains(&v.len()))
        .ok_or_else(|| Fault::arg("Use 1 to 16 independent edits."))?;
    for step in raw.iter() {
        // Group-only validation runs before Plan::parse checks the step ids.
        // Attribute a failure only when that id is valid and unambiguous.
        let reject = |message: &str| plan::Rejection {
            error: Box::new(Fault::arg(message)),
            failed: step["id"]
                .as_str()
                .filter(|id| {
                    plan::valid_step_id(id) && raw.iter().filter(|s| s["id"] == *id).count() == 1
                })
                .map(str::to_owned),
        };
        if step["op"] != "edit"
            || ["dry_run", "if_plan", "verify"]
                .iter()
                .any(|k| step.get(k).is_some())
        {
            return Err(reject(
                "Group review takes edit steps only. Omit step dry_run, if_plan and verify.",
            ));
        }
        if summary && step["show_changes"] == true {
            return Err(reject("Choose summary or show_changes, not both."));
        }
    }
    let mut ids = Vec::with_capacity(raw.len());
    for step in raw {
        step["dry_run"] = true.into();
        ids.push(step["id"].clone());
    }
    args.insert("return".into(), Value::Array(ids));
    Ok(Some(Review { key, summary }))
}

pub(super) fn execute(mode: Review, mut plan: Plan, scope: &Scope, budget: Budget) -> Execution {
    let mut binding = Sha256::new().chain_update(b"SpanPaw/EditGroup/v1\0");
    let mut results = Map::new();
    let available = plan.scan.remaining();
    let mut commit_scan = 0u64;
    let applying = mode.key.is_some();
    let mut group = edit::Group::new(applying);
    // The caller's budget covers the final projection, not hidden samples.
    let preview_budget = if applying || mode.summary {
        Budget {
            bytes: MAX_BYTES,
            tokens: None,
        }
    } else {
        budget
    };

    for step in &mut plan.steps {
        let Action::Edit { scan, detail } = &mut step.action else {
            return rejected_at(
                budget,
                Fault::arg("Group review takes edit steps only."),
                Some(&step.id),
            );
        };
        if plan.compact {
            step.req.args.insert("compact".into(), true.into());
        }
        let (mut summary, commit) =
            match group.preview(&step.req, scope, preview_budget, &plan.scan, *scan) {
                Ok(pair) => pair,
                Err(err) => return rejected_at(budget, err, Some(&step.id)),
            };
        let proof = summary["plan"].take();
        commit_scan = commit_scan.saturating_add(commit);
        // Preview-only presentation does not change the approved edit.
        step.req.args.remove("show_changes");
        // The final result should identify every file, even in a compact review.
        step.req.args.remove("compact");
        serde_json::to_writer(
            &mut binding,
            &(&step.id, scope::tag(step.req.binding()), &proof),
        )
        .expect("plan binding");
        if applying {
            *detail = if mode.summary {
                Detail::Summary
            } else if plan.compact {
                Detail::Compact {
                    keep_encoding: step.req.encoding.is_some(),
                }
            } else {
                Detail::Full
            };
            step.req.args.remove("dry_run");
            step.req.args.insert("if_plan".into(), proof);
            step.req.args.insert("verify".into(), true.into());
        } else {
            let fields = summary.as_object_mut().expect("preview object");
            for key in ["v", "op", "state", "plan", "dry_run"] {
                fields.remove(key);
            }
            if mode.summary {
                fields.retain(|k, _| {
                    matches!(k.as_str(), "changed" | "change_count" | "planned_backup")
                });
            } else if plan.compact {
                // The envelope already guarantees that no file was published.
                if step.req.encoding.is_none() {
                    fields.remove("encoding");
                }
                for key in ["committed", "bytes_written", "mode"] {
                    fields.remove(key);
                }
            }
            fields.insert("resource".into(), step.req.resource().into());
            results.insert(step.id.clone(), summary);
        }
    }
    let key = scope::tag(binding.finalize());
    match mode.key {
        None => {
            let total = commit_scan.saturating_add(available - plan.scan.remaining());
            let body = json!({"v":1,"op":"pipeline","state":"done","dry_run":true,
                "completed":plan.steps.len(),"committed":[],"results":results,
                "plan":key,"apply_scan_bytes":total});
            match budget.pack(body) {
                Ok(payload) => Execution::plain((Some(payload), 0)),
                Err(err) => rejected(budget, err),
            }
        }
        Some(expected) => {
            if expected != key {
                return rejected(
                    budget,
                    Fault::new(
                        "PLAN_CONFLICT",
                        "Group inputs or edits differ from the preview. Preview the group again.",
                        4,
                    ),
                );
            }
            if commit_scan > plan.scan.remaining() {
                return rejected(budget, Fault::scan());
            }
            plan.reviewed = Some(Box::new(group));
            run::run(plan, scope, budget)
        }
    }
}
