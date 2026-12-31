//! A response may disappear after publication. A retry must not write again.
mod common;
use common::{cmd, decode, pipe, run, workspace};
use serde_json::{json, Value};
use std::{fs, path::Path};

fn setup(root: &Path) {
    fs::create_dir(root.join("files")).unwrap();
    fs::create_dir(root.join("receipts")).unwrap();
}
fn keyed(root: &Path, args: &[&str], key: &str, code: i32) -> Value {
    let mut c = cmd(root, args);
    c.args([
        "--root",
        "files",
        "--receipt-dir",
        "receipts",
        "--idempotency-key",
        key,
    ]);
    let out = c.output().unwrap();
    assert_eq!(
        out.status.code(),
        Some(code),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    decode(&out, code)
}
fn status(root: &Path, key: &str, args: &[&str], code: i32) -> Value {
    let mut c = cmd(
        root,
        &[
            "status",
            key,
            "--root",
            "files",
            "--receipt-dir",
            "receipts",
        ],
    );
    decode(&c.args(args).output().unwrap(), code)
}
fn journal_path(root: &Path) -> std::path::PathBuf {
    let mut entries = fs::read_dir(root.join("receipts")).unwrap();
    let p = entries.next().unwrap().unwrap().path();
    assert!(entries.next().is_none());
    p
}

#[test]
fn projected_json_cannot_hide_a_completed_keyed_write() {
    for value in [
        r#"{"$serde_json::private::Number":"private-note"}"#.to_string(),
        format!("{}\"private-note\"{}", "[".repeat(126), "]".repeat(126)),
    ] {
        let w = workspace();
        let root = w.path();
        setup(root);
        let row = format!("{{\"task\":13,\"details\":{value}}}\n");
        fs::write(root.join("files/job.jsonl"), &row).unwrap();
        let args = [
            "write",
            "out.jsonl",
            "--from",
            "job.jsonl",
            "--where",
            "task=13",
            "--report-fields",
            "details",
        ];
        // Parse only the receipt. The full reply contains the user's literal
        // number-like key or a value deeper than a default Value decoder.
        let issued = cmd(root, &args)
            .args([
                "--root",
                "files",
                "--receipt-dir",
                "receipts",
                "--idempotency-key",
                "save",
            ])
            .output()
            .unwrap();
        assert_eq!(
            fs::read(root.join("files/out.jsonl")).unwrap(),
            row.as_bytes()
        );
        let reply = String::from_utf8(issued.stdout).unwrap();
        assert!(issued.status.success() && reply.contains(&value), "{reply}");
        let history = status(root, "save", &["--check", "out.jsonl"], 0);
        assert_eq!(history["observed"]["state"], "version_matches");
        let retry = keyed(root, &args, "save", 0);
        assert_eq!(retry["replayed"], true);
        assert_eq!(retry["committed"], true);
        assert_eq!(retry["version"], history["receipt"]["version"]);
        assert_eq!(retry["matches"], 1);
        assert!(!fs::read_to_string(journal_path(root))
            .unwrap()
            .contains("private-note"));
    }
}

#[test]
fn ordinary_table_exports_can_be_reopened_from_the_receipt_after_a_retry() {
    let tmp = workspace();
    let root = tmp.path();
    setup(root);
    let data = "\u{feff}id;tag\rx;keep\ry;skip\r";
    let bytes: Vec<_> = data.encode_utf16().flat_map(u16::to_le_bytes).collect();
    fs::write(root.join("files/in.csv"), bytes).unwrap();
    for (name, filter, header) in [
        ("bare.dat", &["--where", "tag=keep"][..], false),
        ("headed.dat", &["--rows", "1", "--include-header"][..], true),
    ] {
        let mut args = vec!["write", name, "--from", "in.csv", "--delimiter", ";"];
        args.extend(filter);
        let published = keyed(root, &args, name, 0);
        let recovered = status(root, name, &["--check", name], 0);
        let replay = keyed(root, &args, name, 0);
        assert_eq!(replay["replayed"], true);
        for info in [&published, &recovered["receipt"], &replay] {
            assert_eq!(info["format"], "csv", "{info}");
            assert_eq!(info["encoding"], "utf-16le");
            assert_eq!(info["delimiter"], ";");
            assert_eq!(info["header"], header);
            assert!(info.get("bom_as_data").is_none());
        }
        let mut query = vec![
            "query",
            name,
            "--as",
            replay["format"].as_str().unwrap(),
            "--encoding",
            replay["encoding"].as_str().unwrap(),
            "--delimiter",
            replay["delimiter"].as_str().unwrap(),
        ];
        if replay["header"] == false {
            query.push("--no-header");
        }
        let actual = run(&root.join("files"), &query);
        assert_eq!(actual["version"], published["version"]);
        let key = if header { "tag" } else { "col2" };
        assert_eq!(actual["items"][0]["value"][key], "keep");
    }
}

#[test]
fn recovery_keeps_reopen_settings_without_the_first_field_or_filename() {
    let tmp = workspace();
    let root = tmp.path();
    setup(root);
    fs::write(
        root.join("files/private.csv"),
        "id;n\n\u{feff}secret-field;1\n",
    )
    .unwrap();
    let args = [
        "write",
        "out.dat",
        "--from",
        "private.csv",
        "--delimiter",
        ";",
        "--rows",
        "1",
    ];
    let published = keyed(root, &args, "copy", 0);
    let recovered = status(root, "copy", &["--check", "out.dat"], 0);
    let retry = keyed(root, &args, "copy", 0);
    assert_eq!(recovered["observed"]["state"], "version_matches");
    assert_eq!(retry["replayed"], true);
    for info in [&recovered["receipt"], &retry] {
        assert_eq!(info["bom_as_data"], true);
        for field in ["version", "format", "delimiter", "header"] {
            assert_eq!(info[field], published[field]);
        }
    }
    let record = fs::read_to_string(journal_path(root)).unwrap();
    for value in ["private.csv", "out.dat", "secret-field", "\u{feff}"] {
        assert!(!record.contains(value));
    }
}

#[test]
fn non_utf8_jsonl_export_keeps_its_encoding_after_a_lost_reply() {
    // C3 A9 is valid in either encoding, meaning 茅 in GBK but é in UTF-8.
    for pipeline in [false, true] {
        let tmp = workspace();
        let root = tmp.path();
        setup(root);
        let row = b"{\"id\":1,\"name\":\"\xc3\xa9\"}\n";
        fs::write(root.join("files/input.jsonl"), row).unwrap();
        let p = json!({"steps":[
            {"id":"pick","op":"query","resource":"input.jsonl","encoding":"gbk","where":["id=1"],"return":"ref"},
            {"id":"save","op":"write","resource":"copy.jsonl","from_ref":"pick"}
        ]});
        fs::write(root.join("files/p.json"), p.to_string()).unwrap();
        let args: &[&str] = if pipeline {
            &["pipeline", "--file", "p.json"]
        } else {
            &[
                "write",
                "copy.jsonl",
                "--from",
                "input.jsonl",
                "--encoding",
                "gbk",
                "--where",
                "id=1",
            ]
        };
        let first = keyed(root, args, "copy", 0);
        let status = status(root, "copy", &["--check", "copy.jsonl"], 0);
        let replay = keyed(root, args, "copy", 0);
        assert_eq!(replay["replayed"], true);
        assert_eq!(fs::read(root.join("files/copy.jsonl")).unwrap(), row);
        for v in [&status["receipt"], &replay] {
            let info = if pipeline { &v["steps"]["save"] } else { v };
            assert_eq!(info["encoding"], "gbk", "{first} {v}");
            assert_eq!(info["version"], status["observed"]["version"]);
            let answer = run(
                &root.join("files"),
                &[
                    "query",
                    "copy.jsonl",
                    "--encoding",
                    info["encoding"].as_str().unwrap(),
                ],
            );
            assert_eq!(answer["items"][0]["value"]["name"], "茅");
        }
        let journal = fs::read_to_string(journal_path(root)).unwrap();
        for name in ["input.jsonl", "copy.jsonl", "茅", "é"] {
            assert!(!journal.contains(name));
        }
    }
}

#[test]
fn replay_is_historical_even_after_destination_removal_and_never_recreates_it() {
    let tmp = workspace();
    let root = tmp.path();
    setup(root);
    let secret = "private-content-138";
    let key = "one-off-2026";
    let args = ["write", "private-name.txt", "--text", secret];
    let first = keyed(root, &args, key, 0);
    assert_eq!(first["committed"], true);
    let path = root.join("files/private-name.txt");
    assert_eq!(fs::read(&path).unwrap(), secret.as_bytes());
    let log = journal_path(root);
    let before = fs::read(&log).unwrap();
    let text = String::from_utf8_lossy(&before);
    for data in [secret, "private-name.txt", key] {
        assert!(!text.contains(data));
        assert!(!log.file_name().unwrap().to_string_lossy().contains(data));
    }
    let found = status(root, key, &["--check", "private-name.txt"], 0);
    assert_eq!(found["receipt"]["version"], first["version"]);
    assert_eq!(found["receipt"]["committed"], true);
    assert_eq!(found["observed"]["state"], "version_matches");
    fs::remove_file(&path).unwrap();
    let replay = keyed(root, &args, key, 0);
    assert_eq!(replay["replayed"], true);
    assert_eq!(replay["version"], first["version"]);
    assert_eq!(replay["committed"], true);
    assert!(!path.exists());
    assert_eq!(
        status(root, key, &["--check", "private-name.txt"], 0)["observed"]["state"],
        "missing"
    );
    assert_eq!(fs::read(&log).unwrap(), before);
    let err = keyed(
        root,
        &["write", "private-name.txt", "--text", "changed"],
        key,
        4,
    );
    assert_eq!(err["error"]["code"], "IDEMPOTENCY_CONFLICT");
    assert!(!path.exists());
}

#[test]
fn reconnect_after_lost_append_reply_is_exact_for_both_strategies() {
    for strategy in ["staged", "direct"] {
        let tmp = workspace();
        let root = tmp.path();
        setup(root);
        let log = root.join("files/log.txt");
        fs::write(&log, b"begin\n").unwrap();
        let initial = run(root, &["--root", "files", "inspect", "log.txt"]);
        let args = [
            "write",
            "log.txt",
            "--mode",
            "append",
            "--strategy",
            strategy,
            "--text",
            "tail\n",
            "--if-version",
            initial["version"].as_str().unwrap(),
        ];
        let mut c = cmd(root, &args);
        let s = c
            .args([
                "--root",
                "files",
                "--receipt-dir",
                "receipts",
                "--idempotency-key",
                "step7",
            ])
            .stdout(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(s.success());
        let after = status(root, "step7", &["--check", "log.txt"], 0);
        assert_eq!(after["receipt"]["committed"], true);
        assert_eq!(after["receipt"]["previous_bytes"], 6);
        assert_eq!(
            after["observed"]["state"],
            if strategy == "direct" {
                "append_matches"
            } else {
                "version_matches"
            }
        );
        let again = keyed(root, &args, "step7", 0);
        assert_eq!(again["replayed"], true);
        assert_eq!(again["version"], after["receipt"]["version"]);
        assert_eq!(fs::read(&log).unwrap(), b"begin\ntail\n");
        let record = journal_path(root);
        let original = fs::read(&record).unwrap();
        // A torn terminal record must never make the key available again.
        fs::write(&record, &original[..original.len() - 7]).unwrap();
        let unknown = status(root, "step7", &["--check", "log.txt"], 6);
        assert_eq!(unknown["state"], "unknown");
        assert_eq!(unknown["error"]["code"], "COMMIT_UNKNOWN");
        assert_eq!(unknown["observed"]["state"], after["observed"]["state"]);
        if strategy == "direct" {
            assert_eq!(
                unknown["observed"]["range"],
                json!({"start":6,"end":11,"available_bytes":5})
            );
        }
        assert_eq!(keyed(root, &args, "step7", 6)["state"], "unknown");
        assert_eq!(fs::read(&log).unwrap(), b"begin\ntail\n");
        fs::write(&log, b"begin\nfake\n").unwrap();
        assert_eq!(
            status(root, "step7", &["--check", "log.txt"], 6)["observed"]["state"],
            "different"
        );
    }
}

#[test]
fn receipt_scope_and_invalid_requests_cannot_create_an_output() {
    let tmp = workspace();
    let root = tmp.path();
    setup(root);
    assert_eq!(
        status(root, "new", &[], 4)["error"]["code"],
        "RECEIPT_NOT_FOUND"
    );
    for key in ["../other", "a/b", "x:y", "a b", ""] {
        assert_eq!(
            keyed(root, &["write", "refuse", "--text", "x"], key, 2)["state"],
            "error"
        );
    }
    for args in [
        vec!["write", "refuse", "--text", "x", "--dry-run"],
        vec!["write", "refuse", "--from", "-"],
        vec!["write", "-", "--text", "x"],
    ] {
        let out = cmd(root, &args)
            .args([
                "--root",
                "files",
                "--receipt-dir",
                "receipts",
                "--idempotency-key",
                "dry",
            ])
            .output()
            .unwrap();
        assert!(!out.status.success() && !out.stdout.starts_with(b"x"));
    }
    assert_eq!(fs::read_dir(root.join("receipts")).unwrap().count(), 0);
    for bad_dir in [".", "files", "files/state", "missing"] {
        let out = cmd(
            root,
            &[
                "--root",
                "files",
                "write",
                "refuse",
                "--text",
                "x",
                "--receipt-dir",
                bad_dir,
                "--idempotency-key",
                "one",
            ],
        )
        .output()
        .unwrap();
        assert!(!out.status.success());
    }
    for extra in [["--receipt-dir", "receipts"], ["--idempotency-key", "one"]] {
        assert!(
            !cmd(root, &["write", "refuse", "--root", "files", "--text", "x"])
                .args(extra)
                .output()
                .unwrap()
                .status
                .success()
        );
    }
    assert!(!root.join("files/refuse").exists());
    keyed(root, &["write", "one", "--text", "x"], "taken", 0);
    fs::create_dir(root.join("other")).unwrap();
    let out = cmd(
        root,
        &[
            "write",
            "two",
            "--text",
            "y",
            "--root",
            "other",
            "--receipt-dir",
            "receipts",
            "--idempotency-key",
            "taken",
        ],
    )
    .output()
    .unwrap();
    assert!(!out.status.success());
    assert!(!root.join("other/two").exists());
    assert!(
        status(root, "taken", &["--check", "unrelated"], 3)["error"]["code"] == "ACCESS_DENIED"
    );
    fs::write(journal_path(root), b"").unwrap();
    assert_eq!(
        keyed(root, &["write", "two", "--text", "x"], "taken", 6)["state"],
        "unknown"
    );
    assert!(!root.join("files/two").exists());
}

#[test]
fn partial_pipeline_recovery_keeps_confirmed_steps_and_does_not_continue_on_retry() {
    let tmp = workspace();
    let root = tmp.path();
    setup(root);
    fs::write(root.join("files/a.txt"), b"yes\nno\n").unwrap();
    let p = json!({"steps":[
        {"id":"line","op":"read","resource":"a.txt","lines":"1","return":"ref"},
        {"id":"keep","op":"write","resource":"one.txt","from_ref":"line"},
        {"id":"stop","op":"search","resource":"a.txt","contains":"missing","count":true,"expect_count":1},
        {"id":"later","op":"write","resource":"two.txt","from_ref":"line"}
    ]});
    let do_plan = || {
        pipe(
            root,
            &[
                "pipeline",
                "--stdin",
                "--root",
                "files",
                "--receipt-dir",
                "receipts",
                "--idempotency-key",
                "batch",
            ],
            p.to_string().as_bytes(),
        )
    };
    let first = decode(&do_plan(), 5);
    assert_eq!(first["committed"], json!(["keep"]));
    assert_eq!(first["failed"], "stop");
    let info = status(root, "batch", &["--check", "one.txt"], 0);
    assert_eq!(info["receipt"]["state"], "partial");
    assert_eq!(info["receipt"]["error"]["code"], "MATCH_COUNT");
    assert_eq!(info["receipt"]["committed"], json!(["keep"]));
    fs::write(root.join("files/a.txt"), b"yes\nmissing\n").unwrap();
    fs::remove_file(root.join("files/one.txt")).unwrap();
    let again = decode(&do_plan(), 5);
    assert_eq!(again["replayed"], true);
    assert_eq!(again["committed"], json!(["keep"]));
    assert!(!root.join("files/one.txt").exists() && !root.join("files/two.txt").exists());
    let file = journal_path(root);
    let bytes = fs::read(&file).unwrap();
    fs::write(&file, &bytes[..bytes.len() - 6]).unwrap();
    let interrupted = status(root, "batch", &[], 6);
    assert_eq!(interrupted["confirmed"], json!(["keep"]));
    assert_eq!(interrupted["state"], "unknown");
}

#[test]
fn reviewed_edit_replays_the_original_versions_without_replacing_the_backup() {
    let tmp = workspace();
    let root = tmp.path();
    setup(root);
    fs::write(root.join("files/a.txt"), b"one\ntwo\n").unwrap();
    let mut args = vec![
        "edit",
        "a.txt",
        "--old",
        "two",
        "--new",
        "three",
        "--backup",
        "before.txt",
    ];
    let mut dry = args.clone();
    dry.extend(["--root", "files", "--dry-run"]);
    let preview = run(root, &dry);
    args.extend(["--if-plan", preview["plan"].as_str().unwrap(), "--verify"]);
    let a = keyed(root, &args, "reviewed", 0);
    let b = keyed(root, &args, "reviewed", 0);
    assert_eq!(b["replayed"], true);
    assert_eq!(a["backup_version"], b["backup_version"]);
    assert_eq!(b["change_count"], 1);
    assert_eq!(b["change_count"], a["change_count"]);
    assert_eq!(b["verified"], true);
    assert_eq!(
        fs::read(root.join("files/before.txt")).unwrap(),
        b"one\ntwo\n"
    );
    assert_eq!(fs::read(root.join("files/a.txt")).unwrap(), b"one\nthree\n");
    let h = status(root, "reviewed", &["--check", "before.txt"], 0);
    assert_eq!(h["observed"]["state"], "version_matches");
}

#[test]
fn small_reply_does_not_replace_the_durable_source_conflict() {
    let tmp = workspace();
    let root = tmp.path();
    setup(root);
    fs::write(root.join("files/source"), "before\n").unwrap();
    let version = run(root, &["inspect", "source", "--root", "files"]);
    fs::write(root.join("files/source"), "after change\n").unwrap();
    let operation = [
        "write",
        "destination",
        "--from",
        "source",
        "--lines",
        "1",
        "--if-source-version",
        version["version"].as_str().unwrap(),
    ];
    // Enough for a claim and a small error, not the complete version conflict.
    let mut small = operation.to_vec();
    small.extend(["--max-bytes", "90"]);
    let first = keyed(root, &small, "copy", 2);
    assert!(first.to_string().len() < 90);
    let lookup = status(root, "copy", &[], 0);
    let receipt = &lookup["receipt"];
    assert_eq!(receipt["error"]["code"], "VERSION_CONFLICT", "{lookup}");
    assert_eq!(receipt["committed"], false);
    let again = keyed(root, &operation, "copy", 4);
    assert_eq!(again["replayed"], true);
    assert_eq!(again["error"]["code"], "VERSION_CONFLICT");
    assert_eq!(again["committed"], false);
    assert!(!root.join("files/destination").exists());

    // A real budget refusal remains a budget refusal.
    let too_large = ["write", "second", "--text", "ok", "--max-bytes", "90"];
    keyed(root, &too_large, "budget", 2);
    let budget = status(root, "budget", &[], 0);
    assert_eq!(budget["receipt"]["error"]["code"], "BUDGET_TOO_SMALL");
    assert_eq!(budget["receipt"]["committed"], false);
    assert!(!root.join("files/second").exists());
}

#[test]
fn trimmed_plan_refusal_keeps_the_step_id_for_status_and_replay() {
    let tmp = workspace();
    let root = tmp.path();
    setup(root);
    fs::write(root.join("files/source.csv"), "id\n1\n").unwrap();
    let id = "bad_record_selection_after_copy";
    let plan = json!({"steps":[
        {"id":"rows","op":"read","resource":"source.csv","rows":"1","return":"ref"},
        {"id":"copy","op":"write","resource":"new.csv","from_ref":"rows"},
        {"id":id,"op":"query","resource":"source.csv","count":true,"pointers":true}
    ]});
    fs::write(root.join("files/plan.json"), plan.to_string()).unwrap();
    let first = keyed(
        root,
        &["pipeline", "--file", "plan.json", "--max-bytes", "112"],
        "plan",
        2,
    );
    assert!(first.to_string().len() < 112);
    let lookup = status(root, "plan", &[], 0);
    let replay = keyed(root, &["pipeline", "--file", "plan.json"], "plan", 2);
    assert_eq!(replay["replayed"], true);
    for saved in [&lookup["receipt"], &replay] {
        assert_eq!(saved["error"]["code"], "INVALID_ARGUMENT");
        assert_eq!(saved["failed"], id);
        assert_eq!(saved["completed"], 0);
        assert_eq!(saved["committed"], json!([]));
    }
    assert!(!root.join("files/new.csv").exists());
}

#[test]
fn retry_can_change_output_caps_without_executing_again_or_hiding_prior_commit() {
    let tmp = workspace();
    let root = tmp.path();
    setup(root);
    let args = ["write", "one.txt", "--text", "x"];
    let never = cmd(root, &args)
        .args([
            "--root",
            "files",
            "--receipt-dir",
            "receipts",
            "--idempotency-key",
            "tiny",
            "--max-bytes",
            "2",
        ])
        .output()
        .unwrap();
    assert_eq!(never.status.code(), Some(2));
    assert!(never.stdout.len() <= 2 && !root.join("files/one.txt").exists());
    assert_eq!(fs::read_dir(root.join("receipts")).unwrap().count(), 0);
    let first = keyed(root, &args, "one", 0);
    let mut again = args.to_vec();
    again.extend(["--max-bytes", "120", "--max-tokens", "120"]);
    let small = keyed(root, &again, "one", 0);
    assert_eq!(small["replayed"], true);
    assert_eq!(small["committed"], true);
    assert!(small.to_string().len() < 120);
    again.truncate(args.len());
    again.extend(["--max-bytes", "16384"]);
    assert_eq!(keyed(root, &again, "one", 0)["version"], first["version"]);
    let minimal = cmd(root, &args)
        .args([
            "--root",
            "files",
            "--receipt-dir",
            "receipts",
            "--idempotency-key",
            "one",
            "--max-bytes",
            "2",
        ])
        .output()
        .unwrap();
    assert!(minimal.stdout.len() <= 2);
    assert_eq!(fs::read(root.join("files/one.txt")).unwrap(), b"x");
    assert_eq!(fs::read_dir(root.join("receipts")).unwrap().count(), 1);
}

#[test]
fn a_receipt_is_bound_to_the_claim_and_a_damaged_or_diverted_record_stays_uncertain() {
    let tmp = workspace();
    let root = tmp.path();
    setup(root);
    let create = ["write", "dest", "--text", "one"];
    keyed(root, &create, "first", 0);
    let a = journal_path(root);
    let record = fs::read(&a).unwrap();
    let second = ["write", "other", "--text", "two"];
    keyed(root, &second, "second", 0);
    let b = fs::read_dir(root.join("receipts"))
        .unwrap()
        .map(|r| r.unwrap().path())
        .find(|p| p != &a)
        .unwrap();
    let mut altered = record.clone();
    let i = altered.iter().position(|c| *c == b'\n').unwrap() + 6;
    altered[i] ^= 1;
    let mut trailing = record.clone();
    trailing.push(b'?');
    for bad in [
        altered,
        trailing,
        fs::read(b).unwrap(),
        vec![b' '; 128 * 1024 + 1],
    ] {
        fs::write(&a, bad).unwrap();
        let result = status(root, "first", &[], 6);
        assert_eq!(result["committed"], Value::Null);
        assert_eq!(result["state"], "unknown");
        assert_eq!(
            keyed(root, &create, "first", 6)["error"]["code"],
            "COMMIT_UNKNOWN"
        );
    }
    assert_eq!(fs::read(root.join("files/dest")).unwrap(), b"one");
}

#[test]
fn status_checks_the_exact_append_range_and_does_not_claim_whole_file_integrity() {
    let tmp = workspace();
    let root = tmp.path();
    setup(root);
    let log = root.join("files/log");
    fs::write(&log, b"head\n").unwrap();
    let version = run(root, &["--root", "files", "inspect", "log"]);
    let args = [
        "write",
        "log",
        "--mode",
        "append",
        "--strategy",
        "direct",
        "--text",
        "one\n",
        "--if-version",
        version["version"].as_str().unwrap(),
    ];
    keyed(root, &args, "one", 0);
    fs::write(&log, b"head\none\ntwo\n").unwrap();
    let obs = status(root, "one", &["--check", "log"], 0);
    assert_eq!(obs["observed"]["state"], "append_matches");
    assert_ne!(obs["observed"]["version"], obs["receipt"]["version"]);
    assert_eq!(obs["observed"]["same_file"], true);
    assert_eq!(obs["observed"]["size_bytes"], 13);
    assert_eq!(
        obs["observed"]["range"],
        json!({"start":5,"end":9,"available_bytes":4})
    );
    for (data, available) in [
        (&b"head\non"[..], 2),
        (b"head\n", 0),
        (b"he", 0),
        (b"head\nbad\n", 4),
    ] {
        fs::write(&log, data).unwrap();
        let seen = status(root, "one", &["--check", "log"], 0)["observed"].clone();
        assert_eq!(seen["state"], "different");
        assert_eq!(seen["same_file"], true);
        assert_eq!(seen["size_bytes"], data.len());
        assert_eq!(
            seen["range"],
            json!({"start":5,"end":9,"available_bytes":available})
        );
    }
    fs::rename(&log, root.join("files/rotated")).unwrap();
    fs::write(&log, b"head\none\n").unwrap();
    let rotated = status(root, "one", &["--check", "log"], 0)["observed"].clone();
    assert_eq!(rotated["state"], "different");
    assert_eq!(rotated["same_file"], false);
    assert!(rotated.get("range").is_none());
    assert_eq!(keyed(root, &args, "one", 0)["replayed"], true);
    assert_eq!(fs::read(&log).unwrap(), b"head\none\n");
}

#[test]
fn consumption_of_an_interrupted_key_is_independent_of_source_or_backup_availability() {
    let tmp = workspace();
    let root = tmp.path();
    setup(root);
    let p = root.join("files/src.txt");
    fs::write(&p, b"hello").unwrap();
    let args = ["write", "copy.txt", "--from", "src.txt"];
    let first = keyed(root, &args, "copy", 0);
    fs::remove_file(&p).unwrap();
    assert_eq!(keyed(root, &args, "copy", 0)["version"], first["version"]);
    let record = journal_path(root);
    let data = fs::read(&record).unwrap();
    let end = data.iter().position(|c| *c == b'\n').unwrap() + 1;
    fs::write(&record, &data[..end]).unwrap();
    let absent = status(root, "copy", &["--check", "copy.txt"], 6);
    assert_eq!(absent["observed"]["state"], "unavailable");
    assert_eq!(keyed(root, &args, "copy", 6)["state"], "unknown");
    assert_eq!(fs::read(root.join("files/copy.txt")).unwrap(), b"hello");
}

#[test]
fn committed_pipeline_versions_survive_a_missing_terminal_record() {
    let tmp = workspace();
    let root = tmp.path();
    setup(root);
    fs::write(root.join("files/private.txt"), b"private123\n").unwrap();
    let plan = json!({"steps":[
        {"id":"input","op":"read","resource":"private.txt","lines":"1","return":"ref"},
        {"id":"out","op":"write","resource":"private-out.txt","from_ref":"input"},
        {"id":"check","op":"diff","resource":"private-out.txt","from_ref":"input","expect_equal":true}
    ]});
    let out = pipe(
        root,
        &[
            "pipeline",
            "--stdin",
            "--root",
            "files",
            "--receipt-dir",
            "receipts",
            "--idempotency-key",
            "save",
        ],
        plan.to_string().as_bytes(),
    );
    decode(&out, 0);
    let version = run(root, &["--root", "files", "inspect", "private-out.txt"])["version"].clone();
    let record = journal_path(root);
    let data = fs::read(&record).unwrap();
    let raw = String::from_utf8_lossy(&data);
    assert!(!raw.contains("private"));
    let ok = status(root, "save", &[], 0);
    let input = run(root, &["--root", "files", "inspect", "private.txt"])["version"].clone();
    let facts = &ok["receipt"]["steps"]["out"];
    assert_eq!(facts["version"], version);
    assert_eq!(facts["source"], json!({"version": input}));
    assert_eq!(facts["matches"], 1);
    assert_eq!(facts["bytes_written"], 11);
    assert!(ok["receipt"]["steps"]["check"].is_null());
    let start = data[..data.len() - 1]
        .iter()
        .rposition(|b| *b == b'\n')
        .unwrap()
        + 1;
    fs::write(&record, &data[..start]).unwrap();
    let torn = status(root, "save", &["--check", "private-out.txt"], 6);
    assert_eq!(torn["state"], "unknown");
    assert_eq!(torn["confirmed"], json!(["out"]));
    assert_eq!(torn["steps"]["out"]["version"], version);
    assert_eq!(torn["steps"]["out"], *facts);
    assert_eq!(torn["observed"]["state"], "version_matches");
}

#[test]
fn no_op_or_refused_request_never_uses_check_to_disclose_an_unrelated_file() {
    let t = workspace();
    let root = t.path();
    setup(root);
    fs::write(root.join("files/a"), b"original").unwrap();
    let v = run(root, &["inspect", "a", "--root", "files"])["version"]
        .as_str()
        .unwrap()
        .to_string();
    let update = [
        "write",
        "a",
        "--mode",
        "replace",
        "--text",
        "original",
        "--if-version",
        &v,
    ];
    let no_op = keyed(root, &update, "same", 0);
    assert_eq!(no_op["committed"], false);
    assert_eq!(no_op["changed"], false);
    let result = status(root, "same", &["--check", "a"], 0);
    assert_eq!(result["receipt"]["version"], v);
    assert_eq!(result["observed"], json!({"state":"unavailable"}));
    let refused = ["write", "a", "--text", "invalid"];
    assert_eq!(
        keyed(root, &refused, "refused", 4)["error"]["code"],
        "EXISTS"
    );
    let failed = status(root, "refused", &["--check", "other"], 0);
    assert_eq!(failed["receipt"]["error"]["code"], "EXISTS");
    assert_eq!(failed["observed"], json!({"state":"unavailable"}));
    fs::remove_file(root.join("files/a")).unwrap();
    assert_eq!(keyed(root, &refused, "refused", 4)["replayed"], true);
    assert!(!root.join("files/a").exists());
}

#[test]
fn cached_plan_larger_than_the_retry_budget_is_known_and_never_implies_no_change() {
    let tmp = workspace();
    let root = tmp.path();
    setup(root);
    fs::write(root.join("files/in.txt"), b"data\n").unwrap();
    let mut steps =
        vec![json!({"id":"input","op":"read","resource":"in.txt","lines":"1","return":"ref"})];
    for n in 1..=9 {
        steps.push(json!({"id":format!("destination_number_{n}"),"op":"write","resource":format!("{n}.txt"),"from_ref":"input"}));
    }
    let plan = json!({"steps":steps}).to_string();
    let mut args = vec![
        "pipeline",
        "--stdin",
        "--root",
        "files",
        "--receipt-dir",
        "receipts",
        "--idempotency-key",
        "many",
    ];
    let result = decode(&pipe(root, &args, plan.as_bytes()), 0);
    assert_eq!(result["committed"].as_array().unwrap().len(), 9);
    fs::remove_file(root.join("files/1.txt")).unwrap();
    args.extend(["--max-bytes", "144"]);
    let out = pipe(root, &args, plan.as_bytes());
    assert!(out.stdout.len() <= 144);
    let small = decode(&out, 2);
    assert_eq!(small["error"]["code"], "BUDGET_TOO_SMALL");
    assert_eq!(small["replayed"], true);
    assert!(small.get("committed").is_none());
    assert!(!root.join("files/1.txt").exists());
    assert_eq!(
        status(root, "many", &[], 0)["receipt"]["committed"],
        result["committed"]
    );
}

#[test]
fn interrupted_prefix_can_be_reported_under_a_tight_cap_without_faking_an_empty_list() {
    let tmp = workspace();
    let root = tmp.path();
    setup(root);
    fs::write(root.join("files/source"), b"source\n").unwrap();
    let mut steps =
        vec![json!({"id":"source","op":"read","resource":"source","lines":"1","return":"ref"})];
    for n in 0..15 {
        steps.push(json!({"id":format!("approved_result_file_{n}"),"op":"write","resource":format!("out{n}"),"from_ref":"source"}));
    }
    let p = json!({"steps":steps}).to_string();
    let out = pipe(
        root,
        &[
            "pipeline",
            "--stdin",
            "--root",
            "files",
            "--receipt-dir",
            "receipts",
            "--idempotency-key",
            "all",
        ],
        p.as_bytes(),
    );
    assert_eq!(decode(&out, 0)["committed"].as_array().unwrap().len(), 15);
    let file = journal_path(root);
    let raw = fs::read(&file).unwrap();
    fs::write(&file, &raw[..raw.len() - 3]).unwrap();
    let brief = status(root, "all", &["--max-bytes", "128"], 6);
    assert_eq!(brief["error"]["code"], "COMMIT_UNKNOWN");
    assert_eq!(brief["state"], "unknown");
    assert!(brief.get("confirmed").is_none());
    assert_eq!(brief["confirmed_count"], 15);
    assert!(brief.to_string().len() < 128);
    let full = status(root, "all", &[], 6);
    assert_eq!(full["confirmed"].as_array().unwrap().len(), 15);
    assert_eq!(full["steps"].as_object().unwrap().len(), 15);
}

#[test]
fn lost_export_preserves_counts_and_source_version_without_copying_selected_values() {
    let tmp = workspace();
    let root = tmp.path();
    setup(root);
    let src = root.join("files/hidden-source.csv");
    fs::write(
        &src,
        b"job,status,code\r\nhidden-customer,failed,hidden-value\r\nother,ok,200\r\n",
    )
    .unwrap();
    let args = [
        "write",
        "hidden-report.csv",
        "--from",
        "hidden-source.csv",
        "--where",
        "status=failed",
        "--expect-matches",
        "1",
        "--report-fields",
        "job,code",
    ];
    let first = keyed(root, &args, "cut-42", 0);
    assert_eq!(first["matches"], 1);
    assert_eq!(first["value"]["code"], "hidden-value");
    assert!(first["source"]["version"].is_string());
    fs::remove_file(src).unwrap();
    let retry = keyed(root, &args, "cut-42", 0);
    assert_eq!(retry["replayed"], true);
    let known = status(root, "cut-42", &["--check", "hidden-report.csv"], 0);
    assert_eq!(known["observed"]["state"], "version_matches");
    for facts in [&retry, &known["receipt"]] {
        assert_eq!(
            facts["source"],
            json!({"version":first["source"]["version"]})
        );
        assert_eq!(facts["matches"], 1);
        assert!(facts.get("value").is_none());
        assert!(facts.get("at").is_none());
        assert!(!facts.to_string().contains("hidden-"));
    }
    let journal = fs::read_to_string(journal_path(root)).unwrap();
    assert!(!journal.contains("hidden-"));
    assert!(!journal.contains("cut-42"));
}

#[test]
fn tiny_retry_does_not_hide_a_prior_partial_or_uncertain_exit() {
    let tmp = workspace();
    let root = tmp.path();
    setup(root);
    fs::write(root.join("files/a.txt"), b"first\n").unwrap();
    let p = json!({"steps":[
        {"id":"line","op":"read","resource":"a.txt","lines":"1","return":"ref"},
        {"id":"published","op":"write","resource":"pub.txt","from_ref":"line"},
        {"id":"failed","op":"search","resource":"a.txt","contains":"missing","count":true,"expect_count":1}
    ]}).to_string();
    let run = |key: &str, extra: &[&str]| {
        let mut args = vec![
            "pipeline",
            "--stdin",
            "--root",
            "files",
            "--receipt-dir",
            "receipts",
            "--idempotency-key",
            key,
        ];
        args.extend_from_slice(extra);
        pipe(root, &args, p.as_bytes())
    };
    let limit = ["--max-bytes", "84"];
    assert_eq!(run("no-claim", &limit).status.code(), Some(2));
    assert!(fs::read_dir(root.join("receipts"))
        .unwrap()
        .next()
        .is_none());
    let first = decode(&run("issued", &[]), 5);
    assert_eq!(first["committed"], json!(["published"]));
    let file = journal_path(root);
    let bytes = fs::read(&file).unwrap();
    fs::remove_file(root.join("files/pub.txt")).unwrap();
    let retry = run("issued", &limit);
    assert!(retry.stdout.len() <= 84);
    let partial = decode(&retry, 5);
    assert_eq!(partial["state"], "partial");
    assert_eq!(partial["replayed"], true);
    assert_eq!(run("issued", &["--max-tokens", "1"]).status.code(), Some(5));
    fs::write(&file, &bytes[..bytes.len() - 1]).unwrap();
    let unknown = run("issued", &limit);
    assert!(unknown.stdout.len() <= 84);
    let uncertain = decode(&unknown, 6);
    assert_eq!(uncertain["state"], "unknown");
    assert_eq!(uncertain["committed"], Value::Null);
    assert_eq!(run("issued", &["--max-tokens", "1"]).status.code(), Some(6));
    assert!(!root.join("files/pub.txt").exists());
    assert_eq!(fs::read(file).unwrap(), &bytes[..bytes.len() - 1]);
}

#[test]
fn group_commit_has_one_replayable_receipt_and_review_cannot_consume_a_key() {
    let d = workspace();
    let root = d.path();
    setup(root);
    for f in ["a", "b"] {
        fs::write(root.join("files").join(f), "1").unwrap();
    }
    let steps = json!({"steps":[{"id":"a","op":"edit","resource":"a","old":"1","new":"2"},{"id":"b","op":"edit","resource":"b","old":"1","new":"2"}]});
    fs::write(root.join("files/fix.json"), steps.to_string()).unwrap();
    let preview = ["pipeline", "--file", "fix.json", "--dry-run"];
    let p = run(root, &[&preview[..], &["--root", "files"]].concat());
    let key = "both-approved";
    assert_eq!(
        keyed(root, &preview, key, 2)["error"]["code"],
        "INVALID_ARGUMENT"
    );
    assert_eq!(fs::read_dir(root.join("receipts")).unwrap().count(), 0);
    let apply = [
        "pipeline",
        "--file",
        "fix.json",
        "--if-plan",
        p["plan"].as_str().unwrap(),
    ];
    let c = keyed(root, &apply, key, 0);
    assert_eq!(c["committed"], json!(["a", "b"]));
    fs::write(root.join("files/b"), "external").unwrap();
    let replay = keyed(root, &apply, key, 0);
    assert_eq!(replay["replayed"], true);
    assert_eq!(replay["committed"], json!(["a", "b"]));
    assert_eq!(
        fs::read_to_string(root.join("files/b")).unwrap(),
        "external"
    );
}

#[test]
fn literal_prefix_recovery_preserves_text_interpretation_without_content() {
    let tmp = workspace();
    let root = tmp.path();
    setup(root);
    let args = [
        "write",
        "legacy.txt",
        "--encoding",
        "gbk",
        "--text",
        "锘考-private",
    ];
    let p = keyed(root, &args, "text", 0);
    let info = status(root, "text", &["--check", "legacy.txt"], 0);
    let retry = keyed(root, &args, "text", 0);
    for r in [&p, &info["receipt"], &retry] {
        assert_eq!(r["bom_as_data"], true, "{r}");
        assert_eq!(r["encoding"], "gbk");
    }
    let journal = fs::read_to_string(journal_path(root)).unwrap();
    assert!(!journal.contains("private") && !journal.contains("legacy.txt"));
}

#[test]
fn only_an_append_to_an_empty_file_supplies_the_entire_output_encoding() {
    let dir = workspace();
    let root = dir.path();
    setup(root);
    // The GBK bytes for the first two characters happen to start with a UTF-8 marker.
    let bytes = b"skip\r\n\xef\xbb\xbf\xbc-OK\r\n";
    fs::write(root.join("files/source"), bytes).unwrap();
    for (target, before) in [("empty", &b""[..]), ("mixed", &b"other\n"[..])] {
        let file = root.join("files").join(target);
        fs::write(&file, before).unwrap();
        let args = [
            "write",
            target,
            "--mode",
            "append",
            "--from",
            "source",
            "--lines",
            "2",
            "--encoding",
            "gbk",
        ];
        let mut review = args.to_vec();
        review.extend(["--root", "files", "--dry-run"]);
        let pre = run(root, &review);
        let mut commit = args.to_vec();
        commit.extend(["--if-plan", pre["plan"].as_str().unwrap()]);
        let sent = keyed(root, &commit, target, 0);
        assert_eq!(sent["source"]["encoding"], "gbk");
        let retry = keyed(root, &commit, target, 0);
        let status = status(root, target, &["--check", target], 0);
        assert_eq!(retry["replayed"], true);
        assert_eq!(status["observed"]["state"], "version_matches");
        assert_eq!(fs::read(&file).unwrap(), [before, &bytes[6..]].concat());
        for facts in [&status["receipt"], &retry] {
            if before.is_empty() {
                assert_eq!(facts["encoding"], "gbk", "{facts}");
                assert_eq!(facts["bom_as_data"], true);
            } else {
                assert!(facts.get("encoding").is_none() && facts.get("bom_as_data").is_none());
            }
        }
    }
}
