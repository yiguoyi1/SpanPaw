//! Combine independent, read-only file requests. The reply is one budgeted
//! document, but a continuation always belongs to one original resource.
use crate::{
    budget::{Budget, Payload},
    contract::{Op, Request},
    document::DocumentReply,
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
    let supports_batch = matches!(op, Op::Read | Op::Inspect | Op::Search);
    if !supports_batch
        || !(1..=MAX_FILES).contains(&files.len())
        || files
            .iter()
            .any(|f| !f.as_str().is_some_and(|s| !s.is_empty() && s != "-"))
    {
        return Err(Fault::arg(match (scope.mcp, supports_batch) {
            (true, false) => "Set resource to one file for this operation.",
            (true, true) => "Use 1..64 local paths. Streams need a separate call.",
            _ => {
                "Use 1..64 local paths with read, inspect or search. Streams need a separate call."
            }
        }));
    }
    if args.contains_key("glob") {
        return Err(if op == Op::Search && !scope.mcp {
            Fault::arg("Use search DIR -g GLOB -e TEXT with one directory.")
        } else {
            Fault::arg("Use glob with one directory.")
        });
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
    let mut req = Request::parse_on(op, args, scope.mcp, scope.surface)?;
    req.batch_item = true;
    let out = json!({"items":[],"v":1,"state":"partial","next":null,"op":op.name()});
    let envelope = out.to_string();
    let mut remaining = budget.bytes.saturating_sub(envelope.len() + 1);
    let mut token_room = budget
        .token_limit()
        .map(|n| n.saturating_sub(tokens::measure(&envelope) as u64 + 2));
    let count = files.len();
    // Child pages already have the right envelope. Concatenate complete
    // encoded objects in order, without reparsing user data.
    let mut rows = Rows::new();
    // Counts have no pages to divide fairly. Fit these bounded summaries
    // together, so a PDF can use space left by a shorter ZIP count.
    let counts = op == Op::Search && req.counting();
    // Each count or error must at least identify its resource. Reject
    // impossible batches before scanning large inputs.
    if counts
        && files
            .iter()
            .map(|f| {
                f.as_str().expect("validated path").len() + r#"{"resource":"","state":""}"#.len()
            })
            .sum::<usize>()
            >= budget.encoded_limit()
    {
        return Err(Fault::budget());
    }
    // A ZIP listing and a document may differ greatly in size. Keep the
    // usual fair pages and, only when needed, one bounded fuller reply.
    let mixed = op == Op::Search
        && count > 1
        && !counts
        && req.s("member").is_none()
        && req.s("view").is_none()
        && req.s("as").is_none()
        && req.s("sheet").is_none()
        && req.s("cells").is_none()
        && req.selection().is_ok_and(|range| range.is_none())
        && files
            .iter()
            .any(|n| crate::archive::zip_name(n.as_str().expect("validated path")));
    // Across all windows, spend at most one additional response budget.
    // A long listing must not start that allowance over for every file.
    let mut extra = if mixed { budget.encoded_limit() } else { 0 };
    // Keep at most one alternate response. Text can use the space until
    // a document needs it, regardless of which file comes first.
    let mut fuller: Option<Rows> = None;
    let mut text_fallback: Option<Rows> = None;
    // Even a complete batch needs the closing fields. The child LF
    // already accounts for the LF at the end of the assembled response.
    let tail_len = envelope.len() - HEAD.len() - ("partial".len() - "done".len());
    // A full read that spans many pages is a poor candidate for speculation.
    // Observe the first result before preparing the rest of a full-read batch.
    let start = usize::from(req.args.contains_key("full"));
    let mut probes = None;
    for (index, name) in files.iter().enumerate() {
        let left = count - index;
        let limit = if counts {
            budget
        } else {
            share(remaining, token_room, left)
        };
        limit.validate()?;
        if index == start && rows.complete && count >= 8 {
            probes = probe_many(&files[index..], &req, scope, budget, limit);
        }
        req.args.insert("resource".into(), name.clone());
        let ready = probes
            .as_mut()
            .and_then(|items| items.next())
            .and_then(|p| p.accept(limit, name));
        let mut entries = None;
        let mut upgrade = None;
        let text = extra != 0 && cheap_view(&req);
        let result = ready.unwrap_or_else(|| {
            if op == Op::Inspect {
                inspect::inspect(&req, scope, limit).map(|v| normalize(v, name))
            } else {
                let ceiling = if extra == 0 {
                    limit
                } else {
                    let prefix = fuller.as_ref().unwrap_or(&rows).body.len();
                    let fair = limit.encoded_limit();
                    let overhead = prefix + usize::from(index != 0) + tail_len;
                    let room = budget.encoded_limit().saturating_sub(overhead);
                    Budget {
                        bytes: room.clamp(fair, fair + extra),
                        tokens: budget.tokens,
                    }
                };
                let reply =
                    read::prepare(&req, scope, limit, ceiling, crate::source::Scan::new(None))?;
                let p = match reply {
                    DocumentReply::Batch(window) => {
                        entries = window.entries;
                        extra = extra.saturating_sub(window.hits.extra_bytes(limit));
                        let (page, whole) = window.page.finish_batch(window.hits, limit);
                        upgrade = whole;
                        page?
                    }
                    reply => reply.pack()?,
                };
                Ok((p.is_done(), p.into_json()))
            }
        });
        let detail = entries.filter(|_| result.is_ok());
        let (mut done, mut wire) = result.unwrap_or_else(|fault| error_item(fault, op, name));
        if text {
            // A short complete page can be cheaper than its error or cursor.
            // In a byte-only batch this needs no second allocation decision.
            if budget.token_limit().is_none()
                && upgrade
                    .as_ref()
                    .is_some_and(|p| p.as_json().len() <= wire.len())
            {
                wire = upgrade.take().unwrap().into_json();
                done = true;
            } else if fuller.is_some() || text_fallback.is_some() {
                upgrade = None;
            }
        }
        if !counts {
            charge(&mut remaining, &mut token_room, &wire);
        }
        if upgrade.is_some() && fuller.is_none() {
            if text {
                text_fallback = Some(rows.clone());
            } else {
                text_fallback = None;
                fuller = Some(rows.clone());
            }
        }
        if let Some(all) = fuller.as_mut().or(text_fallback.as_mut()) {
            let (candidate, ready, meta) = match &upgrade {
                Some(page) => (page.as_json(), true, entries),
                None => (wire.as_str(), done, detail),
            };
            if all.body.len() + candidate.len() < budget.encoded_limit() {
                all.push(candidate, ready, meta);
            } else {
                text_fallback = None;
                if fuller.is_some() {
                    fuller = None;
                    extra = 0;
                }
            }
        }
        rows.push(&wire, done, detail);
    }
    if let Some(all) = fuller.or(text_fallback) {
        if let Ok(reply) = all.pack(budget, out.clone(), false, remaining, token_room) {
            return Ok(reply);
        }
    }
    rows.pack(budget, out, counts, remaining, token_room)
}

const HEAD: &str = r#"{"items":["#;

#[derive(Clone)]
struct Rows {
    body: String,
    listings: Vec<(usize, usize)>,
    complete: bool,
}

impl Rows {
    fn new() -> Self {
        Self {
            body: HEAD.into(),
            listings: Vec::new(),
            complete: true,
        }
    }

    fn push(&mut self, wire: &str, done: bool, entries: Option<usize>) {
        if self.body.len() > HEAD.len() {
            self.body.push(',');
        }
        if let Some(entries) = entries {
            self.listings.push((self.body.len() + 1, entries));
        }
        self.complete &= done;
        self.body.push_str(wire);
    }

    fn pack(
        self,
        budget: Budget,
        mut out: Value,
        counts: bool,
        remaining: usize,
        token_room: Option<u64>,
    ) -> Result<Payload> {
        let Self {
            mut body,
            listings,
            complete,
        } = self;
        if complete {
            out["state"] = "done".into();
        }
        let tail = out.to_string();
        body.push_str(tail.strip_prefix(HEAD).expect("batch envelope"));
        if !listings.is_empty() {
            if let Some(payload) = listing_details(&body, &listings, budget, &out) {
                return Ok(payload);
            }
        }
        if counts && (body.len() >= budget.bytes || token_room.is_some()) {
            // Only tight counts can need a second representation. Never parse a
            // file's records, line data or document contents on this path.
            if body.len() < budget.bytes {
                if let Some(payload) = budget.pack_encoded(body.clone(), &out, None) {
                    return Ok(payload);
                }
            }
            return fit_counts(&body, budget, remaining, token_room);
        }
        budget
            .pack_encoded(body, &out, None)
            .ok_or_else(Fault::budget)
    }
}

// Add optional ZIP details only after all files have had their share.
// Positions are just inside each child's opening brace, never in user data.
fn listing_details(
    body: &str,
    listings: &[(usize, usize)],
    budget: Budget,
    out: &Value,
) -> Option<Payload> {
    use std::fmt::Write;
    const FIRST: &str = r#""first":true,"#;
    const MIN: usize = r#""entries":0,"format":"zip","#.len();
    let bytes = body.len()
        + listings
            .iter()
            .map(|(_, n)| MIN + n.checked_ilog10().unwrap_or(0) as usize)
            .sum::<usize>();
    if bytes >= budget.encoded_limit() {
        return None;
    }
    let mut detailed = String::with_capacity(bytes);
    let mut start = 0;
    for &(at, entries) in listings {
        detailed.push_str(&body[start..at]);
        write!(detailed, r#""entries":{entries},"#).unwrap();
        start = at;
        // Keep the canonical key order even with --first.
        if body[at..].starts_with(FIRST) {
            detailed.push_str(FIRST);
            start += FIRST.len();
        }
        detailed.push_str(r#""format":"zip","#);
    }
    detailed.push_str(&body[start..]);
    budget.pack_encoded(detailed, out, None)
}

fn charge(remaining: &mut usize, room: &mut Option<u64>, wire: &str) {
    *remaining = remaining.saturating_sub(wire.len() + 1);
    if let Some(n) = room {
        *n = n.saturating_sub(tokens::measure(wire) as u64 + 1);
    }
}

fn fit_counts(
    body: &str,
    budget: Budget,
    mut remaining: usize,
    mut room: Option<u64>,
) -> Result<Payload> {
    let mut summary: Value = serde_json::from_str(body).map_err(|_| Fault::budget())?;
    let items = summary["items"].as_array().expect("batch items");
    let count = items.len();
    if items.iter().any(|x| x["names_only"] == true) {
        let mut lean = summary.clone();
        for item in lean["items"].as_array_mut().expect("batch items") {
            crate::archive::omit_listing_details(item);
        }
        if let Ok(payload) = budget.pack(lean) {
            return Ok(payload);
        }
    }
    // The aggregate really is too large. Restore ordinary share order,
    // including per-item optional fields, without another scan.
    summary["state"] = "partial".into();
    for (i, item) in summary["items"]
        .as_array_mut()
        .expect("batch items")
        .iter_mut()
        .enumerate()
    {
        let limit = share(remaining, room, count - i);
        if item["state"] == "done" {
            while !limit.fits(item) {
                if !crate::archive::trim_listing(item) {
                    *item = child(Fault::budget().response("search"), &item["resource"]);
                    break;
                }
            }
        }
        charge(&mut remaining, &mut room, &item.to_string());
    }
    budget.pack(summary)
}

fn error_item(fault: Fault, op: Op, name: &Value) -> (bool, String) {
    let mut item = fault.response(op.name());
    // Keep optional hints single-file so they cannot displace other results.
    fault.shorten(&mut item);
    normalize(item, name)
}

fn normalize(item: Value, name: &Value) -> (bool, String) {
    (item["state"] == "done", child(item, name).to_string())
}

fn child(mut item: Value, name: &Value) -> Value {
    let obj = item.as_object_mut().expect("object reply");
    obj.remove("v");
    obj.remove("op");
    if obj.get("next").is_some_and(Value::is_null) {
        obj.remove("next");
    }
    obj.insert("resource".into(), name.clone());
    item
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
