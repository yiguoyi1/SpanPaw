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

#[test]
fn batch_budget_pays_for_the_returned_envelope_only() {
    let w = workspace();
    let root = w.path();
    let text = "完整 λ \"next\":null, \"state\":\"more\"\r\n".repeat(60);
    for file in ["a.txt", "b.txt"] {
        fs::write(root.join(file), &text).unwrap();
    }
    for compact in [false, true] {
        let mut args = vec!["read", "a.txt", "b.txt", "--full"];
        if compact {
            args.push("--compact");
        }
        let baseline = cmd(root, &args).output().unwrap();
        let expected = decode(&baseline, 0);
        // Reserve the three extra bytes in "partial" in case a child fails.
        let cap = (baseline.stdout.len() + 3).to_string();
        args.extend(["--max-bytes", &cap]);
        let tight = cmd(root, &args).output().unwrap();
        assert!(
            tight.status.success(),
            "budget paid twice for compact={compact}"
        );
        assert_eq!(decode(&tight, 0), expected);
        assert_eq!(expected["items"][0]["text"], text);
        assert_eq!(expected["items"][1]["text"], text);
    }
}

#[test]
fn nested_control_fields_are_data_and_batch_cursors_are_standalone() {
    let w = workspace();
    let r = w.path();
    let row =
        json!({"state":"partial","op":"x","resource":"embedded","next":null,"v":99,"items":[]});
    for name in ["a.jsonl", "b.jsonl"] {
        fs::write(r.join(name), format!("{row}\n{row}\n")).unwrap();
    }
    for compact in [true, false] {
        let mut argv = vec!["read", "a.jsonl", "b.jsonl", "--limit", "1"];
        if compact {
            argv.push("--compact");
        }
        let out = cmd(r, &argv).output().unwrap();
        let page = decode(&out, 5);
        assert_eq!(page["state"], "partial");
        for (i, name) in ["a.jsonl", "b.jsonl"].iter().enumerate() {
            let item = &page["items"][i];
            assert_eq!(item["resource"], *name);
            assert_eq!(item["state"], "more");
            assert_eq!(item["items"][0]["value"], row);
            assert!(item.get("op").is_none() && item.get("v").is_none());
            assert_eq!(item.get("view").is_none(), compact);
            let mut args = vec!["read", *name, "--cursor", item["next"].as_str().unwrap()];
            if compact {
                args.push("--compact");
            }
            let tail = run(r, &args);
            assert_eq!(tail["state"], "done");
            assert_eq!(tail["items"][0]["at"]["row"], 2);
            assert_eq!(tail["items"][0]["value"], row);
        }
    }
}

#[test]
fn independent_files_keep_shared_caps_order_and_resumable_boundaries() {
    let tmp = workspace();
    let root = tmp.path();
    let mut names = Vec::new();
    for i in 0..18 {
        let name = format!("case-{i}.log");
        let tail = if i % 4 == 3 {
            "x😀".repeat(1600)
        } else {
            "end".into()
        };
        fs::write(
            root.join(&name),
            format!("id={i}\r\n{}{}", "ERROR!\n".repeat(i), tail),
        )
        .unwrap();
        names.push(name);
    }
    names.insert(0, "missing.log".to_owned());
    names.insert(14, names[2].clone());
    let response = call(
        root,
        "search",
        json!({"resource":names,"contains":"ERROR","count":true,"compact":true,"max_bytes":8192}),
    );
    let out = &response["structuredContent"];
    assert_eq!(out["state"], "partial", "{out}");
    for (i, name) in names.iter().enumerate() {
        let item = &out["items"][i];
        assert_eq!(&item["resource"], name);
        if i == 0 {
            assert_eq!(item["state"], "error");
            continue;
        }
        assert_eq!(
            item["count"],
            name[5..name.len() - 4].parse::<u64>().unwrap()
        );
        assert_eq!(item["exact"], true);
    }
    for tokens in [None, Some(4100)] {
        let mut args = json!({"resource":names,"full":true,"compact":true,"max_bytes":15500});
        if let Some(limit) = tokens {
            args["max_tokens"] = limit.into();
        }
        let response = call(root, "read", args);
        let data = &response["structuredContent"];
        assert_eq!(data["state"], "partial", "{response}");
        let line = format!("{data}\n");
        assert!(line.len() <= 15500);
        if let Some(limit) = tokens {
            assert!(
                tiktoken_rs::o200k_base_singleton()
                    .encode_ordinary(&line)
                    .len()
                    <= limit as usize
            );
        }
        let mut more = 0;
        for (i, name) in names.iter().enumerate().skip(1) {
            let item = &data["items"][i];
            assert_eq!(&item["resource"], name);
            let source = fs::read(root.join(name)).unwrap();
            let end = item["end"].as_u64().unwrap() as usize;
            assert_eq!(item["text"].as_str().unwrap().as_bytes(), &source[..end]);
            if let Some(cursor) = item["next"].as_str() {
                more += 1;
                let rest = run(
                    root,
                    &[
                        "read",
                        name,
                        "--full",
                        "--compact",
                        "--cursor",
                        cursor,
                        "--max-bytes",
                        "32768",
                    ],
                );
                assert_eq!(rest["start"], end);
                assert_eq!(rest["text"].as_str().unwrap().as_bytes(), &source[end..]);
            } else {
                assert_eq!(end, source.len());
            }
        }
        assert!(more > 0);
    }
}
