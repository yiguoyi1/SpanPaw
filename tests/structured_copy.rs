mod common;
use common::*;
use std::fs;

fn encode(s: &str, encoding: usize) -> Vec<u8> {
    match encoding {
        0 => s.as_bytes().to_vec(),
        1 => s.encode_utf16().flat_map(u16::to_le_bytes).collect(),
        _ => s.encode_utf16().flat_map(u16::to_be_bytes).collect(),
    }
}

#[test]
fn row_ranges_and_json_nodes_copy_whole_original_values_with_an_optional_header() {
    let w = workspace();
    let r = w.path();
    for encoding in 0..3 {
        let header = "\u{feff}id,reason\r\n";
        let prior = "1,passed\r\n";
        let second = format!(
            "2,\"中文😀{}\r\nsecond \"\"half\"\"\"\r\n",
            "中".repeat(33000)
        );
        let last = "3,skipped";
        let data = format!("{header}{prior}{second}{last}");
        fs::write(r.join("jobs.csv"), encode(&data, encoding)).unwrap();
        let original = run(
            r,
            &[
                "read",
                "jobs.csv",
                "--rows",
                "2",
                "--offsets",
                "--max-bytes",
                "400",
            ],
        );
        let name = format!("one-{encoding}.txt");
        let one = run(
            r,
            &[
                "write",
                &name,
                "--from",
                "jobs.csv",
                "--rows",
                "2",
                "--if-source-version",
                original["version"].as_str().unwrap(),
            ],
        );
        assert_eq!(fs::read(r.join(&name)).unwrap(), encode(&second, encoding));
        assert_eq!(one["at"], original["fragment"]["at"]);
        let name = format!("both-{encoding}.csv");
        let both = run(
            r,
            &[
                "write",
                &name,
                "--from",
                "jobs.csv",
                "--rows",
                "2-3",
                "--include-header",
            ],
        );
        assert_eq!(both["at"]["first"], 2);
        assert_eq!(both["at"]["last"], 3);
        assert_eq!(
            both["at"]["start"],
            encode(&format!("{header}{prior}"), encoding).len()
        );
        assert_eq!(both["at"]["end"], encode(&data, encoding).len());
        assert_eq!(both["include_header"], true);
        assert_eq!(
            fs::read(r.join(&name)).unwrap(),
            encode(&format!("{header}{second}{last}"), encoding)
        );
        let node = r#"{ "part" : "\u4e2d", "flag": false, "n": 1e+03 }"#;
        let doc = format!("\u{feff} {{\"label\":\"中😀\",\"s/list\":[1, {node} \r\n]}}");
        fs::write(r.join("config.json"), encode(&doc, encoding)).unwrap();
        let name = format!("part-{encoding}.json");
        let expected = encode(node, encoding);
        let copy = run(
            r,
            &[
                "write",
                &name,
                "--from",
                "config.json",
                "--path",
                "/s~1list/1",
                "--expect-bytes",
                &expected.len().to_string(),
            ],
        );
        let page = run(
            r,
            &["read", "config.json", "--path", "/s~1list/1", "--offsets"],
        );
        assert_eq!(copy["at"], page["items"][0]["at"]);
        assert_eq!(copy["bytes_written"], expected.len());
        assert_eq!(
            copy["source"]["encoding"],
            ["utf-8", "utf-16le", "utf-16be"][encoding]
        );
        assert_eq!(fs::read(r.join(&name)).unwrap(), expected);
    }
}

#[test]
fn selected_copies_are_strict_and_never_publish_a_prefix() {
    let w = workspace();
    let r = w.path();
    fs::write(r.join("x.jsonl"), b"{\"i\":1}\r\n{\"i\":2}\n\n").unwrap();
    fs::write(r.join("x.json"), b"[1, 2, 3]").unwrap();
    fs::write(r.join("x.csv"), b"id,note\n1,a\n2,b\n").unwrap();
    run(r, &["write", "two", "--from", "x.jsonl", "--rows", "1-2"]);
    assert_eq!(
        fs::read(r.join("two")).unwrap(),
        b"{\"i\":1}\r\n{\"i\":2}\n"
    );
    for (src, flags, exit) in [
        ("x.jsonl", vec!["--rows", "1-3"], 3),
        ("x.csv", vec!["--rows", "1-3"], 2),
        ("x.json", vec!["--path", "/3"], 3),
        ("x.json", vec!["--path", "/1", "--expect-bytes", "2"], 3),
        ("x.json", vec!["--path", "/1", "--max-scan-bytes", "3"], 5),
        ("x.csv", vec!["--rows", "2", "--max-scan-bytes", "8"], 5),
        ("x.csv", vec!["--rows", "2", "--max-input-bytes", "2"], 3),
        ("x.json", vec!["--path", "/1", "--rows", "1"], 2),
        ("x.csv", vec!["--rows", "1", "--lines", "1"], 2),
        ("x.csv", vec!["--rows", "1", "--where", "id = 1"], 2),
        ("x.csv", vec!["--rows", "1", "--all-matches"], 2),
        ("x.jsonl", vec!["--rows", "1", "--include-header"], 2),
        ("x.json", vec!["--path", "/1", "--include-header"], 2),
        ("x.json", vec!["--path", "/1", "--contains", "2"], 2),
        (
            "x.json",
            vec!["--path", "/1", "--if-source-version", "stale"],
            4,
        ),
    ] {
        let output = cmd(r, &["write", "no", "--from", src])
            .args(flags)
            .output()
            .unwrap();
        assert_eq!(decode(&output, exit)["committed"], false);
        assert!(!r.join("no").exists());
    }
    assert!(!fs::read_dir(r)
        .unwrap()
        .flatten()
        .any(|e| e.file_name().to_string_lossy().starts_with(".spanpaw-")));
}

#[test]
fn raw_or_streaming_transfers_reject_structured_selectors_before_output() {
    let w = workspace();
    let r = w.path();
    fs::write(r.join("x.json"), b"[1]").unwrap();
    let out = pipe(r, &["write", "-", "--from", "x.json", "--path", "/0"], b"");
    assert!(!out.status.success());
    assert!(out.stdout.is_empty());
    let result = pipe(
        r,
        &[
            "write", "new", "--from", "-", "--rows", "1", "--as", "jsonl",
        ],
        b"{}",
    );
    assert_eq!(decode(&result, 2)["committed"], false);
    assert!(!r.join("new").exists());
}
