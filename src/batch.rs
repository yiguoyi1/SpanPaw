//! Combine independent, read-only file requests. The reply is one budgeted
//! document, but a continuation always belongs to one original resource.
use crate::query::document::token;
use crate::{
    budget::{Budget, Payload},
    contract::{Op, Request},
    error::{Fault, Result},
    inspect, read,
    scope::Scope,
    tokens,
};
use serde::de::IgnoredAny;
use serde_json::{json, Map, Value};

pub const MAX_FILES: usize = 64;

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
    if args.get("ocr") == Some(&Value::Bool(true))
        || args.contains_key("max_edge")
        || ["cursor", "save_next", "max_scan_bytes"]
            .iter()
            .any(|k| args.contains_key(*k))
        || matches!(
            args.get("view").and_then(Value::as_str),
            Some("image" | "ocr")
        )
    {
        return Err(Fault::arg(
            "Use one file for a cursor, bookmark, scan cap, image or OCR request.",
        ));
    }
    args.insert("resource".into(), files[0].clone());
    let mut req = Request::parse(op, args, scope.mcp)?;
    let mut out = json!({"v":1,"state":"partial","next":null,"op":op.name(),"items":[]});
    let envelope = out.to_string();
    let mut remaining = budget.bytes.saturating_sub(envelope.len() + 1);
    let mut token_room = budget
        .token_limit()
        .map(|n| n.saturating_sub(tokens::measure(&envelope) as u64 + 2));
    let count = files.len();
    let mut items = String::new();
    let compact = req.args.contains_key("compact");
    let mut complete = true;
    let mut probes = probe_many(&files, &req, scope, budget);
    for (index, name) in files.into_iter().enumerate() {
        let left = count - index;
        let echoed = if compact {
            format!(r#""resource":{name},"#)
        } else {
            String::new()
        };
        let bytes = (remaining / left).saturating_sub(1 + echoed.len());
        let tokens = token_room
            .map(|n| (n / left as u64).saturating_sub(1 + tokens::measure(&echoed) as u64));
        let limit = Budget { bytes, tokens };
        if limit.validate().is_err() {
            return Err(Fault::budget());
        }
        req.args.insert("resource".into(), name.clone());
        let result = if let Some(ref mut probes) = probes {
            probes
                .next()
                .expect("one result per inspected file")
                .map(|v| normalize(v, &name))
        } else if op == Op::Inspect {
            inspect::inspect(&req, scope, limit).map(|v| normalize(v, &name))
        } else {
            read::read(&req, scope, limit).and_then(|p| page_item(p.as_json(), &name))
        };
        let (done, wire) =
            result.unwrap_or_else(|fault| normalize(fault.response(op.name()), &name));
        complete &= done;
        remaining = remaining.saturating_sub(wire.len() + 1);
        if let Some(n) = &mut token_room {
            *n = n.saturating_sub(tokens::measure(&wire) as u64 + 1);
        }
        if index != 0 {
            items.push(',');
        }
        items.push_str(&wire);
    }
    if complete {
        out["state"] = "done".into();
    }
    let mut body = out.to_string();
    // Replace only the empty array in our own envelope. Each item was
    // serialized independently and the final shared budget includes the LF.
    const SLOT: &str = r#""items":[]"#;
    let at = body.find(SLOT).expect("batch item slot") + SLOT.len() - 1;
    body.insert_str(at, &items);
    budget
        .pack_encoded(body, !complete, None)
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

/// Do not parse an already encoded row into Value again. The extra envelope
/// could exceed the parser's nesting limit or reinterpret a literal user key.
fn page_item(body: &str, name: &Value) -> Result<(bool, String)> {
    // Only our own compact wire envelopes enter here. The JSON decoder
    // consumes complete keys and values, including escaped strings.
    let invalid = || Fault::data("Could not assemble a batch page.");
    let mut rest = body
        .strip_prefix('{')
        .and_then(|s| s.strip_suffix('}'))
        .ok_or_else(invalid)?;
    let mut done = false;
    let mut out = String::with_capacity(body.len() + 32);
    out.push_str(r#"{"resource":"#);
    out.push_str(&name.to_string());
    while !rest.is_empty() {
        let (key, n) = token::<&str>(rest)?;
        let values = rest[n..].strip_prefix(':').ok_or_else(invalid)?;
        let (_, len) = token::<IgnoredAny>(values)?;
        let (value, tail) = values.split_at(len);
        if key == "state" {
            done = value == r#""done""#;
        }
        if !matches!(key, "v" | "op" | "resource") && !(key == "next" && value == "null") {
            out.push(',');
            out.push_str(&rest[..n + 1 + len]);
        }
        if tail.is_empty() {
            break;
        }
        rest = tail.strip_prefix(',').ok_or_else(invalid)?;
    }
    out.push('}');
    Ok((done, out))
}

/// File format probes are independent and have a fixed result. Run a few
/// in parallel, then apply the single shared wire budget in input order.
/// Field discovery and reads depend on earlier items' remaining budget.
fn probe_many(
    files: &[Value],
    req: &Request,
    scope: &Scope,
    budget: Budget,
) -> Option<std::vec::IntoIter<Result<Value>>> {
    if files.len() < 8
        || req.op != Op::Inspect
        || req.args.contains_key("fields")
        || req.s("member").is_some()
    {
        return None;
    }
    // Parallelize only shallow probes. Keep the small batch responsive,
    // then add workers gradually as there is more I/O to overlap.
    let workers = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .min(files.len().div_ceil(5).clamp(4, 8));
    if workers < 2 {
        return None;
    }
    let width = files.len().div_ceil(workers);
    let results = std::thread::scope(|pool| {
        let mut handles = Vec::with_capacity(workers);
        for paths in files.chunks(width) {
            let local = scope.for_inspection();
            let mut probe = req.clone();
            let task = std::thread::Builder::new()
                .spawn_scoped(pool, move || {
                    paths
                        .iter()
                        .map(|name| {
                            probe.args.insert("resource".into(), name.clone());
                            inspect::inspect(&probe, &local, budget)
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
