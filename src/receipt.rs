//! Optional, local at-most-once dispatch. The client chooses a key before
//! sending a mutation. The store belongs to the operator, never to a plan.
mod journal;
mod outcome;
mod proof;
mod transport;
use crate::{
    budget::{Budget, Reply},
    error::{Fault, Result},
    scope::Scope,
};
pub(crate) use journal::Ticket;
use journal::{Claim, Event, History, Operation};
pub(crate) use outcome::{Execution, FileFacts, Outcome};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
pub(crate) use transport::{arguments, cli, command, describe, directory, status_cli};

type Args = Map<String, Value>;
pub(crate) struct Store {
    dir: Scope,
}

fn digest(data: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(data))
}

fn validate_key(key: &str) -> Result<()> {
    if !(1..=96).contains(&key.len())
        || !key.as_bytes()[0].is_ascii_alphanumeric()
        || !key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    {
        return Err(Fault::arg("Use a key of 1-96 ASCII letters, digits, dots, underscores or hyphens. Start with a letter or digit."));
    }
    Ok(())
}

fn validate(op: &str, args: &Args) -> Result<()> {
    let eligible = |a: &Args| {
        !a.get("dry_run").is_some_and(|v| v == true)
            && !["resource", "from", "output"]
                .iter()
                .any(|k| a.get(*k).is_some_and(|v| v == "-"))
            && !a.get("kind").is_some_and(|v| v == "directory")
    };
    let valid = match op {
        "write" | "edit" => eligible(args),
        "pipeline" => {
            let mut writes = false;
            let ok = args
                .get("steps")
                .and_then(Value::as_array)
                .is_some_and(|steps| {
                    steps.iter().all(|v| {
                        let mutation = matches!(v["op"].as_str(), Some("write" | "edit"));
                        writes |= mutation;
                        !mutation || v.as_object().is_some_and(eligible)
                    })
                });
            ok && writes && !args.contains_key("dry_run")
        }
        _ => false,
    };
    if !valid {
        return Err(Fault::arg("Keyed requests require a file write or edit. Omit previews, raw streams and directories."));
    }
    Ok(())
}

// Identical output bytes may need different decoding. Preview and recovery
// must agree on these settings without storing the first field or its path.
pub(crate) fn reopen_settings(result: &Value) -> Args {
    let mut settings = Args::new();
    if result["header"].is_boolean() && matches!(result["format"].as_str(), Some("csv" | "tsv")) {
        for key in ["bom_as_data", "header", "format", "delimiter", "encoding"] {
            if let Some(value) = result.get(key) {
                settings.insert(key.into(), value.clone());
            }
        }
    } else {
        if result["bom_as_data"] == true {
            settings.insert("bom_as_data".into(), true.into());
        }
        // A line selection describes its source. It also describes the
        // destination only when no earlier bytes remain in front of it.
        let whole = matches!(result["mode"].as_str(), Some("create" | "replace"))
            || result["mode"] == "append" && result["previous_bytes"] == 0;
        let encoding = if whole && result.get("encoding").is_none() {
            &result["source"]["encoding"]
        } else {
            &result["encoding"]
        };
        if let Some(name) = encoding.as_str().filter(|&s| s != "utf-8") {
            settings.insert("encoding".into(), name.into());
        }
    }
    settings
}

// Only save small, explicitly reviewed facts. In particular, never persist
// a whole pipeline response, a path, a matched string or an error message.
fn publication_details(result: &Value) -> Args {
    let mut facts = reopen_settings(result);
    if let Some(version) = result["source"]["version"].as_str() {
        facts.insert("source".into(), json!({"version":version}));
    }
    for name in ["matches", "change_count", "bytes_written", "result_bytes"] {
        if let Some(n) = result[name].as_u64() {
            facts.insert(name.into(), n.into());
        }
    }
    if let Some(v) = result["previous_version"].as_str() {
        facts.insert("previous_version".into(), v.into());
    }
    facts
}

fn unknown(op: &str, budget: Budget, history: &History, observed: Option<Value>) -> Reply {
    let mut body = Fault::unknown().response(op);
    body["error"]["message"] = "Receipt is incomplete or still in progress. Inspect the destination. Do not reissue with a new key.".into();
    body["committed"] = Value::Null;
    if !history.confirmed.is_empty() {
        body["confirmed"] = json!(history.confirmed);
        body["steps"] = json!(history.steps);
    }
    if let Some(value) = observed {
        body["observed"] = value;
    }
    if let Some((_, value)) = &history.end {
        if value["error"]["code"] == "VERIFY_FAILED" {
            body["error"] = Fault::verification(None).response(op)["error"].clone();
            body["committed"] = value["committed"].clone();
            body["verified"] = false.into();
        }
        body["receipt"] = value.clone();
    }
    for k in [
        "message",
        "retryable",
        "steps",
        "receipt",
        "observed",
        "confirmed",
        "op",
        "committed",
        "confirmed_count",
        "error",
    ] {
        match budget.try_pack(body) {
            Ok(payload) => return (Some(payload), 6),
            Err(v) => body = v,
        }
        if k == "message" || k == "retryable" {
            body["error"].as_object_mut().unwrap().remove(k);
        } else if k == "committed" {
            // A failed readback can carry a long list of published steps.
            if let Some(ids) = body["committed"].as_array() {
                body["confirmed_count"] = ids.len().into();
                body.as_object_mut().unwrap().remove("committed");
            }
        } else {
            if k == "confirmed" && !history.confirmed.is_empty() {
                body["confirmed_count"] = history.confirmed.len().into();
            }
            body.as_object_mut().unwrap().remove(k);
        }
    }
    (budget.pack(body).ok(), 6)
}

impl History {
    fn reply(mut self, op: &str, budget: Budget, observed: Option<Value>) -> Reply {
        let Some((exit, mut receipt)) = self.end.take() else {
            return unknown(op, budget, &self, observed);
        };
        if !self.steps.is_empty() {
            receipt["steps"] = json!(self.steps);
        }
        if op == "status" {
            if exit == 6 {
                self.end = Some((exit, receipt));
                return unknown(op, budget, &self, observed);
            }
            let mut out = json!({"v":1, "op":"status", "state":"done","receipt":receipt});
            if let Some(value) = observed {
                out["observed"] = value;
            }
            return budget.finish("status", budget.pack(out).map(Some));
        }
        receipt["replayed"] = true.into();
        // The retry may request a smaller envelope. Keep all commitment
        // facts, or direct the caller to status without implying no change.
        match budget.try_pack(receipt) {
            Ok(payload) => (Some(payload), exit),
            Err(mut full) => {
                full.as_object_mut().unwrap().retain(|k, _| {
                    matches!(
                        k.as_str(),
                        "v" | "op"
                            | "state"
                            | "replayed"
                            | "committed"
                            | "error"
                            | "failed"
                            | "backup_reported"
                            | "verified"
                    )
                });
                full["summary_only"] = true.into();
                match budget.pack(full) {
                    Ok(body) => (Some(body), exit),
                    Err(_) => {
                        // The receipt is intact. A budget shortfall must not
                        // turn a known result into COMMIT_UNKNOWN, nor hide
                        // the elevated exit code of a partial or unsafe run.
                        let (state, code) = match exit {
                            5 => ("partial", 5),
                            6 => ("unknown", 6),
                            _ => ("error", 2),
                        };
                        let hint = json!({"v":1,"state":state,"replayed":true,
                            "error":{"code":"BUDGET_TOO_SMALL"}});
                        (budget.pack(hint).ok(), code)
                    }
                }
            }
        }
    }
}

fn validate_caps(args: &Args, budget: Budget) -> Result<()> {
    if ["max_bytes", "max_tokens"]
        .iter()
        .any(|k| args.get(*k).is_some_and(|v| !v.is_u64()))
    {
        return Err(Fault::arg("Expected nonnegative integer budgets."));
    }
    budget.validate()
}

impl Store {
    pub(crate) fn status(&self, scope: &Scope, args: &Args) -> Reply {
        let budget = Budget::new(args);
        let result = (|| {
            validate_caps(args, budget)?;
            if args.keys().any(|k| {
                !matches!(
                    k.as_str(),
                    "idempotency_key" | "check" | "max_bytes" | "max_tokens"
                )
            }) {
                return Err(Fault::arg(
                    "Use idempotency_key, optional check and output limits.",
                ));
            }
            let key = args
                .get("idempotency_key")
                .and_then(Value::as_str)
                .ok_or_else(|| Fault::arg("Provide idempotency_key."))?;
            validate_key(key)?;
            let Claim::Existing(history) = self.access(scope, key, None)? else {
                unreachable!()
            };
            let observed = args
                .get("check")
                .map(|v| {
                    let name = v
                        .as_str()
                        .ok_or_else(|| Fault::arg("Expected a destination path."))?;
                    // No-op edits and preflight failures never reached a
                    // publication point. Do not even resolve the supplied name.
                    if history.proofs.is_empty() {
                        return Ok(json!({"state":"unavailable"}));
                    }
                    proof::observe(scope, &history.proofs, name)
                })
                .transpose()?;
            Ok(history.reply("status", budget, observed))
        })();
        result.unwrap_or_else(|e| budget.finish("status", Err(e)))
    }

    fn execute(
        &self,
        scope: &Scope,
        op: &str,
        key: &str,
        args: Args,
        run: impl FnOnce(Args, &Scope) -> Execution,
    ) -> Result<Reply> {
        let budget = Budget::new(&args);
        validate_key(key)?;
        validate_caps(&args, budget)?;
        validate(op, &args)?;
        // A small cap forbids starting a new operation. Existing claims
        // still need a lookup so even an empty reply preserves exit 5 or 6.
        let can_start = budget.fits(&json!({"v":1,"op":op,"state":"unknown","committed":null,
                               "error":{"code":"COMMIT_UNKNOWN"}}));
        let mut fingerprint = Sha256::new();
        // Transport caps may change after reconnect. Scan/input limits,
        // guards, target, plan and payload are part of the operation.
        let identity: std::collections::BTreeMap<_, _> = args
            .iter()
            .filter(|(k, _)| !matches!(k.as_str(), "max_bytes" | "max_tokens"))
            .collect();
        serde_json::to_writer(&mut fingerprint, &(op, identity)).expect("parsed arguments");
        let request = Operation {
            fingerprint: format!("{:x}", fingerprint.finalize()),
            can_start,
        };
        let ticket = match self.access(scope, key, Some(request))? {
            Claim::Existing(history) => return Ok(history.reply(op, budget, None)),
            Claim::Fresh(ticket) => ticket,
        };
        let local = scope.for_recording(ticket);
        let execution = run(args, &local);
        let ticket = local.into_ticket().ok_or_else(Fault::unknown)?;
        Ok(ticket.finish(op, budget, execution))
    }
}

// The caller is still connected. Preserve the actual outcome even when
// the final journal append fails. A later lookup sees only durable facts.
fn incomplete(mut body: Value, budget: Budget) -> Reply {
    if let Some(code) = body["error"]["code"].as_str() {
        body["operation_error"] = code.to_owned().into();
    }
    body["state"] = "unknown".into();
    body["error"] = json!({"code":"RECEIPT_INCOMPLETE","retryable":false,
        "message":"Could not save the final receipt. Check committed and inspect the destination before any further write."});
    let mut body = match budget.try_pack(body) {
        Ok(payload) => return (Some(payload), 6),
        Err(body) => body,
    };
    body["error"] = json!({"code":"RECEIPT_INCOMPLETE"});
    body.as_object_mut().unwrap().retain(|k, _| {
        matches!(
            k.as_str(),
            "v" | "state"
                | "committed"
                | "version"
                | "error"
                | "backup_version"
                | "backup_reported"
                | "verified"
                | "failed"
        )
    });
    if !budget.fits(&body) {
        body.as_object_mut().unwrap().remove("version");
        body.as_object_mut().unwrap().remove("backup_version");
    }
    if !budget.fits(&body) {
        body.as_object_mut().unwrap().remove("error");
    }
    (budget.pack(body).ok(), 6)
}

impl Ticket {
    fn finish(&self, op: &str, budget: Budget, execution: Execution) -> Reply {
        let Execution { reply, outcome } = execution;
        let Some(outcome) = outcome else {
            // A claimed mutation must have produced a terminal record.
            return unknown(op, budget, &History::default(), None);
        };
        let exit = outcome.exit;
        let receipt = outcome.into_receipt(op);
        if self
            .record(Event::End {
                exit,
                receipt: receipt.clone(),
            })
            .is_err()
        {
            return incomplete(receipt, budget);
        }
        reply
    }
}

pub(crate) fn dispatch(
    store: Option<&Store>,
    scope: &Scope,
    op: &str,
    mut args: Args,
    run: impl FnOnce(Args, &Scope) -> Execution,
) -> Reply {
    let Some(key) = args.remove("idempotency_key") else {
        return run(args, scope).reply;
    };
    let budget = Budget::new(&args);
    let result = (|| {
        let key = key
            .as_str()
            .ok_or_else(|| Fault::arg("Expected a string idempotency_key."))?;
        let store =
            store.ok_or_else(|| Fault::arg("Receipts require --receipt-dir on the server."))?;
        store.execute(scope, op, key, args, run)
    })();
    result.unwrap_or_else(|err| budget.finish(op, Err(err)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recording_is_request_local_and_workers_keep_only_the_session_grants() {
        use crate::contract::{Op, Surface};
        let temp = tempfile::tempdir().unwrap();
        let files = temp.path().join("data");
        let receipts = temp.path().join("state");
        std::fs::create_dir_all(files.join("out")).unwrap();
        std::fs::create_dir(&receipts).unwrap();
        let mut session = Scope::open(&files, true, Some("out")).unwrap();
        session.surface = Surface::mcp(&[Op::Read, Op::Write], true);
        let store = Store::open(&session, &receipts).unwrap();
        let args = json!({"resource":"out/copied.txt","text":"published"});
        let (_, exit) = store
            .execute(
                &session,
                "write",
                "one",
                args.as_object().unwrap().clone(),
                |args, local| {
                    assert!(!local.is_worker() && local.recording().is_some());
                    let worker = local.for_batch_worker();
                    assert!(worker.is_worker() && worker.recording().is_none());
                    for request in [local, &worker] {
                        assert!(request.mcp && request.surface.has(Op::Write));
                        assert!(request.surface.pipeline && !request.surface.has(Op::Edit));
                        assert!(!request.allow_edit && request.caches.arrays.is_none());
                        assert_eq!(request.write_root().unwrap().as_deref(), Some("out"));
                        assert!(request.resolve("outside.txt", true).is_err());
                    }
                    crate::dispatch(Op::Write, args, local)
                },
            )
            .unwrap();
        assert_eq!(exit, 0);
        assert!(!session.is_worker() && session.recording().is_none());
        assert_eq!(
            std::fs::read(files.join("out/copied.txt")).unwrap(),
            b"published"
        );
    }

    #[test]
    fn recorded_failures_preserve_the_original_effect_and_omit_request_text() {
        for (error, committed) in [
            (Fault::conflict(), json!(false)),
            (Fault::budget(), json!(false)),
            (Fault::scan(), json!(false)),
            (Fault::unknown(), Value::Null),
            (
                Fault::data("confidential text").after_output(7),
                Value::Null,
            ),
            (Fault::verification(Some("private-backup")), json!(true)),
        ] {
            let full = error.response("edit");
            let outcome = Outcome::file_failure(&error);
            assert_eq!(outcome.exit, error.exit);
            let saved = outcome.into_receipt("edit");
            assert_eq!(saved["state"], full["state"]);
            assert_eq!(saved["committed"], committed);
            assert_eq!(saved["verified"], full["verified"]);
            assert_eq!(saved["bytes_written"], full["bytes_written"]);
            assert_eq!(saved["error"]["code"], error.code);
            assert_eq!(
                saved.get("backup_reported").is_some(),
                error.backup.is_some()
            );
            for key in ["backup", "resource", "message"] {
                assert!(saved.get(key).is_none());
            }
            assert!(saved["error"].get("message").is_none());
        }
    }

    #[test]
    fn a_recorded_readback_failure_is_a_known_publication_even_on_lookup() {
        let failed = Fault::verification(None);
        let logged = Outcome::file_failure(&failed).into_receipt("edit");
        let history = History {
            end: Some((failed.exit, logged)),
            ..Default::default()
        };
        let (body, exit) = history.reply("status", Budget::new(&Args::new()), None);
        let result: Value = serde_json::from_str(body.unwrap().as_json()).unwrap();
        assert_eq!(exit, 6);
        assert_eq!(result["error"]["code"], "VERIFY_FAILED");
        assert_eq!(result["committed"], true);
        assert_eq!(result["receipt"]["verified"], false);
    }
}
