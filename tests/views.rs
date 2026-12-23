mod common;
use base64::{engine::general_purpose::STANDARD, Engine};
use common::*;
use serde_json::{json, Value};
use std::{fs, path::Path};

fn error(root: &Path, args: &[&str], exit: i32) -> String {
    decode(&cmd(root, args).output().unwrap(), exit)["error"]["code"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[test]
fn first_match_stops_without_looking_for_another_page() {
    let w = workspace();
    let r = w.path();
    fs::write(r.join("job.log"), b"ok\nHIT\r\nbroken\xff\n").unwrap();
    let first = [
        "search",
        "job.log",
        "--contains",
        "HIT",
        "--first",
        "--offsets",
    ];
    let hit = run(r, &first);
    assert_eq!(hit["first"], true);
    assert_eq!(hit["state"], "done");
    assert!(hit["next"].is_null());
    assert_eq!(
        hit["items"],
        json!([{"at":{"line":2,"start":3,"end":8},"value":"HIT"}])
    );
    let mut cap = first.to_vec();
    cap.extend(["--max-scan-bytes", "8"]);
    assert_eq!(run(r, &cap), hit);
    *cap.last_mut().unwrap() = "7";
    let partial = decode(&cmd(r, &cap).output().unwrap(), 5);
    assert_eq!(partial["state"], "partial");
    assert_eq!(partial["items"], json!([]));
    assert_eq!(partial["first"], true);
    assert_eq!(
        error(
            r,
            &["search", "job.log", "--contains", "HIT", "--limit", "1"],
            3
        ),
        "INVALID_DATA"
    );
    let mut earlier = first.to_vec();
    earlier.extend(["--lines", "1"]);
    let miss = run(r, &earlier);
    assert_eq!(miss["state"], "done");
    assert_eq!(miss["items"], json!([]));
    let stream = decode(
        &pipe(
            r,
            &["search", "-", "--contains", "HIT", "--first"],
            b"one\nHIT\nHIT\n",
        ),
        0,
    );
    assert_eq!(stream["items"], json!([{"at":{"line":2},"value":"HIT"}]));
    assert_eq!(stream["state"], "done");
}

#[test]
fn first_match_fragments_resume_only_that_item() {
    let w = workspace();
    let r = w.path();
    let hit = format!("found {}", "字".repeat(450));
    fs::write(r.join("job.log"), format!("no\n{hit}\nfound another\n")).unwrap();
    let base = [
        "search",
        "job.log",
        "--contains",
        "found",
        "--max-bytes",
        "520",
    ];
    let mut args = base.to_vec();
    args.push("--first");
    let mut page = run(r, &args);
    let mut wrong = base.to_vec();
    wrong.extend(["--cursor", page["next"].as_str().unwrap()]);
    assert_eq!(error(r, &wrong, 4), "STALE_CURSOR");
    let mut data = Vec::new();
    for _ in 0..40 {
        assert_eq!(page["first"], true);
        let fragment = &page["fragment"];
        assert_eq!(fragment["at"], json!({"line":2}));
        assert_eq!(fragment["offset"], data.len());
        data.extend(
            STANDARD
                .decode(fragment["data_b64"].as_str().unwrap())
                .unwrap(),
        );
        if fragment["last"] == true {
            break;
        }
        assert_eq!(page["state"], "more");
        let mut next = args.clone();
        next.extend(["--cursor", page["next"].as_str().unwrap()]);
        page = run(r, &next);
    }
    assert_eq!(page["state"], "done");
    assert!(page["next"].is_null());
    assert_eq!(
        serde_json::from_slice::<Value>(&data).unwrap(),
        json!({"at":{"line":2},"value":hit})
    );
}

#[test]
fn offsets_on_fragments_describe_the_source_and_exclude_json_wrapping() {
    let w = workspace();
    let r = w.path();
    let data = format!("{}\r\n", "中🚀\t".repeat(500));
    fs::write(r.join("log.txt"), format!("前\n{data}next\n")).unwrap();
    let args = [
        "read",
        "log.txt",
        "--offsets",
        "--lines",
        "2",
        "--max-bytes",
        "420",
    ];
    let initial = run(r, &args);
    let at = json!({"line":2,"start":"前\n".len(),"end":"前\n".len()+data.len()});
    assert_eq!(initial["fragment"]["at"], at);
    assert_eq!(initial["fragment"]["offset"], 0);
    let mut next = args.to_vec();
    next.extend(["--cursor", initial["next"].as_str().unwrap()]);
    let second = run(r, &next);
    assert_eq!(second["fragment"]["at"], at);
    assert!(second["fragment"]["offset"].as_u64().unwrap() > 0);
    let stream = decode(
        &pipe(
            r,
            &[
                "sample",
                "-",
                "--offsets",
                "--view",
                "lines",
                "--lines",
                "1",
            ],
            b"log\r\n",
        ),
        0,
    );
    assert_eq!(
        stream["items"][0]["at"],
        json!({"line":1,"start":0,"end":5})
    );
    fs::write(r.join("x.json"), r#"{"x":"abc"}"#).unwrap();
    let node = run(r, &["read", "x.json", "--path", "/x", "--offsets"]);
    assert_eq!(
        node["items"][0]["at"],
        json!({"path":"/x","start":5,"end":10})
    );
}

#[test]
fn narrow_token_pages_keep_late_validation_and_original_next_positions() {
    let w = workspace();
    let root = w.path();
    let line = "\"items\":[]\\\t\u{0014} 你好\n";
    let path = root.join("dense.log");
    let mut bytes = line.repeat(3000).into_bytes();
    fs::write(&path, &bytes).unwrap();
    let args = [
        "read",
        "dense.log",
        "--view",
        "lines",
        "--limit",
        "100000",
        "--max-bytes",
        "16777216",
        "--max-tokens",
        "180",
    ];
    let initial = run(root, &args);
    let n = initial["items"].as_array().unwrap().len();
    assert!(n > 0 && n < 10);
    assert_eq!(initial["items"][0]["value"], line.trim_end_matches('\n'));
    let mut next = args.to_vec();
    next.extend(["--cursor", initial["next"].as_str().unwrap()]);
    let page = run(root, &next);
    assert_eq!(page["items"][0]["at"]["line"], n + 1);
    bytes.push(0xff);
    fs::write(&path, bytes).unwrap();
    assert_eq!(error(root, &args, 3), "INVALID_DATA");
}

#[test]
fn exact_byte_cap_respects_padding_for_final_pages_and_one_byte_less() {
    let w = workspace();
    let r = w.path();
    let bytes: Vec<_> = (0..=255).cycle().take(32_768).collect();
    fs::write(r.join("a.bin"), &bytes).unwrap();
    for size in [1234, 1235, 1236] {
        let interval = format!("998:{}", 998 + size);
        let args = ["read", "a.bin", "--bytes", &interval];
        let full = cmd(r, &args).output().unwrap();
        assert_eq!(decode(&full, 0)["state"], "done");
        for cap in [full.stdout.len(), full.stdout.len() - 1] {
            let mut limited = args.to_vec();
            let allowance = cap.to_string();
            limited.extend(["--max-bytes", &allowance]);
            let out = cmd(r, &limited).output().unwrap();
            let v = decode(&out, 0);
            assert!(out.stdout.len() <= cap);
            if cap == full.stdout.len() {
                assert_eq!(full.stdout, out.stdout);
            } else {
                assert_eq!(v["state"], "more");
                let end = v["items"][0]["at"]["end"].as_u64().unwrap() as usize;
                assert_eq!(
                    STANDARD
                        .decode(v["items"][0]["data_b64"].as_str().unwrap())
                        .unwrap(),
                    bytes[998..end]
                );
                assert!(end < 998 + size);
            }
        }
    }
}

#[test]
fn large_escaped_line_fragments_reassemble_across_many_boundaries() {
    let w = workspace();
    let r = w.path();
    let line = "中🚀\\\"\t\u{0001}".repeat(26000);
    fs::write(r.join("large.log"), format!("{line}\r\nfinish\n")).unwrap();
    let mut cursor = None::<String>;
    let mut collected = Vec::new();
    for i in 0..30 {
        let max = if i % 2 == 0 { "80017" } else { "57031" };
        let mut args = vec!["read", "large.log", "--max-bytes", max];
        if let Some(ref token) = cursor {
            args.extend(["--cursor", token]);
        }
        let out = cmd(r, &args).output().unwrap();
        let v = decode(&out, 0);
        assert!(out.stdout.len() <= max.parse().unwrap());
        assert_eq!(v["fragment"]["offset"], collected.len());
        collected.extend(
            STANDARD
                .decode(v["fragment"]["data_b64"].as_str().unwrap())
                .unwrap(),
        );
        cursor = Some(v["next"].as_str().unwrap().to_owned());
        if v["fragment"]["last"] == true {
            break;
        }
    }
    let body: Value = serde_json::from_slice(&collected).unwrap();
    assert_eq!(body, json!({"at":{"line":1},"value":line}));
    let tail = run(
        r,
        &["read", "large.log", "--cursor", cursor.as_deref().unwrap()],
    );
    assert_eq!(tail["items"][0]["value"], "finish");
    assert_eq!(tail["state"], "done");
}

#[test]
fn small_token_cap_keeps_exact_binary_offsets_under_a_large_byte_limit() {
    let w = workspace();
    let r = w.path();
    let data: Vec<_> = (0..=255).cycle().take(1024 * 1024).collect();
    fs::write(r.join("large.bin"), &data).unwrap();
    let args = [
        "read",
        "large.bin",
        "--view",
        "bytes",
        "--max-bytes",
        "16777216",
        "--max-tokens",
        "180",
    ];
    let mut cursor = None::<String>;
    let mut start = 0;
    for _ in 0..3 {
        let mut cmd_args = args.to_vec();
        if let Some(ref token) = cursor {
            cmd_args.extend(["--cursor", token]);
        }
        let out = cmd(r, &cmd_args).output().unwrap();
        let v = decode(&out, 0);
        assert_eq!(v["state"], "more");
        let text = std::str::from_utf8(&out.stdout).unwrap();
        assert!(tiktoken_rs::o200k_base_singleton().count_ordinary(text) <= 180);
        let item = &v["items"][0];
        let end = item["at"]["end"].as_u64().unwrap() as usize;
        assert_eq!(item["at"]["start"], start);
        assert!(end > start);
        assert_eq!(
            STANDARD.decode(item["data_b64"].as_str().unwrap()).unwrap(),
            data[start..end]
        );
        cursor = Some(v["next"].as_str().unwrap().to_owned());
        start = end;
    }
}

#[test]
fn paged_binary_intersection_and_one_shot_byte_caps() {
    let w = workspace();
    let r = w.path();
    let data: Vec<_> = (0..=255).cycle().take(4133).collect();
    fs::write(r.join("opaque.bin"), &data).unwrap();
    let mut cursor = None::<String>;
    let mut recovered = Vec::new();
    for i in 0..100 {
        let mut args = vec![
            "read",
            "opaque.bin",
            "--bytes",
            "15:5000",
            "--max-bytes",
            if i % 2 == 0 { "420" } else { "573" },
        ];
        if let Some(ref current) = cursor {
            args.extend(["--cursor", current]);
        }
        let out = cmd(r, &args).output().unwrap();
        assert!(out.stdout.len() <= if i % 2 == 0 { 420 } else { 573 });
        let v = decode(&out, 0);
        let block = &v["items"][0];
        assert_eq!(block["at"]["start"], 15 + recovered.len());
        recovered.extend(
            STANDARD
                .decode(block["data_b64"].as_str().unwrap())
                .unwrap(),
        );
        assert_eq!(block["at"]["end"], 15 + recovered.len());
        if v["state"] == "done" {
            assert!(v["next"].is_null());
            break;
        }
        cursor = Some(v["next"].as_str().unwrap().to_owned());
    }
    assert_eq!(recovered, data[15..]);
    let empty = run(r, &["read", "opaque.bin", "--bytes", "7000:9000"]);
    assert!(empty["items"].as_array().unwrap().is_empty());
    let small = decode(&pipe(r, &["read", "-", "--bytes", "3:10"], &data), 0);
    assert_eq!(small["items"][0]["data_b64"], STANDARD.encode(&data[3..10]));
    let partial = decode(&pipe(r, &["read", "-", "--max-scan-bytes", "7"], &data), 5);
    assert_eq!(partial["items"][0]["data_b64"], STANDARD.encode(&data[..7]));
    assert!(partial["next"].is_null());
    assert_eq!(
        error(
            r,
            &["read", "opaque.bin", "--view", "lines", "--bytes", "0:4"],
            2
        ),
        "INVALID_ARGUMENT"
    );
}

#[test]
fn byte_diff_preserves_block_boundaries_and_pagination() {
    let w = workspace();
    let root = w.path();
    let mut bytes = vec![b'a'; 512 * 1024];
    fs::write(root.join("before"), &bytes).unwrap();
    let boundary = 128 * 1024;
    bytes[boundary - 10..boundary + 30].fill(b'b');
    fs::write(root.join("after"), bytes).unwrap();
    let out = run(root, &["diff", "before", "after", "--limit", "1"]);
    assert_eq!(
        out["items"][0]["at"],
        json!({"start":boundary-10,"end":boundary})
    );
    assert_eq!(out["state"], "more");
    let next = run(
        root,
        &[
            "diff",
            "before",
            "after",
            "--cursor",
            out["next"].as_str().unwrap(),
        ],
    );
    assert_eq!(
        next["items"][0]["at"],
        json!({"start":boundary,"end":boundary+30})
    );
    assert_eq!(next["state"], "done");
}

#[test]
fn diff_resumes_by_position_and_accounts_for_each_eof() {
    let w = workspace();
    let r = w.path();
    fs::write(r.join("old"), b"one\ntwo\n3\n").unwrap();
    fs::write(r.join("new"), b"one\r\nchanged\r\n3\r\n4\r\n").unwrap();
    let v = run(
        r,
        &["diff", "old", "new", "--view", "lines", "--limit", "1"],
    );
    assert_eq!(
        v["items"][0],
        json!({"at":{"line":2},"left":"two","right":"changed"})
    );
    let token = v["next"].as_str().unwrap();
    let next = run(
        r,
        &["diff", "old", "new", "--view", "lines", "--cursor", token],
    );
    assert_eq!(next["state"], "done");
    assert_eq!(
        next["items"][0],
        json!({"at":{"line":4},"left":null,"right":"4"})
    );
    fs::write(r.join("new"), [0, 1, 2, 3, 4, 5, 6]).unwrap();
    assert_eq!(
        error(
            r,
            &["diff", "old", "new", "--view", "lines", "--cursor", token],
            4
        ),
        "STALE_CURSOR"
    );
    fs::write(r.join("old"), [0, 9, 2, 4, 4]).unwrap();
    let v = run(
        r,
        &["diff", "old", "new", "--bytes", "0:20", "--limit", "1"],
    );
    assert_eq!(v["items"][0]["at"], json!({"start":1,"end":2}));
    assert_eq!(v["items"][0]["left_b64"], STANDARD.encode([9]));
    let v = run(
        r,
        &[
            "diff",
            "old",
            "new",
            "--bytes",
            "0:20",
            "--cursor",
            v["next"].as_str().unwrap(),
        ],
    );
    assert_eq!(v["items"].as_array().unwrap().len(), 2);
    assert_eq!(v["items"][1]["right_b64"], STANDARD.encode([5, 6]));
    assert_eq!(v["items"][1]["left_b64"], "");
    let v = decode(
        &cmd(r, &["diff", "old", "new", "--max-scan-bytes", "2"])
            .output()
            .unwrap(),
        5,
    );
    assert!(v["next"].is_null());
}

#[test]
fn strict_ranges_formats_and_invalid_data_are_explicit() {
    let w = workspace();
    let r = w.path();
    fs::write(r.join("binary"), [255, 255, 254]).unwrap();
    assert_eq!(run(r, &["inspect", "binary"])["views"], json!(["bytes"]));
    assert_eq!(
        error(r, &["read", "binary", "--view", "lines"], 3),
        "INVALID_DATA"
    );
    fs::write(
        r.join("x.json"),
        r#"{"root":["a",null],"":42,"decimal":9999999999999999999999999}"#,
    )
    .unwrap();
    let v = run(r, &["read", "x.json", "--path", ""]);
    assert!(v.to_string().contains("9999999999999999999999999"));
    assert_eq!(
        run(r, &["read", "x.json", "--path", "/"])["items"][0]["value"],
        42
    );
    assert_eq!(
        run(r, &["read", "x.json", "--path", "/root/1"])["items"][0]["value"],
        Value::Null
    );
    for invalid in ["//~", "/a~4", "root/0"] {
        assert_eq!(
            error(r, &["read", "x.json", "--path", invalid], 2),
            "INVALID_ARGUMENT"
        );
    }
    assert_eq!(
        error(r, &["read", "x.json", "--path", "/root/01"], 3),
        "NOT_FOUND"
    );
    for pair in [
        ["--lines", "0"],
        ["--lines", "3-2"],
        ["--rows", "-1"],
        ["--bytes", "4:2"],
        ["--limit", "0"],
    ] {
        assert_eq!(
            error(r, &["read", "x.json", pair[0], pair[1]], 2),
            "INVALID_ARGUMENT"
        );
    }
    fs::write(r.join("too-long.log"), vec![b'a'; 8 * 1024 * 1024 + 1]).unwrap();
    assert_eq!(
        error(r, &["read", "too-long.log", "--lines", "1"], 3),
        "INPUT_LIMIT"
    );
    assert_eq!(
        run(r, &["read", "too-long.log", "--bytes", "0:2"])["items"][0]["data_b64"],
        "YWE="
    );
    let f = fs::File::create(r.join("big.json")).unwrap();
    f.set_len(32 * 1024 * 1024 + 1).unwrap();
    assert_eq!(
        error(r, &["read", "big.json", "--path", "/x"], 3),
        "INPUT_LIMIT"
    );
}

#[test]
fn delimited_and_jsonl_queries_filter_before_projection() {
    let w = workspace();
    let r = w.path();
    let csv = b"a,b,c\nid1,\"He said \"\"hello\"\"\",20\nid2,x,-3.2\nid3,y,1e1\nid4,z,inf\n";
    let v = decode(
        &pipe(
            r,
            &[
                "query", "-", "--as", "csv", "--where", "c >= 9.1", "--where", "a != id3",
                "--select", "b",
            ],
            csv,
        ),
        0,
    );
    assert_eq!(
        v["items"],
        json!([{"at":{"row":1},"value":{"b":"He said \"hello\""}}])
    );
    for invalid in ["a,a\n1,2", "a,b\n1", "a,b\nno,\"unclosed", "a,b\n\"a\"x,1"] {
        let v = decode(
            &pipe(r, &["query", "-", "--as", "csv"], invalid.as_bytes()),
            3,
        );
        assert_eq!(v["error"]["code"], "INVALID_DATA");
    }
    fs::write(r.join("rows.csv"), csv).unwrap();
    assert_eq!(
        error(r, &["query", "rows.csv", "--select", "a,a"], 2),
        "INVALID_ARGUMENT"
    );
    assert_eq!(
        error(r, &["query", "rows.csv", "--select", "missing"], 2),
        "INVALID_ARGUMENT"
    );
    let v = run(r, &["sample", "rows.csv", "--rows", "2-4", "--limit", "1"]);
    assert_eq!(v["items"][0]["at"]["row"], 2);
    fs::write(
        r.join("logs.ndjson"),
        "{\"name\":\"a\"}\n{\"name\":\"b\",\"x\":null}\n{\"name\":\"c\",\"x\":1.2}\n",
    )
    .unwrap();
    let v = run(
        r,
        &[
            "query",
            "logs.ndjson",
            "--where",
            "x > -1",
            "--select",
            "name",
        ],
    );
    assert_eq!(v["items"], json!([{"at":{"row":3},"value":{"name":"c"}}]));
}

#[test]
fn publication_rejects_empty_and_short_ranges_and_honors_versions() {
    let w = workspace();
    let r = w.path();
    fs::write(r.join("in"), "ab\r\nc").unwrap();
    let version = run(r, &["inspect", "in"])["version"]
        .as_str()
        .unwrap()
        .to_owned();
    for sel in ["1:1", "0:8", "99:100"] {
        assert_eq!(
            error(r, &["write", "dest", "--from", "in", "--bytes", sel], 2),
            "INVALID_ARGUMENT"
        );
        assert!(!r.join("dest").exists());
    }
    let got = run(
        r,
        &[
            "write",
            "dest",
            "--from",
            "in",
            "--if-source-version",
            &version,
            "--bytes",
            "1:5",
            "--expect-bytes",
            "4",
        ],
    );
    assert_eq!(fs::read(r.join("dest")).unwrap(), b"b\r\nc");
    let inspected = run(r, &["inspect", "dest"]);
    assert_eq!(got["version"], inspected["version"]);
    assert_eq!(got["source"]["version"], version);
    let update = run(
        r,
        &[
            "write",
            "dest",
            "--from",
            "in",
            "--mode",
            "replace",
            "--if-version",
            inspected["version"].as_str().unwrap(),
        ],
    );
    assert_eq!(update["committed"], true);
    assert_eq!(
        fs::read(r.join("dest")).unwrap(),
        fs::read(r.join("in")).unwrap()
    );
    assert_eq!(update["version"], run(r, &["inspect", "dest"])["version"]);
    assert_eq!(
        error(
            r,
            &["write", "dest2", "--from", "in", "--max-input-bytes", "3"],
            3
        ),
        "INPUT_LIMIT"
    );
    let empty = run(r, &["write", "empty", "--text", ""]);
    assert_eq!(empty["bytes_written"], 0);
    assert_eq!(fs::read_dir(r).unwrap().count(), 3);
}

#[test]
fn joint_token_and_byte_budgets_include_final_lf_and_cursor() {
    let w = workspace();
    let r = w.path();
    fs::write(r.join("x.log"), "中文 🐈 Hello <|endoftext|>\n".repeat(80)).unwrap();
    let out = cmd(
        r,
        &[
            "read",
            "x.log",
            "--max-tokens",
            "160",
            "--max-bytes",
            "1024",
        ],
    )
    .output()
    .unwrap();
    let v = decode(&out, 0);
    assert_eq!(v["state"], "more");
    assert!(out.stdout.len() <= 1024);
    let text = std::str::from_utf8(&out.stdout).unwrap();
    assert!(tiktoken_rs::o200k_base_singleton().count_ordinary(text) <= 160);
    assert!(text.ends_with('\n'));
}

#[test]
fn record_search_matches_decoded_values_and_respects_literal_quotes() {
    let w = workspace();
    let r = w.path();
    fs::write(
        r.join("log.csv"),
        "label,text\nA,\"he said \"\"hi\"\"\"\nB,\"line\nbreak\"\n",
    )
    .unwrap();
    for (needle, row) in [("he said \"hi\"", 1), ("line\nbreak", 2)] {
        let v = run(
            r,
            &[
                "search",
                "log.csv",
                "--view",
                "records",
                "--contains",
                needle,
            ],
        );
        assert_eq!(v["items"][0]["at"]["row"], row);
    }
    let v = run(
        r,
        &[
            "search",
            "log.csv",
            "--view",
            "records",
            "--contains",
            "label",
        ],
    );
    assert_eq!(v["items"], json!([]));
}

#[test]
fn incomplete_utf8_at_eof_defaults_to_binary() {
    let w = workspace();
    let r = w.path();
    fs::write(r.join("blob"), [0xe2, 0x82]).unwrap();
    assert_eq!(run(r, &["inspect", "blob"])["format"], "binary");
}

#[test]
fn opaque_version_and_cursor_tokens_are_not_cli_flags() {
    let w = workspace();
    let root = w.path();
    fs::write(root.join("a.txt"), "keep me").unwrap();
    let token = "-u12345678901234567890";
    assert_eq!(
        error(
            root,
            &[
                "write",
                "a.txt",
                "--text",
                "new",
                "--mode",
                "replace",
                "--if-version",
                token
            ],
            4
        ),
        "VERSION_CONFLICT"
    );
    assert_eq!(
        error(
            root,
            &[
                "write",
                "copy",
                "--from",
                "a.txt",
                "--if-source-version",
                token
            ],
            4
        ),
        "VERSION_CONFLICT"
    );
    assert_eq!(
        error(
            root,
            &["read", "a.txt", "--cursor", &format!("-{}", "a".repeat(63))],
            4
        ),
        "STALE_CURSOR"
    );
    assert_eq!(fs::read(root.join("a.txt")).unwrap(), b"keep me");
    assert!(!root.join("copy").exists());
}

#[test]
fn the_returned_cursor_can_be_passed_back_verbatim_after_248_lines() {
    let w = workspace();
    let root = w.path();
    fs::write(root.join("audit.log"), "record\n".repeat(250)).unwrap();
    // With the v1 cursor layout 248 encodes to a leading '-'.
    let first = run(
        root,
        &[
            "read",
            "audit.log",
            "--limit",
            "248",
            "--max-bytes",
            "32000",
        ],
    );
    let next = run(
        root,
        &[
            "read",
            "audit.log",
            "--cursor",
            first["next"].as_str().unwrap(),
        ],
    );
    assert_eq!(next["items"][0]["at"]["line"], 249);
    assert_eq!(next["items"][1]["at"]["line"], 250);
    assert_eq!(next["state"], "done");
}

#[cfg(windows)]
#[test]
fn windows_special_names_are_denied_without_opening_devices() {
    let w = workspace();
    let r = w.path();
    for path in [
        r"\\server\share",
        r"\\?\C:\Windows",
        r"\\.\NUL",
        "CON",
        "prn.txt",
        "aux ",
        "COM1",
        "LPT²",
        "x:secret",
        "name.",
        "a/b:ads",
    ] {
        assert_eq!(error(r, &["inspect", path], 3), "ACCESS_DENIED", "{path}");
    }
}
#[cfg(unix)]
#[test]
fn unix_links_cannot_escape_the_explicit_root() {
    let w = workspace();
    let r = w.path();
    fs::create_dir(r.join("project")).unwrap();
    fs::write(r.join("private"), "test").unwrap();
    std::os::unix::fs::symlink(r, r.join("project/link")).unwrap();
    assert_eq!(
        error(r, &["read", "link/private", "--root", "project"], 3),
        "ACCESS_DENIED"
    );
    assert_eq!(
        error(
            r,
            &["write", "link/new", "--text", "x", "--root", "project"],
            3
        ),
        "ACCESS_DENIED"
    );
}

#[test]
fn compact_text_fragments_keep_utf8_source_offsets_and_versions_within_each_budget() {
    let w = workspace();
    let r = w.path();
    let detail = "service timeout 中文 😀\n".repeat(50);
    let body = format!("{}\n", json!({"id":"404","status":502,"detail":detail}));
    fs::write(r.join("long.jsonl"), &body).unwrap();
    let direct = run(r, &["read", "long.jsonl", "--rows", "1", "--offsets"]);
    let budget = tiktoken_rs::o200k_base().unwrap();
    let args = [
        "read",
        "long.jsonl",
        "--rows",
        "1",
        "--offsets",
        "--max-tokens",
        "128",
        "--max-bytes",
        "500",
        "--compact",
    ];
    let mut next = String::new();
    let mut result = String::new();
    let mut pages = 0;
    for _ in 0..24 {
        let mut argv = args.to_vec();
        if !next.is_empty() {
            argv.extend(["--cursor", &next]);
        }
        let output = cmd(r, &argv).output().unwrap();
        let page = decode(&output, 0);
        let text = std::str::from_utf8(&output.stdout).unwrap();
        assert!(text.len() <= 500);
        assert!(budget.encode_ordinary(text).len() <= 128);
        assert_eq!(page["version"], direct["version"]);
        for name in ["resource", "view", "op"] {
            assert!(page.get(name).is_none());
        }
        let fragment = &page["fragment"];
        assert_eq!(fragment["at"], direct["items"][0]["at"]);
        assert_eq!(fragment["offset"], result.len());
        assert!(fragment.get("data_b64").is_none());
        let piece = fragment["text"].as_str().unwrap();
        assert!(!piece.is_empty());
        result.push_str(piece);
        pages += 1;
        if page["state"] == "done" {
            assert_eq!(fragment["last"], true);
            assert!(page["next"].is_null());
            break;
        }
        assert_eq!(fragment["last"], false);
        assert_eq!(page["state"], "more");
        next = page["next"].as_str().unwrap().to_owned();
        assert!(next.len() < 64);
        if pages == 1 {
            assert_eq!(
                error(
                    r,
                    &[
                        "read",
                        "long.jsonl",
                        "--rows",
                        "1",
                        "--offsets",
                        "--cursor",
                        &next
                    ],
                    4
                ),
                "STALE_CURSOR"
            );
            assert_eq!(
                error(
                    r,
                    &[
                        "read",
                        "long.jsonl",
                        "--rows",
                        "1",
                        "--offsets",
                        "--compact",
                        "--cursor",
                        &next[..next.len() - 1]
                    ],
                    4
                ),
                "STALE_CURSOR"
            );
        }
    }
    assert!(pages < 24, "{pages}");
    assert_eq!(
        serde_json::from_str::<Value>(&result).unwrap(),
        direct["items"][0]
    );
}

#[test]
fn compact_pages_keep_the_ordinary_shape_and_bind_the_entire_selection() {
    let w = workspace();
    let r = w.path();
    fs::write(r.join("l"), "a\nb\nc\n").unwrap();
    let first = run(r, &["read", "l", "--compact", "--limit", "1"]);
    assert_eq!(first["items"], json!([{"at":{"line":1},"value":"a"}]));
    assert_eq!(first["state"], "more");
    let cursor = first["next"].as_str().unwrap();
    let second = run(
        r,
        &[
            "read",
            "l",
            "--compact",
            "--cursor",
            cursor,
            "--max-tokens",
            "200",
        ],
    );
    assert_eq!(
        second["items"],
        json!([{"at":{"line":2},"value":"b"},{"at":{"line":3},"value":"c"}])
    );
    assert_eq!(second["state"], "done");
    assert_eq!(
        error(
            r,
            &["read", "l", "--compact", "--offsets", "--cursor", cursor],
            4
        ),
        "STALE_CURSOR"
    );
    let bytes = run(r, &["read", "l", "--bytes", "0:2", "--compact"]);
    assert_eq!(bytes["items"][0]["data_b64"], "YQo=");
    fs::write(r.join("l"), "different length").unwrap();
    assert_eq!(
        error(r, &["read", "l", "--compact", "--cursor", cursor], 4),
        "STALE_CURSOR"
    );
    for n in [0, 1, 11, 26, 28, 29, 33, 47, 63, 64, 65, 128] {
        assert_eq!(
            error(
                r,
                &["read", "l", "--compact", "--cursor", &"x".repeat(n)],
                4
            ),
            "STALE_CURSOR"
        );
    }
}

#[test]
fn search_snippets_focus_on_the_match_instead_of_paging_through_large_prefixes() {
    let w = workspace();
    let r = w.path();
    let prefix = format!("{}甲🧵", "hidden ".repeat(30_000));
    let term = "故障🚀";
    let line = format!("{prefix}{term}🔥乙 still more {term}\r\n");
    for (encoding, wide, bom) in [
        ("utf-8", false, true),
        ("utf-16le", true, true),
        ("utf-16be", true, true),
        ("utf-16le", true, false),
    ] {
        let encode = |s: &str| -> Vec<u8> {
            if !wide {
                s.as_bytes().to_owned()
            } else {
                s.encode_utf16()
                    .flat_map(|n| {
                        if encoding == "utf-16le" {
                            n.to_le_bytes()
                        } else {
                            n.to_be_bytes()
                        }
                    })
                    .collect()
            }
        };
        let marker = if bom { "\u{feff}" } else { "" };
        let data = encode(&format!("{marker}{line}{term}\n"));
        fs::write(r.join("long.log"), &data).unwrap();
        let args = [
            "search",
            "long.log",
            "--contains",
            term,
            "--snippet",
            "2",
            "--limit",
            "1",
            "--encoding",
            encoding,
            "--compact",
            "--max-tokens",
            "128",
            "--max-bytes",
            "500",
        ];
        let page = run(r, &args);
        let item = &page["items"][0];
        assert_eq!(item["value"], "甲🧵故障🚀🔥乙");
        assert_eq!(item["truncated"], true);
        assert_eq!(page["state"], "more");
        assert!(!page.to_string().contains("hidden"));
        let start = encode(&format!("{marker}{prefix}")).len();
        let end = start + encode(term).len();
        let after = encode(&format!("{marker}{line}")).len();
        assert_eq!(item["hit"], json!({"start":start,"end":end}));
        assert_eq!(item["at"], json!({"line":1,"start":0,"end":after}));
        assert_eq!(data[start..end], encode(term));
        let mut next = args.to_vec();
        next.extend(["--cursor", page["next"].as_str().unwrap()]);
        let last = run(r, &next);
        assert_eq!(last["state"], "done");
        assert_eq!(last["items"][0]["truncated"], false);
        assert_eq!(last["items"][0]["value"], term);
        assert_eq!(last["items"][0]["hit"]["start"], after);
        let zero = run(
            r,
            &[
                "search",
                "long.log",
                "--encoding",
                encoding,
                "--snippet",
                "0",
                "--contains",
                "障",
                "--first",
            ],
        );
        assert_eq!(zero["items"][0]["value"], "障");
        let changed = cmd(
            r,
            &[
                "search",
                "long.log",
                "--encoding",
                encoding,
                "--snippet",
                "1",
                "--contains",
                term,
                "--compact",
                "--cursor",
                page["next"].as_str().unwrap(),
            ],
        )
        .output()
        .unwrap();
        assert_eq!(decode(&changed, 4)["error"]["code"], "STALE_CURSOR");
    }
}

#[test]
fn snippets_only_apply_to_line_search_and_still_validate_all_read_text() {
    let w = workspace();
    let r = w.path();
    fs::write(r.join("log.txt"), "a=HIT\n").unwrap();
    for flags in [
        vec!["--count"],
        vec!["--locations"],
        vec!["--view", "records"],
        vec!["--rows", "1"],
    ] {
        let mut args = vec!["search", "log.txt", "--contains", "HIT", "--snippet", "12"];
        args.extend(flags);
        assert_eq!(error(r, &args, 2), "INVALID_ARGUMENT");
    }
    let input = pipe(
        r,
        &["search", "-", "--contains", "HIT", "--snippet", "2"],
        b"HIT this is invalid \xff\n",
    );
    assert_eq!(decode(&input, 3)["error"]["code"], "INVALID_DATA");
    let line = decode(
        &pipe(
            r,
            &[
                "search",
                "-",
                "--contains",
                "HIT",
                "--snippet",
                "1",
                "--first",
            ],
            b"aHITbHIT\n",
        ),
        0,
    );
    assert_eq!(line["items"][0]["value"], "aHITb");
    assert_eq!(line["items"][0]["hit"], json!({"start":1,"end":4}));
}

#[test]
fn byte_diff_fragments_keep_the_same_range_and_bytes_across_pages() {
    let w = workspace();
    let root = w.path();
    let left = vec![b'a'; 65_700];
    let mut right = left.clone();
    right[65_400..65_650].fill(b'b');
    fs::write(root.join("a"), &left).unwrap();
    fs::write(root.join("b"), &right).unwrap();
    for compact in [false, true] {
        let mut args = vec!["diff", "a", "b", "--max-bytes", "512"];
        if compact {
            args.push("--compact");
        }
        let mut response = run(root, &args);
        let mut data = Vec::new();
        let mut start = 65_400;
        for _ in 0..20 {
            let mut rows = response["items"].as_array().unwrap().clone();
            if let Some(f) = response.get("fragment") {
                let end = if start == 65_400 { 65_536 } else { 65_650 };
                assert_eq!(f["at"], json!({"start":start,"end":end}));
                assert_eq!(f["offset"], data.len());
                if compact {
                    data.extend_from_slice(f["text"].as_str().unwrap().as_bytes());
                } else {
                    data.extend(STANDARD.decode(f["data_b64"].as_str().unwrap()).unwrap());
                }
                if f["last"] == true {
                    rows.push(serde_json::from_slice(&data).unwrap());
                    data.clear();
                }
            }
            for row in rows {
                let end = if start == 65_400 { 65_536 } else { 65_650 };
                assert_eq!(row["at"], json!({"start":start,"end":end}));
                assert_eq!(row["left_b64"], STANDARD.encode(&left[start..end]));
                assert_eq!(row["right_b64"], STANDARD.encode(&right[start..end]));
                start = end;
            }
            if response["state"] == "done" {
                break;
            }
            assert_eq!(response["state"], "more");
            let mut next = args.clone();
            next.extend(["--cursor", response["next"].as_str().unwrap()]);
            response = run(root, &next);
        }
        assert_eq!(response["state"], "done");
        assert!(data.is_empty());
        assert_eq!(start, 65_650);
    }
}

#[test]
fn byte_diff_resuming_a_fragment_cannot_resize_it_with_the_scan_limit() {
    let w = workspace();
    let root = w.path();
    fs::write(root.join("a"), [b'a'; 364]).unwrap();
    fs::write(root.join("b"), [b'b'; 364]).unwrap();
    let args = ["diff", "a", "b", "--compact", "--max-bytes", "400"];
    let mut first = args.to_vec();
    first.extend(["--max-scan-bytes", "400"]);
    let first = run(root, &first);
    assert_eq!(first["fragment"]["last"], false);
    assert_eq!(first["fragment"]["at"], json!({"start":0,"end":200}));
    let mut next = args.to_vec();
    next.extend(["--cursor", first["next"].as_str().unwrap()]);
    let resumed = run(root, &next);
    assert_eq!(resumed["fragment"]["at"], first["fragment"]["at"]);
    next.extend(["--max-scan-bytes", "64"]);
    let short = decode(&cmd(root, &next).output().unwrap(), 5);
    assert_eq!(short["state"], "partial");
    assert!(short.get("fragment").is_none());
    assert_eq!(short["items"], json!([]));
}

#[test]
fn byte_diff_charges_only_the_requested_pair_and_handles_one_sided_eof() {
    let w = workspace();
    let root = w.path();
    fs::write(root.join("a"), [b'a'; 5000]).unwrap();
    fs::write(root.join("b"), [b'b'; 4000]).unwrap();
    let pair = ["diff", "a", "b", "--bytes", "3:4", "--max-scan-bytes", "2"];
    let item = run(root, &pair);
    assert_eq!(
        item["items"],
        json!([{"at":{"start":3,"end":4},"left_b64":"YQ==","right_b64":"Yg=="}])
    );
    let mut short = pair;
    short[6] = "1";
    assert_eq!(
        decode(&cmd(root, &short).output().unwrap(), 5)["items"],
        json!([])
    );
    for (a, b, left, right) in [("a", "b", "YQ==", ""), ("b", "a", "", "YQ==")] {
        let one = run(
            root,
            &[
                "diff",
                a,
                b,
                "--bytes",
                "4000:4001",
                "--max-scan-bytes",
                "1",
            ],
        );
        assert_eq!(
            one["items"],
            json!([{"at":{"start":4000,"end":4001},"left_b64":left,"right_b64":right}])
        );
    }
}
