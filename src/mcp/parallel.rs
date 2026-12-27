//! Optional overlap for an independent, small read during a longer call.
//! The normal session owns caches, batch workers and pipeline execution.
//! The reader can answer one plain read using the same root and tool grants.
use super::{decode, frame, Response, Session};
use serde_json::Value;
use std::{
    io::{self, BufRead},
    sync::mpsc,
    thread,
};

/// This predicate only schedules calls. Both paths still use Session::handle
/// to validate the RPC envelope, allowed tools, paths, arguments and budget.
fn foreground(message: &Value) -> bool {
    if message["method"] != "tools/call" {
        return true;
    }
    let params = &message["params"];
    let Some(args) = params["arguments"].as_object() else {
        return false;
    };
    if !args.get("resource").is_some_and(Value::is_string)
        || args
            .get("max_bytes")
            .is_some_and(|v| crate::query::exact_u64(v).is_none_or(|n| n > 65536))
    {
        return false;
    }
    match params["name"].as_str() {
        Some("io_inspect") => args.keys().all(|k| {
            matches!(
                k.as_str(),
                "resource"
                    | "max_bytes"
                    | "max_tokens"
                    | "max_scan_bytes"
                    | "capabilities"
                    | "compact"
            )
        }),
        Some("io_read") => {
            (args.get("full") == Some(&Value::Bool(true))
                || args.contains_key("lines")
                || args.contains_key("bytes"))
                && args.keys().all(|k| {
                    matches!(
                        k.as_str(),
                        "resource"
                            | "max_bytes"
                            | "max_tokens"
                            | "max_scan_bytes"
                            | "full"
                            | "lines"
                            | "bytes"
                            | "limit"
                            | "cursor"
                            | "offsets"
                            | "compact"
                            | "encoding"
                            | "as"
                    ) || (k == "packed" && args.contains_key("lines"))
                })
        }
        _ => false,
    }
}

/// The main thread owns stdout. It can exit on a broken output pipe even
/// when the input thread is blocked waiting for another frame. On normal
/// EOF, drain all accepted work and join both threads before returning.
pub(super) fn serve(session: Session) -> io::Result<()> {
    let (tx, rx) = mpsc::sync_channel::<Response>(0);
    let input = thread::Builder::new().spawn(move || run(session, io::stdin().lock(), tx))?;
    let mut out = io::BufWriter::new(io::stdout().lock());
    for response in rx {
        response.line(&mut out)?;
    }
    input
        .join()
        .map_err(|_| io::Error::other("MCP input interrupted"))?
}

fn run(
    mut session: Session,
    mut reader: impl BufRead,
    responses: mpsc::SyncSender<Response>,
) -> io::Result<()> {
    if session.scope.allows_write() || session.scope.allow_edit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Expected a read-only session",
        ));
    }
    let mut local = Session {
        scope: session.scope.for_batch_worker(),
        tools: session.tools.clone(),
        pipeline: session.pipeline,
        write_root: None,
        structured_only: session.structured_only,
        legacy_initialized: false,
        plans: None,
        store: None,
        status: false,
    };
    let send = |response| {
        responses
            .send(response)
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "MCP output closed"))
    };
    thread::scope(|threads| {
        // One running call and at most one queued message in this channel.
        // Additional requests apply backpressure at the stdio reader.
        let (tx, rx) = mpsc::sync_channel::<(bool, Value)>(1);
        let worker = thread::Builder::new().spawn_scoped(threads, move || -> io::Result<()> {
            #[cfg(windows)]
            let _previews = crate::image::preview_session();
            for (initialized, message) in rx {
                // Arrival order controls the handshake even if replies race.
                session.legacy_initialized = initialized;
                if let Some(response) = session.handle(message) {
                    send(response)?;
                }
            }
            Ok(())
        })?;
        let mut buf = Vec::new();
        while frame(&mut reader, &mut buf)? {
            match decode(&buf) {
                Err(response) => send(response)?,
                Ok(message) if foreground(&message) => {
                    if let Some(response) = local.handle(message) {
                        send(response)?;
                    }
                }
                Ok(message) => {
                    if tx.send((local.legacy_initialized, message)).is_err() {
                        break;
                    }
                }
            }
        }
        drop(tx);
        worker
            .join()
            .map_err(|_| io::Error::other("MCP worker interrupted"))?
    })
}

#[cfg(test)]
mod tests {
    use super::foreground;
    use serde_json::json;

    #[test]
    fn compact_single_file_inspections_still_use_the_short_read_lane() {
        let mut call = json!({"method":"tools/call","params":{"name":"io_inspect",
            "arguments":{"resource":"config.txt","compact":true}}});
        assert!(foreground(&call));
        call["params"]["arguments"]["fields"] = json!(true);
        assert!(!foreground(&call));
    }

    #[test]
    fn packed_explicit_lines_keep_foreground_eligibility() {
        let mut call = json!({"method":"tools/call", "params":{"name":"io_read",
            "arguments":{"resource":"config.txt", "lines":"1-3", "compact":true}}});
        assert!(foreground(&call));
        call["params"]["arguments"]["packed"] = json!(true);
        assert!(foreground(&call));
        call["params"]["arguments"]["max_bytes"] = json!(65536);
        assert!(foreground(&call));
        call["params"]["arguments"]["max_bytes"] = json!(65536.0);
        assert!(foreground(&call));
        call["params"]["arguments"]["max_bytes"] = json!(65536.01);
        assert!(!foreground(&call));
        call["params"]["arguments"]["max_bytes"] = json!(65537);
        assert!(!foreground(&call));

        for args in [
            json!({"resource":["a.txt","b.txt"], "lines":"1-3", "packed":true}),
            json!({"resource":"config.txt", "full":true, "packed":true}),
            json!({"resource":"config.txt", "bytes":"0:12", "packed":true}),
            json!({"resource":"config.txt", "records":"1-3", "packed":true}),
        ] {
            call["params"]["arguments"] = args;
            assert!(!foreground(&call));
        }
    }
}
