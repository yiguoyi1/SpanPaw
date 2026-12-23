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
