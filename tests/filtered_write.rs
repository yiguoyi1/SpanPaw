mod common;
use common::*;
use serde_json::json;
use std::{fs, path::Path};

fn failed(root: &Path, args: &[&str], exit: i32, code: &str) {
    let out = cmd(root, args).output().unwrap();
    let v = decode(&out, exit);
    assert_eq!(v["error"]["code"], code, "{args:?}: {v}");
    assert_eq!(v["committed"], false, "{v}");
    assert!(!root.join(args[1]).exists(), "{args:?}");
    assert!(!fs::read_dir(root).unwrap().any(|entry| entry
        .unwrap()
        .file_name()
        .to_string_lossy()
        .starts_with(".spanpaw-")));
}

#[test]
fn save_a_unique_multiline_row_without_sending_its_contents_to_the_caller() {
    let w = workspace();
    let r = w.path();
    let header = "job,state,code,log\r\n";
    let decoy = "7,ok,F0,failed\r\n";
    let row = "008,failed,E42,\"private, \"\"quoted\"\"\r\n第二行 😀\"\r\n";
    let data = format!("{header}{decoy}{row}9,ok,11,done\n");
    fs::write(r.join("jobs.csv"), &data).unwrap();
    let version = run(r, &["inspect", "jobs.csv"])["version"]
        .as_str()
        .unwrap()
        .to_owned();
    let args = [
        "write",
        "failed.txt",
        "--from",
        "jobs.csv",
        "--where",
        "state = failed",
        "--where",
        "job = 008",
        "--report-fields",
        "job,code",
        "--if-source-version",
        &version,
        "--max-tokens",
        "160",
    ];
    let out = run(r, &args);
    let start = header.len() + decoy.len();
    assert_eq!(out["committed"], true);
    assert_eq!(out["matches"], 1);
    assert_eq!(
        out["at"],
        json!({"row":2,"start":start,"end":start+row.len()})
    );
    assert_eq!(out["value"], json!({"job":"008","code":"E42"}));
    assert_eq!(out["source"]["version"], version);
    assert_eq!(out["source"]["encoding"], "utf-8");
    assert_eq!(out["bytes_written"], row.len());
    assert!(!out.to_string().contains("private"));
    assert_eq!(fs::read(r.join("failed.txt")).unwrap(), row.as_bytes());
    assert_eq!(
        decode(&cmd(r, &args).output().unwrap(), 4)["error"]["code"],
        "EXISTS"
    );
    assert_eq!(fs::read(r.join("failed.txt")).unwrap(), row.as_bytes());
    fs::write(r.join("jobs.csv"), data + "10,ok,11,end\n").unwrap();
    let mut stale = args;
    stale[1] = "stale";
    failed(r, &stale, 4, "VERSION_CONFLICT");
}

#[test]
fn multi_match_exports_copy_only_disjoint_original_ranges_and_the_requested_header() {
    let w = workspace();
    let r = w.path();
    let header = "name\tstate\tpayload\r\n";
    let first = format!(
        "甲\tfail\t\"{}\r\n{}\"\r\n",
        "α".repeat(42_000),
        "😀".repeat(800)
    );
    let middle = "private\tok\tmust not be copied\r\n";
    let second = "乙\tfail\tlast";
    for (suffix, big) in [("le", false), ("be", true)] {
        let encode = |s: &str| {
            s.encode_utf16()
                .flat_map(|n| {
                    if big {
                        n.to_be_bytes()
                    } else {
                        n.to_le_bytes()
                    }
                })
                .collect::<Vec<u8>>()
        };
        let src = format!("src-{suffix}.tsv");
        let data = encode(&format!("\u{feff}{header}{first}{middle}{second}"));
        fs::write(r.join(&src), data).unwrap();
        let dst = format!("subset-{suffix}.tsv");
        let a = run(
            r,
            &[
                "write",
                &dst,
                "--from",
                &src,
                "--where",
                "state = fail",
                "--expect-matches",
                "2",
                "--include-header",
            ],
        );
        assert_eq!(a["matches"], 2);
        assert_eq!(a["source"]["encoding"], format!("utf-16{suffix}"));
        assert_eq!(a["include_header"], true);
        assert!(a.get("value").is_none());
        assert!(a.get("at").is_none());
        assert_eq!(
            fs::read(r.join(&dst)).unwrap(),
            encode(&format!("\u{feff}{header}{first}{second}"))
        );
        let dest = format!("rows-{suffix}.txt");
        let b = run(
            r,
            &[
                "write",
                &dest,
                "--from",
                &src,
                "--where",
                "state = fail",
                "--all-matches",
            ],
        );
        assert_eq!(b["matches"], 2);
        assert_eq!(
            fs::read(r.join(&dest)).unwrap(),
            encode(&format!("{first}{second}"))
        );
    }
}

#[test]
fn jsonl_export_uses_strict_typed_pointers_and_validates_the_tail_before_publication() {
    let w = workspace();
    let r = w.path();
    let first = "{\"id\":1,\"body\":{\"ok\":\"false\"}}\r\n";
    let second =
        "{ \"id\" : 9007199254740993, \"body\" : { \"ok\" : false, \"note\":\"private\" } }\n";
    let path = r.join("events.ndjson");
    fs::write(&path, format!("{first}{second}")).unwrap();
    let args = [
        "write",
        "chosen.jsonl",
        "--from",
        "events.ndjson",
        "--pointers",
        "--where",
        "/body/ok === false",
        "--report-fields",
        "id,/body/ok",
    ];
    let a = run(r, &args);
    assert_eq!(
        a["value"],
        json!({"id":9007199254740993u64,"/body/ok":false})
    );
    assert_eq!(a["matches"], 1);
    assert_eq!(a["at"]["row"], 2);
    assert!(!a.to_string().contains("private"));
    assert_eq!(fs::read(r.join("chosen.jsonl")).unwrap(), second.as_bytes());
    failed(
        r,
        &[
            "write",
            "wrong",
            "--from",
            "events.ndjson",
            "--where",
            "body.ok = false",
        ],
        2,
        "FIELD_NOT_FOUND",
    );
    failed(
        r,
        &[
            "write",
            "wrong",
            "--from",
            "events.ndjson",
            "--where",
            "id = 1",
            "--report-fields",
            "typo",
        ],
        2,
        "FIELD_NOT_FOUND",
    );
    fs::write(&path, format!("{first}{second}{{broken}}\n")).unwrap();
    let mut invalid = args;
    invalid[1] = "invalid";
    failed(r, &invalid, 3, "INVALID_DATA");
}

#[test]
fn log_selection_preserves_line_endings_boundaries_and_byte_limits() {
    let w = workspace();
    let r = w.path();
    let a = format!("needle {} END\r\n", "a".repeat(70_000));
    let b = "second needle";
    let middle = "do not include me\n".repeat(20_000);
    let log = format!("skip\n{a}{middle}{b}");
    fs::write(r.join("input.log"), &log).unwrap();
    let receipt = run(
        r,
        &[
            "write",
            "all.txt",
            "--from",
            "input.log",
            "--contains",
            "needle",
            "--all-matches",
        ],
    );
    assert_eq!(receipt["matches"], 2);
    assert_eq!(
        fs::read(r.join("all.txt")).unwrap(),
        format!("{a}{b}").as_bytes()
    );
    let one = run(
        r,
        &[
            "write",
            "line.txt",
            "--from",
            "input.log",
            "--contains",
            "second needle",
        ],
    );
    assert_eq!(
        one["at"],
        json!({"line":20003,"start":log.len()-b.len(),"end":log.len()})
    );
    assert_eq!(fs::read(r.join("line.txt")).unwrap(), b.as_bytes());
    let base = [
        "write",
        "bad",
        "--from",
        "input.log",
        "--contains",
        "needle",
        "--all-matches",
    ];
    for (flag, value, exit, code) in [
        ("--max-input-bytes", "120", 3, "INPUT_LIMIT"),
        ("--max-scan-bytes", "71000", 5, "SCAN_LIMIT"),
        ("--expect-bytes", "12", 3, "INVALID_DATA"),
        ("--max-bytes", "115", 2, "BUDGET_TOO_SMALL"),
    ] {
        let mut args = base.to_vec();
        args.extend([flag, value]);
        failed(r, &args, exit, code);
    }
}

#[test]
fn cardinality_conflicts_and_invalid_combinations_never_create_an_output() {
    let w = workspace();
    let r = w.path();
    fs::write(r.join("in.csv"), "id,flag\n1,ok\n2,ok\n").unwrap();
    for clauses in [
        vec!["--where", "flag = bad"],
        vec!["--where", "flag = ok"],
        vec!["--contains", "ok"],
        vec!["--where", "flag = ok", "--expect-matches", "3"],
        vec!["--contains", "missing", "--all-matches"],
    ] {
        let mut args = vec!["write", "no", "--from", "in.csv"];
        args.extend(clauses);
        failed(r, &args, 4, "MATCH_COUNT");
    }
    for clauses in [
        vec!["--where", "id = 1", "--contains", "ok"],
        vec!["--where", "id = 1", "--bytes", "0:1"],
        vec!["--contains", "ok", "--lines", "1"],
        vec!["--where", "id = 1", "--expect-matches", "0"],
        vec![
            "--where",
            "flag = ok",
            "--all-matches",
            "--report-fields",
            "id",
        ],
        vec![
            "--where",
            "id = 1",
            "--all-matches",
            "--expect-matches",
            "1",
        ],
        vec!["--contains", "ok", "--include-header"],
        vec!["--contains", ""],
        vec!["--max-scan-bytes", "20"],
        vec!["--pointers"],
        vec!["--expect-matches", "1"],
        vec!["--report-fields", "id"],
        vec!["--include-header"],
        vec!["--all-matches"],
    ] {
        let mut args = vec!["write", "no", "--from", "in.csv"];
        args.extend(clauses);
        failed(r, &args, 2, "INVALID_ARGUMENT");
    }
    let raw = pipe(
        r,
        &["write", "-", "--from", "in.csv", "--where", "id = 1"],
        b"",
    );
    assert!(!raw.status.success());
    assert!(raw.stdout.is_empty());
    let stdin = decode(
        &pipe(
            r,
            &[
                "write", "no", "--from", "-", "--where", "id = 1", "--as", "csv",
            ],
            b"id\n1\n",
        ),
        2,
    );
    assert_eq!(stdin["committed"], false);
    assert!(!r.join("no").exists());
}

#[test]
fn disjoint_table_records_cannot_form_a_new_crlf_on_export() {
    let w = workspace();
    let d = w.path();
    fs::write(d.join("in.csv"), b"a\rx\n\n").unwrap();
    for selector in [["--where", "a="], ["--rows", "2"]] {
        let mut args = vec!["write", "out.csv", "--from", "in.csv", "--include-header"];
        args.extend(selector);
        failed(d, &args, 3, "INVALID_DATA");
        args.push("--dry-run");
        failed(d, &args, 3, "INVALID_DATA");
    }
    // Omitting the header leaves a valid one-record table.
    run(
        d,
        &["write", "blank.csv", "--from", "in.csv", "--rows", "2"],
    );
    assert_eq!(fs::read(d.join("blank.csv")).unwrap(), b"\n");
    assert_eq!(
        run(d, &["query", "blank.csv", "--no-header", "--count"])["count"],
        1
    );
    fs::write(d.join("in.csv"), b"a\n1\rx\n\n").unwrap();
    failed(
        d,
        &[
            "write",
            "out.csv",
            "--from",
            "in.csv",
            "--where",
            "a!=x",
            "--all-matches",
        ],
        3,
        "INVALID_DATA",
    );
    for tail in ["\"\"\n", "\r\n", "z\n"] {
        fs::write(d.join("in.csv"), format!("a\rx\n{tail}")).unwrap();
        run(
            d,
            &[
                "write",
                "safe.csv",
                "--from",
                "in.csv",
                "--include-header",
                "--rows",
                "2",
            ],
        );
        assert_eq!(
            fs::read_to_string(d.join("safe.csv")).unwrap(),
            format!("a\r{tail}")
        );
        fs::remove_file(d.join("safe.csv")).unwrap();
    }
}
