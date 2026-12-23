mod common;

use base64::{engine::general_purpose::STANDARD, Engine};
use common::*;
use serde_json::{json, Value};
use std::fs;

fn encode(text: &str, enc: &str, bom: bool) -> Vec<u8> {
    let text = if bom {
        format!("\u{feff}{text}")
    } else {
        text.into()
    };
    match enc {
        "utf-8" => text.into_bytes(),
        "utf-16le" => text.encode_utf16().flat_map(u16::to_le_bytes).collect(),
        "utf-16be" => text.encode_utf16().flat_map(u16::to_be_bytes).collect(),
        _ => unreachable!(),
    }
}

fn original(page: &Value) -> Vec<u8> {
    assert!(page.get("items").is_none());
    if let Some(b64) = page.get("data_b64") {
        assert!(page.get("text").is_none());
        STANDARD.decode(b64.as_str().unwrap()).unwrap()
    } else {
        encode(
            page["text"].as_str().unwrap(),
            page["encoding"].as_str().unwrap(),
            page["bom"] == true,
        )
    }
}

#[test]
fn full_is_one_verbatim_text_block_even_for_tables_unknown_suffixes_and_non_json() {
    let w = workspace();
    let r = w.path();
    let text = "user;note\r\nx;\"两\n行\"\r\n\r \n\t\n".repeat(480) + "end\t ";
    assert!((8192..30000).contains(&text.len()));
    for name in [
        "file.csv",
        "file.jsonl",
        "file.rs",
        "file.ipynb",
        "file.xyz",
        "no-ext",
    ] {
        fs::write(r.join(name), &text).unwrap();
        let out = cmd(r, &["read", name, "--full"]).output().unwrap();
        let page = decode(&out, 0);
        assert_eq!(page["state"], "done");
        assert_eq!(page["view"], "full");
        assert_eq!(page["text"].as_str(), Some(text.as_str()));
        assert_eq!(page["size_bytes"], text.len());
        assert_eq!(page["start"], 0);
        assert_eq!(page["end"], text.len());
        assert!(page["next"].is_null());
        assert_eq!(original(&page), text.as_bytes());
        assert!(out.stdout.len() <= 32768);
    }
    let lines = cmd(r, &["read", "file.rs"]).output().unwrap();
    assert_eq!(decode(&lines, 0)["items"].as_array().unwrap().len(), 50);
    assert!(lines.stdout.len() <= 8192);
}

#[test]
fn every_text_page_is_contiguous_and_reversible_even_across_utf16_and_escape_boundaries() {
    let w = workspace();
    let r = w.path();
    let text = "😸雪e\u{301}\r\n\n\t\\\" \u{000b}\u{feff}\r".repeat(65) + "无结尾换行";
    for enc in ["utf-8", "utf-16le", "utf-16be"] {
        for bom in [true, false] {
            let bytes = encode(&text, enc, bom);
            fs::write(r.join("in.txt"), &bytes).unwrap();
            let mut result = String::new();
            let mut cursor = String::new();
            let mut offset = 0;
            let mut version = Value::Null;
            for n in 0..100 {
                let cap = if n % 2 == 0 { 293 } else { 400 };
                let number = cap.to_string();
                let mut args = vec![
                    "read",
                    "in.txt",
                    "--full",
                    "--compact",
                    "--max-bytes",
                    &number,
                ];
                if !bom {
                    args.extend(["--encoding", enc]);
                }
                if !cursor.is_empty() {
                    args.extend(["--cursor", &cursor]);
                }
                let out = cmd(r, &args).output().unwrap();
                assert!(out.stdout.len() <= cap);
                let p = decode(&out, 0);
                assert!(p.get("resource").is_none());
                assert_eq!(p["encoding"], enc);
                assert_eq!(p["bom"] == true, n == 0 && bom);
                assert_eq!(p["start"], offset);
                assert_eq!(p["size_bytes"], bytes.len());
                if n == 0 {
                    version = p["version"].clone();
                }
                assert_eq!(version, p["version"]);
                let next = p["end"].as_u64().unwrap() as usize;
                assert!(next > offset);
                assert_eq!(original(&p), &bytes[offset..next]);
                result.push_str(p["text"].as_str().unwrap());
                offset = next;
                if p["state"] == "done" {
                    assert!(p["next"].is_null());
                    break;
                }
                assert_eq!(p["state"], "more");
                cursor = p["next"].as_str().unwrap().into();
            }
            assert_eq!(offset, bytes.len());
            assert_eq!(result, text);
        }
    }
}

#[test]
fn binary_full_round_trip_and_forced_binary_preserve_bytes_and_never_suggest_text() {
    let w = workspace();
    let r = w.path();
    let bytes: Vec<_> = (0..=255).cycle().take(1300).collect();
    fs::write(r.join("x.png"), &bytes).unwrap();
    let mut cursor = String::new();
    let mut got = Vec::new();
    for _ in 0..30 {
        let mut args = vec!["read", "x.png", "--full", "--max-bytes", "420"];
        if !cursor.is_empty() {
            args.extend(["--cursor", &cursor]);
        }
        let out = cmd(r, &args).output().unwrap();
        assert!(out.stdout.len() <= 420);
        let p = decode(&out, 0);
        assert_eq!(got.len() as u64, p["start"].as_u64().unwrap());
        assert_eq!(p["size_bytes"], bytes.len());
        assert!(p["data_b64"].is_string());
        got.extend(original(&p));
        assert_eq!(got.len() as u64, p["end"].as_u64().unwrap());
        if p["state"] == "done" {
            break;
        }
        assert_eq!(p["state"], "more");
        cursor = p["next"].as_str().unwrap().into();
    }
    assert_eq!(got, bytes);
    fs::write(r.join("notes"), "plain").unwrap();
    let p = run(r, &["read", "notes", "--full", "--as", "binary"]);
    assert_eq!(p["data_b64"], "cGxhaW4=");
    fs::write(r.join("notes.dat"), "plain").unwrap();
    assert_eq!(
        run(r, &["read", "notes.dat", "--full", "--as", "text"])["text"],
        "plain"
    );
}

#[test]
fn full_preserves_boms_empty_files_and_strictly_rejects_broken_text() {
    let w = workspace();
    let r = w.path();
    for raw in [&b""[..], b"\xef\xbb\xbf", b"\xff\xfe", b"\xfe\xff"] {
        fs::write(r.join("empty"), raw).unwrap();
        let p = run(r, &["read", "empty", "--full"]);
        assert_eq!(p["state"], "done");
        assert_eq!(p["text"], "");
        assert_eq!(original(&p), raw);
        assert_eq!(p["end"], raw.len());
        assert_eq!(p["size_bytes"], raw.len());
    }
    fs::write(r.join("empty.bin"), b"").unwrap();
    assert_eq!(run(r, &["read", "empty.bin", "--full"])["data_b64"], "");
    for raw in [
        &b"x\xe4"[..],
        b"x\xff",
        b"\xfe\xff\xd8\x01",
        b"\xff\xfe\x00",
        b"\xff\xfe\x00\xdc",
    ] {
        fs::write(r.join("x"), raw).unwrap();
        let out = cmd(r, &["read", "x", "--full", "--as", "text"])
            .output()
            .unwrap();
        assert_eq!(decode(&out, 3)["error"]["code"], "INVALID_DATA");
    }
}

#[test]
fn full_scan_and_stream_shortfalls_do_not_claim_completion_or_return_partial_scalars() {
    let w = workspace();
    let r = w.path();
    for enc in ["utf-8", "utf-16le", "utf-16be"] {
        let text = "先😸\r\n另";
        let raw = encode(text, enc, true);
        fs::write(r.join("a"), &raw).unwrap();
        let eof = decode(&pipe(r, &["read", "-", "--full"], &raw), 0);
        assert_eq!(eof["state"], "done");
        assert!(eof["version"].is_null());
        assert_eq!(eof["text"], text);
        assert_eq!(original(&eof), raw);
        for cap in 0..=raw.len() {
            let out = cmd(
                r,
                &["read", "a", "--full", "--max-scan-bytes", &cap.to_string()],
            )
            .output()
            .unwrap();
            let done = cap == raw.len();
            let p = decode(&out, if done { 0 } else { 5 });
            assert_eq!(p["state"], if done { "done" } else { "partial" }, "{p}");
            assert!(p["next"].is_null());
            if p["text"].is_string() {
                let n = p["end"].as_u64().unwrap() as usize;
                assert!(n <= cap);
                assert_eq!(original(&p), &raw[..n]);
            }
        }
    }
    let partial = decode(
        &pipe(
            r,
            &["read", "-", "--full", "--max-bytes", "300"],
            &vec![b'a'; 500],
        ),
        5,
    );
    assert_eq!(partial["state"], "partial");
    assert!(partial["next"].is_null());
    assert!(!partial["text"].as_str().unwrap().is_empty());
    let binary = decode(&pipe(r, &["read", "-", "--full"], b"a\x00\xff"), 0);
    assert_eq!(original(&binary), b"a\x00\xff");
    assert!(binary["data_b64"].is_string());
}

#[test]
fn complete_single_line_larger_than_record_limit_resumes_without_reading_it_as_a_record() {
    let w = workspace();
    let r = w.path();
    let data = "z".repeat(8 * 1024 * 1024 + 9);
    fs::write(r.join("long"), &data).unwrap();
    let a = run(r, &["read", "long", "--full", "--save-next", "next.json"]);
    assert_eq!(a["state"], "more");
    assert!(a["end"].as_u64().unwrap() > 32000);
    let b = run(r, &["next", "next.json", "--max-bytes", "9000000"]);
    assert_eq!(b["start"], a["end"]);
    assert_eq!(b["end"], data.len());
    assert_eq!(b["state"], "done");
    assert_eq!(
        a["text"].as_str().unwrap().len() + b["text"].as_str().unwrap().len(),
        data.len()
    );
    assert!(b["text"].as_str().unwrap().bytes().all(|b| b == b'z'));
    let tok = a["next"].as_str().unwrap();
    for other in [
        &["read", "long", "--cursor", tok][..],
        &["read", "long", "--full", "--as", "binary", "--cursor", tok],
    ] {
        assert_eq!(
            decode(&cmd(r, other).output().unwrap(), 4)["error"]["code"],
            "STALE_CURSOR"
        );
    }
    fs::write(r.join("long"), "new content").unwrap();
    assert_eq!(
        decode(&cmd(r, &["next", "next.json"]).output().unwrap(), 4)["error"]["code"],
        "STALE_CURSOR"
    );
}

#[test]
fn full_honors_exact_reply_budgets_and_keeps_user_limits_when_resuming() {
    let w = workspace();
    let r = w.path();
    let enc = tiktoken_rs::o200k_base().unwrap();
    let text = "  😀中文,\n\r\t\"\\\u{1}hello\n".repeat(78);
    fs::write(r.join("x"), &text).unwrap();
    let base = ["read", "x", "--full", "--compact"];
    let one = cmd(r, &base).output().unwrap();
    let count = |b: &[u8]| enc.encode_ordinary(std::str::from_utf8(b).unwrap()).len();
    let tokens = count(&one.stdout);
    for (flag, cap) in [("--max-bytes", one.stdout.len()), ("--max-tokens", tokens)] {
        for n in [cap - 1, cap] {
            let mut c = cmd(r, &base);
            let out = c.args([flag, &n.to_string()]).output().unwrap();
            let p = decode(&out, 0);
            if n == cap {
                assert_eq!(out.stdout, one.stdout);
            } else {
                assert_eq!(p["state"], "more");
            }
            assert!(if flag == "--max-bytes" {
                out.stdout.len() <= n
            } else {
                count(&out.stdout) <= n
            });
        }
    }
    let mut cursor = String::new();
    let mut result = String::new();
    for _ in 0..100 {
        let mut c = cmd(r, &base);
        c.args(["--max-bytes", "540", "--max-tokens", "155"]);
        if !cursor.is_empty() {
            c.args(["--cursor", &cursor]);
        }
        let out = c.output().unwrap();
        assert!(out.stdout.len() <= 540 && count(&out.stdout) <= 155);
        let p = decode(&out, 0);
        assert_eq!(p["start"], result.len());
        result.push_str(p["text"].as_str().unwrap());
        if p["state"] == "done" {
            break;
        }
        cursor = p["next"].as_str().unwrap().into();
    }
    assert_eq!(result, text);
    let too_small = cmd(r, &base).args(["--max-bytes", "105"]).output().unwrap();
    assert_eq!(decode(&too_small, 2)["error"]["code"], "BUDGET_TOO_SMALL");
}

#[test]
fn full_rejects_selections_or_row_semantics_and_directories_before_saving() {
    let w = workspace();
    let r = w.path();
    fs::write(r.join("a.csv"), b"abc\n").unwrap();
    for opts in [
        &["--limit", "1"][..],
        &["--lines", "1"],
        &["--bytes", "0:1"],
        &["--path", ""],
        &["--rows", "1"],
        &["--view", "bytes"],
        &["--as", "csv"],
        &["--reverse"],
        &["--no-header"],
        &["--delimiter", ";"],
    ] {
        let mut c = cmd(
            r,
            &["read", "a.csv", "--full", "--save-next", "not-created"],
        );
        assert_eq!(
            decode(&c.args(opts).output().unwrap(), 2)["error"]["code"],
            "INVALID_ARGUMENT"
        );
        assert!(!r.join("not-created").exists());
    }
    assert_eq!(
        decode(&cmd(r, &["read", ".", "--full"]).output().unwrap(), 3)["error"]["code"],
        "UNSUPPORTED"
    );
}

fn mcp(root: &std::path::Path, args: Value) -> Value {
    let rpc = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{
         "_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28",
                  "io.modelcontextprotocol/clientCapabilities":{}},
         "name":"io_read","arguments":args}});
    let out = pipe(
        root,
        &["mcp", "--root", ".", "--tools", "read"],
        format!("{rpc}\n").as_bytes(),
    );
    let body: Value = serde_json::from_slice(&out.stdout).unwrap();
    let p = &body["result"]["structuredContent"];
    assert_eq!(
        body["result"]["content"][0]["text"]
            .as_str()
            .map(|s| serde_json::from_str::<Value>(s).unwrap())
            .as_ref(),
        Some(p)
    );
    assert_eq!(
        body["result"]["isError"],
        matches!(p["state"].as_str(), Some("partial" | "error"))
    );
    p.clone()
}

#[test]
fn full_cli_mcp_and_bookmarks_share_selection_but_a_false_switch_is_ordinary_read() {
    let w = workspace();
    let r = w.path();
    let text = "name,desc\napp,\"line\n two\"\n".repeat(57);
    fs::write(r.join("a.csv"), &text).unwrap();
    let a = run(
        r,
        &[
            "read",
            "a.csv",
            "--full",
            "--max-bytes",
            "500",
            "--save-next",
            "mark",
        ],
    );
    assert_eq!(
        a,
        mcp(r, json!({"resource":"a.csv","full":true,"max_bytes":500}))
    );
    let b = mcp(
        r,
        json!({"resource":"a.csv","full":true,"cursor":a["next"],"max_bytes":4096}),
    );
    assert_eq!(b, run(r, &["next", "mark", "--max-bytes", "4096"]));
    assert_eq!(b["state"], "done");
    assert_eq!(
        a["text"].as_str().unwrap().to_owned() + b["text"].as_str().unwrap(),
        text
    );
    let partial = mcp(
        r,
        json!({"resource":"a.csv","full":true,"max_scan_bytes":5}),
    );
    assert_eq!(partial["state"], "partial");
    assert_eq!(partial["text"], "name,");
    assert_eq!(
        mcp(r, json!({"resource":"a.csv","full":false})),
        run(r, &["read", "a.csv"])
    );
    assert_eq!(
        mcp(r, json!({"resource":"../outside","full":true}))["error"]["code"],
        "ACCESS_DENIED"
    );
    assert_eq!(
        mcp(
            r,
            json!({"resource":"a.csv","full":true,"view":"lines","range":{"first":1,"last":2}})
        )["error"]["code"],
        "INVALID_ARGUMENT"
    );
}
