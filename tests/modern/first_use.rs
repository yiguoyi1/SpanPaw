//! First requests and tool discovery across CLI and MCP.
use super::*;

#[test]
fn compact_inspect_keeps_evidence_and_fits_fields_before_truncation() {
    let w = workspace();
    let d = w.path();
    let file = "telemetry-2026-12-24.jsonl";
    fs::write(
        d.join(file),
        "{\"status\":503,\"job\":\"build\"}\n{\"status\":200}\n",
    )
    .unwrap();
    for mut args in [
        vec!["inspect", "."],
        vec!["inspect", file],
        vec!["inspect", file, "--edit-hints"],
        vec![
            "inspect",
            file,
            "--fields",
            "--sample-rows",
            "1",
            "--capabilities",
        ],
    ] {
        let mut expected = run(d, &args);
        let map = expected.as_object_mut().unwrap();
        assert_eq!(map.remove("op"), Some(json!("inspect")));
        assert_eq!(map.remove("resource"), Some(json!(args[1])));
        assert!(expected["version"].is_string());
        args.push("--compact");
        assert_eq!(run(d, &args), expected);
    }

    let mut fields = run(d, &["inspect", file, "--fields"]);
    fields.as_object_mut().unwrap().remove("op");
    fields.as_object_mut().unwrap().remove("resource");
    let cap = (fields.to_string().len() + 1).to_string();
    let reply = pipe(
        d,
        &[
            "inspect",
            file,
            "--fields",
            "--compact",
            "--max-bytes",
            &cap,
        ],
        b"",
    );
    assert!(reply.status.success(), "{reply:?}");
    assert!(reply.stdout.len() <= cap.parse().unwrap());
    assert_eq!(
        serde_json::from_slice::<Value>(&reply.stdout).unwrap(),
        fields
    );
    assert_eq!(fields["truncated"], false);

    let batch = run(d, &["inspect", file, ".", "--compact"]);
    assert_eq!(batch["items"][0]["resource"], file);
    assert_eq!(batch["items"][1]["resource"], ".");
}

#[test]
fn batch_field_discovery_preserves_room_for_a_wide_later_header() {
    let w = workspace();
    let d = w.path();
    let mut many = json!({});
    for i in 0..12 {
        many[format!("{i:03}kk")] = i.into();
    }
    let wide = "k".repeat(124);
    fs::write(d.join("big.json"), many.to_string()).unwrap();
    fs::write(d.join("wide.json"), json!({(wide.as_str()):0}).to_string()).unwrap();

    // Both files fit this v0.9.8 budget if the first schema shares it fairly.
    let mut args = vec![
        "inspect",
        "big.json",
        "wide.json",
        "--fields",
        "--max-bytes",
        "678",
    ];
    let result = run(d, &args);
    assert_eq!(result["state"], "done");
    assert_eq!(result["items"][0]["truncated"], true);
    assert_eq!(result["items"][1]["truncated"], false);
    assert_eq!(
        result["items"][1]["fields"][format!("/{wide}")],
        json!(["number"])
    );
    args.push("--compact");
    assert_eq!(run(d, &args), result);
}

#[test]
fn compact_inspect_is_discoverable_and_consistent_over_mcp() {
    let w = workspace();
    fs::write(w.path().join("jobs.csv"), "job,status\nbuild,failed\n").unwrap();
    let replies = exchange(
        w.path(),
        false,
        &[
            modern(1, "tools/list", json!({})),
            modern(
                2,
                "tools/call",
                json!({"name":"io_inspect","arguments":{"resource":"jobs.csv","fields":true,"compact":true}}),
            ),
        ],
    );
    let inspect = replies[0]["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["name"] == "io_inspect")
        .unwrap();
    assert_eq!(
        inspect["inputSchema"]["properties"]["compact"]["type"],
        "boolean"
    );
    let body = &replies[1]["result"]["structuredContent"];
    assert_eq!(body["state"], "done", "{body}");
    assert!(body.get("resource").is_none() && body.get("op").is_none());
    assert!(body["version"].is_string());
    assert_eq!(body["coverage"], "header");
    assert_eq!(body["fields"]["status"], json!(["string"]));
}

#[test]
fn cli_routes_json_fields_and_search_mistakes_without_using_the_value() {
    let w = workspace();
    for (args, hints) in [
        (
            vec!["query", "src.json", "--path=/private"],
            vec!["read --path", "query --array"],
        ),
        (
            vec!["query", "src.json", "--fields", "private"],
            vec!["query --select", "inspect --fields"],
        ),
        (
            vec!["query", "src.json", "--lines", "private"],
            vec!["query --rows"],
        ),
        (
            vec!["read", "src.json", "--select", "private"],
            vec!["query --select"],
        ),
        (
            vec!["read", "src.json", "--array", "private"],
            vec!["query --array"],
        ),
        (
            vec!["search", "src.json", "--pattern", "private"],
            vec!["search --contains", "literal"],
        ),
        (
            vec!["search", "src.json"],
            vec!["-e TEXT", "--contains=--count"],
        ),
        (
            vec!["search", "src.json", "-e", "--count"],
            vec!["--contains=--count"],
        ),
    ] {
        let reply = pipe(w.path(), &args, b"");
        assert_eq!(reply.status.code(), Some(2), "{args:?}");
        let v: Value = serde_json::from_slice(&reply.stdout).unwrap();
        assert_eq!(v["error"]["code"], "INVALID_ARGUMENT");
        let msg = v["error"]["message"].as_str().unwrap();
        assert!(
            !msg.contains("private") && hints.iter().all(|h| msg.contains(h)),
            "{args:?} -> {msg}"
        );
    }

    // Follow the two suggested JSON routes against the same input.
    fs::write(w.path().join("src.json"), r#"{"jobs":[{"id":7},{"id":8}]}"#).unwrap();
    let one = run(w.path(), &["read", "src.json", "--path", "/jobs/0/id"]);
    assert_eq!(one["items"][0]["value"], 7);
    let rows = run(
        w.path(),
        &["query", "src.json", "--array", "/jobs", "--count"],
    );
    assert_eq!(rows["count"], 2);
}

#[test]
fn small_cli_errors_keep_the_action_without_echoing_input() {
    let d = Path::new("examples");
    for (args, hints) in [
        (
            vec!["query", "settings.json", "--path", "/private"],
            vec!["--array", "--path"],
        ),
        (
            vec!["query", "jobs.csv", "--fields", "private"],
            vec!["--select"],
        ),
        (vec!["search", "build.log"], vec!["-e TEXT"]),
        (
            vec!["read", "settings.json", "--path", "private.name"],
            vec!["/"],
        ),
    ] {
        for cap in [["--max-bytes", "160"], ["--max-tokens", "40"]] {
            let mut request = args.clone();
            request.extend(cap);
            let reply = pipe(d, &request, b"");
            let v = common::decode(&reply, 2);
            assert_eq!(v["error"]["code"], "INVALID_ARGUMENT");
            let message = v["error"]["message"].as_str().unwrap_or_default();
            assert!(
                hints.iter().all(|s| message.contains(s)) && !message.contains("private"),
                "{request:?} {v}"
            );
        }
    }
}

#[test]
fn json_search_offers_a_working_view_even_on_a_search_only_server() {
    let d = Path::new("examples");
    for explicit in [false, true] {
        let mut args = vec![
            "search",
            "settings.json",
            "-e",
            "server",
            "--view",
            "records",
        ];
        let mut body = json!({"resource":"settings.json","contains":"server","view":"records"});
        if explicit {
            args.extend(["--as", "json"]);
            body["as"] = json!("json");
        }
        let err = common::decode(&pipe(d, &args, b""), 3);
        assert_eq!(err["error"]["code"], "UNSUPPORTED");
        let msg = err["error"]["message"].as_str().unwrap();
        assert!(
            msg.contains("--view lines") && !msg.contains("--as"),
            "{err}"
        );
        args[5] = "lines";
        let hit = run(d, &args);
        assert_eq!(hit["items"][0]["at"]["line"], 4);
        let search = |id, body: &Value| {
            modern(
                id,
                "tools/call",
                json!({"name":"io_search","arguments":body}),
            )
        };
        let first = search(1, &body);
        body["view"] = json!("lines");
        let reply = with_options(d, &["--tools", "search"], &[first, search(2, &body)]);
        let msg = reply[0]["result"]["structuredContent"]["error"]["message"]
            .as_str()
            .unwrap();
        assert!(
            msg.contains("lines")
                && msg.contains("view")
                && !msg.contains("--")
                && !msg.contains("io_query"),
            "{msg}"
        );
        assert_eq!(
            reply[1]["result"]["structuredContent"]["items"],
            hit["items"]
        );
    }
}

#[test]
fn reading_rows_on_a_json_document_offers_working_choices() {
    let d = Path::new("examples");
    for args in [
        vec!["read", "settings.json", "--rows", "1"],
        vec!["read", "settings.json", "--rows", "1", "--as", "json"],
    ] {
        let v = common::decode(&pipe(d, &args, b""), 3);
        let msg = v["error"]["message"].as_str().unwrap();
        assert_eq!(v["error"]["code"], "UNSUPPORTED");
        assert!(
            msg.contains("read --path") && msg.contains("query --array") && !msg.contains("--as"),
            "{v}"
        );
    }
    let value = run(d, &["read", "settings.json", "--path", "/targets/0"]);
    let row = run(
        d,
        &[
            "query",
            "settings.json",
            "--array",
            "/targets",
            "--rows",
            "1",
        ],
    );
    assert_eq!(value["items"][0]["value"], row["items"][0]["value"]);
    let frame = modern(
        1,
        "tools/call",
        json!({"name":"io_read","arguments":{"resource":"settings.json","rows":1}}),
    );
    for tools in ["read", "read,query"] {
        let reply = with_options(d, &["--tools", tools], std::slice::from_ref(&frame));
        let err = &reply[0]["result"]["structuredContent"]["error"];
        let msg = err["message"].as_str().unwrap();
        assert!(msg.contains("path") && !msg.contains("--"), "{err}");
        assert_eq!(msg.contains("query"), tools.contains("query"), "{err}");
    }
}

#[test]
fn mcp_routes_use_schema_names_and_respect_the_enabled_tools() {
    let w = workspace();
    let cases = [
        ("query", json!({"path":"/private"}), "array", "io_read"),
        (
            "query",
            json!({"fields":["private"]}),
            "select",
            "io_inspect",
        ),
        ("query", json!({"lines":"private"}), "rows", ""),
        ("read", json!({"array":"/private"}), "array", "io_query"),
        ("search", json!({"pattern":"private"}), "contains", ""),
        ("search", json!({}), "contains", ""),
        ("read", json!({"where":["private"]}), "where", "io_query"),
        (
            "read",
            json!({"contains":"private"}),
            "contains",
            "io_search",
        ),
    ];
    for (op, mut args, field, other) in cases {
        args["resource"] = "missing".into();
        let frame = modern(
            1,
            "tools/call",
            json!({"name":format!("io_{op}"),"arguments":args}),
        );
        let mut tiny = frame.clone();
        tiny["id"] = 2.into();
        tiny["params"]["arguments"]["max_tokens"] = 33.into();
        for reply in exchange(w.path(), false, &[frame.clone(), tiny]) {
            let err = &reply["result"]["structuredContent"]["error"];
            assert_eq!(err["code"], "INVALID_ARGUMENT", "{err}");
            let msg = err["message"].as_str().unwrap_or_default();
            assert!(
                msg.contains(field)
                    && msg.contains(other)
                    && !msg.contains("--")
                    && !msg.contains("private"),
                "{op}: {err}"
            );
        }

        if !other.is_empty() {
            let out = pipe(
                w.path(),
                &["mcp", "--root", ".", "--tools", op],
                format!("{frame}\n").as_bytes(),
            );
            let reply: Value = serde_json::from_slice(&out.stdout).unwrap();
            let err = &reply["result"]["structuredContent"]["error"];
            let msg = err["message"].as_str().unwrap();
            assert!(
                !msg.contains(other) && !msg.contains("private"),
                "{op}: {msg}"
            );
            if op == "query" {
                assert!(msg.contains(field), "{msg}");
            }
        }
    }
}

#[test]
fn range_errors_do_not_recommend_the_rejected_view() {
    let w = workspace();
    for (op, view, allowed) in [
        ("search", "pages", "slides"),
        ("search", "paragraphs", "lines"),
        ("query", "lines", "records"),
        ("diff", "records", "bytes"),
        ("read", "cells", "pages"),
    ] {
        let mut args = json!({"resource":"a","view":view,"range":{"first":1,"last":2}});
        if op == "search" {
            args["contains"] = "api".into();
        } else if op == "diff" {
            args["other"] = "b".into();
        }
        let frame = modern(
            1,
            "tools/call",
            json!({"name":format!("io_{op}"),"arguments":args}),
        );
        let reply = exchange(w.path(), false, &[frame]);
        let error = &reply[0]["result"]["structuredContent"]["error"];
        assert_eq!(error["code"], "INVALID_ARGUMENT");
        let msg = error["message"].as_str().unwrap();
        assert!(msg.contains(allowed) && !msg.contains(view), "{op}: {msg}");
    }
}

#[test]
fn directory_search_suggests_a_glob_without_losing_hit_locations() {
    let tmp = workspace();
    let d = tmp.path();
    fs::write(d.join("app.log"), "ok\nERROR\n").unwrap();
    let mut args = vec!["search", ".", "-e", "ERROR", "--locations"];
    let failure = pipe(d, &args, b"");
    let error: Value = serde_json::from_slice(&failure.stdout).unwrap();
    assert!(
        error["error"]["message"]
            .as_str()
            .unwrap()
            .contains("--glob"),
        "{error}"
    );
    args.extend(["--glob", "*.log"]);
    let found = run(d, &args);
    assert_eq!(found["items"][0]["at"]["line"], 2);
    let args = json!({"resource":".","contains":"ERROR","locations":true});
    let call = |id, a| modern(id, "tools/call", json!({"name":"io_search","arguments":a}));
    let mut fixed = args.clone();
    fixed["glob"] = "*.log".into();
    let replies = exchange(d, false, &[call(1, args), call(2, fixed)]);
    let message = replies[0]["result"]["structuredContent"]["error"]["message"]
        .as_str()
        .unwrap();
    assert!(
        message.contains("glob") && !message.contains("--glob"),
        "{message}"
    );
    assert_eq!(
        replies[1]["result"]["structuredContent"]["items"],
        found["items"]
    );
}

#[test]
fn mcp_missing_resource_does_not_confuse_a_filename_with_a_selector() {
    let w = workspace();
    for (tool, args) in [
        ("io_read", json!({"path":"private.json"})),
        ("io_query", json!({"path":"private.json"})),
        (
            "io_search",
            json!({"file":"private.json","contains":"private"}),
        ),
    ] {
        let replies = exchange(
            w.path(),
            false,
            &[modern(
                1,
                "tools/call",
                json!({"name":tool,"arguments":args}),
            )],
        );
        let msg = replies[0]["result"]["structuredContent"]["error"]["message"]
            .as_str()
            .unwrap();
        assert!(
            msg.contains("resource") && !msg.contains("private"),
            "{msg}"
        );
        if tool == "io_read" {
            assert!(msg.contains("JSON Pointer"), "{msg}");
        }
    }
}

#[test]
fn agent_help_topics_offer_real_flags_and_examples_at_bounded_cost() {
    let w = workspace();
    let enc = tiktoken_rs::o200k_base_singleton();
    for (topic, flag) in [
        ("inspect", "--compact"),
        ("read", "--path"),
        ("query", "--array"),
        ("search", "--contains"),
        ("sample", "--limit"),
        ("diff", "--view"),
        ("write", "--if-source-version"),
        ("edit", "--if-plan"),
        ("pipeline", "--from-search"),
        ("mcp", "--tools"),
        ("next", "--max-tokens"),
        ("status", "--receipt-dir"),
    ] {
        let result = pipe(w.path(), &["help", "--agent", topic], b"");
        assert!(
            result.status.success() && result.stderr.is_empty(),
            "{result:?}"
        );
        let body = String::from_utf8(result.stdout).unwrap();
        let count = enc.encode_ordinary(&body).len();
        assert!(count <= 500, "{topic} has {count} tokens");
        assert!(
            body.contains("Usage:") && body.contains(flag) && body.contains("--root"),
            "{body}"
        );
        if matches!(topic, "write" | "edit" | "pipeline") {
            for key in ["--dry-run", "--if-plan", "--idempotency-key"] {
                assert!(body.contains(key), "{topic} missing {key}");
            }
        }
        if topic == "write" {
            assert!(
                body.contains("--if-plan PLAN") && body.contains("approval"),
                "{body}"
            );
        }
        if topic == "pipeline" {
            assert!(
                body.contains("top-level return") && body.contains("last step"),
                "{body}"
            );
        }
        if topic == "status" {
            assert!(
                body.contains("receipt.committed") && body.contains("observed"),
                "{body}"
            );
        }
        if topic == "query" {
            assert!(
                body.contains("/targets") && body.contains("--where") && body.contains("--select"),
                "{body}"
            );
        }
    }
    assert_eq!(fs::read_dir(w.path()).unwrap().count(), 0);
}

#[test]
fn write_help_distinguishes_filtered_exports_from_raw_stdout() {
    let d = Path::new("examples");
    for args in [vec!["write", "--help"], vec!["help", "--agent", "write"]] {
        let out = pipe(d, &args, b"");
        assert!(out.status.success());
        let help = String::from_utf8(out.stdout).unwrap();
        assert!(
            help.contains("new file")
                && help.contains("raw stdout")
                && help.contains("--rows")
                && help.contains("--path"),
            "{help}"
        );
    }
    let filtered = pipe(
        d,
        &[
            "write",
            "-",
            "--from",
            "jobs.csv",
            "--where",
            "status=failed",
            "--receipt",
        ],
        b"",
    );
    assert_eq!(filtered.status.code(), Some(2));
    assert!(filtered.stdout.is_empty());
    let message: Value = serde_json::from_slice(&filtered.stderr).unwrap();
    assert_eq!(message["committed"], false);
    let raw = pipe(
        d,
        &[
            "write",
            "-",
            "--from",
            "jobs.csv",
            "--lines",
            "1",
            "--receipt",
        ],
        b"",
    );
    assert!(raw.status.success());
    let source = fs::read(d.join("jobs.csv")).unwrap();
    assert_eq!(
        raw.stdout,
        source.split_inclusive(|&b| b == b'\n').next().unwrap()
    );
}

#[test]
fn parent_components_are_rejected_with_a_path_free_correction() {
    let w = workspace();
    let root = w.path();
    fs::create_dir(root.join("private")).unwrap();
    fs::write(root.join("private/x"), "data").unwrap();
    for rejected in ["private/../private", r"private\..\private"] {
        let v = common::decode(&pipe(root, &["--root", rejected, "inspect", "x"], b""), 3);
        assert_eq!(v["error"]["code"], "ACCESS_DENIED");
        let message = v["error"]["message"].as_str().unwrap();
        assert!(
            message.contains("..") && !message.contains("private"),
            "{v}"
        );
    }
    assert_eq!(
        run(root, &["--root", "private", "inspect", "x"])["state"],
        "done"
    );
}

#[test]
fn agent_help_accepts_a_global_root_without_opening_it() {
    let w = workspace();
    for lookup in [
        &["help", "--agent"][..],
        &["help", "--agent", "read"],
        &["help", "--agent", "query", "--where"],
        &["help", "--agent", "write", "--root"],
    ] {
        let expected = pipe(w.path(), lookup, b"");
        assert!(expected.status.success());
        for root in [&["--root", "not created"][..], &["--root=help"]] {
            let args = [root, lookup].concat();
            let actual = pipe(w.path(), &args, b"");
            assert!(
                actual.status.success() && actual.stderr.is_empty(),
                "{args:?}"
            );
            assert_eq!(actual.stdout, expected.stdout, "{args:?}");
        }
    }
    for args in [
        &["--root", "--oops", "help", "--agent"][..],
        &["--root", "help", "--agent"],
        &["--root=.", "help", "--agent", "write", "--text", "extra"],
    ] {
        assert_eq!(pipe(w.path(), args, b"").status.code(), Some(2), "{args:?}");
    }
    assert_eq!(fs::read_dir(w.path()).unwrap().count(), 0);
}

#[test]
fn agent_help_option_is_a_lookup_without_parsing_or_executing_user_input() {
    let w = workspace();
    for (topic, flag, meaning) in [
        ("query", "--where", "EXPRESSION"),
        ("edit", "--where", "EXPRESSION"),
        ("write", "--where", "EXPRESSION"),
        ("mcp", "--root", ".."),
        ("search", "-e", "--contains"),
        ("read", "--max-tokens", "o200k_base"),
        ("edit", "--replace", "OLD"),
        ("mcp", "--write-root", "SUBDIR"),
        ("pipeline", "--file", "PLAN.json"),
        ("pipeline", "--from-search", "--locations"),
        ("status", "--max-bytes", "LF"),
        ("status", "--max-tokens", "o200k_base"),
    ] {
        let result = pipe(w.path(), &["help", "--agent", topic, flag], b"");
        assert!(
            result.status.success() && result.stderr.is_empty(),
            "{result:?}"
        );
        let body = String::from_utf8(result.stdout).unwrap();
        assert!(body.contains(meaning) && body.contains(flag), "{body}");
        if flag == "--where" {
            assert!(body.contains("trim") && body.contains("object"), "{body}");
        }
        if cfg!(windows) && flag == "--where" {
            assert!(
                body.contains("PowerShell 5.1")
                    && body.contains(r#"'ok === \"false\"'"#)
                    && body.contains("'ok === false'"),
                "{body}"
            );
        }
        if flag == "--from-search" {
            for marker in [
                "search examples/canary",
                "--packed",
                "--first",
                "--cursor",
                "done",
            ] {
                assert!(body.contains(marker), "{body}");
            }
        }
        if topic == "query" && flag == "--where" {
            assert!(body.contains("XLSX") && body.contains("==="), "{body}");
        }
        assert!(
            tiktoken_rs::o200k_base_singleton()
                .encode_ordinary(&body)
                .len()
                <= 120,
            "{body}"
        );
    }
    for args in [
        vec!["help", "--agent", "query", "--path"],
        vec!["help", "--agent", "write", "--text=private"],
        vec!["help", "--agent", "edit", "--dry-run", "private"],
        vec!["help", "--agent", "private"],
    ] {
        let out = pipe(w.path(), &args, b"");
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        let body: Value = serde_json::from_slice(&out.stdout).unwrap();
        let msg = body["error"]["message"].as_str().unwrap();
        assert!(!msg.contains("private"), "{msg}");
        if args[2] == "query" {
            assert!(
                msg.contains("read --path") && msg.contains("query --array"),
                "{msg}"
            );
        }
    }
    assert_eq!(fs::read_dir(w.path()).unwrap().count(), 0);
}

#[test]
fn mcp_diff_distinguishes_a_complete_match_from_a_short_scan() {
    let w = workspace();
    fs::write(w.path().join("a"), "same head, different tail").unwrap();
    fs::write(w.path().join("b"), "same head, other tail").unwrap();
    let replies = exchange(
        w.path(),
        false,
        &[
            modern(1, "tools/list", json!({})),
            modern(
                2,
                "tools/call",
                json!({"name":"io_diff", "arguments":{"resource":"a", "other":"a"}}),
            ),
            modern(
                3,
                "tools/call",
                json!({"name":"io_diff", "arguments":{"resource":"a", "other":"b", "max_scan_bytes":1}}),
            ),
        ],
    );
    for (i, state) in [(1, "done"), (2, "partial")] {
        let page = &replies[i]["result"]["structuredContent"];
        assert_eq!(page["state"], state, "{page}");
        assert_eq!(page["items"], json!([]));
        assert!(page.get("equal").is_none());
    }
    let diff = replies[0]["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "io_diff")
        .unwrap();
    let hint = diff["description"].as_str().unwrap();
    assert!(
        hint.contains("done") && hint.contains("items") && hint.contains("every page"),
        "{hint}"
    );
}

#[test]
fn mcp_discovery_distinguishes_one_json_value_from_an_array_of_records() {
    let w = workspace();
    let list = exchange(w.path(), false, &[modern(1, "tools/list", json!({}))]);
    let tools = list[0]["result"]["tools"].as_array().unwrap();
    for (op, key, hint) in [
        ("io_read", "path", "/targets/0/name"),
        ("io_query", "array", "/targets"),
        ("io_inspect", "compact", "path"),
    ] {
        let tool = tools.iter().find(|t| t["name"] == op).unwrap();
        let arg = &tool["inputSchema"]["properties"][key];
        assert!(
            arg["description"]
                .as_str()
                .is_some_and(|s| s.contains(hint)),
            "{op} {arg}"
        );
    }
}

#[test]
fn mcp_first_call_accepts_scalar_read_coordinates_and_one_condition() {
    let w = workspace();
    let root = w.path();
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
    for name in [
        "build.log",
        "incident.pdf",
        "incident.docx",
        "incident.pptx",
        "jobs.csv",
        "traffic.jsonl",
    ] {
        fs::copy(examples.join(name), root.join(name)).unwrap();
    }
    let pairs = [
        (
            "io_read",
            json!({"resource":"build.log","lines":4}),
            json!({"resource":"build.log","lines":"4"}),
        ),
        (
            "io_read",
            json!({"resource":"incident.pdf","pages":2}),
            json!({"resource":"incident.pdf","pages":"2"}),
        ),
        (
            "io_read",
            json!({"resource":"incident.docx","paragraphs":14}),
            json!({"resource":"incident.docx","paragraphs":"14"}),
        ),
        (
            "io_read",
            json!({"resource":"incident.pptx","slides":3}),
            json!({"resource":"incident.pptx","slides":"3"}),
        ),
        (
            "io_query",
            json!({"resource":"jobs.csv","rows":2,"select":["job","code"]}),
            json!({"resource":"jobs.csv","rows":"2","select":["job","code"]}),
        ),
        (
            "io_query",
            json!({"resource":"jobs.csv","where":"status = failed","select":["job"]}),
            json!({"resource":"jobs.csv","where":["status = failed"],"select":["job"]}),
        ),
        (
            "io_query",
            json!({"resource":"traffic.jsonl","pointers":true,"where":"/http/status >= 500","count":true}),
            json!({"resource":"traffic.jsonl","pointers":true,"where":["/http/status >= 500"],"count":true}),
        ),
    ];
    for (name, short, long) in pairs {
        let calls = [
            modern(1, "tools/call", json!({"name":name,"arguments":short})),
            modern(2, "tools/call", json!({"name":name,"arguments":long})),
        ];
        let reply = exchange(root, false, &calls);
        let got = &reply[0]["result"]["structuredContent"];
        let expected = &reply[1]["result"]["structuredContent"];
        assert_eq!(expected["state"], "done", "{long}: {expected}");
        assert_eq!(got, expected, "{short}");
    }
}

#[test]
fn mcp_whole_number_coordinates_are_exact_across_serializers() {
    let d = Path::new("examples");
    let call = |id, arguments| {
        modern(
            id,
            "tools/call",
            json!({"name":"io_read","arguments":arguments}),
        )
    };
    let mut calls = vec![
        call(1, json!({"resource":"build.log","lines":"4"})),
        call(
            2,
            json!({"resource":"build.log","view":"lines","range":{"first":4.0,"last":4.0}}),
        ),
    ];
    let ordinal = |s: &str| {
        let n: Value = serde_json::from_str(s).unwrap();
        json!({"resource":"build.log","lines":n})
    };
    for number in ["4.0", "40e-1", "0.04e2"] {
        calls.push(call(calls.len() as i32 + 1, ordinal(number)));
    }
    let valid = calls.len();
    for number in [
        "4.00000000000000001",
        "3.99999999999999999",
        "-4.0",
        "0.0",
        "1e1000000000",
        "18446744073709551616.0",
    ] {
        calls.push(call(calls.len() as i32 + 1, ordinal(number)));
    }
    let out = exchange(d, false, &calls);
    assert_eq!(out.len(), calls.len());
    let expected = &out[0]["result"]["structuredContent"];
    assert_eq!(expected["items"][0]["at"]["line"], 4);
    for (i, response) in out.iter().enumerate().skip(1) {
        let got = &response["result"]["structuredContent"];
        if i < valid {
            assert_eq!(got, expected, "{}", calls[i]);
        } else {
            assert_eq!(
                got["error"]["code"], "INVALID_ARGUMENT",
                "{} {got}",
                calls[i]
            );
        }
    }
    for (range, reason) in [
        (json!({"first":4,"end":4}), "Missing"),
        (json!({"first":4,"last":4.5}), "integer"),
    ] {
        let frame = call(
            1,
            json!({"resource":"build.log","view":"lines","range":range,"max_bytes":125}),
        );
        let out = exchange(d, false, &[frame]);
        let e = &out[0]["result"]["structuredContent"]["error"];
        assert_eq!(e["code"], "INVALID_ARGUMENT");
        let message = e["message"].as_str().unwrap();
        assert!(
            message.contains(reason) && message.contains("range.last"),
            "{e}"
        );
    }
}

#[test]
fn mcp_equivalent_integer_limits_bound_success_and_error_replies() {
    let root = Path::new("examples");
    let mut frames = Vec::new();
    let mut add = |key: &str, number: &str| {
        let n: Value = serde_json::from_str(number).unwrap();
        frames.push(modern(
            frames.len() as i32 + 1,
            "tools/call",
            json!({"name":"io_read","arguments":{"resource":"build.log","lines":4,(key):n}}),
        ));
    };
    for (key, numbers) in [
        ("max_bytes", ["100", "100.0", "1e2"]),
        ("max_tokens", ["30", "30.0", "3e1"]),
        ("limit", ["1", "1.0", "10e-1"]),
    ] {
        for n in numbers {
            add(key, n);
        }
    }
    for n in [
        "0.99999999999999999",
        "1.00000000000000001",
        "18446744073709551616.0",
        "-1.0",
        "1e99999",
    ] {
        add("limit", n);
    }
    let replies = exchange(root, false, &frames);
    let item = |i: usize| &replies[i]["result"]["structuredContent"];
    assert_eq!(item(0)["error"]["code"], "BUDGET_TOO_SMALL");
    assert_eq!(item(3)["error"]["code"], "BUDGET_TOO_SMALL");
    assert_eq!(item(6)["items"][0]["at"]["line"], 4);
    for (i, frame) in frames.iter().enumerate().take(9) {
        assert_eq!(item(i), item(i / 3 * 3), "{frame}");
    }
    for (i, frame) in frames.iter().enumerate().skip(9) {
        assert_eq!(item(i)["error"]["code"], "INVALID_ARGUMENT", "{frame}");
    }
}

#[test]
fn pipeline_integer_limits_and_count_assertions_use_their_exact_json_values() {
    let root = Path::new("examples");
    let plan = json!({"max_bytes":4096.0,"max_scan_bytes":4096.0,"max_ranges":10.0,
        "steps":[{"op":"search","id":"errors","resource":"build.log","contains":"ERROR",
        "count":true,"expect_count":1.0}]});
    let cli = pipe(
        root,
        &["pipeline", "--stdin", "--max-bytes", "8192"],
        plan.to_string().as_bytes(),
    );
    let expected = common::decode(&cli, 0);
    assert_eq!(expected["results"]["errors"]["count"], 1);
    let rpc = modern(
        1,
        "tools/call",
        json!({"name":"io_pipeline","arguments":plan}),
    );
    let mcp = pipe(
        root,
        &["mcp", "--root", ".", "--tools", "search,pipeline"],
        format!("{rpc}\n").as_bytes(),
    );
    let response: Value = serde_json::from_slice(&mcp.stdout).unwrap();
    assert_eq!(response["result"]["structuredContent"], expected);
}

#[test]
fn integer_edit_guards_accept_exact_numbers_only_and_keep_the_same_plan() {
    let w = workspace();
    let d = w.path();
    fs::write(d.join("a.txt"), b"x x\n").unwrap();
    let preview = |n: &str| {
        let script = format!(r#"[{{"old":"x","new":"b","expect_matches":{n}}}]"#);
        pipe(
            d,
            &["edit", "a.txt", "--edits", "-", "--dry-run"],
            script.as_bytes(),
        )
    };
    let baseline = common::decode(&preview("2"), 0);
    assert_eq!(baseline["change_count"], 2);
    for n in ["2.0", "20e-1"] {
        let plan = common::decode(&preview(n), 0);
        assert_eq!(plan["plan"], baseline["plan"]);
    }
    assert!(!preview("2.0000000000000001").status.success());
    assert_eq!(fs::read(d.join("a.txt")).unwrap(), b"x x\n");
}

#[test]
fn mcp_read_shorthands_are_advertised_and_never_normalize_mutating_selectors() {
    let w = workspace();
    let root = w.path();
    fs::create_dir(root.join("out")).unwrap();
    fs::write(root.join("out/a.txt"), "original\n").unwrap();
    let frames = [
        modern(1, "tools/list", json!({})),
        modern(
            2,
            "tools/call",
            json!({"name":"io_edit","arguments":{"resource":"out/a.txt","lines":1,"text":"new","dry_run":true}}),
        ),
        modern(
            3,
            "tools/call",
            json!({"name":"io_write","arguments":{"resource":"out/b.txt","from":"out/a.txt","where":"x=1"}}),
        ),
        modern(
            4,
            "tools/call",
            json!({"name":"io_read","arguments":{"resource":"out/a.txt","lines":0}}),
        ),
        modern(
            5,
            "tools/call",
            json!({"name":"io_read","arguments":{"resource":"out/a.txt","lines":true}}),
        ),
        modern(
            6,
            "tools/call",
            json!({"name":"io_read","arguments":{"resource":"out/a.txt","bytes":1}}),
        ),
    ];
    let wire = frames.iter().map(|f| format!("{f}\n")).collect::<String>();
    let output = pipe(
        root,
        &["mcp", "--root", ".", "--write-root", "out", "--allow-edit"],
        wire.as_bytes(),
    );
    let replies: Vec<Value> = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(replies.len(), frames.len());
    let tools = replies[0]["result"]["tools"].as_array().unwrap();
    let property = |name: &str, key: &str| {
        &tools.iter().find(|t| t["name"] == name).unwrap()["inputSchema"]["properties"][key]
    };
    assert_eq!(
        property("io_read", "pages")["type"],
        json!(["string", "integer"])
    );
    assert_eq!(
        property("io_query", "where")["type"],
        json!(["array", "string"])
    );
    assert_eq!(property("io_query", "select")["type"], "array");
    assert_eq!(property("io_edit", "lines")["type"], "string");
    assert_eq!(property("io_write", "where")["type"], "array");
    for reply in &replies[1..] {
        let result = &reply["result"]["structuredContent"];
        assert_eq!(result["error"]["code"], "INVALID_ARGUMENT", "{reply}");
    }
    assert_eq!(fs::read(root.join("out/a.txt")).unwrap(), b"original\n");
    assert!(!root.join("out/b.txt").exists());
}

#[test]
fn budgeted_mcp_requests_still_explain_the_right_operation() {
    let w = workspace();
    for limits in [
        json!({"max_tokens":128}),
        json!({"max_bytes":512}),
        json!({"max_bytes":192}),
        json!({"max_bytes":138}),
        json!({"max_tokens":40}),
    ] {
        let mut args = limits;
        args["resource"] = "src.json".into();
        args["path"] = "/private".into();
        let frame = modern(1, "tools/call", json!({"name":"io_query","arguments":args}));
        let reply = exchange(w.path(), false, &[frame]);
        let msg = reply[0]["result"]["structuredContent"]["error"]["message"]
            .as_str()
            .unwrap();
        assert!(
            msg.contains("io_read") && msg.contains("array") && !msg.contains("private"),
            "{msg}"
        );
    }
}

#[test]
fn single_condition_resumes_and_select_keeps_literal_column_names() {
    let w = workspace();
    let root = w.path();
    fs::write(
        root.join("jobs.csv"),
        "job,status,\"cost,usd\",cost,usd\none,ok,5,unused,unused\ntwo,ok,7,unused,unused\n",
    )
    .unwrap();
    let call = |args: Value| {
        exchange(
            root,
            false,
            &[modern(
                1,
                "tools/call",
                json!({"name":"io_query","arguments":args}),
            )],
        )
        .remove(0)["result"]["structuredContent"]
            .clone()
    };
    let first = call(
        json!({"resource":"jobs.csv","where":"status=ok","select":["job","status"],"limit":1}),
    );
    assert_eq!(first["state"], "more", "{first}");
    assert_eq!(
        first["items"][0]["value"],
        json!({"job":"one","status":"ok"})
    );
    let next = call(
        json!({"resource":"jobs.csv","where":["status=ok"],"select":["job","status"],"limit":1,"cursor":first["next"]}),
    );
    assert_eq!(
        next["items"][0]["value"],
        json!({"job":"two","status":"ok"}),
        "{next}"
    );
    assert_eq!(next["version"], first["version"]);
    let column = call(json!({"resource":"jobs.csv","select":["cost,usd"],"first":true}));
    assert_eq!(
        column["items"][0]["value"],
        json!({"cost,usd":"5"}),
        "{column}"
    );
    for (file, data) in [
        ("cols.csv", "job, code,code\nbuild,spaced,plain\n"),
        (
            "cols.jsonl",
            r#"{"job":"build"," code":"spaced","code":"plain"}"#,
        ),
    ] {
        fs::write(root.join(file), data).unwrap();
        let exact = call(json!({"resource":file,"select":["job"," code"]}));
        assert_eq!(
            exact["items"][0]["value"],
            json!({"job":"build"," code":"spaced"})
        );
        assert_eq!(exact, run(root, &["query", file, "--select", "job, code"]));
        let ambiguous = call(json!({"resource":file,"select":"job, code"}));
        assert_eq!(
            ambiguous["error"]["code"], "INVALID_ARGUMENT",
            "{ambiguous}"
        );
    }
    for fields in ["", "job,,status", "job, job", "cost,usd"] {
        let bad = call(json!({"resource":"jobs.csv","select":fields}));
        assert_eq!(bad["error"]["code"], "INVALID_ARGUMENT", "{bad}");
    }
}

#[test]
fn zip_cell_first_call_over_mcp_needs_no_directory_round_trip() {
    let w = workspace();
    fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/incident.zip"),
        w.path().join("incident.zip"),
    )
    .unwrap();
    let frames = [
        modern(
            1,
            "tools/call",
            json!({"name":"io_read","arguments":{"resource":"incident.zip","cells":"C22"}}),
        ),
        modern(
            2,
            "tools/call",
            json!({"name":"io_read","arguments":{"resource":"incident.zip","member":"reports/traffic.xlsx","cells":"C22"}}),
        ),
        modern(
            3,
            "tools/call",
            json!({"name":"io_read","arguments":{"resource":"incident.zip","pages":2}}),
        ),
        modern(
            4,
            "tools/call",
            json!({"name":"io_read","arguments":{"resource":"incident.zip","cells":"C22","sheet":"private"}}),
        ),
    ];
    let replies = exchange(w.path(), false, &frames);
    let body = |i: usize| &replies[i]["result"]["structuredContent"];
    assert_eq!(body(0), body(1));
    assert_eq!(body(0)["items"][0]["value"]["C"], 503);
    assert_eq!(body(2)["member"], "reports/incident.pdf");
    assert_eq!(body(2)["items"][0]["at"]["page"], 2);
    assert_eq!(body(3)["error"]["choices"]["field"], "sheet");
    assert!(!body(3).to_string().contains("private"));
}

#[test]
fn mcp_onboarding_explains_the_first_call_within_the_active_grants() {
    let w = workspace();
    let list = exchange(w.path(), false, &[modern(1, "server/discover", json!({}))]);
    let guide = list[0]["result"]["instructions"].as_str().unwrap();
    // Route recovery details to the specific error that needs them.
    assert!(!guide.contains("error.choices"));
    for rule in [
        "resource",
        "JSON Pointer",
        "member",
        "ZIP",
        "unique",
        "names_only",
        "io_query",
        "sheet",
        "no_header",
        "col1",
        "bom_as_data",
        r#"as="text""#,
    ] {
        assert!(guide.contains(rule), "{rule}: {guide}");
    }
}

#[test]
fn restricted_range_examples_match_the_enabled_tools() {
    let discover = modern(1, "server/discover", json!({}));
    for (tools, required, excluded) in [
        ("query", "rows", "lines"),
        ("search", "lines/rows", "bytes like"),
        ("diff", "lines", "rows"),
        ("inspect", "resource", "range with view"),
    ] {
        let out = with_options(
            Path::new("examples"),
            &["--tools", tools],
            std::slice::from_ref(&discover),
        );
        let msg = out[0]["result"]["instructions"].as_str().unwrap();
        assert!(
            msg.contains(required) && !msg.contains(excluded),
            "{tools} {msg}"
        );
        if tools == "query" {
            assert!(!msg.contains(r#"as="text""#));
            assert!(
                msg.contains("records") && !msg.contains("bytes like"),
                "{msg}"
            );
        }
    }
}

#[test]
fn csv_feedback_uses_the_callers_options_without_disclosing_the_first_row() {
    let w = workspace();
    let d = w.path();
    fs::write(d.join("sales.csv"), "private_name,usd\nSam,10\n").unwrap();
    fs::write(d.join("many.csv"), "private_name;usd\nSam;10\n").unwrap();
    fs::write(d.join("raw.csv"), "private_name,private_name\nSam,10\n").unwrap();
    let request = |n, name, field| {
        modern(
            n,
            "tools/call",
            json!({"name":"io_query","arguments":{"resource":name,"select":[field]}}),
        )
    };
    let calls = [
        request(1, "sales.csv", "private_amount"),
        request(2, "many.csv", "usd"),
        request(3, "raw.csv", "col2"),
    ];
    let replies = exchange(d, false, &calls);
    for (i, expected) in ["io_inspect", r#""delimiter":";""#, "no_header"]
        .iter()
        .enumerate()
    {
        let err = &replies[i]["result"]["structuredContent"]["error"];
        let msg = err["message"].as_str().unwrap();
        assert!(msg.contains(expected) && !msg.contains("--"), "{err}");
        assert!(!err.to_string().contains("private") && !err.to_string().contains("Sam"));
    }
    let out = pipe(
        d,
        &["mcp", "--root", ".", "--tools", "query"],
        format!("{}\n", calls[0]).as_bytes(),
    );
    let frame: Value = serde_json::from_slice(&out.stdout).unwrap();
    let msg = frame["result"]["structuredContent"]["error"]["message"]
        .as_str()
        .unwrap();
    assert!(
        !msg.contains("io_inspect") && !msg.contains("--") && msg.contains("no_header"),
        "{msg}"
    );
    let retry = modern(
        1,
        "tools/call",
        json!({"name":"io_query","arguments":{"resource":"many.csv","select":["usd"],"delimiter":";"}}),
    );
    let done = exchange(d, false, &[retry]);
    assert_eq!(
        done[0]["result"]["structuredContent"]["items"][0]["value"]["usd"],
        "10"
    );

    // A header correction shares the byte cap with later valid files.
    fs::write(d.join("yes.csv"), "field1,field2,field3\n1,data,3\n").unwrap();
    let batch = modern(
        1,
        "tools/call",
        json!({"name":"io_inspect","arguments":{
            "resource":["raw.csv","yes.csv"],"fields":true,"capabilities":true,"max_bytes":830
        }}),
    );
    let replies = exchange(d, false, &[batch]);
    let items = &replies[0]["result"]["structuredContent"]["items"];
    assert_eq!(items[0]["error"]["code"], "INVALID_DATA");
    assert_eq!(items[1]["fields"]["field1"], json!(["string"]), "{items}");

    for (file, look_for) in [
        ("sales.csv", "inspect FILE --fields"),
        ("many.csv", "--delimiter ';'"),
        ("raw.csv", "--no-header"),
    ] {
        let out = common::cmd(d, &["query", file, "--select", "private_amount"])
            .output()
            .unwrap();
        let body: Value = serde_json::from_slice(&out.stdout).unwrap();
        let err = &body["error"];
        assert!(err["message"].as_str().unwrap().contains(look_for), "{err}");
        assert!(!err.to_string().contains("private"));
    }
}

#[test]
fn mcp_can_reuse_a_worksheet_citation_verbatim_in_a_zip() {
    let w = workspace();
    let d = w.path();
    fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/incident.zip"),
        d.join("reports.zip"),
    )
    .unwrap();
    let invoke =
        |id, args: Value| modern(id, "tools/call", json!({"name":"io_read","arguments":args}));
    let replies = exchange(
        d,
        false,
        &[
            invoke(1, json!({"resource":"reports.zip","cells":"Requests!C22"})),
            invoke(
                2,
                json!({"resource":"reports.zip","member":"reports/traffic.xlsx","sheet":"Requests","cells":"C22"}),
            ),
            invoke(
                3,
                json!({"resource":"reports.zip","cells":"Services!C22","sheet":"Requests"}),
            ),
        ],
    );
    let body = |i: usize| &replies[i]["result"]["structuredContent"];
    assert_eq!(body(0), body(1));
    assert_eq!(body(0)["items"][0]["value"]["C"], 503);
    assert_eq!(body(2)["error"]["code"], "INVALID_ARGUMENT");
    assert!(body(2)["error"]["message"]
        .as_str()
        .is_some_and(|s| s.contains("sheet") && !s.contains("--")));
}

#[test]
fn mcp_qualified_edit_error_uses_json_fields_and_never_echoes_the_selector() {
    let w = workspace();
    let root = w.path();
    fs::create_dir(root.join("out")).unwrap();
    let bytes =
        fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/traffic.xlsx")).unwrap();
    fs::write(root.join("out/book.xlsx"), &bytes).unwrap();
    let frame = modern(
        1,
        "tools/call",
        json!({"name":"io_edit","arguments":{"resource":"out/book.xlsx","cells":"private!C22","text":"mutate","dry_run":true}}),
    );
    let result = pipe(
        root,
        &["mcp", "--root", ".", "--write-root", "out", "--allow-edit"],
        format!("{frame}\n").as_bytes(),
    );
    let reply: Value = serde_json::from_slice(&result.stdout).unwrap();
    let err = &reply["result"]["structuredContent"]["error"];
    assert_eq!(err["code"], "INVALID_ARGUMENT", "{err}");
    let msg = err["message"].as_str().unwrap();
    assert!(
        msg.contains("sheet")
            && msg.contains("cells")
            && !msg.contains("--")
            && !msg.contains("private"),
        "{msg}"
    );
    assert_eq!(fs::read(root.join("out/book.xlsx")).unwrap(), bytes);
}

#[test]
fn one_zip_worksheet_supports_direct_mcp_discovery_search_and_counts() {
    let w = workspace();
    let d = w.path();
    fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/incident.zip"),
        d.join("case.zip"),
    )
    .unwrap();
    let call = |n, op, args| modern(n, "tools/call", json!({"name":op,"arguments":args}));
    let replies = exchange(
        d,
        false,
        &[
            call(
                1,
                "io_inspect",
                json!({"resource":"case.zip","fields":true,"sheet":"Requests"}),
            ),
            call(
                2,
                "io_search",
                json!({"resource":"case.zip","contains":"503","cells":"Requests!C22"}),
            ),
            call(
                3,
                "io_query",
                json!({"resource":"case.zip","sheet":"Requests","where":["status>=500","service=web"],"select":["request","status"]}),
            ),
        ],
    );
    let body = |i: usize| &replies[i]["result"]["structuredContent"];
    for i in 0..3 {
        assert_eq!(body(i)["state"], "done", "{}", body(i));
        assert_eq!(body(i)["member"], "reports/traffic.xlsx");
        assert_eq!(body(i)["version"], body(0)["version"]);
    }
    assert_eq!(body(0)["fields"]["status"], json!(["number"]));
    assert_eq!(body(1)["items"][0]["at"]["row"], 22);
    assert_eq!(
        body(2)["items"],
        json!([{"at":{"row":22},"value":{"request":20,"status":503}}])
    );
}

#[test]
fn zip_validation_suggests_only_available_mcp_tools() {
    let call = |id, op, args| modern(id, "tools/call", json!({"name":op,"arguments":args}));
    let mut calls = vec![
        call(
            1,
            "io_query",
            json!({"resource":"incident.zip","view":"sheets","count":true,"max_scan_bytes":1}),
        ),
        call(
            2,
            "io_search",
            json!({"resource":"incident.zip","view":"sheets","contains":"web","count":true}),
        ),
        call(
            3,
            "io_query",
            json!({"resource":"incident.zip","array":"/logs","count":true}),
        ),
    ];
    for (tools, read) in [("query,search", false), ("query,search,read", true)] {
        if read {
            calls.push(call(
                4,
                "io_read",
                json!({"resource":"incident.zip","path":"/logs"}),
            ));
        }
        let frames = with_options(Path::new("examples"), &["--tools", tools], &calls);
        assert_eq!(frames.len(), calls.len());
        for f in frames {
            let e = &f["result"]["structuredContent"]["error"];
            let sheets = f["id"].as_u64().unwrap() <= 2;
            assert_eq!(
                e["code"],
                if sheets {
                    "INVALID_ARGUMENT"
                } else {
                    "INVALID_DATA"
                },
                "{f}"
            );
            let msg = e["message"].as_str().unwrap();
            assert_eq!(msg.contains("io_read"), read, "{msg}");
            assert!(
                msg.contains(if sheets { "sheets" } else { "member" })
                    && !msg.contains("--")
                    && !msg.contains("with lines"),
                "{msg}"
            );
        }
    }
}

#[test]
fn zip_scope_in_restricted_mcp_never_requires_an_unavailable_tool() {
    let w = workspace();
    let d = w.path();
    fs::copy("examples/incident.zip", d.join("case.zip")).unwrap();
    let call = |n, op, args| modern(n, "tools/call", json!({"name":op,"arguments":args}));
    let calls = [
        call(
            1,
            "io_search",
            json!({"resource":"case.zip","contains":"web","count":true,"compact":true}),
        ),
        call(2, "io_query", json!({"resource":"case.zip","count":true})),
        call(
            3,
            "io_search",
            json!({"resource":"case.zip","contains":"web","view":"pages","count":true}),
        ),
    ];
    let data = calls.iter().map(|v| format!("{v}\n")).collect::<String>();
    let out = pipe(
        d,
        &["mcp", "--root", ".", "--tools", "query,search"],
        data.as_bytes(),
    );
    let mut results = std::collections::BTreeMap::new();
    for line in std::str::from_utf8(&out.stdout).unwrap().lines() {
        let f: Value = serde_json::from_str(line).unwrap();
        results.insert(
            f["id"].as_u64().unwrap(),
            f["result"]["structuredContent"].clone(),
        );
    }
    let msg = results[&2]["error"]["message"].as_str().unwrap();
    assert!(
        msg.contains("sheet")
            && msg.contains("member")
            && !msg.contains("--")
            && !msg.contains("read"),
        "{msg}"
    );
    assert_eq!(results[&1]["names_only"], true);
    assert_eq!(results[&1]["count"], 0);
    assert!(results[&3].get("names_only").is_none());
    assert_eq!(results[&3]["count"], 2);
}

#[test]
fn json_first_call_distinguishes_shape_missing_and_syntax_without_echoing_input() {
    let w = workspace();
    let d = w.path();
    fs::write(
        d.join("input.json"),
        r#"{"private":["secret"],"a/b":[{"k":"ok"}],"meta":{"foo":1}}"#,
    )
    .unwrap();
    let err = |args: &[&str], exit| {
        let v = common::decode(&common::cmd(d, args).output().unwrap(), exit);
        let detail = &v["error"];
        for raw in ["private", "secret", "guess", "a/b"] {
            assert!(!detail.to_string().contains(raw), "{v}");
        }
        detail["message"].as_str().unwrap().to_owned()
    };
    let m = err(&["query", "input.json", "--count"], 3);
    assert!(
        m.contains("root") && m.contains("--array") && m.contains("inspect FILE --fields"),
        "{m}"
    );
    let m = err(&["query", "input.json", "--array", "/meta", "--count"], 3);
    assert!(
        m.contains("selected") && !m.contains("root") && m.contains("read FILE --path"),
        "{m}"
    );
    for args in [
        vec!["query", "input.json", "--array", "/guess"],
        vec!["read", "input.json", "--path", "/guess"],
        vec!["read", "input.json", "--path", "/guess", "--offsets"],
    ] {
        let m = err(&args, 3);
        assert!(
            m.contains("inspect FILE --fields") && m.contains("JSON Pointer"),
            "{m}"
        );
    }
    let m = err(&["read", "input.json", "--path", "$.private[0]"], 2);
    assert!(m.contains("/targets/0/name"), "{m}");
    let m = err(&["query", "input.json", "--array", "/a~b"], 2);
    assert!(m.contains("~0") && m.contains("~1"), "{m}");
    let got = run(d, &["query", "input.json", "--array", "/a~1b", "--count"]);
    assert_eq!(got["count"], 1);
    fs::write(d.join("bad.json"), "{").unwrap();
    let m = err(&["query", "bad.json", "--count"], 3);
    assert!(!m.contains("--array") && !m.contains("--fields"), "{m}");
    let h = common::cmd(d, &["help", "--agent", "query", "--sheet"])
        .output()
        .unwrap();
    assert!(h.status.success() && std::str::from_utf8(&h.stdout).unwrap().contains("ZIP"));
}

fn check_query_hint(args: Value, code: &str, tool: &str) {
    let mut step = args.clone();
    step["id"] = "check".into();
    step["op"] = "query".into();
    let calls = [
        modern(1, "tools/call", json!({"name":"io_query","arguments":args})),
        modern(
            2,
            "tools/call",
            json!({"name":"io_pipeline","arguments":{"steps":[step]}}),
        ),
    ];
    for tools in [
        "query,pipeline",
        "query,pipeline,inspect",
        "query,pipeline,read",
        "query,pipeline,inspect,read",
    ] {
        let replies = with_options(Path::new("examples"), &["--tools", tools], &calls);
        assert_eq!(replies.len(), calls.len());
        for reply in replies {
            let err = &reply["result"]["structuredContent"]["error"];
            assert_eq!(err["code"], code, "{tools} {reply}");
            let msg = err["message"].as_str().unwrap();
            assert!(!msg.contains("private") && !msg.contains("--"), "{msg}");
            assert_eq!(
                msg.contains(&format!("io_{tool}")),
                tools.split(',').any(|name| name == tool),
                "{tools} {msg}"
            );
            if !tools.contains("inspect") {
                assert!(!msg.to_lowercase().contains("inspect"), "{tools} {msg}");
            }
            if !tools.contains("read") {
                assert!(
                    !msg.contains("io_read") && !msg.contains("list ZIP"),
                    "{tools} {msg}"
                );
            }
        }
    }
}

#[test]
fn mcp_missing_members_respect_discovery_grants() {
    for (file, tool) in [("incident.zip", "read"), ("traffic.jsonl.gz", "inspect")] {
        check_query_hint(
            json!({"resource":file,"member":"private.jsonl","count":true}),
            "NOT_FOUND",
            tool,
        );
    }
}

#[test]
fn zip_member_presence_and_tight_search_agree_over_mcp() {
    let calls = [
        modern(
            1,
            "tools/call",
            json!({"name":"io_query","arguments":{"resource":"incident.zip","member":"missing.pdf","count":true}}),
        ),
        modern(
            2,
            "tools/call",
            json!({"name":"io_search","arguments":{"resource":"incident.zip","contains":"web","count":true,"max_bytes":132,"compact":true}}),
        ),
    ];
    let out = with_options(Path::new("examples"), &["--tools", "query,search"], &calls);
    let err = &out[0]["result"]["structuredContent"]["error"];
    assert_eq!(err["code"], "NOT_FOUND");
    assert!(!err["message"].as_str().unwrap().contains("io_read"));
    let v = &out[1]["result"]["structuredContent"];
    assert_eq!(v["state"], "done", "{v}");
    assert_eq!(v["count"], 0);
    assert_eq!(v["names_only"], true);
    assert_eq!(v["exact"], true);
    assert!(v["version"].is_string());
}

#[test]
fn mcp_hands_off_literal_bom_to_a_new_read_only_session() {
    let w = workspace();
    let d = w.path();
    fs::create_dir(d.join("out")).unwrap();
    fs::write(d.join("in.csv"), "id,x\n\u{feff}foo,1\nfoo,2\n").unwrap();
    let path = "out/rows.csv";
    let call =
        |id, op: &str, args: Value| modern(id, "tools/call", json!({"name":op,"arguments":args}));
    let export = call(
        1,
        "io_write",
        json!({"resource":path,"from":"in.csv","rows":"1-2"}),
    );
    let out = exchange(d, true, &[export]);
    let receipt = &out[0]["result"]["structuredContent"];
    assert_eq!(receipt["bom_as_data"], true, "{out:?}");
    let fields = json!({"resource":path,"no_header":true,"bom_as_data":receipt["bom_as_data"]});
    let mut count = fields.clone();
    count["where"] = "col1=foo".into();
    count["count"] = true.into();
    let results = exchange(
        d,
        false,
        &[
            call(1, "io_query", count),
            call(2, "io_read", fields),
            call(
                3,
                "io_search",
                json!({"resource":path,"no_header":true,"bom_as_data":true,"view":"records","contains":"\u{feff}","count":true}),
            ),
            call(4, "io_query", json!({"resource":path,"bom_as_data":true})),
        ],
    );
    let body = |i: usize| &results[i]["result"]["structuredContent"];
    assert_eq!(body(0)["count"], 1, "{results:?}");
    assert_eq!(body(0)["version"], receipt["version"]);
    assert_eq!(body(1)["items"][0]["value"]["col1"], "\u{feff}foo");
    assert_eq!(body(2)["count"], 1);
    assert_eq!(body(3)["error"]["code"], "INVALID_ARGUMENT");
    assert!(body(3)["error"]["message"]
        .as_str()
        .unwrap()
        .contains("no_header"));
}

#[test]
fn mcp_zip_hints_keep_the_required_selection_on_retry() {
    let d = Path::new("examples");
    let call = |op: &str, args: Value| {
        let request = modern(1, "tools/call", json!({"name":op,"arguments":args}));
        exchange(d, false, &[request])[0]["result"]["structuredContent"].clone()
    };
    let bad = call(
        "io_query",
        json!({"resource":"incident.zip","sheet":"Requests","where":"bad=1",
               "max_bytes":162,"max_tokens":39}),
    );
    let message = bad["error"]["message"].as_str().unwrap();
    assert!(
        ["io_inspect", "fields", "sheet", "member"]
            .iter()
            .all(|s| message.contains(s)),
        "{bad}"
    );
    let good = call(
        "io_inspect",
        json!({"resource":"incident.zip","sheet":"Requests","fields":true}),
    );
    assert_eq!(good["fields"]["status"], json!(["number"]));
    let lines = call("io_read", json!({"resource":"incident.zip","lines":1}));
    let msg = lines["error"]["message"].as_str().unwrap();
    assert!(
        msg.contains("ZIP") && msg.contains("member") && !msg.contains("--"),
        "{msg}"
    );
    let names = call("io_read", json!({"resource":"incident.zip"}));
    assert_eq!(names["view"], "entries");
}

#[test]
fn mcp_bad_qualified_cell_explains_how_to_use_a_sheet_choice() {
    for op in ["io_read", "io_search"] {
        let mut args = json!({"resource":"incident.zip","cells":"Typo!C22"});
        if op == "io_search" {
            args["contains"] = "503".into();
        }
        let request = |args: &Value| modern(1, "tools/call", json!({"name":op,"arguments":args}));
        let check = |args: &Value| {
            exchange(Path::new("examples"), false, &[request(args)])[0]["result"]
                ["structuredContent"]
                .clone()
        };
        // A retry hint must leave room for the names at the previous limit.
        let mut tight = args.clone();
        tight["max_bytes"] = if op == "io_read" { 211 } else { 213 }.into();
        let err = check(&tight);
        let msg = err["error"]["message"].as_str().unwrap();
        assert!(
            msg.contains("cells")
                && msg.contains("sheet")
                && msg.contains("io_read")
                && msg.contains("sheets")
                && !msg.contains("--")
                && !msg.contains("Typo"),
            "{err}"
        );
        assert!(
            err["error"]["choices"]["values"]
                .as_array()
                .is_some_and(|choices| choices.iter().any(|name| name == "Requests")),
            "{err}"
        );
        if op == "io_search" {
            let only = with_options(
                Path::new("examples"),
                &["--tools", "search"],
                &[request(&args)],
            );
            let error = &only[0]["result"]["structuredContent"]["error"];
            assert_eq!(error["code"], "NOT_FOUND");
            let hint = error["message"].as_str().unwrap();
            assert!(
                hint.contains("sheet") && !hint.contains("io_read") && !hint.contains("view"),
                "{hint}"
            );
        }
        args["sheet"] = "Requests".into();
        assert_eq!(check(&args)["error"]["code"], "INVALID_ARGUMENT");
        args["cells"] = "C22".into();
        assert_eq!(check(&args)["items"][0]["value"]["C"], 503);
    }
}

#[test]
fn mcp_unknown_worksheet_columns_respect_discovery_grants() {
    check_query_hint(
        json!({"resource":"traffic.xlsx","sheet":"Requests","where":["private = web"],"count":true}),
        "INVALID_ARGUMENT",
        "inspect",
    );
}

#[test]
fn pipeline_discovery_hints_keep_the_error_and_choices_under_the_original_budget() {
    // These caps fit the original failed step, before optional tool hints.
    let cases = [
        (
            json!({"resource":"traffic.xlsx","where":["private = web"]}),
            200,
            47,
        ),
        (
            json!({"resource":"traffic.xlsx","sheet":"private"}),
            267,
            66,
        ),
        (
            json!({"resource":"settings.json","array":"/private"}),
            183,
            47,
        ),
        (json!({"resource":"settings.json"}), 227, 58),
        (
            json!({"resource":"jobs.csv","where":["private = web"]}),
            252,
            59,
        ),
    ];
    let calls: Vec<_> = cases
        .into_iter()
        .enumerate()
        .map(|(i, (mut step, bytes, tokens))| {
            step["id"] = "check".into();
            step["op"] = "query".into();
            step["count"] = true.into();
            modern(
                i as i32,
                "tools/call",
                json!({"name":"io_pipeline","arguments":{
                    "steps":[step],"max_bytes":bytes,"max_tokens":tokens
                }}),
            )
        })
        .collect();
    let out = with_options(
        Path::new("examples"),
        &["--tools", "query,pipeline,read,inspect"],
        &calls,
    );
    assert_eq!(out.len(), calls.len());
    for reply in out {
        let result = &reply["result"]["structuredContent"];
        assert_eq!(result["failed"], "check");
        assert_eq!(result["committed"], json!([]));
        assert!(result["error"]["message"].is_string(), "{result}");
        if reply["id"] == 1 {
            assert_eq!(result["error"]["choices"]["field"], "sheet");
        }
    }
}

#[test]
fn json_first_call_over_mcp_only_suggests_enabled_discovery_and_read_tools() {
    let w = workspace();
    let d = w.path();
    fs::write(d.join("input.json"), r#"{"private":{"data":"secret"}}"#).unwrap();
    let call = |id, args| {
        modern(
            id,
            "tools/call",
            json!({"name":"io_query","arguments":args}),
        )
    };
    let args = [
        call(1, json!({"resource":"input.json","count":true})),
        call(2, json!({"resource":"input.json","array":"/private"})),
        call(3, json!({"resource":"input.json","array":"/guess"})),
    ];
    let lines = args.iter().map(|v| format!("{v}\n")).collect::<String>();
    for tools in ["query", "query,inspect", "query,read", "query,read,inspect"] {
        let out = pipe(
            d,
            &["mcp", "--root", ".", "--tools", tools],
            lines.as_bytes(),
        );
        let replies = std::str::from_utf8(&out.stdout).unwrap().lines();
        assert_eq!(replies.clone().count(), 3);
        for line in replies {
            let f: Value = serde_json::from_str(line).unwrap();
            let e = &f["result"]["structuredContent"]["error"];
            let m = e["message"].as_str().unwrap();
            for s in ["--", "private", "secret", "guess"] {
                assert!(!e.to_string().contains(s), "{tools} {e}");
            }
            assert_eq!(
                m.contains("io_inspect"),
                tools.contains("inspect"),
                "{tools} {e}"
            );
            if f["id"] == 3 {
                assert_eq!(e["code"], "NOT_FOUND");
            } else {
                assert_eq!(e["code"], "INVALID_DATA");
                assert!(m.contains("array"), "{e}");
                assert_eq!(m.contains("io_read"), tools.contains("read"), "{tools} {e}");
            }
        }
    }
}

#[test]
fn batch_error_preserves_the_next_files_data_even_when_a_hint_would_fit_locally() {
    let w = workspace();
    let d = w.path();
    let value = "b".repeat(130);
    fs::write(d.join("m.json"), "{}").unwrap();
    fs::write(d.join("b.json"), json!({"key":value}).to_string()).unwrap();
    let out = common::cmd(
        d,
        &[
            "read",
            "m.json",
            "b.json",
            "--path",
            "/key",
            "--max-bytes",
            "466",
        ],
    )
    .output()
    .unwrap();
    assert!(out.stdout.len() <= 466);
    let batch = common::decode(&out, 5);
    let call = modern(
        1,
        "tools/call",
        json!({"name":"io_read","arguments":{
            "resource":["m.json","b.json"],"path":"/key","max_bytes":466
        }}),
    );
    let reply = exchange(d, false, &[call]);
    for v in [&batch, &reply[0]["result"]["structuredContent"]] {
        let items = &v["items"];
        assert_eq!(v["state"], "partial");
        assert_eq!(items[0]["error"]["code"], "NOT_FOUND");
        assert_eq!(items[1]["state"], "done", "{v}");
        assert_eq!(items[1]["items"][0]["value"], value);
    }
}

#[test]
fn json_first_call_optional_guidance_cannot_displace_a_correction_or_another_file() {
    let d = Path::new(env!("CARGO_MANIFEST_DIR"));
    for flags in [["--max-bytes", "162"], ["--max-tokens", "60"]] {
        let mut args = vec!["query", "examples/settings.json", "--count"];
        args.extend(flags);
        let out = common::cmd(d, &args).output().unwrap();
        let error = common::decode(&out, 3);
        assert_eq!(error["error"]["code"], "INVALID_DATA");
        assert!(
            error["error"]["message"]
                .as_str()
                .is_some_and(|s| s.contains("--array")),
            "{error}"
        );
        if flags[0] == "--max-bytes" {
            assert!(out.stdout.len() <= 162);
        }
    }
    let out = common::cmd(
        d,
        &[
            "read",
            "examples/settings.json",
            "examples/settings.json",
            "--path",
            "/missing",
            "--max-bytes",
            "420",
        ],
    )
    .output()
    .unwrap();
    let v = common::decode(&out, 5);
    assert!(out.stdout.len() <= 420);
    assert_eq!(v["state"], "partial");
    let errors = v["items"].as_array().unwrap();
    assert_eq!(errors.len(), 2);
    for err in errors {
        assert_eq!(err["error"]["code"], "NOT_FOUND");
        assert!(err["error"]["message"]
            .as_str()
            .unwrap()
            .contains("JSON Pointer"));
    }
    let call = modern(
        1,
        "tools/call",
        json!({"name":"io_query","arguments":{"resource":"examples/settings.json","max_bytes":162}}),
    );
    let v = exchange(d, false, &[call]);
    let m = v[0]["result"]["structuredContent"]["error"]["message"]
        .as_str()
        .unwrap();
    assert!(m.contains("array") && !m.contains("--"), "{m}");
}

#[test]
fn pipeline_rejects_direct_only_shorthand_and_accepts_the_suggested_type() {
    let call = |id, step| {
        modern(
            id,
            "tools/call",
            json!({"name":"io_pipeline","arguments":{"steps":[step],"max_bytes":180}}),
        )
    };
    let query =
        json!({"id":"q","op":"query","resource":"jobs.csv","where":"status=failed","count":true});
    let lines = json!({"id":"r","op":"read","resource":"build.log","lines":2,"return":"ref"});
    for (mut step, field, fix, expected, wrong) in [
        (query, "where", json!(["status=failed"]), "array", "string"),
        (lines, "lines", json!("2"), "string", "integer"),
    ] {
        let bad = call(1, step.clone());
        step[field] = fix;
        let good = modern(
            2,
            "tools/call",
            json!({"name":"io_pipeline","arguments":{"steps":[step]}}),
        );
        let out = with_options(
            Path::new("examples"),
            &["--tools", "read,query,pipeline"],
            &[bad, good],
        );
        let v = &out[0]["result"]["structuredContent"];
        assert_eq!(v["error"]["code"], "INVALID_ARGUMENT");
        assert_eq!(v["failed"], step["id"], "{v}");
        let msg = v["error"]["message"].as_str().unwrap();
        assert!(
            msg.contains(field) && msg.contains(expected) && !msg.contains(wrong),
            "{v}"
        );
        assert_eq!(v["committed"], json!([]));
        assert_eq!(v["completed"], 0);
        let v = &out[1]["result"]["structuredContent"];
        assert_eq!(v["state"], "done", "{v}");
        assert_eq!(v["results"][step["id"].as_str().unwrap()]["count"], 1);
    }
}

#[test]
fn rejected_plan_keeps_zero_commits_before_optional_detail() {
    let root = workspace();
    // The old unscoped error fit in 125 bytes or 35 tokens. The reason
    // should still be present alongside the empty execution prefix.
    for (mut plan, message, op) in [
        (json!({"max_bytes":125}), true, false),
        (json!({"max_tokens":35}), true, false),
        (json!({"max_bytes":105}), false, true),
        (json!({"max_bytes":89}), false, false),
    ] {
        plan["steps"] = json!([]);
        let output = pipe(
            root.path(),
            &["pipeline", "--stdin"],
            plan.to_string().as_bytes(),
        );
        let v = common::decode(&output, 2);
        assert_eq!(v["error"]["code"], "INVALID_ARGUMENT", "{v}");
        assert_eq!(v["completed"], 0, "{v}");
        assert_eq!(v["committed"], json!([]), "{v}");
        if op {
            assert_eq!(v["op"], "pipeline", "{v}");
        }
        if message {
            assert!(
                v["error"]["message"]
                    .as_str()
                    .is_some_and(|s| s.contains("steps")),
                "{v}"
            );
        }
    }
}

#[test]
fn first_step_failure_keeps_its_actual_cause_and_identity() {
    let mut plan = json!({"steps":[{"id":"check","op":"query","resource":"incident.zip",
        "member":"missing.jsonl","count":true}]});
    for limit in [109, 125] {
        plan["max_bytes"] = limit.into();
        let output = pipe(
            Path::new("examples"),
            &["pipeline", "--stdin"],
            plan.to_string().as_bytes(),
        );
        let v = common::decode(&output, 3);
        assert!(output.stdout.len() <= limit as usize);
        assert_eq!(v["error"]["code"], "NOT_FOUND");
        assert_eq!(v["failed"], "check");
        assert_eq!(v["committed"], json!([]));
        assert_eq!(v["completed"], 0);
        if limit == 125 {
            assert_eq!(v["op"], "pipeline", "{v}");
        }
    }
}

#[test]
fn missing_csv_column_still_explains_the_failure_at_previous_limits() {
    let root = Path::new("examples");
    let cli = pipe(
        root,
        &[
            "query",
            "jobs.csv",
            "--where",
            "bad=1",
            "--max-bytes",
            "192",
        ],
        b"",
    );
    let mut query = json!({"resource":"jobs.csv","where":["bad=1"],"count":true,"max_bytes":192});
    let direct = modern(
        1,
        "tools/call",
        json!({"name":"io_query","arguments":query}),
    );
    query.as_object_mut().unwrap().remove("max_bytes");
    query["id"] = "check".into();
    query["op"] = "query".into();
    let plan = json!({"steps":[query],"max_bytes":241});
    let cli_plan = pipe(root, &["pipeline", "--stdin"], plan.to_string().as_bytes());
    let pipeline = modern(
        2,
        "tools/call",
        json!({"name":"io_pipeline","arguments":plan}),
    );
    let out = with_options(root, &["--tools", "query,pipeline"], &[direct, pipeline]);
    for pair in [
        [common::decode(&cli, 2), common::decode(&cli_plan, 2)],
        [
            out[0]["result"]["structuredContent"].clone(),
            out[1]["result"]["structuredContent"].clone(),
        ],
    ] {
        assert_eq!(pair[1]["failed"], "check");
        assert_eq!(pair[1]["committed"], json!([]));
        for v in pair {
            assert_eq!(v["error"]["code"], "INVALID_ARGUMENT");
            let text = v["error"]["message"].as_str().unwrap_or_default();
            assert!(
                text.to_lowercase().contains("column") && !text.contains("bad"),
                "{v}"
            );
        }
    }
}

#[test]
fn restricted_query_routes_only_to_available_tools() {
    let query = |id, resource| {
        modern(
            id,
            "tools/call",
            json!({
                "name":"io_query", "arguments":{"resource":resource,"count":true}
            }),
        )
    };
    let calls = [
        query(1, "incident.pdf"),
        query(2, "brand/spanpaw-cover.png"),
        query(3, "."),
        modern(
            4,
            "tools/call",
            json!({"name":"io_query","arguments":{
                "resource":"jobs.csv","array":"/private","count":true
            }}),
        ),
        modern(
            5,
            "tools/call",
            json!({"name":"io_pipeline","arguments":{"steps":[
                {"op":"query","id":"q","resource":"traffic.xlsx","return":"ref"}
            ]}}),
        ),
    ];
    for tools in [
        "query,pipeline",
        "query,pipeline,read",
        "query,pipeline,search",
        "query,pipeline,read,search",
    ] {
        let out = with_options(Path::new("examples"), &["--tools", tools], &calls);
        assert_eq!(out.len(), calls.len());
        for reply in out {
            let result = &reply["result"]["structuredContent"];
            let msg = result["error"]["message"].as_str().unwrap();
            assert!(
                !msg.contains("--") && !msg.contains("private"),
                "{tools} {msg}"
            );
            for tool in ["read", "search"] {
                if !tools.contains(tool) {
                    assert!(!msg.contains(tool), "{tools} {msg}");
                }
            }
            match reply["id"].as_i64().unwrap() {
                1 if tools.contains("search") => {
                    assert!(msg.contains("io_search") && msg.contains("contains"))
                }
                2 if tools.contains("read") => {
                    assert!(msg.contains("io_read") && msg.contains("max_edge"))
                }
                3 if tools.contains("search") => assert!(msg.contains("glob")),
                3 if tools.contains("read") => assert!(msg.contains("io_read")),
                4 => assert!(msg.contains("array") && msg.contains("CSV"), "{msg}"),
                5 => {
                    assert!(msg.contains("count:true"));
                    assert_eq!(result["committed"], json!([]));
                }
                _ => {}
            }
        }
    }
}

#[test]
fn restricted_json_syntax_errors_keep_the_location_and_use_wire_names() {
    let w = workspace();
    let d = w.path();
    fs::write(d.join("bad.json"), "{\n// private\n}").unwrap();
    fs::write(d.join("config.yaml"), "private: 1\n").unwrap();
    let calls = ["bad.json", "config.yaml"].map(|resource| modern(
        if resource == "bad.json" {1} else {2},
        "tools/call", json!({"name":"io_query","arguments":{"resource":resource,"array":"/private","count":true}})));
    for tools in ["query", "query,read", "query,search"] {
        let out = with_options(d, &["--tools", tools], &calls);
        assert_eq!(out.len(), calls.len());
        for reply in out {
            let msg = reply["result"]["structuredContent"]["error"]["message"]
                .as_str()
                .unwrap();
            assert!(
                msg.contains(if reply["id"] == 1 { "line 2" } else { "YAML" }),
                "{msg}"
            );
            assert!(!msg.contains("--") && !msg.contains("private"), "{msg}");
            for name in ["read", "search"] {
                assert_eq!(msg.contains(name), tools.contains(name), "{tools} {msg}");
            }
        }
    }
}

#[test]
fn empty_predicates_in_a_direct_query_have_no_effect_at_any_scan_limit() {
    let root = Path::new("examples");
    for (name, count) in [
        ("jobs.csv", 3),
        ("traffic.xlsx", 24),
        ("traffic.jsonl", 24),
        ("settings.json", 2),
    ] {
        let size = fs::metadata(root.join(name)).unwrap().len();
        let mut calls = Vec::new();
        for cap in [Some(1), Some(size), None] {
            let mut args = json!({"resource":name,"count":true});
            if name.ends_with(".json") {
                args["array"] = "/targets".into();
            }
            if let Some(n) = cap {
                args["max_scan_bytes"] = n.into();
            }
            for empty in [false, true] {
                if empty {
                    args["where"] = json!([]);
                }
                calls.push(modern(
                    calls.len() as i32 + 1,
                    "tools/call",
                    json!({"name":"io_query","arguments":args}),
                ));
            }
        }
        let replies = with_options(root, &["--tools", "query"], &calls);
        assert_eq!(replies.len(), 6);
        for (i, pair) in replies.chunks_exact(2).enumerate() {
            let data = &pair[0]["result"]["structuredContent"];
            assert_eq!(
                *data, pair[1]["result"]["structuredContent"],
                "{name} cap #{i}"
            );
            assert_eq!(data["exact"], i != 0);
            if i != 0 {
                assert_eq!(data["count"], count);
            }
        }
    }
}

#[test]
fn read_path_hint_recommends_a_document_view_only_after_parsing_fails() {
    for (name, view) in [
        ("traffic.xlsx", "cells"),
        ("incident.docx", "paragraphs"),
        ("incident.pptx", "slides"),
        ("incident.pdf", "pages"),
    ] {
        let call = modern(
            1,
            "tools/call",
            json!({"name":"io_read","arguments":{"resource":name,"path":"/a"}}),
        );
        let replies = with_options(Path::new("examples"), &["--tools", "read"], &[call]);
        let error = &replies[0]["result"]["structuredContent"]["error"];
        let msg = error["message"].as_str().unwrap();
        assert!(
            msg.contains(view) && !msg.contains("lines") && !msg.contains("--"),
            "{name} {msg}"
        );
    }
    let tmp = workspace();
    fs::write(tmp.path().join("unusual.xlsx"), br#"{"a":7}"#).unwrap();
    let good = run(tmp.path(), &["read", "unusual.xlsx", "--path", "/a"]);
    assert_eq!(good["items"][0]["value"], 7);
}

#[test]
fn a_document_is_not_a_text_file_after_json_selection_fails() {
    for tools in ["query", "query,read", "query,search"] {
        let frames = [
            "traffic.xlsx",
            "incident.pdf",
            "incident.docx",
            "incident.pptx",
        ]
        .into_iter()
        .enumerate()
        .map(|(i, name)| {
            modern(
                i as i32 + 1,
                "tools/call",
                json!({
                    "name":"io_query","arguments":{"resource":name,"array":"/rows","count":true}
                }),
            )
        })
        .collect::<Vec<_>>();
        let res = with_options(Path::new("examples"), &["--tools", tools], &frames);
        assert_eq!(res.len(), 4);
        for reply in res {
            let err = &reply["result"]["structuredContent"]["error"];
            let msg = err["message"].as_str().unwrap();
            assert!(!msg.contains("lines") && !msg.contains("--"), "{msg}");
            if reply["id"] == 1 {
                assert!(msg.contains("XLSX") && msg.contains("array"), "{msg}");
            } else {
                assert_eq!(msg.contains("io_search"), tools.contains("search"), "{msg}");
                assert_eq!(msg.contains("io_read"), tools.contains("read"), "{msg}");
            }
        }
    }
}

#[test]
fn an_incomplete_archive_does_not_recommend_an_unavailable_read() {
    let tmp = workspace();
    let root = tmp.path();
    fs::write(
        root.join("cut.zip"),
        &fs::read("examples/incident.zip").unwrap()[..90],
    )
    .unwrap();
    for (tool, args) in [
        (
            "query",
            json!({"resource":"cut.zip","sheet":"Requests","count":true}),
        ),
        ("search", json!({"resource":"cut.zip","contains":"web"})),
    ] {
        let call = modern(
            1,
            "tools/call",
            json!({"name":format!("io_{tool}"),"arguments":args}),
        );
        let reply = with_options(root, &["--tools", tool], &[call]);
        let err = &reply[0]["result"]["structuredContent"]["error"];
        assert_eq!(err["code"], "INVALID_DATA");
        let msg = err["message"].as_str().unwrap();
        assert!(
            msg.contains("archive") && !msg.contains("full") && !msg.contains("io_read"),
            "{msg}"
        );
    }
}

#[test]
fn single_tool_errors_do_not_send_the_request_to_another_operation() {
    let root = Path::new("examples");
    for (tool, args, correction) in [
        ("io_query", json!({"resource":["jobs.csv"]}), "resource"),
        (
            "io_query",
            json!({"resource":"build.log","no_header":true}),
            "as",
        ),
        ("io_read", json!({"resource":[]}), "paths"),
        (
            "io_read",
            json!({"resource":"jobs.csv","view":"invalid"}),
            "view",
        ),
        (
            "io_pipeline",
            json!({"steps":[{
                "id":"node","op":"read","resource":"settings.json","rows":"1","return":"ref"
            }]}),
            "path",
        ),
    ] {
        let tools = if tool == "io_query" {
            "query"
        } else {
            "read,pipeline"
        };
        let call = modern(1, "tools/call", json!({"name":tool,"arguments":args}));
        let out = with_options(root, &["--tools", tools], &[call]);
        let err = &out[0]["result"]["structuredContent"]["error"];
        let msg = err["message"].as_str().unwrap().to_lowercase();
        assert!(msg.contains(correction) && !msg.contains("--"), "{err}");
        for op in ["inspect", "query", "read", "search"] {
            assert!(tools.contains(op) || !msg.contains(op), "{err}");
        }
    }
}

#[test]
fn recovery_hint_keeps_the_worksheet_selection_when_listing_columns() {
    let d = Path::new("examples");
    let bad = super::common::cmd(
        d,
        &[
            "query",
            "incident.zip",
            "--sheet",
            "Requests",
            "--select",
            "missing",
        ],
    )
    .output()
    .unwrap();
    let msg = super::common::decode(&bad, 2)["error"]["message"]
        .as_str()
        .unwrap()
        .to_owned();
    for term in ["Keep", "--sheet", "--member", "inspect FILE --fields"] {
        assert!(msg.contains(term), "{msg}");
    }
    let good = run(
        d,
        &["inspect", "incident.zip", "--fields", "--sheet", "Requests"],
    );
    assert_eq!(good["fields"]["status"], json!(["number"]));
    let m = modern(
        1,
        "tools/call",
        json!({"name":"io_query","arguments":{"resource":"incident.zip",
            "sheet":"Requests","select":["missing"],"max_bytes":162,"max_tokens":39}}),
    );
    let answer = exchange(d, false, &[m]);
    let msg = answer[0]["result"]["structuredContent"]["error"]["message"]
        .as_str()
        .unwrap();
    assert!(
        msg.contains("Keep") && msg.contains("io_inspect") && !msg.contains("--"),
        "{msg}"
    );
}
