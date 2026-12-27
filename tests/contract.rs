mod common;
use base64::{engine::general_purpose::STANDARD, Engine};
use common::*;
use serde_json::{json, Value};
use std::{fs, process::Stdio};

#[test]
fn bytes_and_mixed_endings_survive_transfers() {
    let t = workspace();
    let r = t.path();
    let data = [0, 255, 13, 10, 26, 128, 42, 0];
    fs::write(r.join("opaque.bin"), data).unwrap();
    let part = run(r, &["read", "opaque.bin", "--bytes", "1:6"]);
    assert_eq!(
        STANDARD
            .decode(part["items"][0]["data_b64"].as_str().unwrap())
            .unwrap(),
        data[1..6]
    );
    let raw = cmd(r, &["write", "-", "--from", "opaque.bin"])
        .output()
        .unwrap();
    assert!(raw.status.success());
    assert_eq!(raw.stdout, data);
    assert!(raw.stderr.is_empty());
    let input = "一\r\nsecond\n末行";
    fs::write(r.join("源.log"), input).unwrap();
    let v = run(r, &["read", "源.log", "--lines", "2-99"]);
    assert_eq!(v["items"][1]["value"], "末行");
    assert_eq!(v["items"][0]["at"]["line"], 2);
    run(r, &["write", "子 目录", "--kind", "directory"]);
    let receipt = run(
        r,
        &[
            "write",
            "子 目录/copy",
            "--from",
            "源.log",
            "--lines",
            "1-2",
        ],
    );
    assert_eq!(receipt["committed"], true);
    assert_eq!(
        fs::read(r.join("子 目录/copy")).unwrap(),
        "一\r\nsecond\n".as_bytes()
    );
    let err = decode(
        &cmd(
            r,
            &["write", "truncated", "--from", "源.log", "--lines", "2-4"],
        )
        .output()
        .unwrap(),
        2,
    );
    assert_eq!(err["committed"], false);
    assert!(!r.join("truncated").exists());
}

#[test]
fn pagination_resumes_filtered_results_and_invalidates_on_changes() {
    let t = workspace();
    let r = t.path();
    fs::write(r.join("a.txt"), "hit 1\nskip\nhit 3\nskip\nhit 5\n").unwrap();
    let a = run(r, &["search", "a.txt", "--contains", "hit", "--limit", "1"]);
    assert_eq!(a["state"], "more");
    let cursor = a["next"].as_str().unwrap();
    let b = run(
        r,
        &[
            "search",
            "a.txt",
            "--contains",
            "hit",
            "--limit",
            "5",
            "--cursor",
            cursor,
        ],
    );
    assert_eq!(b["state"], "done");
    assert_eq!(b["items"][0]["at"]["line"], 3);
    assert_eq!(b["items"][1]["at"]["line"], 5);
    let changed = decode(
        &cmd(
            r,
            &["search", "a.txt", "--contains", "skip", "--cursor", cursor],
        )
        .output()
        .unwrap(),
        4,
    );
    assert_eq!(changed["error"]["code"], "STALE_CURSOR");
    fs::write(r.join("a.txt"), "now different").unwrap();
    let stale = decode(
        &cmd(
            r,
            &["search", "a.txt", "--contains", "hit", "--cursor", cursor],
        )
        .output()
        .unwrap(),
        4,
    );
    assert_eq!(stale["error"]["code"], "STALE_CURSOR");
}

#[test]
fn directory_pages_preserve_relative_names_types_and_scan_costs() {
    let tmp = workspace();
    let root = tmp.path();
    fs::create_dir(root.join("目录 mix")).unwrap();
    fs::create_dir(root.join("目录 mix/sub")).unwrap();
    fs::write(root.join("目录 mix/子"), b"one").unwrap();
    fs::write(root.join("目录 mix/-"), b"two").unwrap();
    let page = run(
        root,
        &["read", "目录 mix", "--limit", "1", "--max-scan-bytes", "7"],
    );
    assert_eq!(
        page["items"][0],
        json!({"at":{"entry":1},"kind":"file","name":"-","path":"目录 mix/-"})
    );
    let next = run(
        root,
        &[
            "read",
            "目录 mix",
            "--cursor",
            page["next"].as_str().unwrap(),
        ],
    );
    assert_eq!(
        next["items"],
        json!([
            {"at":{"entry":2},"kind":"directory","name":"sub","path":"目录 mix/sub"},
            {"at":{"entry":3},"kind":"file","name":"子","path":"目录 mix/子"}
        ])
    );
    assert_eq!(
        run(root, &["inspect", "目录 mix"])["version"],
        page["version"]
    );
    let short = decode(
        &cmd(root, &["read", "目录 mix", "--max-scan-bytes", "6"])
            .output()
            .unwrap(),
        5,
    );
    assert_eq!(short["error"]["code"], "SCAN_LIMIT");
    fs::write(root.join("-"), b"named dash").unwrap();
    let direct = run(root, &["read", "."]);
    assert_eq!(direct["items"][0]["path"], "./-");
}

#[test]
fn directory_entries_are_sorted_shallow_and_versioned() {
    let t = workspace();
    let r = t.path();
    fs::create_dir(r.join("b")).unwrap();
    fs::write(r.join("b/no"), b"hello").unwrap();
    fs::write(r.join("a 1"), b"1").unwrap();
    fs::write(r.join("中文"), b"2").unwrap();
    let v = run(r, &["read", ".", "--view", "entries", "--limit", "1"]);
    assert_eq!(v["items"][0]["name"], "a 1");
    let cursor = v["next"].as_str().unwrap();
    let b = run(r, &["read", ".", "--view", "entries", "--cursor", cursor]);
    assert_eq!(b["items"].as_array().unwrap().len(), 2);
    fs::write(r.join("fresh"), b"3").unwrap();
    decode(
        &cmd(r, &["read", ".", "--view", "entries", "--cursor", cursor])
            .output()
            .unwrap(),
        4,
    );
}

#[test]
fn long_unicode_record_reconstructs_exactly_with_changing_budget() {
    let t = workspace();
    let r = t.path();
    let line = "🚀你好\t\"\\e".repeat(400);
    fs::write(r.join("a.log"), format!("{line}\nlast\n")).unwrap();
    let mut cursor = None::<String>;
    let mut bytes = Vec::new();
    for i in 0..200 {
        let budget = if i < 2 { "512" } else { "4096" };
        let mut args = vec!["read", "a.log", "--max-bytes", budget];
        if let Some(ref v) = cursor {
            args.extend(["--cursor", v]);
        }
        let out = cmd(r, &args).output().unwrap();
        assert!(out.stdout.len() <= budget.parse::<usize>().unwrap());
        let v = decode(&out, 0);
        let frag = &v["fragment"];
        assert_eq!(frag["offset"], bytes.len());
        bytes.extend(STANDARD.decode(frag["data_b64"].as_str().unwrap()).unwrap());
        cursor = Some(v["next"].as_str().unwrap().to_string());
        if frag["last"] == true {
            break;
        }
    }
    let item: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(item["value"], line);
    let v = run(r, &["read", "a.log", "--cursor", &cursor.unwrap()]);
    assert_eq!(v["items"], json!([{"at":{"line":2},"value":"last"}]));
}

#[test]
fn csv_jsonl_and_json_pointer_have_distinct_coordinates() {
    let t = workspace();
    let r = t.path();
    fs::write(
        r.join("x.csv"),
        "\u{feff}id,label,n\r\n001,\"A\r\nB\",9.5\r\n1,\"C,D\",12.5\r\n003,xx,9007199254740993\r\n",
    )
    .unwrap();
    let v = run(
        r,
        &["query", "x.csv", "--where", "id = 001", "--select", "label"],
    );
    assert_eq!(
        v["items"][0],
        json!({"at":{"row":1},"value":{"label":"A\r\nB"}})
    );
    assert_eq!(v["items"].as_array().unwrap().len(), 1);
    let v = run(r, &["query", "x.csv", "--where", "n > 9007199254740992"]);
    assert_eq!(v["items"][0]["at"]["row"], 3);
    let v = run(
        r,
        &["query", "x.csv", "--where", "n >= 9.5", "--limit", "1"],
    );
    let n = run(
        r,
        &[
            "query",
            "x.csv",
            "--where",
            "n >= 9.5",
            "--cursor",
            v["next"].as_str().unwrap(),
        ],
    );
    assert_eq!(n["items"][0]["value"]["label"], "C,D");
    fs::write(
        r.join("x.jsonl"),
        "{\"id\":\"001\",\"a\":100}\n{\"id\":\"111\",\"a\":0}\n",
    )
    .unwrap();
    let q = run(
        r,
        &["query", "x.jsonl", "--where", "a >= 1", "--select", "id"],
    );
    assert_eq!(q["items"][0]["value"], json!({"id":"001"}));
    fs::write(r.join("x.json"), r#"{"a/b":{"~field":[42]}}"#).unwrap();
    let q = run(r, &["read", "x.json", "--path", "/a~1b/~0field/0"]);
    assert_eq!(q["items"][0]["value"], 42);
}

#[test]
fn no_match_and_scan_limit_are_disjoint() {
    let t = workspace();
    let r = t.path();
    fs::write(r.join("x.log"), "one\ntwo\nthree\n").unwrap();
    let full = run(r, &["search", "x.log", "--contains", "absent"]);
    assert_eq!(full["state"], "done");
    assert_eq!(full["items"], json!([]));
    let partial = decode(
        &cmd(
            r,
            &[
                "search",
                "x.log",
                "--contains",
                "absent",
                "--max-scan-bytes",
                "6",
            ],
        )
        .output()
        .unwrap(),
        5,
    );
    assert_eq!(partial["state"], "partial");
    assert_eq!(partial["next"], Value::Null);
    let diff = run(r, &["diff", "x.log", "x.log", "--view", "lines"]);
    assert_eq!(diff["items"], json!([]));
}

#[test]
fn search_preserves_line_numbers_and_cursor_across_utf8_block_edges() {
    let t = workspace();
    let r = t.path();
    // Split the first byte of the needle from the rest at the 64 KiB boundary.
    let mut log = String::from("\u{feff}");
    log.push_str(&"skip\r\n".repeat(10_922));
    assert_eq!(log.len(), 65_535);
    log.push_str("目标 一\r\n");
    log.push_str(&"不匹配\n".repeat(24_000));
    log.push_str("目标 二");
    fs::write(r.join("edge.log"), &log).unwrap();
    let search = ["search", "edge.log", "--contains", "目标", "--limit", "1"];
    let first = run(r, &search);
    assert_eq!(first["state"], "more");
    assert_eq!(
        first["items"],
        json!([{"at":{"line":10923},"value":"目标 一"}])
    );
    let mut resume = search.to_vec();
    resume.extend(["--cursor", first["next"].as_str().unwrap()]);
    let last = run(r, &resume);
    assert_eq!(last["state"], "done");
    assert_eq!(
        last["items"],
        json!([{"at":{"line":34924},"value":"目标 二"}])
    );
    assert_eq!(
        last["items"],
        run(r, &["read", "edge.log", "--lines", "34924"])["items"]
    );
    let mut capped = search.to_vec();
    capped.extend(["--max-scan-bytes", "65536"]);
    let partial = decode(&cmd(r, &capped).output().unwrap(), 5);
    assert_eq!(partial["state"], "partial");
    assert_eq!(partial["items"], json!([]));
    assert!(partial["next"].is_null());
}

#[test]
fn skipped_lines_keep_validation_and_range_boundaries() {
    let t = workspace();
    let r = t.path();
    let mut bytes = b"ok\n".repeat(9_000);
    bytes.extend_from_slice(b"\xff\nok\nhit\n");
    fs::write(r.join("bounds.log"), &bytes).unwrap();
    let search = ["search", "bounds.log", "--contains", "hit"];
    let invalid = decode(&cmd(r, &search).output().unwrap(), 3);
    assert_eq!(invalid["error"]["code"], "INVALID_DATA");
    assert!(invalid["error"]["message"]
        .as_str()
        .unwrap()
        .contains("9001"));
    let mut range = search.to_vec();
    range.extend(["--lines", "1-9000"]);
    let page = run(r, &range);
    assert_eq!(page["state"], "done");
    assert_eq!(page["items"], json!([]));
    // The existing UTF-8 line reader validates only selected rows.
    range[5] = "9002-9003";
    assert_eq!(
        run(r, &range)["items"],
        json!([{"at":{"line":9003},"value":"hit"}])
    );
    let overlong = vec![b'x'; 8 * 1024 * 1024 + 1];
    let err = decode(
        &pipe(r, &["search", "-", "--contains", "hit"], &overlong),
        3,
    );
    assert_eq!(err["error"]["code"], "INPUT_LIMIT");
}

#[test]
fn stream_is_one_shot_and_input_failures_do_not_publish() {
    let t = workspace();
    let r = t.path();
    let v = decode(
        &pipe(
            r,
            &["read", "-", "--as", "text", "--limit", "1"],
            b"abc\ndef\n",
        ),
        5,
    );
    assert_eq!(v["state"], "partial");
    assert!(v["next"].is_null());
    let a = decode(
        &pipe(
            r,
            &["write", "out", "--from", "-", "--max-input-bytes", "2"],
            b"abc",
        ),
        3,
    );
    assert_eq!(a["error"]["code"], "INPUT_LIMIT");
    decode(
        &pipe(
            r,
            &["write", "out", "--from", "-", "--expect-bytes", "4"],
            b"abc",
        ),
        3,
    );
    assert_eq!(fs::read_dir(r).unwrap().count(), 0);
    let ok = decode(
        &pipe(
            r,
            &["write", "out", "--from", "-", "--expect-bytes", "3"],
            b"abc",
        ),
        0,
    );
    assert_eq!(ok["bytes_written"], 3);
    decode(&pipe(r, &["write", "out", "--from", "-"], b"def"), 4);
    assert_eq!(fs::read(r.join("out")).unwrap(), b"abc");
}

#[test]
fn create_is_exclusive_and_version_checks_precede_commit() {
    let t = workspace();
    let r = t.path();
    fs::write(r.join("one"), b"1").unwrap();
    fs::write(r.join("two"), b"2").unwrap();
    let mut children = Vec::new();
    for i in 0..8 {
        let f = if i % 2 == 0 { "one" } else { "two" };
        children.push(
            cmd(r, &["write", "dst", "--from", f])
                .stdout(Stdio::piped())
                .spawn()
                .unwrap(),
        );
    }
    let codes: Vec<_> = children
        .into_iter()
        .map(|ch| ch.wait_with_output().unwrap().status.code().unwrap())
        .collect();
    assert_eq!(codes.iter().filter(|v| **v == 0).count(), 1);
    assert_eq!(codes.iter().filter(|v| **v == 4).count(), 7);
    let before = fs::read(r.join("dst")).unwrap();
    let err = decode(
        &cmd(
            r,
            &[
                "write",
                "dst",
                "--from",
                "one",
                "--mode",
                "replace",
                "--if-version",
                "stale",
            ],
        )
        .output()
        .unwrap(),
        4,
    );
    assert_eq!(err["error"]["code"], "VERSION_CONFLICT");
    decode(
        &cmd(
            r,
            &[
                "write",
                "new",
                "--from",
                "one",
                "--if-source-version",
                "stale",
            ],
        )
        .output()
        .unwrap(),
        4,
    );
    assert_eq!(fs::read(r.join("dst")).unwrap(), before);
    assert_eq!(fs::read_dir(r).unwrap().count(), 3);
}

#[test]
fn denies_remote_paths_escapes_and_tiny_write_receipts() {
    let t = workspace();
    let r = t.path();
    fs::create_dir(r.join("sub")).unwrap();
    fs::write(r.join("private"), "secret").unwrap();
    let a = decode(
        &cmd(r, &["read", "../private", "--root", "sub"])
            .output()
            .unwrap(),
        3,
    );
    assert_eq!(a["error"]["code"], "ACCESS_DENIED");
    let a = decode(
        &cmd(r, &["inspect", "https://example.invalid/a"])
            .output()
            .unwrap(),
        3,
    );
    assert_eq!(a["error"]["code"], "UNSUPPORTED");
    let o = cmd(
        r,
        &["write", "copy", "--from", "private", "--max-bytes", "8"],
    )
    .output()
    .unwrap();
    assert_eq!(o.status.code(), Some(2));
    assert!(o.stdout.len() <= 8);
    assert!(!r.join("copy").exists());
}

#[test]
fn hyphen_literals_work_without_consuming_real_options() {
    let w = workspace();
    let d = w.path();
    fs::write(
        d.join("test.log"),
        "--- FAIL: TestA\nexit status -1\n--my-flag\n",
    )
    .unwrap();
    for value in ["--- FAIL", "-1", "--my-flag"] {
        let row = run(
            d,
            &[
                "search",
                "test.log",
                "--contains",
                value,
                "--count",
                "--compact",
            ],
        );
        assert_eq!(row["count"], 1);
    }
    assert_eq!(
        run(d, &["search", "test.log", "--contains=-1", "--count"])["count"],
        1
    );
    run(d, &["write", "minus.txt", "--text", "-5"]);
    run(
        d,
        &[
            "edit",
            "minus.txt",
            "--old",
            "-5",
            "--new",
            "-7",
            "--output",
            "minus2.txt",
        ],
    );
    assert_eq!(fs::read(d.join("minus2.txt")).unwrap(), b"-7");
    run(d, &["write", "literal", "--text=--dry-run"]);
    assert_eq!(fs::read(d.join("literal")).unwrap(), b"--dry-run");
    for switch in ["--dry-run", "--receipt", "--max-bytes=10", "--help"] {
        let out = cmd(d, &["write", "bad", "--text", switch])
            .output()
            .unwrap();
        assert!(!out.status.success() || switch == "--help");
        assert!(!d.join("bad").exists());
    }
    fs::write(d.join("keys.csv"), "-id,score\none,7\n").unwrap();
    let v = run(
        d,
        &[
            "query",
            "keys.csv",
            "--where",
            "-id = one",
            "--select",
            "-id",
        ],
    );
    assert_eq!(v["items"][0]["value"]["-id"], "one");
    fs::write(d.join("num.json"), r#"{"x":0}"#).unwrap();
    run(
        d,
        &[
            "edit", "num.json", "--path", "/x", "--json", "-2.5", "--output", "neg.json",
        ],
    );
    assert_eq!(
        fs::read_to_string(d.join("neg.json")).unwrap().trim(),
        r#"{"x":-2.5}"#
    );
}

#[test]
fn search_literals_keep_the_published_option_grammar() {
    let w = workspace();
    let d = w.path();
    fs::write(
        d.join("flags.txt"),
        "-error\n-greeting\n--line\n--backup=x\n--count\n",
    )
    .unwrap();
    for term in ["-error", "-greeting", "--line"] {
        let v = run(d, &["search", "flags.txt", "--contains", term, "--count"]);
        assert_eq!(v["count"], 1, "{term}");
    }
    let help = cmd(d, &["help", "search"]).output().unwrap();
    assert!(String::from_utf8(help.stdout)
        .unwrap()
        .contains("-e=--flag"));
    for option in ["--contains=--count", "-e=--backup=x"] {
        let v = run(d, &["search", "flags.txt", option, "--count"]);
        assert_eq!(v["count"], 1, "{option}");
    }
    for control in [
        "-e",
        "-g",
        "-C",
        "-C2",
        "-g*.rs",
        "--count",
        "--backup",
        "--save-next",
    ] {
        let out = cmd(d, &["search", "flags.txt", "-e", control])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(2), "{control}: {out:?}");
    }
    let out = cmd(
        d,
        &[
            "write",
            "bad.txt",
            "--from",
            "flags.txt",
            "--contains",
            "--backup",
        ],
    )
    .output()
    .unwrap();
    assert!(!out.status.success());
    assert!(!d.join("bad.txt").exists());
}

#[test]
fn search_never_reinterprets_a_missing_path_as_a_literal() {
    let w = workspace();
    let root = w.path();
    fs::write(root.join("build.log"), "ok\nERROR one\nERROR two\n").unwrap();
    for exists in [false, true] {
        if exists {
            fs::write(root.join("ERROR"), "other\n").unwrap();
        }
        let out = cmd(root, &["search", "build.log", "ERROR"])
            .output()
            .unwrap();
        let err = decode(&out, 2);
        assert_eq!(err["error"]["code"], "INVALID_ARGUMENT");
        assert!(err["error"]["message"].as_str().unwrap().contains("-e"));
        let hits = run(root, &["search", "build.log", "-e", "ERROR", "--count"]);
        assert_eq!(hits["count"], 2);
    }
    let both = run(
        root,
        &["search", "build.log", "ERROR", "-e", "ERROR", "--count"],
    );
    assert_eq!(both["items"][0]["count"], 2);
    assert_eq!(both["items"][1]["count"], 0);
}

#[test]
fn missing_search_text_cannot_swallow_an_attached_selector() {
    let w = workspace();
    let root = w.path();
    fs::write(root.join("flags.txt"), b"--line=4\n--cell=C22\n").unwrap();
    for flag in ["--line=4", "--lines=4", "--cell=C22", "--cells=C22"] {
        let out = cmd(
            root,
            &["search", "flags.txt", "--contains", flag, "--count"],
        )
        .output()
        .unwrap();
        assert_eq!(decode(&out, 2)["error"]["code"], "INVALID_ARGUMENT");
    }
    for literal in ["--line=4", "--cell=C22"] {
        let found = run(
            root,
            &[
                "search",
                "flags.txt",
                &format!("--contains={literal}"),
                "--count",
            ],
        );
        assert_eq!(found["count"], 1);
    }
    run(root, &["write", "out", "--text", "--line=4"]);
    assert_eq!(fs::read(root.join("out")).unwrap(), b"--line=4");
}

#[test]
fn read_aliases_are_literal_data_in_writes() {
    let w = workspace();
    let d = w.path();
    let preview = run(d, &["write", "out", "--text", "--line", "--dry-run"]);
    assert_eq!(preview["committed"], false);
    assert!(!d.join("out").exists());
    run(d, &["write", "out", "--text", "--cell"]);
    run(
        d,
        &[
            "edit", "out", "--old", "--cell", "--new", "--row", "--output", "copy",
        ],
    );
    assert_eq!(fs::read(d.join("out")).unwrap(), b"--cell");
    assert_eq!(fs::read(d.join("copy")).unwrap(), b"--row");
}

#[test]
fn singular_read_flags_match_canonical_selectors_but_never_enable_writes() {
    let w = workspace();
    let root = w.path();
    let examples = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
    for (op, name, flag, number) in [
        ("read", "build.log", "line", "4"),
        ("read", "traffic.xlsx", "cell", "C22"),
        ("read", "incident.pdf", "page", "2"),
        ("read", "incident.docx", "paragraph", "14"),
        ("read", "incident.pptx", "slide", "3"),
        ("query", "jobs.csv", "row", "2"),
    ] {
        fs::copy(examples.join(name), root.join(name)).unwrap();
        let expected = run(root, &[op, name, &format!("--{flag}s"), number]);
        assert_eq!(
            run(root, &[op, name, &format!("--{flag}"), number]),
            expected
        );
    }
    let bytes = fs::read(root.join("build.log")).unwrap();
    let out = cmd(
        root,
        &[
            "edit",
            "build.log",
            "--line",
            "1",
            "--text",
            "changed",
            "--dry-run",
        ],
    )
    .output()
    .unwrap();
    assert_eq!(decode(&out, 2)["error"]["code"], "INVALID_ARGUMENT");
    assert_eq!(fs::read(root.join("build.log")).unwrap(), bytes);
}

#[test]
fn misplaced_directory_search_term_shows_the_full_pattern_without_guessing() {
    let w = workspace();
    for args in [
        ["search", ".", "-g", "*.ini", "private-term"],
        ["search", ".", "private-term", "-g", "*.ini"],
    ] {
        let v = decode(&cmd(w.path(), &args).output().unwrap(), 2);
        let msg = v["error"]["message"].as_str().unwrap();
        assert!(
            msg.contains("search DIR -g GLOB -e TEXT") && !msg.contains("private-term"),
            "{msg}"
        );
    }
}
