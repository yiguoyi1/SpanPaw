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
fn zip_count_details_cannot_displace_another_file_in_either_order() {
    let root = Path::new(".");
    let zip = "examples/incident.zip";
    let pdf = "examples/incident.pdf";
    for files in [[pdf, zip], [zip, pdf]] {
        let args = [
            "search",
            files[0],
            files[1],
            "-e",
            "web",
            "--count",
            "--compact",
        ];
        let full = run(root, &args);
        let zi = usize::from(files[0] != zip);
        let mut required = full.clone();
        let entry = required["items"][zi].as_object_mut().unwrap();
        assert_eq!(entry.remove("format").unwrap(), "zip");
        assert_eq!(entry.remove("entries").unwrap(), 5);
        assert_eq!(entry["names_only"], true);
        assert_eq!(entry["exact"], true);
        assert_eq!(entry["count"], 0);
        assert_eq!(required["items"][1 - zi]["count"], 2);
        let min = required.to_string().len() + 1;
        let tokens = tiktoken_rs::o200k_base_singleton()
            .encode_ordinary(&format!("{required}\n"))
            .len()
            .to_string();
        for bytes in [400, min, 386, 390, 394, 401, 404, 405] {
            let mut a = args.to_vec();
            let cap = bytes.to_string();
            a.extend(["--max-bytes", &cap]);
            if bytes == min {
                a.extend(["--max-tokens", &tokens]);
            }
            let got = run(root, &a);
            assert!(got == required || got == full, "{bytes}: {got}");
            assert!(got.to_string().len() < bytes);
            let reply = call(
                root,
                "search",
                json!({"resource":files,"contains":"web","count":true,"compact":true,"max_bytes":bytes}),
            );
            assert_eq!(reply["structuredContent"], got);
        }
        let mut tight = args.to_vec();
        tight.extend(["--max-bytes", "360"]);
        let partial = decode(&cmd(root, &tight).output().unwrap(), 5);
        assert_eq!(partial["state"], "partial", "{partial}");
        // When the PDF's own error is shorter than its share, the caller
        // still gets the optional entry total on the later ZIP count.
        if zi == 1 {
            required["items"][zi]["entries"] = 5.into();
        }
        assert_eq!(partial["items"][zi], required["items"][zi]);
        assert_eq!(
            partial["items"][1 - zi]["error"]["code"],
            "BUDGET_TOO_SMALL"
        );
    }
}

#[test]
fn zip_search_budget_goes_to_later_hits_before_listing_details() {
    let root = Path::new("examples");
    for (file, locations, bytes) in [("incident.docx", false, 400), ("incident.pdf", true, 370)] {
        let mut args = vec!["search", "incident.zip", file, "-e", "web"];
        if locations {
            args.push("--locations");
        }
        let full = run(root, &args);
        let listing = &full["items"][0];
        assert_eq!(listing["format"], "zip");
        assert_eq!(listing["entries"], 5);
        assert_eq!(listing["names_only"], true);
        let expected = if locations {
            json!([{"at":{"page":1}},{"at":{"page":2}}])
        } else {
            json!([{"at":{"paragraph":14},"value":"web"}])
        };
        assert_eq!(full["items"][1]["items"], expected);
        let mut lean = full.clone();
        let meta = lean["items"][0].as_object_mut().unwrap();
        meta.remove("format");
        meta.remove("entries");
        let enc = tiktoken_rs::o200k_base_singleton();
        let tokens = enc.encode_ordinary(&format!("{lean}\n")).len() + 5;
        for (flag, key, limit) in [
            ("--max-bytes", "max_bytes", bytes),
            ("--max-tokens", "max_tokens", tokens),
        ] {
            let mut limited = args.clone();
            let cap = limit.to_string();
            limited.extend([flag, &cap]);
            let out = cmd(root, &limited).output().unwrap();
            let got = decode(&out, 0);
            if flag == "--max-bytes" {
                assert!(out.stdout.len() <= limit);
            } else {
                assert!(
                    enc.encode_ordinary(std::str::from_utf8(&out.stdout).unwrap())
                        .len()
                        <= limit
                );
            }
            let mut plain = got.clone();
            let fields = plain["items"][0].as_object_mut().unwrap();
            fields.remove("format");
            fields.remove("entries");
            assert_eq!(plain, lean);
            let mcp = call(
                root,
                "search",
                json!({"resource":["incident.zip",file],
                "contains":"web","locations":locations,(key):limit}),
            );
            assert_eq!(mcp["structuredContent"], got);
        }
    }
}

#[test]
fn a_short_zip_name_search_also_leaves_room_for_an_earlier_document() {
    let root = Path::new("examples");
    let files = ["incident.docx", "incident.zip"];
    let mut args = vec!["search", files[0], files[1], "-e", "web"];
    let full = run(root, &args);
    args.extend(["--max-bytes", "400"]);
    let short = run(root, &args);
    assert_eq!(short["items"][0], full["items"][0]);
    assert_eq!(short["items"][0]["items"][0]["at"]["paragraph"], 14);
    assert_eq!(short["items"][1]["names_only"], true);
    assert_eq!(short["items"][1]["items"], json!([]));
    assert_eq!(short["items"][1]["version"], full["items"][1]["version"]);
    let mcp = call(
        root,
        "search",
        json!({"resource":files,"contains":"web","max_bytes":400}),
    );
    assert_eq!(mcp["structuredContent"], short);
}

#[test]
fn either_side_of_a_mixed_search_can_use_the_other_files_spare_room() {
    let root = Path::new("examples");
    let zip = "incident.zip";
    let doc = "incident.docx";
    for files in [[zip, doc], [doc, zip]] {
        for needle in ["reports", "web"] {
            let args = ["search", files[0], files[1], "-e", needle];
            let full = run(root, &args);
            let zi = usize::from(files[0] != zip);
            let hits = full["items"][zi]["items"].as_array().unwrap();
            assert_eq!(hits.len(), if needle == "reports" { 4 } else { 0 });
            let wire = format!("{full}\n");
            let bytes = wire.len();
            let tokens = tiktoken_rs::o200k_base_singleton()
                .encode_ordinary(&wire)
                .len();
            let mut capped = args.to_vec();
            let (b, t) = (bytes.to_string(), tokens.to_string());
            capped.extend(["--max-bytes", &b, "--max-tokens", &t]);
            let output = cmd(root, &capped).output().unwrap();
            assert_eq!(decode(&output, 0), full);
            assert_eq!(std::str::from_utf8(&output.stdout).unwrap(), wire);
            let mcp = call(
                root,
                "search",
                json!({"resource":files,"contains":needle,"max_bytes":bytes,"max_tokens":tokens}),
            );
            assert_eq!(mcp["structuredContent"], full);
        }
    }
}

#[test]
fn a_short_zip_listing_leaves_room_for_text_hits_in_either_order() {
    let root = Path::new("examples");
    let log = "traffic.jsonl";
    let zip = "incident.zip";
    for files in [[log, zip], [zip, log]] {
        let args = ["search", files[0], files[1], "-e", "web", "--locations"];
        let full = run(root, &args);
        let li = usize::from(files[0] != log);
        assert_eq!(full["items"][li]["items"].as_array().unwrap().len(), 4);
        assert_eq!(full["items"][1 - li]["names_only"], true);
        let wire = format!("{full}\n");
        let bytes = wire.len();
        let tokens = tiktoken_rs::o200k_base_singleton()
            .encode_ordinary(&wire)
            .len();
        let (b, t) = (bytes.to_string(), tokens.to_string());
        for cap in [
            vec!["--max-bytes", &b],
            vec!["--max-tokens", &t],
            vec!["--max-bytes", &b, "--max-tokens", &t],
        ] {
            let mut limited = args.to_vec();
            limited.extend(cap);
            let out = cmd(root, &limited).output().unwrap();
            assert_eq!(decode(&out, 0), full);
            assert_eq!(out.stdout, wire.as_bytes());
        }
        let mcp = call(
            root,
            "search",
            json!({"resource":files,"contains":"web","locations":true,"max_bytes":bytes,"max_tokens":tokens}),
        );
        assert_eq!(mcp["structuredContent"], full);
    }
}

#[test]
fn a_mixed_search_does_not_move_an_invalid_tail_into_the_first_page() {
    let w = workspace();
    let root = w.path();
    fs::copy("examples/incident.zip", root.join("incident.zip")).unwrap();
    for bad in [b'\0', 0xff] {
        let mut log = b"hit-0123456789\n".repeat(4);
        log.extend_from_slice(&[b'h', b'i', b't', b'-', bad, b'\n']);
        fs::write(root.join("invalid.log"), &log).unwrap();
        let args = [
            "search",
            "invalid.log",
            "incident.zip",
            "-e",
            "hit",
            "--max-bytes",
            "500",
        ];
        let page = decode(&cmd(root, &args).output().unwrap(), 5);
        let child = &page["items"][0];
        assert_eq!(child["state"], "more", "{page}");
        assert_eq!(child["items"][0]["at"]["line"], 1);
        let next = child["next"].as_str().unwrap();
        let resume = cmd(
            root,
            &["search", "invalid.log", "-e", "hit", "--cursor", next],
        )
        .output()
        .unwrap();
        assert_eq!(decode(&resume, 3)["error"]["code"], "INVALID_DATA");
    }
}

#[test]
fn mixed_search_can_share_only_the_remaining_buffer_after_a_long_prefix() {
    let w = workspace();
    let root = w.path();
    fs::copy("examples/incident.zip", root.join("incident.zip")).unwrap();
    for wide in [false, true] {
        let log = format!("{}{}", "x\n".repeat(34000), "hit-0123456789\n".repeat(6));
        let bytes = if wide {
            "\u{feff}"
                .encode_utf16()
                .chain(log.encode_utf16())
                .flat_map(u16::to_le_bytes)
                .collect()
        } else {
            log.into_bytes()
        };
        fs::write(root.join("long.log"), bytes).unwrap();
        let mut args = vec![
            "search",
            "long.log",
            "incident.zip",
            "-e",
            "hit",
            "--locations",
        ];
        let full = run(root, &args);
        assert_eq!(full["items"][0]["items"].as_array().unwrap().len(), 6);
        let limit = (full.to_string().len() + 1).to_string();
        args.extend(["--max-bytes", &limit]);
        assert_eq!(run(root, &args), full);
    }
}

#[test]
fn empty_text_results_can_cost_less_than_the_budget_errors_they_replace() {
    let root = Path::new("examples");
    for files in [
        ["incident.zip", "traffic.jsonl", "build.log"],
        ["traffic.jsonl", "incident.zip", "build.log"],
        ["traffic.jsonl", "build.log", "incident.zip"],
    ] {
        let mut args = vec![
            "search",
            files[0],
            files[1],
            files[2],
            "-e",
            "never-matches",
            "--compact",
        ];
        let mut expected = run(root, &args);
        let zip = expected["items"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|v| v["names_only"] == true)
            .unwrap()
            .as_object_mut()
            .unwrap();
        zip.remove("entries");
        zip.remove("format");
        let limit = (expected.to_string().len() + 1).to_string();
        args.extend(["--max-bytes", &limit]);
        assert_eq!(run(root, &args), expected);
    }
}

#[test]
fn an_optional_text_expansion_cannot_displace_a_document_hit() {
    let root = Path::new("examples");
    let files = ["build.log", "incident.pptx", "incident.zip"];
    let out = cmd(
        root,
        &[
            "search",
            files[0],
            files[1],
            files[2],
            "-e",
            ".",
            "--compact",
            "--locations",
            "--max-bytes",
            "476",
        ],
    )
    .output()
    .unwrap();
    let partial = decode(&out, 5);
    assert!(out.stdout.len() <= 476);
    assert_eq!(partial["items"][1]["items"], json!([{"at":{"slide":3}}]));
    let mcp = call(
        root,
        "search",
        json!({"resource":files,"contains":".","locations":true,"compact":true,"max_bytes":476}),
    );
    assert_eq!(mcp["structuredContent"], partial);
}

#[test]
fn equal_rounded_shares_do_not_mean_the_first_zip_fits() {
    let root = Path::new("examples");
    // One byte beyond a half share can still leave an identical rounded
    // share for the short document. Test the same edge with a token cap.
    for (file, needle, flag) in [
        ("incident.pdf", "log", "--max-bytes"),
        ("build.log", "web", "--max-tokens"),
    ] {
        let args = ["search", "incident.zip", file, "-e", needle, "--compact"];
        let full = run(root, &args);
        let cap = if flag == "--max-bytes" {
            509
        } else {
            tiktoken_rs::o200k_base_singleton()
                .encode_ordinary(&format!("{full}\n"))
                .len()
        }
        .to_string();
        let mut limited = args.to_vec();
        limited.extend([flag, &cap]);
        assert_eq!(run(root, &limited), full);
    }
}

#[test]
fn a_zip_budget_error_keeps_the_slide_hit_in_either_order() {
    let root = Path::new("examples");
    let (zip, ppt) = ("incident.zip", "incident.pptx");
    for paths in [[zip, ppt], [ppt, zip]] {
        let zi = usize::from(paths[0] != zip);
        let args = [
            "search",
            paths[0],
            paths[1],
            "-e",
            "xlsx",
            "--compact",
            "--locations",
        ];
        let full = run(root, &args);
        let slide = &full["items"][1 - zi];
        assert_eq!(slide["items"], json!([{"at":{"slide":3}}]));
        for bytes in [341, 342, 343] {
            let mut capped = args.to_vec();
            let cap = bytes.to_string();
            capped.extend(["--max-bytes", &cap]);
            let output = cmd(root, &capped).output().unwrap();
            let short = decode(&output, 5);
            assert!(output.stdout.len() <= bytes);
            assert_eq!(short["items"][zi]["error"]["code"], "BUDGET_TOO_SMALL");
            assert_eq!(&short["items"][1 - zi], slide);
            let mcp = call(
                root,
                "search",
                json!({"resource":paths,"contains":"xlsx",
                    "compact":true,"locations":true,"max_bytes":bytes}),
            );
            assert_eq!(mcp["structuredContent"], short);
        }
    }
}

#[test]
fn a_bounded_mixed_batch_uses_spare_room_outside_the_adjacent_pair() {
    let root = Path::new("examples");
    let (zip, ppt, doc, pdf, book, log) = (
        "incident.zip",
        "incident.pptx",
        "incident.docx",
        "incident.pdf",
        "traffic.xlsx",
        "build.log",
    );
    for files in [
        vec![ppt, zip, log],
        vec![zip, pdf, doc],
        vec![pdf, zip, doc],
        vec![book, ppt, zip, log],
        vec![log, zip, doc, book, doc, ppt, zip, book, ppt, doc, book],
    ] {
        for needle in ["xlsx", "web"] {
            let mut args = vec!["search"];
            args.extend(&files);
            args.extend(["-e", needle]);
            let full = run(root, &args);
            let wire = format!("{full}\n");
            let cap = wire.len();
            let bytes = cap.to_string();
            args.extend(["--max-bytes", &bytes]);
            assert_eq!(run(root, &args), full);
            let mcp = call(
                root,
                "search",
                json!({"resource":files,"contains":needle,"max_bytes":cap}),
            );
            assert_eq!(mcp["structuredContent"], full);
        }
    }
}

#[test]
fn deferred_zip_details_preserve_first_and_real_hits_in_order() {
    let root = Path::new("examples");
    let args = [
        "search",
        "incident.docx",
        "incident.zip",
        "incident.zip",
        "-e",
        "reports",
        "--first",
    ];
    let full = cmd(root, &args).output().unwrap();
    let all = decode(&full, 0);
    let listing = &all["items"][1];
    assert_eq!(all["items"][0]["items"], json!([]));
    assert_eq!(listing["items"][0]["at"]["entry"], 2);
    assert_eq!(listing["items"][0]["name"], "reports/incident.pdf");
    assert_eq!(listing["names_only"], true);
    assert_eq!(listing["first"], true);
    assert_eq!(listing["format"], "zip");
    assert_eq!(listing["entries"], 5);
    assert_eq!(listing, &all["items"][2]);
    // Preserve the canonical JSON order that the token cap measures.
    assert_eq!(
        std::str::from_utf8(&full.stdout).unwrap(),
        format!("{all}\n")
    );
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
