mod common;
use common::*;
use serde_json::{json, Value};
use std::{fs, io::Read, path::Path, process::Stdio};

fn rpc(root: &Path, write: bool, calls: Vec<(&str, Value)>) -> Vec<Value> {
    let mut lines = vec![
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"tests","version":"1"}}}),
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
    ];
    for (i, (name, args)) in calls.into_iter().enumerate() {
        lines.push(json!({"jsonrpc":"2.0","id":i+3,"method":"tools/call","params":{"name":name,"arguments":args}}));
    }
    let mut args = vec!["mcp", "--root", "."];
    if write {
        args.extend(["--write-root", "out"])
    }
    let frames = lines.iter().map(|v| format!("{v}\n")).collect::<String>();
    let result = pipe(root, &args, frames.as_bytes());
    assert!(result.status.success(), "{result:?}");
    assert!(result.stderr.is_empty());
    let responses: Vec<Value> = String::from_utf8(result.stdout)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(responses.len(), lines.len() - 1);
    for (i, r) in responses.iter().enumerate() {
        assert_eq!(r["id"], i + 1);
        assert_eq!(r["jsonrpc"], "2.0");
        if let Some(data) = r["result"].get("structuredContent") {
            assert_eq!(
                data,
                &serde_json::from_str::<Value>(r["result"]["content"][0]["text"].as_str().unwrap())
                    .unwrap()
            );
        }
    }
    assert_eq!(responses[0]["result"]["protocolVersion"], "2025-11-25");
    responses
}

#[test]
fn first_match_is_explicit_in_cli_and_mcp_and_keeps_earlier_errors() {
    let w = workspace();
    let r = w.path();
    fs::write(r.join("events.jsonl"), "{\"x\":1}\n{\"x\":2}\ninvalid\n").unwrap();
    let frames = rpc(
        r,
        false,
        vec![
            (
                "io_query",
                json!({"resource":"events.jsonl","where":["x > 1"],"first":true,"offsets":true}),
            ),
            (
                "io_query",
                json!({"resource":"events.jsonl","where":["x > 1"],"first":false,"limit":1}),
            ),
            (
                "io_query",
                json!({"resource":"events.jsonl","where":["x > 2"],"first":true}),
            ),
            (
                "io_search",
                json!({"resource":"events.jsonl","view":"records","contains":"2","first":true}),
            ),
            ("io_read", json!({"resource":"events.jsonl","first":true})),
            (
                "io_search",
                json!({"resource":"events.jsonl","contains":"2","first":"yes"}),
            ),
        ],
    );
    for tool in frames[1]["result"]["tools"].as_array().unwrap() {
        let field = tool["inputSchema"]["properties"].get("first");
        if matches!(tool["name"].as_str(), Some("io_query" | "io_search")) {
            assert_eq!(field.unwrap()["type"], "boolean");
        } else {
            assert!(field.is_none());
        }
    }
    let v = run(
        r,
        &[
            "query",
            "events.jsonl",
            "--where",
            "x > 1",
            "--first",
            "--offsets",
        ],
    );
    assert_eq!(frames[2]["result"]["structuredContent"], v);
    assert_eq!(
        v["items"],
        json!([{"at":{"row":2,"start":8,"end":16},"value":{"x":2}}])
    );
    for frame in &frames[3..5] {
        assert_eq!(
            frame["result"]["structuredContent"]["error"]["code"],
            "INVALID_DATA"
        );
    }
    let hit = &frames[5]["result"]["structuredContent"];
    assert_eq!(hit["first"], true);
    assert_eq!(hit["items"], json!([{"at":{"row":2},"value":{"x":2}}]));
    for frame in &frames[6..8] {
        assert_eq!(
            frame["result"]["structuredContent"]["error"]["code"],
            "INVALID_ARGUMENT"
        );
    }
}

#[test]
fn cli_and_mcp_agree_and_default_to_no_mcp_writes() {
    let w = workspace();
    let r = w.path();
    fs::write(r.join("input.txt"), "甲\n乙\n丙\n").unwrap();
    let payload = run(r, &["read", "input.txt", "--lines", "1-3", "--limit", "1"]);
    let requests = rpc(
        r,
        false,
        vec![
            (
                "io_read",
                json!({"resource":"input.txt","view":"lines","range":{"first":1,"last":3},"limit":1}),
            ),
            ("io_write", json!({"resource":"no","text":"x"})),
            ("io_read", json!({"resource":"-"})),
            ("io_inspect", json!({"resource":r.join("input.txt")})),
            ("io_read", json!({"resource":"../no"})),
            (
                "io_read",
                json!({"resource":"input.txt","view":"lines","range":{"first":1,"last":3},"cursor":payload["next"]}),
            ),
            (
                "io_search",
                json!({"resource":"input.txt","contains":"none","max_scan_bytes":2}),
            ),
        ],
    );
    let tools = requests[1]["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 5);
    assert!(tools
        .iter()
        .all(|v| v["annotations"]["readOnlyHint"] == true && v["inputSchema"]["type"] == "object"));
    assert_eq!(requests[2]["result"]["structuredContent"], payload);
    assert_eq!(requests[3]["error"]["code"], -32602);
    for request in &requests[4..7] {
        assert_eq!(request["result"]["isError"], true);
        assert_eq!(
            request["result"]["structuredContent"]["error"]["code"],
            "ACCESS_DENIED"
        );
    }
    assert_eq!(
        requests[7]["result"]["structuredContent"]["items"][0]["value"],
        "乙"
    );
    assert_eq!(requests[8]["result"]["isError"], true);
    assert_eq!(
        requests[8]["result"]["structuredContent"]["state"],
        "partial"
    );
    assert!(!r.join("no").exists());
}

#[test]
fn record_checkpoints_never_confuse_lines_headers_or_other_delimiters() {
    let w = workspace();
    let root = w.path();
    fs::create_dir(root.join("out")).unwrap();
    let header = "id,note\r\n";
    let row = "1,\"一段跨行内容,\r\nsecond line\"\r\n";
    let prefix = format!("{header}{}", row.repeat(50000));
    let last = "2,bad\r\n";
    fs::write(root.join("events.csv"), format!("{prefix}{last}")).unwrap();
    let selected = run(
        root,
        &["query", "events.csv", "--where", "id = 2", "--offsets"],
    );
    let responses = rpc(
        root,
        true,
        vec![
            (
                "io_query",
                json!({"resource":"events.csv","where":["id = 2"],"offsets":true}),
            ),
            (
                "io_read",
                json!({"resource":"events.csv","rows":"50001","offsets":true}),
            ),
            ("io_read", json!({"resource":"events.csv","lines":"50001"})),
            (
                "io_write",
                json!({"resource":"out/physical","from":"events.csv","lines":"50001","if_source_version":selected["version"]}),
            ),
            (
                "io_read",
                json!({"resource":"events.csv","rows":"50001","max_scan_bytes":50000}),
            ),
            (
                "io_read",
                json!({"resource":"events.csv","rows":"50001","as":"tsv"}),
            ),
            (
                "io_read",
                json!({"resource":"events.csv","rows":"50001","as":"jsonl"}),
            ),
            (
                "io_search",
                json!({"resource":"events.csv","rows":"50001","contains":"bad","offsets":true}),
            ),
        ],
    );
    let body = |i: usize| &responses[i]["result"]["structuredContent"];
    assert_eq!(body(2), &selected);
    assert_eq!(body(3)["items"], selected["items"]);
    assert_eq!(body(3)["items"][0]["at"]["start"], prefix.len());
    assert_eq!(body(4)["items"][0]["value"], "second line\"");
    assert_eq!(body(5)["committed"], true);
    assert_eq!(
        fs::read(root.join("out/physical")).unwrap(),
        b"second line\"\r\n"
    );
    assert_eq!(body(6)["state"], "partial");
    for i in [7, 8] {
        assert_eq!(body(i)["error"]["code"], "INVALID_DATA");
    }
    assert_eq!(body(9)["items"], selected["items"]);
}

#[test]
fn offsets_bind_cursors_and_enable_one_exact_mcp_record_copy() {
    let w = workspace();
    let root = w.path();
    fs::create_dir(root.join("out")).unwrap();
    let first = "\u{feff}{\"id\":1}\r\n";
    let second = " {\"id\":2,\"value\":\"⚙️\"}  \r\n";
    let input = format!("{first}{second}{{\"id\":3}}");
    fs::write(root.join("items.jsonl"), &input).unwrap();
    let cli = run(
        root,
        &[
            "query",
            "items.jsonl",
            "--where",
            "id >= 2",
            "--select",
            "id",
            "--limit",
            "1",
            "--offsets",
        ],
    );
    let start = first.len();
    let end = start + second.len();
    assert_eq!(
        cli["items"][0]["at"],
        json!({"row":2,"start":start,"end":end})
    );
    let resp = rpc(
        root,
        true,
        vec![
            (
                "io_query",
                json!({"resource":"items.jsonl","where":["id >= 2"],"select":["id"],"limit":1,"offsets":true}),
            ),
            (
                "io_query",
                json!({"resource":"items.jsonl","where":["id >= 2"],"select":["id"],"offsets":true,"cursor":cli["next"]}),
            ),
            (
                "io_write",
                json!({"resource":"out/one.jsonl","from":"items.jsonl","if_source_version":cli["version"],"bytes":format!("{start}:{end}")}),
            ),
            (
                "io_search",
                json!({"resource":"items.jsonl","contains":"⚙️","offsets":true}),
            ),
            (
                "io_read",
                json!({"resource":"items.jsonl","rows":"1","offsets":true}),
            ),
            ("io_read", json!({"resource":"out","offsets":true})),
            (
                "io_read",
                json!({"resource":"items.jsonl","offsets":"true"}),
            ),
        ],
    );
    for tool in resp[1]["result"]["tools"].as_array().unwrap() {
        let schema = &tool["inputSchema"]["properties"]["offsets"];
        if matches!(
            tool["name"].as_str().unwrap(),
            "io_read" | "io_query" | "io_search"
        ) {
            assert_eq!(schema["type"], "boolean");
        } else {
            assert!(schema.is_null());
        }
    }
    let data = |i: usize| &resp[i]["result"]["structuredContent"];
    assert_eq!(data(2), &cli);
    assert_eq!(
        data(3)["items"][0]["at"],
        json!({"row":3,"start":end,"end":input.len()})
    );
    assert_eq!(data(4)["committed"], true);
    assert_eq!(
        fs::read(root.join("out/one.jsonl")).unwrap(),
        second.as_bytes()
    );
    assert_eq!(
        data(5)["items"][0]["at"],
        json!({"line":2,"start":start,"end":end})
    );
    assert_eq!(
        data(6)["items"][0]["at"],
        json!({"row":1,"start":0,"end":start})
    );
    assert_eq!(data(7)["error"]["code"], "INVALID_ARGUMENT");
    assert_eq!(data(8)["error"]["code"], "INVALID_ARGUMENT");
}

#[test]
fn revisiting_mcp_lines_keeps_ranges_caps_and_raw_evidence_consistent() {
    let w = workspace();
    let root = w.path();
    fs::create_dir(root.join("out")).unwrap();
    let filename = "run.log";
    let mut bytes = "this job passed\r\n".repeat(100000);
    bytes.push_str("证据 🚩\r\nlast");
    fs::write(root.join(filename), bytes.as_bytes()).unwrap();
    let tail = run(root, &["read", filename, "--lines", "99999-100002"]);
    let res = rpc(
        root,
        true,
        vec![
            ("io_search", json!({"resource":filename,"contains":"证据"})),
            (
                "io_read",
                json!({"resource":filename,"lines":"99999-100002"}),
            ),
            (
                "io_read",
                json!({"resource":filename,"lines":"99999-100002","max_scan_bytes":65536}),
            ),
            (
                "io_search",
                json!({"resource":filename,"contains":"证据","lines":"1-100000"}),
            ),
            (
                "io_search",
                json!({"resource":filename,"contains":"证据","lines":"99999-100002"}),
            ),
            (
                "io_write",
                json!({"resource":"out/copy","from":filename,"lines":"100001-100002","if_source_version":tail["version"]}),
            ),
            (
                "io_write",
                json!({"resource":"out/stale","from":filename,"lines":"100001-100002","if_source_version":"old"}),
            ),
            (
                "io_read",
                json!({"resource":filename,"lines":"100003-100005"}),
            ),
        ],
    );
    let data = |i: usize| &res[i]["result"]["structuredContent"];
    assert_eq!(data(2)["items"][0]["at"]["line"], 100001);
    assert_eq!(data(3), &tail);
    assert_eq!(data(4)["state"], "partial");
    assert_eq!(data(5)["items"], json!([]));
    assert_eq!(data(6)["items"], data(2)["items"]);
    assert_eq!(data(7)["committed"], true);
    assert_eq!(
        fs::read(root.join("out/copy")).unwrap(),
        "证据 🚩\r\nlast".as_bytes()
    );
    assert!(res[8]["result"]["isError"].as_bool().unwrap());
    assert!(!root.join("out/stale").exists());
    assert_eq!(data(9)["items"], json!([]));
}

#[test]
fn mcp_validates_write_root_and_input_shapes() {
    let w = workspace();
    let r = w.path();
    fs::create_dir(r.join("out")).unwrap();
    fs::write(r.join("metrics.tsv"), "name\tn\nA\t4\nB\t8\n").unwrap();
    let res = rpc(
        r,
        true,
        vec![
            ("io_write", json!({"resource":"out/x.bin","base64":"AP8="})),
            ("io_write", json!({"resource":"out/abc","text":"中文"})),
            ("io_write", json!({"resource":"outside","text":"secret"})),
            (
                "io_write",
                json!({"resource":"out/no","text":"x","from":"metrics.tsv"}),
            ),
            ("io_write", json!({"resource":"out/no","from":"-"})),
            (
                "io_write",
                json!({"resource":"out/no","text":"x".repeat(65537)}),
            ),
            ("io_write", json!({"resource":"out/d","kind":"directory"})),
            (
                "io_write",
                json!({"resource":"out/d/copy","from":"metrics.tsv","lines":"2"}),
            ),
            (
                "io_query",
                json!({"resource":"metrics.tsv","where":[{"field":"n","op":">=","value":5}],"select":["name"]}),
            ),
            ("io_read", json!({"resource":"metrics.tsv","unknown":7})),
        ],
    );
    assert_eq!(res[1]["result"]["tools"].as_array().unwrap().len(), 6);
    for i in [2, 3, 8, 9, 10] {
        assert_eq!(res[i]["result"]["isError"], false, "{}", res[i])
    }
    for i in [4, 5, 6, 7, 11] {
        assert_eq!(res[i]["result"]["isError"], true, "{}", res[i])
    }
    assert_eq!(fs::read(r.join("out/x.bin")).unwrap(), [0, 255]);
    assert_eq!(fs::read_to_string(r.join("out/abc")).unwrap(), "中文");
    assert_eq!(fs::read(r.join("out/d/copy")).unwrap(), b"A\t4\n");
    assert_eq!(
        res[10]["result"]["structuredContent"]["items"][0]["value"],
        json!({"name":"B"})
    );
    assert!(!r.join("outside").exists());
    assert!(!r.join("out/no").exists());
}

#[test]
fn a_replaced_file_cannot_reuse_old_positions_or_break_mcp_framing() {
    use std::io::{BufRead, BufReader, Write};
    let w = workspace();
    let root = w.path();
    let file = root.join("run.log");
    let tail = "终点 🚀 \"items\":[]\\ \t\u{14} ";
    let mut text = "original\n".repeat(150000);
    text.push_str(tail);
    fs::write(&file, &text).unwrap();
    let saved = file.metadata().unwrap().modified().unwrap();
    let mut child = cmd(root, &["mcp", "--root", "."])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap());
    {
        let mut ask = |id: &str, method: &str, params: Value| {
            let msg = json!({"jsonrpc":"2.0","id":id,"method":method,"params":params});
            writeln!(input, "{msg}").unwrap();
            let mut result = String::new();
            output.read_line(&mut result).unwrap();
            let response: Value = serde_json::from_str(&result).unwrap();
            assert_eq!(response["id"], id);
            let v = &response["result"];
            if method == "tools/call" {
                assert_eq!(v["isError"], false, "{v}");
                assert_eq!(
                    v["structuredContent"],
                    serde_json::from_str::<Value>(v["content"][0]["text"].as_str().unwrap())
                        .unwrap()
                );
            }
            v["structuredContent"].clone()
        };
        ask(
            "init",
            "initialize",
            json!({"protocolVersion":"2025-11-25"}),
        );
        let first = ask(
            "id\n\"\t\\🚀",
            "tools/call",
            json!({"name":"io_search","arguments":{"resource":"run.log","contains":"终点"}}),
        );
        assert_eq!(first["items"][0]["at"]["line"], 150001);
        assert_eq!(first["items"][0]["value"], tail);
        // Same name, length and modification time, different identity and newlines.
        text.replace_range(..1, "\n");
        let replacement = root.join("new.log");
        fs::write(&replacement, text).unwrap();
        fs::OpenOptions::new()
            .write(true)
            .open(&replacement)
            .unwrap()
            .set_modified(saved)
            .unwrap();
        fs::rename(&replacement, &file).unwrap();
        let next = ask(
            "next",
            "tools/call",
            json!({"name":"io_read","arguments":{"resource":"run.log","lines":"150002"}}),
        );
        assert_ne!(first["version"], next["version"]);
        assert_eq!(next["items"][0], json!({"at":{"line":150002},"value":tail}));
    }
    drop(input);
    assert!(child.wait().unwrap().success());
}

#[test]
fn malformed_and_oversize_frames_recover_without_desynchronizing() {
    let w = workspace();
    let r = w.path();
    let frames = format!(
        "{{bad\n{}\n{}\n",
        " ".repeat(1024 * 1024 + 1),
        json!({"jsonrpc":"2.0","id":"p","method":"ping"})
    );
    let out = pipe(r, &["mcp", "--root", "."], frames.as_bytes());
    assert!(out.status.success());
    let values: Vec<Value> = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(values.len(), 3);
    assert_eq!(values[0]["error"]["code"], -32700);
    assert_eq!(values[1]["error"]["code"], -32600);
    assert_eq!(values[2]["id"], "p");
    assert_eq!(values[2]["result"], json!({}));
    assert_eq!(cmd(r, &["mcp"]).output().unwrap().status.code(), Some(2));
}

#[test]
fn raw_output_never_mixes_payload_with_receipts() {
    let w = workspace();
    let r = w.path();
    let out = pipe(r, &["write", "-", "--from", "-", "--receipt"], b"\xff\0abc");
    assert!(out.status.success());
    assert_eq!(out.stdout, b"\xff\0abc");
    let v: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(v["bytes_written"], 5);
    let out = cmd(r, &["write", "-", "--text", "ok", "--max-bytes", "5"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, b"ok");
    assert!(out.stderr.is_empty());
    for args in [
        vec!["write", "-", "--from", "none"],
        vec!["write", "-", "--text", "x", "--expect-bytes", "1"],
        vec!["write", "-", "--text", "x", "--receipt", "--max-bytes", "8"],
        vec!["write", "-", "--not-an-option"],
    ] {
        let out = cmd(r, &args).output().unwrap();
        assert!(!out.status.success());
        assert!(out.stdout.is_empty());
        assert!(!out.stderr.is_empty());
    }
}

#[test]
fn invalid_arguments_also_respect_the_response_budget() {
    let w = workspace();
    for args in [
        ["read", "x", "--limit", "nan", "--max-bytes", "20"],
        ["read", "x", "--other", "x", "--max-bytes", "20"],
        ["read", "x", "--limit", "-4", "--max-bytes", "20"],
    ] {
        let o = cmd(w.path(), &args).output().unwrap();
        assert_eq!(o.status.code(), Some(2));
        assert!(o.stdout.is_empty(), "{o:?}");
        assert!(!o.stderr.is_empty());
    }
}

#[test]
fn closing_consumer_reports_irreversible_output() {
    let w = workspace();
    let r = w.path();
    fs::write(r.join("a.bin"), vec![b'X'; 4 * 1024 * 1024]).unwrap();
    let mut child = cmd(r, &["write", "-", "--from", "a.bin"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut pipe = child.stdout.take().unwrap();
    pipe.read_exact(&mut [0; 80_000]).unwrap();
    drop(pipe);
    let out = child.wait_with_output().unwrap();
    let err: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(out.status.code(), Some(5), "{err}");
    assert_eq!(err["state"], "partial");
    assert!(err["bytes_written"].as_u64().unwrap() > 0);
    assert_eq!(err["error"]["code"], "STREAM_CLOSED");
}

#[test]
fn query_mcp_can_express_typed_json_and_detect_an_absent_path() {
    let w = workspace();
    let r = w.path();
    fs::write(
        r.join("nested.jsonl"),
        concat!(
            "{\"a\":[false],\"n\":1e3}\n{\"a\":[\"false\"],\"n\":\"1000\"}\n",
            "{\"a\":[null]}\n{\"a\":[\"null\"]}\n"
        ),
    )
    .unwrap();
    let mut calls = Vec::new();
    for v in [json!(false), json!("false"), Value::Null, json!("null")] {
        calls.push((
            "io_query",
            json!({"resource":"nested.jsonl","pointers":true,
            "where":[{"field":"/a/0","op":"===","value":v}],"select":["/a/0"]}),
        ));
    }
    calls.push((
        "io_query",
        json!({"resource":"nested.jsonl","where":[{"field":"n","op":"===","value":1000}]}),
    ));
    calls.push((
        "io_query",
        json!({"resource":"nested.jsonl","where":["a.0 = false"]}),
    ));
    calls.push((
        "io_query",
        json!({"resource":"nested.jsonl","pointers":true,
        "where":[{"field":"/a/0","op":"=","value":false}]}),
    ));
    let frames = rpc(r, false, calls);
    let tool = frames[1]["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "io_query")
        .unwrap();
    let props = &tool["inputSchema"]["properties"];
    assert_eq!(props["pointers"]["type"], "boolean");
    assert!(
        props["where"]["items"]["oneOf"][1]["properties"]["op"]["enum"]
            .as_array()
            .unwrap()
            .contains(&json!("==="))
    );
    for (i, row) in [1, 2, 3, 4, 1].iter().enumerate() {
        let data = &frames[2 + i]["result"]["structuredContent"];
        assert_eq!(data["items"].as_array().unwrap().len(), 1, "{data}");
        assert_eq!(data["items"][0]["at"]["row"], *row);
    }
    assert_eq!(frames[7]["result"]["isError"], true);
    assert_eq!(
        frames[7]["result"]["structuredContent"]["error"]["code"],
        "FIELD_NOT_FOUND"
    );
    assert_eq!(
        frames[8]["result"]["structuredContent"]["items"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn compact_mcp_fragments_are_readable_and_identical_to_cli() {
    let w = workspace();
    let r = w.path();
    fs::write(
        r.join("huge.txt"),
        format!("{}\n", "quote \" and \\ 😀\t".repeat(200)),
    )
    .unwrap();
    let frames = rpc(
        r,
        false,
        vec![
            (
                "io_read",
                json!({"resource":"huge.txt","compact":true,"max_tokens":128}),
            ),
            (
                "io_read",
                json!({"resource":"huge.txt","compact":false,"max_tokens":128}),
            ),
        ],
    );
    let compact = &frames[2]["result"]["structuredContent"];
    assert_eq!(compact["state"], "more");
    assert!(compact["fragment"]["text"].is_string());
    assert_eq!(
        *compact,
        run(r, &["read", "huge.txt", "--compact", "--max-tokens", "128"])
    );
    assert!(frames[3]["result"]["structuredContent"]["fragment"]["data_b64"].is_string());
}

#[test]
fn mcp_never_writes_cli_bookmarks() {
    let w = workspace();
    let r = w.path();
    fs::create_dir(r.join("out")).unwrap();
    fs::write(r.join("x.log"), "a\nb\n").unwrap();
    let replies = rpc(
        r,
        true,
        vec![(
            "io_read",
            json!({"resource":"x.log","limit":1,"save_next":"out/saved"}),
        )],
    );
    assert_eq!(
        replies[2]["result"]["structuredContent"]["error"]["code"],
        "INVALID_ARGUMENT"
    );
    assert!(!r.join("out/saved").exists());
}

#[test]
fn mcp_count_and_locations_agree_with_cli_and_do_not_expose_match_contents() {
    let w = workspace();
    let r = w.path();
    fs::write(
        r.join("run.csv"),
        "id,ok,details\n1,y,private\n2,n,private\n",
    )
    .unwrap();
    let replies = rpc(
        r,
        false,
        vec![
            (
                "io_query",
                json!({"resource":"run.csv","where":["ok = n"],"locations":true}),
            ),
            (
                "io_query",
                json!({"resource":"run.csv","where":["ok = n"],"count":true}),
            ),
            (
                "io_search",
                json!({"resource":"run.csv","contains":"private","count":true}),
            ),
            (
                "io_search",
                json!({"resource":"run.csv","contains":"private","count":true,"max_scan_bytes":26}),
            ),
        ],
    );
    for (i, flag) in ["--locations", "--count"].iter().enumerate() {
        let data = &replies[2 + i]["result"]["structuredContent"];
        assert_eq!(
            *data,
            run(r, &["query", "run.csv", "--where", "ok = n", flag])
        );
        assert!(!data.to_string().contains("private"));
    }
    assert_eq!(replies[4]["result"]["structuredContent"]["count"], 2);
    assert_eq!(replies[5]["result"]["structuredContent"]["exact"], false);
    assert_eq!(replies[5]["result"]["isError"], true);
}

#[test]
fn mcp_field_discovery_works_without_a_preview_of_record_values() {
    let w = workspace();
    let r = w.path();
    fs::write(
        r.join("a.jsonl"),
        "{\"http\":{\"status\":501},\"token\":\"never-show-this\"}\n",
    )
    .unwrap();
    let res = rpc(
        r,
        false,
        vec![
            (
                "io_inspect",
                json!({"resource":"a.jsonl","fields":true,"sample_rows":1}),
            ),
            ("io_inspect", json!({"resource":"a.jsonl","fields":false})),
        ],
    );
    let out = &res[2]["result"]["structuredContent"];
    assert_eq!(out["fields"]["/http/status"], json!(["number"]));
    assert!(!res[2].to_string().contains("never-show-this"));
    assert_eq!(
        *out,
        run(r, &["inspect", "a.jsonl", "--fields", "--sample-rows", "1"])
    );
    assert!(res[3]["result"]["structuredContent"]
        .get("fields")
        .is_none());
}

#[test]
fn mcp_filtered_write_checks_permissions_match_count_and_receipt_budget() {
    let w = workspace();
    let r = w.path();
    fs::create_dir(r.join("out")).unwrap();
    let rows="{\"ok\":false,\"id\":\"009\",\"private\":\"do not return\"}\r\n{\"ok\":\"false\",\"id\":\"010\"}\n";
    fs::write(r.join("data.jsonl"), rows).unwrap();
    let args = json!({"resource":"out/failed.jsonl","from":"data.jsonl","where":[{"field":"ok","op":"===","value":false}],"report_fields":["id"]});
    let mut outside = args.clone();
    outside["resource"] = "leak".into();
    let mut empty = args.clone();
    empty["where"] = json!([]);
    empty["resource"] = "out/empty".into();
    let mut extra = args.clone();
    extra["where"] = json!(["ok = false"]);
    extra["resource"] = "out/extra".into();
    let mut tiny = args.clone();
    tiny["resource"] = "out/tiny".into();
    tiny["max_tokens"] = 65.into();
    let res = rpc(
        r,
        true,
        vec![
            ("io_write", outside),
            ("io_write", empty),
            ("io_write", extra),
            ("io_write", tiny),
            ("io_write", args.clone()),
            ("io_write", args),
        ],
    );
    for (n, code) in [
        (2, "ACCESS_DENIED"),
        (3, "INVALID_ARGUMENT"),
        (4, "MATCH_COUNT"),
        (5, "BUDGET_TOO_SMALL"),
        (7, "EXISTS"),
    ] {
        assert_eq!(
            res[n]["result"]["structuredContent"]["error"]["code"], code,
            "{}",
            res[n]
        );
        assert_eq!(res[n]["result"]["structuredContent"]["committed"], false);
    }
    let receipt = &res[6]["result"]["structuredContent"];
    assert_eq!(receipt["value"], json!({"id":"009"}));
    assert_eq!(receipt["committed"], true);
    assert!(!receipt.to_string().contains("do not return"));
    assert_eq!(
        fs::read(r.join("out/failed.jsonl")).unwrap(),
        rows.split_inclusive('\n').next().unwrap().as_bytes()
    );
    assert_eq!(fs::read_dir(r.join("out")).unwrap().count(), 1);
    assert!(!r.join("leak").exists());
}

#[test]
fn mcp_can_fetch_the_match_and_copy_the_exact_original_token_range() {
    let w = workspace();
    let r = w.path();
    fs::create_dir(r.join("out")).unwrap();
    fs::write(r.join("run.log"), "中文 abc🔥diagnostic🚀 xyz\r\n").unwrap();
    let res = rpc(
        r,
        true,
        vec![(
            "io_search",
            json!({"resource":"run.log","contains":"diagnostic","snippet":1,"compact":true}),
        )],
    );
    let page = &res[2]["result"]["structuredContent"];
    let item = &page["items"][0];
    assert_eq!(item["value"], "🔥diagnostic🚀");
    assert_eq!(item["hit"], json!({"start":14,"end":24}));
    let range = format!("{}:{}", item["hit"]["start"], item["hit"]["end"]);
    let copy = rpc(
        r,
        true,
        vec![(
            "io_write",
            json!({"resource":"out/term","from":"run.log","bytes":range,"if_source_version":page["version"]}),
        )],
    );
    assert_eq!(copy[2]["result"]["structuredContent"]["committed"], true);
    assert_eq!(fs::read(r.join("out/term")).unwrap(), b"diagnostic");
}

#[test]
fn mcp_latest_log_error_with_source_limits_matches_the_cli() {
    let w = workspace();
    let r = w.path();
    fs::write(
        r.join("build.log"),
        format!("{}ERR latest\nok\n", "ERR older\n".repeat(1000)),
    )
    .unwrap();
    let args = json!({"resource":"build.log","contains":"ERR","reverse":true,"max_scan_bytes":32,"first":true});
    let result = rpc(r, false, vec![("io_search", args)]);
    let page = &result[2]["result"]["structuredContent"];
    assert_eq!(
        *page,
        run(
            r,
            &[
                "search",
                "build.log",
                "--contains",
                "ERR",
                "--max-scan-bytes",
                "32",
                "--reverse",
                "--first"
            ]
        )
    );
    assert_eq!(page["items"][0]["value"], "ERR latest");
    assert_eq!(page["items"][0]["at"]["from_end"], 2);
}

#[test]
fn mcp_slices_a_formatted_array_element_without_reformatting_it() {
    let w = workspace();
    let r = w.path();
    fs::create_dir(r.join("out")).unwrap();
    let item = "{ \"ok\": false, \"tag\" : 1e+3 }";
    fs::write(
        r.join("d.json"),
        format!("{{\"list\":[{{\"ok\":true}}, {item}]}}"),
    )
    .unwrap();
    let replies = rpc(
        r,
        true,
        vec![
            (
                "io_query",
                json!({"resource":"d.json","array":"/list","where":["ok === false"],"locations":true}),
            ),
            (
                "io_read",
                json!({"resource":"d.json","path":"/list/1","offsets":true}),
            ),
            (
                "io_write",
                json!({"resource":"out/one.json","from":"d.json","array":"/list","where":["ok === false"]}),
            ),
        ],
    );
    let location = &replies[2]["result"]["structuredContent"]["items"][0]["at"];
    let node = &replies[3]["result"]["structuredContent"]["items"][0]["at"];
    assert_eq!(location["row"], 2);
    assert_eq!(location["start"], node["start"]);
    assert_eq!(location["end"], node["end"]);
    assert_eq!(replies[4]["result"]["structuredContent"]["committed"], true);
    assert_eq!(fs::read(r.join("out/one.json")).unwrap(), item.as_bytes());
}

#[test]
fn mcp_count_by_shows_top_values_and_accounts_for_the_rest() {
    let w = workspace();
    let r = w.path();
    fs::write(
        r.join("jobs.jsonl"),
        "{\"service\":\"api\"}\n{\"service\":\"jobs\"}\n{\"service\":\"api\"}\n",
    )
    .unwrap();
    let replies = rpc(
        r,
        false,
        vec![(
            "io_query",
            json!({"resource":"jobs.jsonl","count_by":"service","limit":1,"max_tokens":128,"compact":true}),
        )],
    );
    let body = &replies[2]["result"]["structuredContent"];
    assert_eq!(body["items"], json!([{"value":"api","count":2}]));
    assert_eq!(body["other"], 1);
    assert_eq!(body["count"], 3);
    assert_eq!(body["exact"], true);
}

#[test]
fn mcp_copies_a_node_or_logical_row_by_position() {
    let w = workspace();
    let r = w.path();
    fs::create_dir(r.join("out")).unwrap();
    fs::write(r.join("x.tsv"), "id\tmessage\r\n1\tok\r\n2\t\"a\r\nb\"").unwrap();
    fs::write(r.join("s.json"), r#"{"inner": [ 1.0 , "hi" ]}"#).unwrap();
    let replies = rpc(
        r,
        true,
        vec![
            (
                "io_write",
                json!({"resource":"out/t.tsv","from":"x.tsv","rows":"2","include_header":true}),
            ),
            (
                "io_write",
                json!({"resource":"out/n.json","from":"s.json","path":"/inner"}),
            ),
            (
                "io_write",
                json!({"resource":"elsewhere","from":"s.json","path":"/inner"}),
            ),
        ],
    );
    assert_eq!(replies[2]["result"]["structuredContent"]["at"]["row"], 2);
    assert_eq!(
        replies[3]["result"]["structuredContent"]["at"]["path"],
        "/inner"
    );
    assert_eq!(replies[4]["result"]["isError"], true);
    assert_eq!(
        fs::read(r.join("out/t.tsv")).unwrap(),
        b"id\tmessage\r\n2\t\"a\r\nb\""
    );
    assert_eq!(
        fs::read(r.join("out/n.json")).unwrap(),
        br#"[ 1.0 , "hi" ]"#
    );
    assert!(!r.join("elsewhere").exists());
}

#[test]
fn mcp_context_returns_the_latest_incident_in_chronological_order() {
    let w = workspace();
    let r = w.path();
    fs::write(r.join("app.log"), b"ERROR old\nbefore\nERROR new\nafter\n").unwrap();
    let frames = rpc(
        r,
        false,
        vec![(
            "io_search",
            json!({"resource":"app.log","contains":"ERROR","context":1,"first":true,"reverse":true,"compact":true,"max_tokens":180}),
        )],
    );
    let item = &frames[2]["result"]["structuredContent"]["items"][0];
    assert_eq!(item["value"], "ERROR new");
    assert_eq!(item["at"]["from_end"], 2);
    assert_eq!(
        item["context"],
        json!({"before":["before"],"after":["after"],"start":10,"end":33})
    );
}

#[test]
fn short_stream_preserves_written_count_and_exit_under_tight_budgets() {
    let w = workspace();
    for (option, limit) in [
        ("--max-bytes", "90"),
        ("--max-tokens", "32"),
        ("--max-bytes", "64"),
    ] {
        let p = pipe(
            w.path(),
            &["write", "-", "--from", "-", "--lines", "1-2", option, limit],
            b"OK\n",
        );
        assert_eq!(p.stdout, b"OK\n");
        assert_eq!(p.status.code(), Some(5), "{p:?}");
        let err: Value = serde_json::from_slice(&p.stderr).unwrap();
        assert_eq!(err["state"], "partial");
        assert_eq!(err["bytes_written"], 3);
        if option == "--max-bytes" {
            assert!(p.stderr.len() <= limit.parse::<usize>().unwrap());
        }
    }
    let p = pipe(
        w.path(),
        &[
            "write",
            "-",
            "--from",
            "-",
            "--lines",
            "1-2",
            "--max-bytes",
            "2",
        ],
        b"OK\n",
    );
    assert_eq!(p.stdout, b"OK\n");
    assert_eq!(p.status.code(), Some(5));
    assert!(!p.stderr.is_empty());
}

#[test]
fn raw_success_receipts_use_the_response_token_budget_before_sending() {
    let w = workspace();
    for args in [
        vec!["write", "-", "--text", "hello", "--receipt"],
        vec!["write", "-", "--from", "-", "--receipt"],
        vec!["write", "-", "--from", "-", "--lines", "1", "--receipt"],
    ] {
        let mut limited = args.clone();
        limited.extend(["--max-tokens", "128"]);
        let p = pipe(w.path(), &limited, b"hello");
        assert!(p.status.success(), "{p:?}");
        assert_eq!(p.stdout, b"hello");
        let v: Value = serde_json::from_slice(&p.stderr).unwrap();
        assert_eq!(v["state"], "done");
        assert_eq!(v["bytes_written"], 5);
        let tokens = tiktoken_rs::o200k_base_singleton()
            .count_ordinary(std::str::from_utf8(&p.stderr).unwrap());
        assert!(tokens <= 128);
        let mut tiny = args;
        tiny.extend(["--max-tokens", "32"]);
        let p = pipe(w.path(), &tiny, b"hello");
        assert_eq!(p.status.code(), Some(2));
        assert!(p.stdout.is_empty());
    }
}

#[test]
fn a_typed_condition_cannot_treat_a_literal_object_as_a_decimal() {
    let tmp = workspace();
    let root = tmp.path();
    fs::write(root.join("data.jsonl"), b"{\"n\":1}\n").unwrap();
    let clause = r#"n === {"$serde_json::private::Number":"1"}"#;
    let args = json!({"resource":"data.jsonl","where":[{"field":"n","op":"===","value":{"$serde_json::private::Number":"1"}}],"count":true});
    let responses = rpc(
        root,
        false,
        vec![
            ("io_query", args),
            (
                "io_query",
                json!({"resource":"data.jsonl","where":[clause],"count":true}),
            ),
        ],
    );
    let cli = cmd(root, &["query", "data.jsonl", "--where", clause, "--count"])
        .output()
        .unwrap();
    let code = &responses[2]["result"]["structuredContent"]["error"]["code"];
    assert_eq!(code, "INVALID_ARGUMENT");
    assert_eq!(
        responses[3]["result"]["structuredContent"]["error"]["code"],
        code.clone()
    );
    assert_eq!(decode(&cli, 2)["error"]["code"], code.clone());
}

#[test]
fn mcp_headerless_and_delimited_reads_do_not_share_wrong_row_positions() {
    let temp = workspace();
    let r = temp.path();
    fs::create_dir(r.join("out")).unwrap();
    let fill = "x;12345678901234567890123456789\r\n".repeat(36000);
    fs::write(
        r.join("items.csv"),
        format!("name;status\r\n{fill}last;503\r\n"),
    )
    .unwrap();
    let frames = rpc(
        r,
        true,
        vec![
            (
                "io_query",
                json!({"resource":"items.csv","delimiter":";","count":true}),
            ),
            (
                "io_read",
                json!({"resource":"items.csv","delimiter":";","no_header":true,"rows":"36002"}),
            ),
            (
                "io_read",
                json!({"resource":"items.csv","delimiter":";","no_header":false,"rows":"36001"}),
            ),
            (
                "io_inspect",
                json!({"resource":"items.csv","delimiter":";","no_header":true,"fields":true}),
            ),
            (
                "io_search",
                json!({"resource":"items.csv","delimiter":";","view":"records","no_header":true,"contains":"name","locations":true}),
            ),
            (
                "io_write",
                json!({"resource":"out/one","from":"items.csv","delimiter":";","no_header":true,"where":["col1 = name"],"report_fields":["col2"]}),
            ),
        ],
    );
    for tool in frames[1]["result"]["tools"].as_array().unwrap() {
        let props = &tool["inputSchema"]["properties"];
        if tool["name"] != "io_diff" {
            assert_eq!(props["no_header"]["type"], "boolean");
            assert_eq!(props["delimiter"]["type"], "string");
        }
    }
    let body = |n: usize| &frames[n]["result"]["structuredContent"];
    assert_eq!(body(2)["count"], 36001);
    assert_eq!(body(3)["items"][0]["value"]["col1"], "last");
    assert_eq!(body(4)["items"][0]["value"]["name"], "last");
    assert_eq!(
        body(5)["fields"],
        json!({"col1":["string"],"col2":["string"]})
    );
    assert_eq!(
        body(6)["items"][0]["at"],
        json!({"row":1,"start":0,"end":13})
    );
    assert_eq!(body(7)["value"], json!({"col2":"status"}));
    assert_eq!(fs::read(r.join("out/one")).unwrap(), b"name;status\r\n");
}
