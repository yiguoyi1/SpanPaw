mod common;

use common::*;
use serde_json::{json, Value};
use std::{fs, path::Path};

fn fail(root: &Path, args: &[&str], exit: i32) -> Value {
    let v = decode(&pipe(root, args, b""), exit);
    assert_eq!(v["committed"], false, "{v}");
    v
}

#[test]
fn pair_flags_use_one_original_and_the_same_plan_as_edits() {
    let dir = workspace();
    let root = dir.path();
    let original = "\u{feff}文档 0.8\r\nmiddle 0.9\r\nend";
    fs::write(root.join("guide"), original).unwrap();
    let pairs = [
        "edit",
        "guide",
        "--replace",
        "文档 0.8",
        "middle 0.9",
        "--replace",
        "middle 0.9",
        "其他",
        "--replace",
        "end",
        "",
    ];
    let preview = run(
        root,
        &[&pairs[..], &["--dry-run", "--show-changes"]].concat(),
    );
    assert_eq!(preview["change_count"], 3);
    assert_eq!(preview["committed"], false);
    assert_eq!(fs::read(root.join("guide")).unwrap(), original.as_bytes());
    let full = run(
        root,
        &[
            "edit",
            "guide",
            "--dry-run",
            "--edits",
            r#"[{"old":"文档 0.8","new":"middle 0.9"},{"old":"middle 0.9","new":"其他"},{"old":"end","new":""}]"#,
        ],
    );
    assert_eq!(preview["plan"], full["plan"]);
    let plan = preview["plan"].as_str().unwrap();
    let saved = run(
        root,
        &[&pairs[..], &["--if-plan", plan, "--verify"]].concat(),
    );
    assert_eq!(saved["verified"], true);
    assert_eq!(saved["committed"], true);
    assert_eq!(
        fs::read(root.join("guide")).unwrap(),
        "\u{feff}middle 0.9\r\n其他\r\n".as_bytes()
    );
    assert_eq!(
        run(root, &["inspect", "guide"])["version"],
        saved["version"]
    );
}

#[test]
fn mismatch_identifies_the_input_position_without_echoing_text() {
    let dir = workspace();
    let root = dir.path();
    fs::write(root.join("a"), "secret secret one").unwrap();
    for word in ["missing", "secret"] {
        for opt in [
            vec!["--replace", "one", "1", "--replace", word, "sensitive"],
            vec![
                "--edits",
                if word == "missing" {
                    r#"[{"old":"one","new":"1"},{"old":"missing","new":"sensitive"}]"#
                } else {
                    r#"[{"old":"one","new":"1"},{"old":"secret","new":"sensitive"}]"#
                },
            ],
        ] {
            let r = fail(
                root,
                &[&["edit", "a", "--dry-run"], opt.as_slice()].concat(),
                4,
            );
            assert_eq!(r["error"]["code"], "MATCH_COUNT");
            assert_eq!(r["error"]["edit_index"], 2);
            assert!(!r.to_string().contains("secret") && !r.to_string().contains("sensitive"));
        }
    }
}

#[test]
fn invalid_pairs_and_missing_values_never_start_a_write() {
    let dir = workspace();
    let root = dir.path();
    fs::write(root.join("a"), "one two").unwrap();
    let version = run(root, &["inspect", "a"])["version"]
        .as_str()
        .unwrap()
        .to_owned();
    for tail in [
        &["--replace", "one", "--dry-run"][..],
        &["--replace", "", "other"],
        &[
            "--replace",
            "one",
            "a",
            "--edits",
            r#"[{"old":"two","new":"b"}]"#,
        ],
        &["--replace", "one", "a", "--old", "two", "--new", "b"],
        &["--replace", "one", "a", "--expect-matches", "2"],
        &["--replace", "one", "a", "--lines", "1", "--text", "b"],
        &["--replace", "one", "a", "--replace", "one two", "b"],
    ] {
        let opts = [&["edit", "a", "--if-version", &version][..], tail].concat();
        let out = pipe(root, &opts, b"");
        assert!(!out.status.success(), "{tail:?}");
        assert_eq!(fs::read_to_string(root.join("a")).unwrap(), "one two");
    }
}

#[test]
fn verification_needs_a_reviewed_plan_and_a_sufficient_receipt_budget() {
    let dir = workspace();
    let root = dir.path();
    fs::write(root.join("a"), "one two").unwrap();
    let args = &["edit", "a", "--old", "one", "--new", "1", "--backup", "old"][..];
    let p = run(root, &[args, &["--dry-run"]].concat());
    let plan = p["plan"].as_str().unwrap();
    let version = p["previous_version"].as_str().unwrap();
    for extra in [
        &["--dry-run", "--verify"][..],
        &["--if-version", version, "--verify"],
        &["--if-plan", plan, "--verify", "--max-bytes", "155"],
    ] {
        fail(root, &[args, extra].concat(), 2);
        assert!(!root.join("old").exists());
        assert_eq!(fs::read(root.join("a")).unwrap(), b"one two");
    }
    let opts = [args, &["--if-plan", plan, "--verify"]].concat();
    let c = run(root, &opts);
    assert_eq!(c["verified"], true);
    assert_eq!(c["committed"], true);
    assert_eq!(fs::read(root.join("a")).unwrap(), b"1 two");
    assert_eq!(fs::read(root.join("old")).unwrap(), b"one two");
    assert!(c["backup_version"].is_string());
}

#[test]
fn verified_copy_and_noop_distinguish_readback_from_commit() {
    let dir = workspace();
    let root = dir.path();
    fs::write(root.join("a"), "value").unwrap();
    for extra in [&[][..], &["--output", "copy"]] {
        let args = [
            &["edit", "a", "--old", "value", "--new", "value"][..],
            extra,
        ]
        .concat();
        let p = run(root, &[args.as_slice(), &["--dry-run"]].concat());
        assert!(p.get("verified").is_none());
        let plan = p["plan"].as_str().unwrap();
        let c = run(
            root,
            &[args.as_slice(), &["--if-plan", plan, "--verify"]].concat(),
        );
        assert_eq!(c["committed"], !extra.is_empty());
        assert_eq!(c["verified"], true);
    }
    assert_eq!(fs::read(root.join("a")).unwrap(), b"value");
    assert_eq!(fs::read(root.join("copy")).unwrap(), b"value");
}

fn session(p: &Path, calls: &[Value]) -> Vec<Value> {
    let mut frames = vec![
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"tests","version":"1"}}}),
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
    ];
    for (i, args) in calls.iter().enumerate() {
        frames.push(json!({"jsonrpc":"2.0","id":i+2,"method":"tools/call","params":{"name":"io_edit","arguments":args}}));
    }
    let body = frames.iter().map(|v| format!("{v}\n")).collect::<String>();
    let out = pipe(
        p,
        &[
            "mcp",
            "--root",
            ".",
            "--tools",
            "edit",
            "--write-root",
            "out",
            "--allow-edit",
            "--structured-only",
        ],
        body.as_bytes(),
    );
    assert!(out.status.success(), "{out:?}");
    let replies = std::str::from_utf8(&out.stdout)
        .unwrap()
        .lines()
        .skip(1)
        .map(|line| {
            let mut frame: Value = serde_json::from_str(line).unwrap();
            let data = frame["result"]["structuredContent"].take();
            assert!(data.is_object(), "{frame}");
            data
        })
        .collect::<Vec<_>>();
    assert_eq!(replies.len(), calls.len());
    replies
}

#[test]
fn reuse_is_opt_in_path_bound_single_use_and_scoped_to_one_session() {
    let dir = workspace();
    let p = dir.path();
    fs::create_dir(p.join("out")).unwrap();
    fs::write(p.join("out/a"), "one\ntwo\n").unwrap();
    fs::write(p.join("out/b"), "one\ntwo\n").unwrap();
    let plan = run(
        p,
        &[
            "edit",
            "out/a",
            "--edits",
            r#"[{"old":"one","new":"1"},{"old":"two","new":"2"}]"#,
            "--dry-run",
        ],
    )["plan"]
        .clone();
    let preview = json!({"resource":"out/a","replace":[["one","1"],["two","2"]],"dry_run":true,"show_changes":true,"reuse":true});
    let commit = json!({"resource":"out/a","if_plan":plan,"reuse":true,"verify":true});
    let mut plain = preview.clone();
    plain.as_object_mut().unwrap().remove("reuse");
    let first = session(p, &[plain, commit.clone(), preview.clone()]);
    assert_eq!(first[0]["plan"], plan);
    assert_eq!(first[1]["error"]["code"], "PLAN_EXPIRED");
    assert_eq!(first[2]["plan"], plan);
    let r = session(
        p,
        &[
            commit.clone(),
            preview,
            json!({"resource":"out/b","if_plan":plan,"reuse":true}),
            json!({"resource":"out/a","if_plan":plan,"reuse":true,"new":"oops"}),
            json!({"resource":"out/a","if_plan":plan,"reuse":true,"output":"out/bad"}),
            json!({"resource":"out/a","if_plan":plan,"reuse":true,"backup":"out/bad"}),
            json!({"resource":"out/a","if_plan":plan}),
            commit.clone(),
            commit,
        ],
    );
    assert_eq!(r[0]["error"]["code"], "PLAN_EXPIRED");
    assert_eq!(r[1]["plan"], plan);
    for failure in &r[2..7] {
        assert_eq!(failure["committed"], false, "{failure}");
        assert!(failure["error"]["code"].is_string(), "{failure}");
    }
    assert_eq!(r[7]["verified"], true, "{}", r[7]);
    assert_eq!(r[7]["committed"], true);
    assert_eq!(r[8]["error"]["code"], "PLAN_EXPIRED");
    assert_eq!(fs::read(p.join("out/a")).unwrap(), b"1\n2\n");
    assert_eq!(fs::read(p.join("out/b")).unwrap(), b"one\ntwo\n");
    assert!(!p.join("out/bad").exists());
}

#[test]
fn reuse_keeps_the_reviewed_copy_target_and_guards() {
    let dir = workspace();
    let p = dir.path();
    fs::create_dir(p.join("out")).unwrap();
    fs::write(p.join("src"), "one").unwrap();
    let plan = run(
        p,
        &[
            "edit",
            "src",
            "--old",
            "one",
            "--new",
            "new",
            "--output",
            "out/b",
            "--dry-run",
        ],
    )["plan"]
        .clone();
    let results = session(
        p,
        &[
            json!({"resource":"src","old":"one","new":"new","output":"out/b","dry_run":true,"reuse":true,"expect_bytes":3}),
            json!({"resource":"src","if_plan":plan,"reuse":true}),
            json!({"resource":"src","output":"out/b","if_plan":plan,"reuse":true,"expect_bytes":4}),
            json!({"resource":"src","output":"out/b","if_plan":plan,"reuse":true,"verify":true}),
        ],
    );
    assert_eq!(results[0]["plan"], plan);
    assert_eq!(results[1]["committed"], false);
    assert_eq!(results[2]["committed"], false);
    assert_eq!(results[3]["verified"], true, "{}", results[3]);
    assert_eq!(fs::read(p.join("src")).unwrap(), b"one");
    assert_eq!(fs::read(p.join("out/b")).unwrap(), b"new");
}

#[test]
fn bad_pairs_are_rejected_before_publication() {
    let dir = workspace();
    let p = dir.path();
    fs::create_dir(p.join("out")).unwrap();
    fs::write(p.join("out/a"), "one").unwrap();
    let mut calls = vec![];
    for bad in [
        json!([]),
        json!([["one"]]),
        json!([["one", true]]),
        json!([["", "x"]]),
        json!([["a", "b", 3]]),
        json!(vec![["one", "1"]; 65]),
    ] {
        calls.push(json!({"resource":"out/a","replace":bad,"dry_run":true,"reuse":true}));
    }
    calls.extend([
        json!({"resource":"out/a","dry_run":true,"replace":[["one","a".repeat(65536)]]}),
        json!({"resource":"out/a","replace":[["one","2"]],"reuse":true}),
        json!({"resource":"out/a","replace":[["one","2"]],"reuse":"yes","dry_run":true}),
        json!({"resource":"out/a","replace":[["one","2"]],"reuse":true,"dry_run":true,"if_plan":"x"}),
    ]);
    for r in session(p, &calls) {
        assert_eq!(r["committed"], false, "{r}");
        assert!(r["error"]["code"].is_string(), "{r}");
    }
    assert_eq!(fs::read(p.join("out/a")).unwrap(), b"one");
}

#[test]
fn compact_preview_retains_every_span_guard_and_omission_count() {
    let dir = workspace();
    let root = dir.path();
    fs::create_dir(root.join("out")).unwrap();
    fs::write(root.join("out/a"), "a b c d e f g h i j").unwrap();
    let spec: Vec<_> = ('a'..='j').map(|c| json!({"old":c,"new":"字"})).collect();
    let body = serde_json::to_string(&spec).unwrap();
    let core = &["edit", "out/a", "--edits", &body, "--backup", "out/backup"][..];
    let report = run(root, &[core, &["--dry-run"]].concat());
    let plan = report["plan"].as_str().unwrap();
    let preview = run(root, &[core, &["--dry-run", "--compact"]].concat());
    assert_eq!(report["plan"], preview["plan"]);
    assert!(preview.to_string().len() < report.to_string().len());
    assert_eq!(preview["spans"][0], json!([0, 1, 3]));
    assert_eq!(preview["spans"][7], json!([14, 15, 3]));
    assert_eq!(preview["changes_omitted"], 2);
    assert_eq!(preview["change_count"], 10);
    assert_eq!(preview["committed"], false);
    assert_eq!(preview["planned_backup"], "out/backup");
    assert!(preview["previous_version"].is_string());
    let cap = (preview.to_string().len() - 10).to_string();
    let smaller = run(
        root,
        &[core, &["--dry-run", "--compact", "--max-bytes", &cap]].concat(),
    );
    let shown = smaller["spans"].as_array().unwrap().len();
    assert!(shown < 8);
    assert_eq!(
        shown + smaller["changes_omitted"].as_u64().unwrap() as usize,
        10
    );
    let snippets = run(
        root,
        &[core, &["--dry-run", "--compact", "--show-changes"]].concat(),
    );
    assert_eq!(snippets["changes"][0]["before"], "a");
    assert_eq!(snippets["changes"][0]["after"], "字");
    assert!(snippets.get("spans").is_none());
    let saved = run(
        root,
        &[core, &["--if-plan", plan, "--compact", "--verify"]].concat(),
    );
    assert_eq!(saved["committed"], true);
    assert_eq!(saved["verified"], true);
    assert!(saved["backup_version"].is_string() && saved["version"].is_string());
    assert_eq!(saved["backup"], "out/backup");
    assert_eq!(
        fs::read_to_string(root.join("out/a")).unwrap(),
        ["字"; 10].join(" ")
    );
}

#[test]
fn compact_reuse_never_drops_output_or_logical_positions() {
    let dir = workspace();
    let p = dir.path();
    fs::create_dir(p.join("out")).unwrap();
    fs::write(p.join("jobs.csv"), "id,code\n1,failed\n").unwrap();
    let plan = run(
        p,
        &[
            "edit",
            "jobs.csv",
            "--where",
            "id=1",
            "--field",
            "code",
            "--text",
            "ok",
            "--dry-run",
            "--output",
            "out/jobs.csv",
        ],
    );
    let r = session(
        p,
        &[
            json!({"resource":"jobs.csv","where":["id=1"],"field":"code","text":"ok",
            "dry_run":true,"output":"out/jobs.csv","reuse":true,"compact":true}),
            json!({"resource":"jobs.csv","output":"out/jobs.csv","if_plan":plan["plan"],"verify":true,"reuse":true}),
        ],
    );
    assert_eq!(r[0]["changes"][0]["row"], 1, "{}", r[0]);
    assert_eq!(r[0]["changes"][0]["start"], 10);
    for result in &r {
        assert_eq!(result["resource"], "out/jobs.csv");
        assert_eq!(result["source"]["resource"], "jobs.csv");
        assert!(result["source"]["version"].is_string());
    }
    assert_eq!(r[1]["verified"], true);
    assert_eq!(
        fs::read(p.join("out/jobs.csv")).unwrap(),
        b"id,code\n1,ok\n"
    );
}

#[test]
fn many_literals_cross_blocks_and_reject_duplicate_prefix_and_repeated_matches() {
    let w = workspace();
    let root = w.path();
    let mut original = "x".repeat(1024 * 1024);
    let mut expected = original.clone();
    let mut edits = Vec::new();
    for i in 0..64 {
        let old = format!("词条🌐{i:02}界");
        let new = format!("替换🦀{i:02}行");
        let at = 16 * 1024 * (i + 1) - if i == 63 { 64 } else { 5 };
        let range = at..at + old.len();
        original.replace_range(range.clone(), &old);
        expected.replace_range(range, &new);
        edits.push(json!({"old":old,"new":new}));
    }
    let file = root.join("many");
    fs::write(&file, original.as_bytes()).unwrap();
    let preview = |edits: &[Value], code: i32| {
        let out = pipe(
            root,
            &["edit", "many", "--edits", "-", "--dry-run", "--compact"],
            &serde_json::to_vec(edits).unwrap(),
        );
        decode(&out, code)
    };
    let ready = preview(&edits, 0);
    assert_eq!(ready["change_count"], 64);
    for overlap in ["词条🌐00界", "词条🌐00", "🌐00界"] {
        let mut ambiguous = edits.clone();
        ambiguous[63]["old"] = overlap.into();
        assert_eq!(preview(&ambiguous, 4)["error"]["code"], "OVERLAP");
    }
    let mut repeated = edits.clone();
    repeated[57]["old"] = "词条🌐".into();
    let bad = preview(&repeated, 4);
    assert_eq!(bad["error"]["code"], "MATCH_COUNT");
    assert_eq!(bad["error"]["edit_index"], 58);
    assert_eq!(fs::read(&file).unwrap(), original.as_bytes());
    let out = pipe(
        root,
        &[
            "edit",
            "many",
            "--edits",
            "-",
            "--if-plan",
            ready["plan"].as_str().unwrap(),
            "--verify",
        ],
        &serde_json::to_vec(&edits).unwrap(),
    );
    assert_eq!(decode(&out, 0)["verified"], true);
    assert_eq!(fs::read(&file).unwrap(), expected.as_bytes());
}
