//! Explicit, short-lived replay of io_edit arguments in this stdio session.
//! Retained arguments are never file contents read by the server, a staged
//! file or authority to publish. The ordinary edit path still checks the plan.
use crate::{
    budget::{Budget, Reply},
    contract::Op,
    dispatch,
    error::{Fault, Result},
    scope::Scope,
};
use serde_json::{Map, Value};
use std::time::{Duration, Instant};

const CAPACITY: usize = 4;
const MAX_ENTRY: usize = 128 * 1024;
const LIFETIME: Duration = Duration::from_secs(300);
const PATHS: [&str; 4] = ["resource", "output", "backup", "member"];

struct Entry {
    plan: String,
    modern: bool,
    created: Instant,
    args: Box<[u8]>,
}

#[derive(Default)]
pub(super) struct Plans(Vec<Entry>);

impl Plans {
    pub(super) fn clear(&mut self) {
        self.0.clear();
    }

    pub(super) fn expire(&mut self) {
        self.0.retain(|entry| entry.created.elapsed() < LIFETIME);
    }

    fn remember(&mut self, plan: &str, modern: bool, args: Box<[u8]>) {
        self.0
            .retain(|entry| entry.plan != plan || entry.modern != modern);
        if self.0.len() == CAPACITY {
            self.0.remove(0);
        }
        self.0.push(Entry {
            plan: plan.to_owned(),
            modern,
            created: Instant::now(),
            args,
        });
    }

    fn resume(&mut self, args: Map<String, Value>, modern: bool) -> Result<Map<String, Value>> {
        let token = args
            .get("if_plan")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| Fault::arg("Use reuse with dry_run or an approved if_plan."))?;
        if args.keys().any(|k| {
            !PATHS.contains(&k.as_str())
                && !matches!(
                    k.as_str(),
                    "if_plan" | "verify" | "compact" | "max_bytes" | "max_tokens"
                )
        }) {
            return Err(Fault::arg(
                "With reuse and if_plan repeat only paths, plus optional verify, compact and reply limits.",
            ));
        }
        let missing = || {
            Fault::new(
                "PLAN_EXPIRED",
                "No saved edit in this session. Preview again with dry_run and reuse.",
                4,
            )
        };
        let i = self
            .0
            .iter()
            .position(|e| e.plan == token && e.modern == modern)
            .ok_or_else(missing)?;
        let mut saved: Map<String, Value> =
            serde_json::from_slice(&self.0[i].args).map_err(|_| missing())?;
        if PATHS.iter().any(|&k| saved.get(k) != args.get(k)) {
            return Err(Fault::arg(
                "Repeat the reviewed resource, output, backup and member paths exactly.",
            ));
        }
        // Consume before dispatch, including on conflicts or uncertain outcomes.
        self.0.remove(i);
        saved.remove("dry_run");
        saved.remove("show_changes");
        saved.extend(args);
        Ok(saved)
    }

    fn call(&mut self, args: Map<String, Value>, scope: &Scope, modern: bool) -> Result<Reply> {
        if args.get("dry_run") != Some(&Value::Bool(true)) {
            let args = self.resume(args, modern)?;
            return Ok(dispatch(Op::Edit, args, scope));
        }
        let saved = serde_json::to_vec(&args).map_err(|_| Fault::arg("Invalid edit."))?;
        if saved.len() > MAX_ENTRY {
            return Err(Fault::limit(
                "Saved arguments exceed 128 KiB. Omit reuse and repeat the edit on commit.",
            ));
        }
        let reply = dispatch(Op::Edit, args, scope);
        if let (Some(payload), 0) = &reply {
            let result: Value = serde_json::from_str(payload.as_json())
                .map_err(|_| Fault::arg("Invalid edit preview."))?;
            let plan = result["plan"]
                .as_str()
                .ok_or_else(|| Fault::arg("No plan to save."))?;
            self.remember(plan, modern, saved.into_boxed_slice());
        }
        Ok(reply)
    }
}

pub(super) fn edit(
    plans: Option<&mut Plans>,
    mut args: Map<String, Value>,
    scope: &Scope,
    modern: bool,
) -> Reply {
    let budget = Budget::new(&args);
    let result = match args.remove("reuse") {
        Some(Value::Bool(false)) | None => return dispatch(Op::Edit, args, scope),
        Some(Value::Bool(true)) => match plans {
            Some(plans) => plans.call(args, scope, modern),
            None => Err(Fault::arg("Saved edits disabled. Omit reuse.")),
        },
        _ => Err(Fault::arg("Expected boolean reuse.")),
    };
    result.unwrap_or_else(|err| budget.finish("edit", Err(err)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn expiry_eviction_and_protocol_boundaries() {
        let mut plans = Plans::default();
        for i in 0..=CAPACITY {
            plans.remember(
                &i.to_string(),
                true,
                br#"{"resource":"a","dry_run":true}"#.to_vec().into_boxed_slice(),
            );
        }
        let request = |key: &str| {
            json!({"resource":"a","if_plan":key})
                .as_object()
                .unwrap()
                .clone()
        };
        assert_eq!(plans.0.len(), CAPACITY);
        assert!(plans.resume(request("0"), true).is_err());
        assert!(plans.resume(request("1"), false).is_err());
        plans.0[0].created -= LIFETIME;
        plans.expire();
        assert!(plans.resume(request("1"), true).is_err());
        assert!(!plans
            .resume(request("2"), true)
            .unwrap()
            .contains_key("dry_run"));
        assert!(plans.resume(request("2"), true).is_err());
        plans.clear();
        assert!(plans.0.is_empty());
    }

    #[test]
    fn a_changed_source_rechecks_the_whole_plan_and_consumes_the_attempt() {
        let root = tempfile::tempdir_in(
            std::env::var_os("TEST_TMPDIR")
                .map(std::path::PathBuf::from)
                .unwrap_or_else(std::env::temp_dir),
        )
        .unwrap();
        let mut scope = Scope::open(root.path(), true, Some(".")).unwrap();
        scope.allow_edit = true;
        let file = root.path().join("a");
        std::fs::write(&file, b"a foo").unwrap();
        let mut plans = Plans::default();
        let mut call = |input: Value| {
            let (payload, _) = edit(
                Some(&mut plans),
                input.as_object().unwrap().clone(),
                &scope,
                true,
            );
            serde_json::from_str::<Value>(payload.unwrap().as_json()).unwrap()
        };
        let preview =
            call(json!({"resource":"a","old":"foo","new":"bar","dry_run":true,"reuse":true}));
        assert!(preview["plan"].is_string(), "{preview}");
        std::fs::write(&file, b"b foo").unwrap();
        let apply = json!({"resource":"a","if_plan":preview["plan"],"verify":true,"reuse":true});
        let conflict = call(apply.clone());
        assert_eq!(conflict["error"]["code"], "PLAN_CONFLICT", "{conflict}");
        assert_eq!(conflict["committed"], false);
        assert_eq!(call(apply)["error"]["code"], "PLAN_EXPIRED");
        assert_eq!(std::fs::read(&file).unwrap(), b"b foo");
    }

    #[test]
    fn disabled_cache_limits_and_failed_previews_never_keep_arguments() {
        let root = tempfile::tempdir_in(
            std::env::var_os("TEST_TMPDIR")
                .map(std::path::PathBuf::from)
                .unwrap_or_else(std::env::temp_dir),
        )
        .unwrap();
        let mut scope = Scope::open(root.path(), true, Some(".")).unwrap();
        scope.allow_edit = true;
        let input = |old: &str| {
            json!({"resource":"a","old":old,"new":"bar","dry_run":true,"reuse":true})
                .as_object()
                .unwrap()
                .clone()
        };
        let mut plans = Plans::default();
        std::fs::write(root.path().join("a"), b"a foo").unwrap();
        assert_eq!(edit(None, input("foo"), &scope, true).1, 2);
        assert_eq!(edit(Some(&mut plans), input("missing"), &scope, true).1, 4);
        assert_eq!(
            edit(
                Some(&mut plans),
                input(&"x".repeat(MAX_ENTRY)),
                &scope,
                true
            )
            .1,
            3
        );
        let mut too_small = input("foo");
        too_small.insert("max_tokens".into(), json!(1));
        let (result, status) = edit(Some(&mut plans), too_small, &scope, true);
        assert!(result.is_none() && status == 2);
        assert!(plans.0.is_empty());
    }
}
