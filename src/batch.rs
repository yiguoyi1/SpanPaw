//! Combine independent, read-only file requests. The reply is one budgeted
//! document, but a continuation always belongs to one original resource.
use crate::{
    budget::{Budget, Payload},
    contract::{Op, Request},
    error::{Fault, Result},
    inspect, read,
    scope::Scope,
    tokens,
};
use serde_json::{json, Map, Value};

pub const MAX_FILES: usize = 64;

pub(crate) fn count_workers(files: usize) -> usize {
    files.div_ceil(2).clamp(4, 8)
}

pub fn run(op: Op, mut args: Map<String, Value>, scope: &Scope, budget: Budget) -> Result<Payload> {
    budget.validate()?;
    let Some(Value::Array(files)) = args.remove("resource") else {
        unreachable!()
    };
    if !matches!(op, Op::Read | Op::Inspect | Op::Search)
        || !(1..=MAX_FILES).contains(&files.len())
        || files
            .iter()
            .any(|f| !f.as_str().is_some_and(|s| !s.is_empty() && s != "-"))
    {
        return Err(Fault::arg(
            "Use 1..64 local paths with read, inspect or search. Streams need a separate call.",
        ));
    }
    if args.contains_key("glob") {
        return Err(Fault::arg("Use glob with one directory."));
    }
    if args.get("ocr") == Some(&Value::Bool(true))
        || args.contains_key("max_edge")
        || ["cursor", "save_next", "max_scan_bytes", "since"]
            .iter()
            .any(|k| args.contains_key(*k))
        || matches!(
            args.get("view").and_then(Value::as_str),
            Some("image" | "ocr")
        )
    {
        return Err(Fault::arg(
            "Use one file for a cursor, checkpoint, bookmark, scan cap, image or OCR request.",
        ));
    }
    args.insert("resource".into(), files[0].clone());
    let mut req = Request::parse(op, args, scope.mcp)?;
    req.batch_item = true;
    let mut out = json!({"items":[],"v":1,"state":"partial","next":null,"op":op.name()});
    let envelope = out.to_string();
    let mut remaining = budget.bytes.saturating_sub(envelope.len() + 1);
    let mut token_room = budget
        .token_limit()
        .map(|n| n.saturating_sub(tokens::measure(&envelope) as u64 + 2));
    let count = files.len();
    // Child pages already have the right envelope. Concatenate complete
    // encoded objects in order, without reparsing user data.
    const HEAD: &str = r#"{"items":["#;
    let mut body = String::from(HEAD);
    let mut complete = true;
    // A full read that spans many pages is a poor candidate for speculation.
    // Observe the first result before preparing the rest of a full-read batch.
    let start = usize::from(req.args.contains_key("full"));
    let mut probes = None;
    for (index, name) in files.iter().enumerate() {
        let left = count - index;
        let limit = share(remaining, token_room, left);
        if limit.validate().is_err() {
            return Err(Fault::budget());
        }
        if index == start && complete && count >= 8 {
            probes = probe_many(&files[index..], &req, scope, budget, limit);
        }
        req.args.insert("resource".into(), name.clone());
        let ready = probes
            .as_mut()
            .and_then(|items| items.next())
            .and_then(|p| p.accept(limit, name));
        let result = ready.unwrap_or_else(|| {
            if op == Op::Inspect {
                inspect::inspect(&req, scope, limit).map(|v| normalize(v, name))
            } else {
                read::read(&req, scope, limit).map(|p| (p.is_done(), p.into_json()))
            }
        });
        let (done, wire) =
            result.unwrap_or_else(|fault| normalize(fault.response(op.name()), name));
        complete &= done;
        remaining = remaining.saturating_sub(wire.len() + 1);
        if let Some(n) = &mut token_room {
            *n = n.saturating_sub(tokens::measure(&wire) as u64 + 1);
        }
        if index != 0 {
            body.push(',');
        }
        body.push_str(&wire);
    }
    if complete {
        out["state"] = "done".into();
    }
    let tail = if complete { out.to_string() } else { envelope };
    body.push_str(tail.strip_prefix(HEAD).expect("batch envelope"));
    budget
        .pack_encoded(body, &out, None)
        .ok_or_else(Fault::budget)
}

fn normalize(mut item: Value, name: &Value) -> (bool, String) {
    let done = item["state"] == "done";
    let obj = item.as_object_mut().expect("object reply");
    obj.remove("v");
    obj.remove("op");
    if obj.get("next").is_some_and(Value::is_null) {
        obj.remove("next");
    }
    obj.insert("resource".into(), name.clone());
    (done, item.to_string())
}

fn share(bytes: usize, tokens: Option<u64>, left: usize) -> Budget {
    // The standalone LF pays for the comma between children. Reserve only
    // separators still to be written.
    Budget {
        bytes: bytes.saturating_sub(left - 1) / left + 1,
        tokens: tokens.map(|n| (n / left as u64).saturating_sub(1)),
    }
}

enum Prepared {
    Inspect(Result<Value>),
    Page(Budget, Result<Payload>),
    Serial,
}

impl Prepared {
    /// Complete and item-limited pages survive a larger budget. A shorter
    /// page may have a different last item or cursor. If its cap changes,
    /// let the normal reader choose the boundary under the actual budget.
    fn accept(self, limit: Budget, name: &Value) -> Option<Result<(bool, String)>> {
        match self {
            Self::Inspect(result) => Some(result.map(|v| normalize(v, name))),
            Self::Page(guess, page)
                if (guess.bytes == limit.bytes && guess.tokens == limit.tokens)
                    || (page.as_ref().is_ok_and(Payload::stable_page)
                        && limit.bytes >= guess.bytes
                        && limit.tokens >= guess.tokens) =>
            {
                Some(page.map(|p| (p.is_done(), p.into_json())))
            }
            _ => None,
        }
    }
}

fn cheap_view(req: &Request) -> bool {
    if req.member().is_some() {
        return false;
    }
    if req.args.contains_key("full") {
        return true;
    }
    let Ok(selection) = req.selection() else {
        return false;
    };
    let view = selection.map(|s| s.0).or(req.s("view"));
    match view {
        Some("lines" | "bytes") => true,
        None if req.op == Op::Search => {
            !crate::archive::listing(req, None)
                && crate::document::view(req, None).is_none()
                && matches!(crate::office::view(req, None), Ok(None))
        }
        _ => false,
    }
}

/// Preserve input order. Independent count and full-file pages have no
/// shared continuation. Keep general lookahead on the smaller worker pool.
fn probe_many(
    files: &[Value],
    req: &Request,
    scope: &Scope,
    budget: Budget,
    mut guess: Budget,
) -> Option<std::vec::IntoIter<Prepared>> {
    if req.s("member").is_some() || (req.op == Op::Read && !cheap_view(req)) {
        return None;
    }
    let workers = std::thread::available_parallelism().map_or(1, usize::from);
    let workers = if req.op == Op::Inspect {
        if req.args.contains_key("fields") {
            return None;
        }
        workers.min(files.len().div_ceil(5).clamp(4, 8))
    } else {
        if req.args.contains_key("reverse")
            || req.num("context").is_some()
            || guess.bytes < 192
            || guess.tokens.is_some_and(|t| t < 48)
        {
            return None;
        }
        // Keep completed page buffers under 4 MiB in total. Each worker
        // uses a separate scope without nested scan workers or session caches.
        guess.bytes = guess
            .bytes
            .min(128 * 1024)
            .min(4 * 1024 * 1024 / files.len());
        let cap = if req.counting() {
            count_workers(files.len())
        } else if req.args.contains_key("full") {
            files.len().div_ceil(4).clamp(4, 8)
        } else {
            4
        };
        workers.min(cap)
    };
    if workers < 2 {
        return None;
    }
    let width = files.len().div_ceil(workers);
    let results = std::thread::scope(|pool| {
        let mut handles = Vec::with_capacity(workers);
        for paths in files.chunks(width) {
            let local = scope.for_batch_worker();
            let mut probe = req.clone();
            let task = std::thread::Builder::new()
                .spawn_scoped(pool, move || {
                    paths
                        .iter()
                        .map(|name| {
                            probe.args.insert("resource".into(), name.clone());
                            if probe.op == Op::Inspect {
                                Prepared::Inspect(inspect::inspect(&probe, &local, budget))
                            } else if cheap_view(&probe) {
                                Prepared::Page(guess, read::read(&probe, &local, guess))
                            } else {
                                Prepared::Serial
                            }
                        })
                        .collect::<Vec<_>>()
                })
                .ok()?;
            handles.push(task);
        }
        let mut out = Vec::with_capacity(files.len());
        for h in handles {
            out.extend(h.join().ok()?);
        }
        Some(out)
    })?;
    Some(results.into_iter())
}
