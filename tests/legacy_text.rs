mod common;

use common::*;
use serde_json::{json, Value};
use std::fs;

fn encoded(s: &str, name: &str) -> Vec<u8> {
    let (bytes, _, err) = encoding_rs::Encoding::for_label(name.as_bytes())
        .unwrap()
        .encode(s);
    assert!(!err);
    bytes.into_owned()
}
fn slice<'a>(bytes: &'a [u8], at: &Value) -> &'a [u8] {
    &bytes[at["start"].as_u64().unwrap() as usize..at["end"].as_u64().unwrap() as usize]
}

#[test]
fn table_rows_keep_cr_lf_and_crlf_distinct_from_quoted_newlines() {
    let w = workspace();
    let d = w.path();
    let text = "id,note\r1,\"a\rb\r\nc\"\r2,x\r\n3,y\n4,z";
    for (path, bytes) in [
        ("a.csv", text.as_bytes().to_vec()),
        (
            "a.tsv",
            format!("\u{feff}{}", text.replace(',', "\t"))
                .encode_utf16()
                .flat_map(u16::to_be_bytes)
                .collect(),
        ),
    ] {
        fs::write(d.join(path), &bytes).unwrap();
        let page = run(d, &["query", path, "--offsets"]);
        let rows = page["items"].as_array().unwrap();
        assert_eq!(rows.len(), 4, "{page}");
        assert_eq!(rows[0]["value"]["note"], "a\rb\r\nc");
        assert_eq!(rows[3]["value"]["note"], "z");
        let one = format!("part-{path}");
        run(d, &["write", &one, "--from", path, "--rows", "1"]);
        let row = "1,\"a\rb\r\nc\"\r";
        let expected = if path == "a.csv" {
            row.as_bytes().to_vec()
        } else {
            row.replace(',', "\t")
                .encode_utf16()
                .flat_map(u16::to_be_bytes)
                .collect()
        };
        assert_eq!(slice(&bytes, &rows[0]["at"]), expected);
        assert_eq!(fs::read(d.join(&one)).unwrap(), expected);
    }
}

#[test]
fn headerless_cr_rows_export_exactly_one_record_without_changing_text_lines() {
    let w = workspace();
    let d = w.path();
    let bytes = b"001,30\r002,50\r";
    fs::write(d.join("a.csv"), bytes).unwrap();
    run(
        d,
        &[
            "write",
            "first.csv",
            "--from",
            "a.csv",
            "--no-header",
            "--where",
            "col1=001",
            "--expect-matches",
            "1",
        ],
    );
    assert_eq!(fs::read(d.join("first.csv")).unwrap(), b"001,30\r");
    run(d, &["write", "line.txt", "--from", "a.csv", "--lines", "1"]);
    assert_eq!(fs::read(d.join("line.txt")).unwrap(), bytes);
}

#[test]
fn marker_receipt_carries_export_settings_across_a_rename() {
    let w = workspace();
    let d = w.path();
    let source = "\u{feff}id;n\r\n\u{feff}foo;1\r\nfoo;2\r\n";
    let bytes: Vec<_> = source.encode_utf16().flat_map(u16::to_le_bytes).collect();
    fs::write(d.join("data.csv"), &bytes).unwrap();
    let receipt = run(
        d,
        &[
            "write",
            "bare.dat",
            "--from",
            "data.csv",
            "--delimiter",
            ";",
            "--where",
            "n>=1",
            "--all-matches",
        ],
    );
    assert_eq!(receipt["bom_as_data"], true);
    assert_eq!(receipt["encoding"], "utf-16le");
    assert_eq!(receipt["header"], false);
    let v = run(
        d,
        &[
            "query",
            "bare.dat",
            "--as",
            receipt["format"].as_str().unwrap(),
            "--delimiter",
            receipt["delimiter"].as_str().unwrap(),
            "--encoding",
            receipt["encoding"].as_str().unwrap(),
            "--no-header",
            "--bom-as-data",
            "--where",
            "col1=foo",
            "--count",
        ],
    );
    assert_eq!(v["count"], 1);
    assert_eq!(v["version"], receipt["version"]);
    assert_eq!(fs::read(d.join("bare.dat")).unwrap(), &bytes[14..]);
}

#[test]
fn marker_shaped_data_survives_filtered_and_ranged_exports_and_a_new_process() {
    let w = workspace();
    let d = w.path();
    let rows = "\u{feff}foo\t1\r\nfoo\t2\r\n";
    fs::write(d.join("in.tsv"), format!("id\tn\r\n{rows}")).unwrap();
    for (file, select) in [
        ("range.tsv", &["--rows", "1-2"][..]),
        ("filter.tsv", &["--where", "n>=1", "--all-matches"][..]),
    ] {
        let mut args = vec!["write", file, "--from", "in.tsv"];
        args.extend_from_slice(select);
        let receipt = run(d, &args);
        assert_eq!(receipt["bom_as_data"], true, "{receipt}");
        assert_eq!(receipt["format"], "tsv");
        assert_eq!(receipt["header"], false);
        assert_eq!(receipt["delimiter"], "\t");
        assert_eq!(fs::read(d.join(file)).unwrap(), rows.as_bytes());
        let plain = run(
            d,
            &[
                "query",
                file,
                "--no-header",
                "--where",
                "col1=foo",
                "--count",
            ],
        );
        assert_eq!(plain["count"], 2);
        let page = run(
            d,
            &[
                "query",
                file,
                "--no-header",
                "--bom-as-data",
                "--offsets",
                "--limit",
                "1",
            ],
        );
        assert_eq!(page["items"][0]["value"]["col1"], "\u{feff}foo");
        assert_eq!(page["version"], receipt["version"]);
        let cursor = page["next"].as_str().unwrap();
        let next = run(
            d,
            &[
                "query",
                file,
                "--no-header",
                "--bom-as-data",
                "--offsets",
                "--cursor",
                cursor,
            ],
        );
        assert_eq!(next["items"][0]["value"]["col1"], "foo");
        assert_eq!(
            decode(
                &pipe(
                    d,
                    &[
                        "query",
                        file,
                        "--no-header",
                        "--offsets",
                        "--cursor",
                        cursor
                    ],
                    b""
                ),
                4
            )["error"]["code"],
            "STALE_CURSOR"
        );
    }
    let again = run(
        d,
        &[
            "write",
            "again.tsv",
            "--from",
            "range.tsv",
            "--no-header",
            "--bom-as-data",
            "--where",
            "col2=1",
        ],
    );
    assert_eq!(again["bom_as_data"], true);
    for (file, args) in [
        (
            "full.tsv",
            &["--from", "in.tsv", "--rows", "1", "--include-header"][..],
        ),
        ("plain.tsv", &["--from", "in.tsv", "--rows", "2"][..]),
        (
            "real.tsv",
            &["--from", "range.tsv", "--rows", "1", "--no-header"][..],
        ),
        ("raw.tsv", &["--from", "range.tsv", "--bytes", "0:9"][..]),
    ] {
        let mut a = vec!["write", file];
        a.extend_from_slice(args);
        let result = run(d, &a);
        assert!(result.get("bom_as_data").is_none(), "{result}");
    }
}

#[test]
fn local_encodings_preserve_full_text_pages_and_independent_raw_offsets() {
    let w = workspace();
    let d = w.path();
    for (name, part) in [
        ("gb18030", "南昌天气🌧😀\tA𠀀"),
        ("gbk", "错误编号，处理完成"),
        ("windows-1252", "café · € ’ déjà vu"),
    ] {
        let text = format!("start {} end\r\n", part.repeat(120));
        let bytes = encoded(&text, name);
        fs::write(d.join("log.txt"), &bytes).unwrap();
        let mut cursor = String::new();
        let mut start = 0;
        let mut all = String::new();
        for _ in 0..60 {
            let mut args = vec![
                "read",
                "log.txt",
                "--encoding",
                name,
                "--full",
                "--compact",
                "--max-bytes",
                "349",
            ];
            if !cursor.is_empty() {
                args.extend(["--cursor", &cursor]);
            }
            let output = cmd(d, &args).output().unwrap();
            assert!(output.stdout.len() <= 349);
            let v = decode(&output, 0);
            let page = v["text"].as_str().unwrap();
            assert!(!page.is_empty());
            assert_eq!(v["encoding"], name);
            assert_eq!(v["start"], start);
            assert_eq!(encoded(page, name), slice(&bytes, &v));
            all.push_str(page);
            start = v["end"].as_u64().unwrap();
            if v["state"] == "done" {
                break;
            }
            cursor = v["next"].as_str().unwrap().to_owned();
        }
        assert_eq!(all, text);
        assert_eq!(start, bytes.len() as u64);
    }
}
#[test]
fn original_spans_survive_csv_multiline_copy_json_array_and_snippet() {
    let w = workspace();
    let d = w.path();
    for (name, needle) in [
        ("gbk", "故障"),
        ("gb18030", "公共🚀"),
        ("windows-1252", "Über €"),
    ] {
        let pre = "city,status\r\nx,200\r\n";
        let record = format!("\"-{}\r\nmore\",503\r\n", needle);
        let csv = encoded(&format!("{pre}{record}final,200"), name);
        fs::write(d.join("a.csv"), &csv).unwrap();
        let q = run(
            d,
            &[
                "query",
                "a.csv",
                "--encoding",
                name,
                "--where",
                "status >= 500",
                "--offsets",
            ],
        );
        assert_eq!(q["items"][0]["at"]["row"], 2);
        assert_eq!(slice(&csv, &q["items"][0]["at"]), encoded(&record, name));
        let dest = format!("out-{name}.csv");
        let r = run(
            d,
            &[
                "write",
                &dest,
                "--from",
                "a.csv",
                "--encoding",
                name,
                "--where",
                "status >= 500",
            ],
        );
        assert_eq!(r["source"]["encoding"], name);
        assert_eq!(fs::read(d.join(&dest)).unwrap(), encoded(&record, name));
        let report =
            format!(r#"{{"name":"{needle}","arr":[{{"msg":"{needle}"}},{{"msg":"ok"}}]}}"#);
        let bytes = encoded(&report, name);
        fs::write(d.join("a.json"), &bytes).unwrap();
        let node = run(
            d,
            &[
                "read",
                "a.json",
                "--encoding",
                name,
                "--path",
                "/arr/0/msg",
                "--offsets",
            ],
        );
        assert_eq!(node["items"][0]["value"], needle);
        assert_eq!(
            slice(&bytes, &node["items"][0]["at"]),
            encoded(&format!("\"{needle}\""), name)
        );
        let array = run(
            d,
            &[
                "query",
                "a.json",
                "--encoding",
                name,
                "--array",
                "/arr",
                "--offsets",
            ],
        );
        assert_eq!(slice(&bytes, &array["items"][1]["at"]), br#"{"msg":"ok"}"#);
        for tail in [false, true] {
            let mut args = vec![
                "search",
                "a.csv",
                "--encoding",
                name,
                "--contains",
                needle,
                "--snippet",
                "2",
                "--first",
            ];
            if tail {
                args.push("--reverse");
            }
            let hit = run(d, &args);
            assert_eq!(slice(&csv, &hit["items"][0]["hit"]), encoded(needle, name));
        }
        let stream = pipe(
            d,
            &[
                "query",
                "-",
                "--as",
                "csv",
                "--where",
                "status = 503",
                "--encoding",
                name,
                "--count",
            ],
            &csv,
        );
        assert_eq!(decode(&stream, 0)["count"], 1);
    }
}
#[test]
fn invalid_or_split_legacy_text_never_becomes_a_complete_or_lossy_result() {
    let w = workspace();
    let d = w.path();
    fs::write(d.join("bad.log"), b"ok\n\x81\x31\x82").unwrap();
    for args in [
        vec!["read", "bad.log", "--encoding", "gb18030", "--full"],
        vec![
            "search",
            "bad.log",
            "--encoding",
            "gb18030",
            "--contains",
            "absent",
            "--count",
        ],
        vec!["read", "bad.log", "--encoding", "gb18030", "--reverse"],
    ] {
        let reply = cmd(d, &args).output().unwrap();
        assert_eq!(decode(&reply, 3)["error"]["code"], "INVALID_DATA");
    }
    let mut data = b"abc".to_vec();
    data.extend(encoded("🚀end", "gb18030"));
    fs::write(d.join("split.log"), data).unwrap();
    for n in ["4", "5", "6"] {
        let limited = decode(
            &cmd(
                d,
                &[
                    "read",
                    "split.log",
                    "--encoding",
                    "gb18030",
                    "--full",
                    "--max-scan-bytes",
                    n,
                ],
            )
            .output()
            .unwrap(),
            5,
        );
        assert_eq!(limited["end"], 3);
        assert_eq!(limited["text"], "abc");
        assert_eq!(limited["state"], "partial");
    }
}
#[test]
fn mcp_accepts_gbk_for_a_real_two_byte_fixture() {
    let w = workspace();
    let d = w.path();
    fs::write(d.join("events.csv"), b"id,note\n1,\xd6\xd0\xce\xc4\n").unwrap();
    let msg = json!({"jsonrpc":"2.0","id":7,"method":"tools/call","params":{
        "_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}},
        "name":"io_query","arguments":{"resource":"events.csv","encoding":"gbk","where":["id = 1"]}}});
    let out = pipe(d, &["mcp", "--root", "."], format!("{msg}\n").as_bytes());
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        v["result"]["structuredContent"]["items"][0]["value"]["note"], "中文",
        "{v}"
    );
}

#[test]
fn stdout_lines_checks_receipt_before_emitting_any_legacy_bytes() {
    let w = workspace();
    for (enc, sample) in [
        ("gbk", "甲乙丙"),
        ("gb18030", "报告𠀀"),
        ("windows-1252", "café €"),
    ] {
        let line = encoded(&format!("{sample}\n"), enc);
        let input = [line.clone(), line.clone()].concat();
        fs::write(w.path().join("in.txt"), &input).unwrap();
        for src in ["in.txt", "-"] {
            let args = [
                "write",
                "-",
                "--from",
                src,
                "--lines",
                "1",
                "--encoding",
                enc,
                "--receipt",
            ];
            let bytes = if src == "-" { &input[..] } else { &[] };
            for (key, cap) in [("--max-bytes", "120"), ("--max-tokens", "30")] {
                let out = pipe(w.path(), &[&args[..], &[key, cap]].concat(), bytes);
                assert_eq!(out.status.code(), Some(2));
                assert!(out.stdout.is_empty(), "{enc} {src} {key}: {:?}", out.stdout);
            }
            let ok = pipe(w.path(), &args, bytes);
            assert!(ok.status.success());
            assert_eq!(ok.stdout, line);
            let receipt: Value = serde_json::from_slice(&ok.stderr).unwrap();
            assert_eq!(receipt["bytes_written"], line.len());
            assert_eq!(receipt["source"]["encoding"], enc);
        }
    }
}

#[test]
fn search_rejects_ambiguous_nul_streams_instead_of_proving_absence() {
    let w = workspace();
    let d = w.path();
    for enc in ["utf-16le", "utf-16be"] {
        let plain = "INFO start\r\nERROR disk full\r\n";
        let wide = plain
            .encode_utf16()
            .flat_map(|c| {
                if enc == "utf-16le" {
                    c.to_le_bytes()
                } else {
                    c.to_be_bytes()
                }
            })
            .collect::<Vec<_>>();
        fs::write(d.join("log.txt"), &wide).unwrap();
        assert_eq!(run(d, &["inspect", "log.txt"])["format"], "binary");
        for opts in [
            &["--count"][..],
            &["--as", "text"],
            &["--reverse"],
            &["--context", "1", "--first"],
            &["--view", "lines"],
        ] {
            let mut base = vec!["search", "log.txt", "--contains", "ERROR"];
            base.extend_from_slice(opts);
            let v = decode(&pipe(d, &base, b""), 3);
            assert_eq!(v["error"]["code"], "INVALID_DATA");
            assert!(
                v["error"]["message"]
                    .as_str()
                    .unwrap()
                    .contains("--encoding utf-16le"),
                "{v}"
            );
            assert_ne!(v["exact"], true);
            base.extend(["--encoding", enc]);
            let ok = run(d, &base);
            assert!(
                ok["count"] == 1 || !ok["items"].as_array().unwrap().is_empty(),
                "{ok}"
            );
        }
        let p = pipe(d, &["search", "-", "--contains", "ERROR", "--count"], &wide);
        assert_ne!(decode(&p, 3)["exact"], true);
    }
    fs::write(d.join("record.csv"), b"id,val\n1,a\0b\n").unwrap();
    let err = decode(&pipe(d, &["query", "record.csv"], b""), 3);
    assert!(
        err["error"]["message"].as_str().unwrap().contains("utf-8"),
        "{err}"
    );
    let ok = run(d, &["query", "record.csv", "--encoding", "utf-8"]);
    assert_eq!(ok["items"][0]["value"]["val"], "a\0b");
    // A fast miss must still route the unmarked line to the checked decoder.
    let late = [b"ok\n".repeat(30_000), b"E\0R\0R\0O\0R\0\n".to_vec()].concat();
    fs::write(d.join("log.txt"), late).unwrap();
    let args = ["search", "log.txt", "--contains", "ERROR", "--count"];
    assert_ne!(decode(&pipe(d, &args, b""), 3)["exact"], true);
    assert_eq!(
        run(d, &[&args[..], &["--encoding", "utf-8"]].concat())["count"],
        0
    );
}

#[test]
fn gbk_table_errors_distinguish_text_encoding_from_csv_syntax() {
    let w = workspace();
    let d = w.path();
    for (file, fmt, sep) in [("jobs.csv", "csv", ","), ("jobs.tsv", "tsv", "\t")] {
        for sample in [
            "编号,状态\r\n001,已完成\r\n002,未完成\r\n",
            "编号,状态\r\n002,\"未完成\"\r\n",
            "\"编号\",状态\r\n002,未完成\r\n",
        ] {
            let data = encoded(&sample.replace(',', sep), "gbk");
            fs::write(d.join(file), &data).unwrap();
            for opts in [&[][..], &["--as", fmt]] {
                let mut args = vec!["query", file, "--where", "状态 = 未完成"];
                args.extend_from_slice(opts);
                let err = decode(&pipe(d, &args, b""), 3);
                let msg = err["error"]["message"].as_str().unwrap();
                assert!(
                    msg.contains("UTF-8") && msg.contains("--encoding gbk"),
                    "{err}"
                );
                args.extend(["--encoding", "gbk"]);
                assert_eq!(run(d, &args)["items"][0]["value"]["编号"], "002");
            }
        }
    }
    let bad = decode(
        &pipe(
            d,
            &["query", "-", "--as", "csv"],
            &encoded("id,value\n1,\"第一行\n第二行\"\n", "gbk"),
        ),
        3,
    );
    assert!(
        bad["error"]["message"]
            .as_str()
            .unwrap()
            .contains("--encoding gbk"),
        "{bad}"
    );
    let syntax = decode(
        &pipe(
            d,
            &["query", "-", "--as", "csv"],
            b"id,name\n1,\"unclosed\n",
        ),
        3,
    );
    assert!(
        syntax["error"]["message"]
            .as_str()
            .unwrap()
            .contains("Malformed delimited"),
        "{syntax}"
    );
}

#[test]
fn literal_prefix_full_text_keeps_raw_offsets_but_requires_explicit_text() {
    let w = workspace();
    let d = w.path();
    for (enc, prefix) in [
        ("gbk", "锘考"),
        ("windows-1252", "ÿþ"),
        ("utf-8", "\u{feff}"),
    ] {
        let text = format!("{prefix}{}", "example\r\n".repeat(99));
        let bytes = encoded(&text, enc);
        fs::write(d.join("a.dat"), &bytes).unwrap();
        let args = [
            "read",
            "a.dat",
            "--full",
            "--as",
            "text",
            "--encoding",
            enc,
            "--max-bytes",
            "384",
        ];
        if enc == "utf-8" {
            let normal = run(d, &args);
            assert_eq!(normal["bom"], true);
            assert!(normal["text"].as_str().unwrap().starts_with("example"));
        } else {
            assert_eq!(
                decode(&pipe(d, &args, b""), 3)["error"]["code"],
                "INVALID_DATA"
            );
        }
        let mut request = args.to_vec();
        request.push("--bom-as-data");
        let mut page = run(d, &request);
        let mut start = 0;
        for _ in 0..32 {
            assert_eq!(page["start"], start);
            let raw = encoded(page["text"].as_str().unwrap(), enc);
            assert_eq!(raw, slice(&bytes, &page));
            assert!(page.get("bom").is_none());
            start = page["end"].as_u64().unwrap();
            if page["state"] == "done" {
                break;
            }
            let cursor = page["next"].as_str().unwrap();
            let mut stale = args.to_vec();
            stale.extend(["--cursor", cursor]);
            let err = pipe(d, &stale, b"");
            assert!(!err.status.success());
            let mut next = request.clone();
            next.extend(["--cursor", cursor]);
            page = run(d, &next);
        }
        assert_eq!(start, bytes.len() as u64);
    }
    for flags in [
        &["--full", "--as", "binary"][..],
        &["--full"],
        &["--as", "text"],
    ] {
        let mut argv = vec!["read", "a.dat", "--bom-as-data"];
        argv.extend(flags);
        assert_eq!(
            decode(&pipe(d, &argv, b""), 2)["error"]["code"],
            "INVALID_ARGUMENT"
        );
    }
}

#[test]
fn literal_prefix_write_distinguishes_a_signature_from_identical_text_bytes() {
    let w = workspace();
    let d = w.path();
    let preview = run(d, &["write", "out", "--text", "\u{feff}x", "--dry-run"]);
    assert_eq!(preview["bom_as_data"], true);
    let token = preview["plan"].as_str().unwrap();
    let err = pipe(
        d,
        &["write", "out", "--text", "x", "--bom", "--if-plan", token],
        b"",
    );
    assert_eq!(decode(&err, 4)["error"]["code"], "PLAN_CONFLICT");
    assert!(!d.join("out").exists());
    let receipt = run(
        d,
        &["write", "out", "--text", "\u{feff}x", "--if-plan", token],
    );
    assert_eq!(receipt["bom_as_data"], true);
    let normal = run(d, &["write", "sig", "--text", "x", "--bom"]);
    assert!(normal.get("bom_as_data").is_none());
    assert_eq!(
        fs::read(d.join("out")).unwrap(),
        fs::read(d.join("sig")).unwrap()
    );
    for (file, enc, s) in [
        ("be", "utf-16be", "\u{fffe}x"),
        ("le", "utf-16le", "\u{feff}x"),
        ("zh", "gb18030", "锘考x"),
    ] {
        let info = run(d, &["write", file, "--text", s, "--encoding", enc]);
        assert_eq!(info["bom_as_data"], true);
        let v = run(
            d,
            &[
                "read",
                file,
                "--full",
                "--as",
                "text",
                "--bom-as-data",
                "--encoding",
                enc,
            ],
        );
        assert_eq!(v["text"], s);
    }
}

#[test]
fn literal_prefix_line_exports_identify_interior_data_in_both_scan_paths() {
    let w = workspace();
    let d = w.path();
    let lines = format!("\u{feff}head\n\u{feff}target\n{}", "filler\n".repeat(40));
    fs::write(d.join("lines"), &lines).unwrap();
    for (name, flags, literal) in [
        ("head", &["--lines", "1"][..], false),
        ("small", &["--lines", "2"], true),
        ("large", &["--lines", "2-40"], true),
        ("single", &["--contains", "target"], true),
        ("fast", &["--contains", "target", "--all-matches"], true),
        ("actual", &["--contains", "head", "--all-matches"], false),
        ("raw", &["--bytes", "8:14"], false),
    ] {
        let mut args = vec!["write", name, "--from", "lines"];
        args.extend(flags);
        let r = run(d, &args);
        assert_eq!(
            r.get("bom_as_data"),
            literal.then_some(&Value::Bool(true)),
            "{name} {r}"
        );
    }
}

#[test]
fn literal_prefix_edit_recognizes_bytes_joined_by_deletion_or_split_across_changes() {
    let w = workspace();
    let d = w.path();
    for (source, old, new, literal) in [
        ("removeï»¿done", "remove", "", true),
        ("ï?¿done", "?", "»", true),
        ("removeï?!", "remove", "", false),
        ("?x", "?", "ÿþ", true),
    ] {
        fs::write(d.join("orig"), encoded(source, "windows-1252")).unwrap();
        let mut args = vec![
            "edit",
            "orig",
            "--old",
            old,
            "--new",
            new,
            "--encoding",
            "windows-1252",
        ];
        let mut pre = args.clone();
        pre.push("--dry-run");
        let p = run(d, &pre);
        args.extend(["--if-plan", p["plan"].as_str().unwrap(), "--verify"]);
        let r = run(d, &args);
        for v in [p, r] {
            assert_eq!(
                v.get("bom_as_data"),
                literal.then_some(&Value::Bool(true)),
                "{v}"
            );
        }
        assert_eq!(
            fs::read(d.join("orig")).unwrap(),
            encoded(&source.replace(old, new), "windows-1252")
        );
    }
    fs::write(d.join("orig"), "\u{feff}x").unwrap();
    let r = run(
        d,
        &[
            "edit",
            "orig",
            "--old",
            "x",
            "--new",
            "\u{feff}z",
            "--dry-run",
        ],
    );
    assert!(r.get("bom_as_data").is_none());
}

#[test]
fn literal_prefix_is_specific_to_the_start_of_a_new_text_or_member() {
    let w = workspace();
    let d = w.path();
    let text = "\u{feff}point\n";
    for name in ["out.zip", "item.txt.gz"] {
        let receipt = run(d, &["write", name, "--member", "item.txt", "--text", text]);
        assert_eq!(receipt["bom_as_data"], true, "{receipt}");
        let v = run(
            d,
            &[
                "read",
                name,
                "--member",
                "item.txt",
                "--full",
                "--as",
                "text",
                "--bom-as-data",
            ],
        );
        assert_eq!(v["text"], text);
    }
    for strategy in ["direct", "staged"] {
        for initial in ["", "data\n", "\u{feff}existing"] {
            fs::write(d.join("log"), initial).unwrap();
            let version = run(d, &["inspect", "log"]);
            let r = run(
                d,
                &[
                    "write",
                    "log",
                    "--mode",
                    "append",
                    "--strategy",
                    strategy,
                    "--if-version",
                    version["version"].as_str().unwrap(),
                    "--text",
                    text,
                ],
            );
            assert_eq!(
                r.get("bom_as_data"),
                initial.is_empty().then_some(&Value::Bool(true)),
                "{r}"
            );
            assert_eq!(
                fs::read_to_string(d.join("log")).unwrap(),
                format!("{initial}{text}")
            );
        }
    }
}

#[test]
fn literal_prefix_respects_a_scan_cap_inside_an_apparent_signature() {
    let w = workspace();
    let d = w.path();
    for (encoding, text, cap, prefix) in [
        ("windows-1252", "ÿþabc", "1", "ÿ"),
        ("windows-1252", "ï»¿abc", "2", "ï»"),
        ("gbk", "锘考abc", "2", "锘"),
        ("gb18030", "锘考abc", "2", "锘"),
        ("utf-8", "\u{feff}abc", "2", ""),
    ] {
        fs::write(d.join("log"), encoded(text, encoding)).unwrap();
        let args = [
            "read",
            "log",
            "--full",
            "--as",
            "text",
            "--encoding",
            encoding,
            "--max-scan-bytes",
            cap,
            "--bom-as-data",
        ];
        let v = decode(&pipe(d, &args, b""), 5);
        assert_eq!(v["state"], "partial", "{v}");
        assert_eq!(v["text"], prefix, "{v}");
        assert_eq!(v["start"], 0);
        assert_eq!(v["end"], encoded(prefix, encoding).len());
        assert!(v.get("bom").is_none());
    }
}

#[test]
fn raw_output_inline_receipts_distinguish_text_from_signatures_and_binary() {
    let w = workspace();
    for (args, expected, encoding, literal) in [
        (
            vec!["--text", "锘考", "--encoding", "gbk"],
            encoded("锘考", "gbk"),
            Some("gbk"),
            true,
        ),
        (
            vec!["--text", "\u{feff}x"],
            b"\xef\xbb\xbfx".to_vec(),
            None,
            true,
        ),
        (
            vec!["--text", "x", "--bom"],
            b"\xef\xbb\xbfx".to_vec(),
            Some("utf-8"),
            false,
        ),
        (
            vec!["--base64", "77u/eA=="],
            b"\xef\xbb\xbfx".to_vec(),
            None,
            false,
        ),
    ] {
        let out = pipe(
            w.path(),
            &[&["write", "-", "--receipt"][..], &args].concat(),
            b"",
        );
        assert!(out.status.success());
        assert_eq!(out.stdout, expected);
        let receipt: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(receipt["encoding"].as_str(), encoding, "{receipt}");
        assert_eq!(
            receipt.get("bom_as_data"),
            literal.then_some(&Value::Bool(true)),
            "{receipt}"
        );
    }
}

#[test]
fn raw_output_lines_check_the_literal_prefix_before_sending_bytes() {
    let w = workspace();
    let args = [
        "write",
        "-",
        "--from",
        "-",
        "--lines",
        "2",
        "--encoding",
        "gbk",
        "--receipt",
    ];
    let data = encoded("header\n锘考", "gbk");
    for budget in [["--max-bytes", "181"], ["--max-tokens", "54"]] {
        let limited = [&args[..], &budget].concat();
        let ordinary = pipe(w.path(), &limited, b"header\ndata");
        assert!(ordinary.status.success());
        assert_eq!(ordinary.stdout, b"data");
        let blocked = pipe(w.path(), &limited, &data);
        assert!(blocked.stdout.is_empty());
        assert_eq!(blocked.status.code(), Some(2));
    }
    let ok = pipe(w.path(), &args, &data);
    assert!(ok.status.success());
    assert_eq!(ok.stdout, encoded("锘考", "gbk"));
    let v: Value = serde_json::from_slice(&ok.stderr).unwrap();
    assert_eq!(v["source"]["encoding"], "gbk");
    assert_eq!(v["bom_as_data"], true);
}
