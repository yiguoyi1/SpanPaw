mod common;
use common::*;
use serde_json::{json, Value};
use std::{fs, path::Path};

fn call(r: &Path, op: &str, args: Value) -> Value {
    let rpc = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{
      "_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}},
      "name":format!("io_{op}"),"arguments":args}});
    let response = pipe(r, &["mcp", "--root", "."], format!("{rpc}\n").as_bytes());
    let got: Value = serde_json::from_slice(&response.stdout).unwrap();
    assert!(got["result"].is_object(), "{got}");
    got["result"].clone()
}

#[test]
fn multiple_paths_share_an_ordered_envelope_in_cli_and_mcp() {
    let w = workspace();
    let r = w.path();
    fs::write(r.join("one.txt"), "start\r\nlast\n").unwrap();
    fs::write(r.join("报告 2.txt"), "下一行 😀\n").unwrap();
    let paths = json!(["报告 2.txt", "one.txt", "报告 2.txt"]);
    let full = run(
        r,
        &[
            "read",
            "报告 2.txt",
            "one.txt",
            "报告 2.txt",
            "--full",
            "--compact",
        ],
    );
    assert_eq!(full["state"], "done");
    assert_eq!(full["items"][0]["text"], "下一行 😀\n");
    assert_eq!(full["items"][1]["text"], "start\r\nlast\n");
    assert_eq!(full["items"][0], full["items"][2]);
    assert_eq!(full["items"][1]["resource"], "one.txt");
    assert_eq!(
        full,
        call(
            r,
            "read",
            json!({"resource":paths,"full":true,"compact":true})
        )["structuredContent"]
    );
    let info = run(r, &["inspect", "one.txt", "报告 2.txt"]);
    assert_eq!(info["items"][1]["format"], "text");
    assert_eq!(info["items"][0]["size_bytes"], 12);
    assert_eq!(
        info,
        call(r, "inspect", json!({"resource":["one.txt","报告 2.txt"]}))["structuredContent"]
    );
    let found = run(
        r,
        &[
            "search",
            "one.txt",
            "报告 2.txt",
            "--contains",
            "last",
            "--count",
        ],
    );
    assert_eq!(found["items"][0]["count"], 1);
    assert_eq!(found["items"][1]["count"], 0);
    assert_eq!(
        found,
        call(
            r,
            "search",
            json!({"resource":["one.txt","报告 2.txt"],"contains":"last","count":true})
        )["structuredContent"]
    );
}

#[test]
fn batch_is_read_only_and_partial_has_file_specific_results() {
    let w = workspace();
    let r = w.path();
    fs::write(r.join("ok"), "data").unwrap();
    let reply = decode(
        &cmd(r, &["read", "ok", "missing", "../escape", "--full"])
            .output()
            .unwrap(),
        5,
    );
    assert_eq!(reply["state"], "partial");
    assert_eq!(reply["items"][0]["text"], "data");
    assert_eq!(reply["items"][1]["state"], "error");
    assert_eq!(reply["items"][2]["error"]["code"], "ACCESS_DENIED");
    let m = call(
        r,
        "read",
        json!({"resource":["ok","missing","../escape"],"full":true}),
    );
    assert_eq!(m["isError"], true);
    assert_eq!(reply, m["structuredContent"]);
    let bad = cmd(r, &["write", "out", "ok", "--text", "oops"])
        .output()
        .unwrap();
    assert!(!bad.status.success());
    assert!(!r.join("out").exists());
    assert_eq!(fs::read(r.join("ok")).unwrap(), b"data");
}

#[test]
fn aggregate_budget_never_clips_data_silently_and_cursors_resume_per_file() {
    let w = workspace();
    let r = w.path();
    let long = "内容 😀\t\n".repeat(112);
    for name in ["big", "two"] {
        fs::write(r.join(name), &long).unwrap();
    }
    let out = cmd(
        r,
        &[
            "read",
            "big",
            "two",
            "--full",
            "--compact",
            "--max-bytes",
            "1200",
            "--max-tokens",
            "360",
        ],
    )
    .output()
    .unwrap();
    let v = decode(&out, 5);
    assert!(out.stdout.len() <= 1200);
    assert!(
        tiktoken_rs::o200k_base_singleton()
            .encode_ordinary(std::str::from_utf8(&out.stdout).unwrap())
            .len()
            <= 360
    );
    for (i, name) in ["big", "two"].iter().enumerate() {
        let item = &v["items"][i];
        assert_eq!(item["state"], "more", "{v}");
        let suffix = run(
            r,
            &[
                "read",
                name,
                "--full",
                "--compact",
                "--cursor",
                item["next"].as_str().unwrap(),
            ],
        );
        assert_eq!(suffix["start"], item["end"]);
        assert_eq!(
            format!(
                "{}{}",
                item["text"].as_str().unwrap(),
                suffix["text"].as_str().unwrap()
            ),
            long
        );
    }
}

#[test]
fn invalid_or_ambiguous_batches_do_not_read_stdin_or_write_bookmarks() {
    let w = workspace();
    let r = w.path();
    fs::write(r.join("a"), "a").unwrap();
    for opts in [
        &["read", "a", "-"][..],
        &["read", "a", "a", "--cursor", "x"],
        &["read", "a", "a", "--save-next", "n"],
        &["read", "a", "a", "--view", "image"],
        &["read", "a", "a", "--max-scan-bytes", "3"],
    ] {
        assert_eq!(
            decode(&cmd(r, opts).output().unwrap(), 2)["error"]["code"],
            "INVALID_ARGUMENT"
        );
    }
    for resource in [
        json!([]),
        json!(["a", null]),
        json!(["a", ""]),
        json!(vec!["a"; 65]),
    ] {
        assert_eq!(
            call(r, "read", json!({"resource":resource}))["isError"],
            true
        );
    }
    assert!(!r.join("n").exists());
}

#[test]
fn many_inspections_preserve_input_order_errors_duplicates_and_budgets() {
    let w = workspace();
    let r = w.path();
    let mut names = Vec::new();
    for n in 0..35 {
        let name = format!("item {n}.txt");
        if n != 6 {
            fs::write(r.join(&name), "a".repeat(n + 1)).unwrap();
        }
        names.push(name);
    }
    names.insert(12, names[3].clone());
    let out = call(r, "inspect", json!({"resource":names,"max_bytes":16384}));
    let reply = &out["structuredContent"];
    assert_eq!(reply["state"], "partial");
    for (i, name) in names.iter().enumerate() {
        let item = &reply["items"][i];
        assert_eq!(item["resource"], name.as_str());
        if i == 6 {
            assert_eq!(item["state"], "error");
        } else {
            assert_eq!(
                item["size_bytes"],
                fs::metadata(r.join(name)).unwrap().len()
            );
        }
    }
    assert!(reply.to_string().len() < 16384);
}

#[test]
fn batch_retains_deep_json_and_literal_keys_without_reinterpreting_serialized_items() {
    let w = workspace();
    let r = w.path();
    let deep = format!(r#"{{"cells":{}42{}}}"#, "[".repeat(125), "]".repeat(125));
    let literal = r#"{"$serde_json::private::Number":"1234"}"#;
    let raw = r#"{"$serde_json::private::RawValue":"[1,2]"}"#;
    fs::write(r.join("deep.jsonl"), format!("{deep}\n")).unwrap();
    fs::write(r.join("literal.jsonl"), format!("{literal}\n{raw}\n")).unwrap();
    let response = cmd(r, &["read", "deep.jsonl", "literal.jsonl", "--compact"])
        .output()
        .unwrap();
    assert!(response.status.success(), "{response:?}");
    let text = String::from_utf8(response.stdout).unwrap();
    for item in [&deep, literal, raw] {
        assert!(text.contains(item), "{text}");
    }
    let rpc = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{
        "_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}},
        "name":"io_read","arguments":{"resource":["deep.jsonl","literal.jsonl"],"compact":true}}});
    let mcp = pipe(r, &["mcp", "--root", "."], format!("{rpc}\n").as_bytes());
    assert!(mcp.status.success());
    assert!(String::from_utf8(mcp.stdout).unwrap().contains(text.trim()));
    let literal_only = cmd(r, &["read", "literal.jsonl", "deep.jsonl"])
        .output()
        .unwrap();
    assert!(literal_only.status.success());
    let text = String::from_utf8(literal_only.stdout).unwrap();
    assert!(text.contains(literal) && text.contains(raw));
}
