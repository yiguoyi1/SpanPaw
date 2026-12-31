//! Durable outcomes contain typed publication facts and only allowlisted
//! metadata. The bounded client reply never participates in journal encoding.
use super::{publication_details, Args};
use crate::{
    budget::{Budget, Reply},
    error::Fault,
    scope::Scope,
};
use serde_json::{json, Value};

#[derive(Default)]
pub(crate) struct FileFacts {
    pub committed: Option<bool>,
    pub version: Option<String>,
    pub backup_version: Option<String>,
    pub verified: Option<bool>,
}

impl FileFacts {
    /// Read the shared transfer engine's result once, before any projection.
    pub(crate) fn capture(body: &Value) -> Self {
        Self {
            committed: body["committed"].as_bool(),
            version: body["version"].as_str().map(str::to_owned),
            backup_version: body["backup_version"].as_str().map(str::to_owned),
            verified: body["verified"].as_bool(),
        }
    }

    pub(crate) fn read(version: String) -> Self {
        Self {
            version: Some(version),
            ..Self::default()
        }
    }
}

enum Progress {
    File(FileFacts),
    Pipeline {
        completed: usize,
        committed: Vec<String>,
        failed: Option<String>,
    },
}

pub(crate) struct Outcome {
    pub(super) exit: u8,
    code: Option<&'static str>,
    progress: Progress,
    details: Args,
}

impl Outcome {
    fn file(body: &Value) -> Self {
        let facts = FileFacts::capture(body);
        let mut details = publication_details(body);
        for key in [
            "changed",
            "range_verified",
            "previous_bytes",
            "input_bytes",
            "mode",
            "strategy",
        ] {
            if let Some(value) = body.get(key) {
                details.insert(key.into(), value.clone());
            }
        }
        if body.get("backup").is_some() {
            details.insert("backup_reported".into(), true.into());
        }
        Self {
            exit: 0,
            code: None,
            progress: Progress::File(facts),
            details,
        }
    }

    pub(crate) fn pipeline(completed: usize, committed: &[&str]) -> Self {
        Self {
            exit: 0,
            code: None,
            progress: Progress::Pipeline {
                completed,
                committed: committed.iter().map(|id| (*id).to_owned()).collect(),
                failed: None,
            },
            details: Args::new(),
        }
    }

    fn failure(err: &Fault, exit: u8, progress: Progress) -> Self {
        let mut details = Args::new();
        if err.backup.is_some() {
            details.insert("backup_reported".into(), true.into());
        }
        if let Some(n) = err.written {
            details.insert("bytes_written".into(), n.into());
        }
        if err.code == "VERIFY_FAILED" {
            details.insert("verified".into(), false.into());
        }
        Self {
            exit,
            code: Some(err.code),
            progress,
            details,
        }
    }

    pub(super) fn file_failure(err: &Fault) -> Self {
        Self::failure(
            err,
            err.exit,
            Progress::File(FileFacts {
                committed: err.file_commit(),
                ..FileFacts::default()
            }),
        )
    }

    pub(crate) fn failed_plan(
        err: &Fault,
        exit: u8,
        completed: usize,
        committed: &[&str],
        failed: Option<&str>,
    ) -> Self {
        Self::failure(
            err,
            exit,
            Progress::Pipeline {
                completed,
                committed: committed.iter().map(|id| (*id).to_owned()).collect(),
                failed: failed.map(str::to_owned),
            },
        )
    }

    /// Preserve the v1 journal shape, including the distinction between a
    /// file with an uncertain outcome and a pipeline with an empty prefix.
    pub(super) fn into_receipt(self, op: &str) -> Value {
        let mut receipt = Value::Object(self.details);
        receipt["v"] = 1.into();
        receipt["op"] = op.into();
        receipt["state"] = Fault::state(self.exit).into();
        if let Some(code) = self.code {
            receipt["error"] = json!({"code":code,"retryable":false});
        }
        match self.progress {
            Progress::File(facts) => {
                receipt["committed"] = facts.committed.into();
                if let Some(version) = facts.version {
                    receipt["version"] = version.into();
                }
                if let Some(version) = facts.backup_version {
                    receipt["backup_version"] = version.into();
                }
                if let Some(verified) = facts.verified {
                    receipt["verified"] = verified.into();
                }
            }
            Progress::Pipeline {
                completed,
                committed,
                failed,
            } => {
                receipt["completed"] = completed.into();
                receipt["committed"] = committed.into();
                if let Some(id) = failed {
                    receipt["failed"] = id.into();
                }
            }
        }
        receipt
    }

    pub(crate) fn with_reply(self, reply: Reply) -> Execution {
        Execution {
            reply,
            outcome: Some(Box::new(self)),
        }
    }
}

pub(crate) struct Execution {
    pub(crate) reply: Reply,
    pub(super) outcome: Option<Box<Outcome>>,
}

impl Execution {
    pub(crate) fn plain(reply: Reply) -> Self {
        Self {
            reply,
            outcome: None,
        }
    }

    pub(crate) fn file_error(scope: &Scope, budget: Budget, op: &str, err: Fault) -> Self {
        let outcome = scope
            .recording()
            .map(|_| Box::new(Outcome::file_failure(&err)));
        Self {
            reply: budget.finish(op, Err(err)),
            outcome,
        }
    }

    pub(crate) fn file(scope: &Scope, budget: Budget, op: &str, body: Value) -> Self {
        let outcome = scope.recording().map(|_| Box::new(Outcome::file(&body)));
        let reply = budget.finish(op, budget.pack(body).map(Some));
        Self { reply, outcome }
    }
}
