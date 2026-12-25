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

#[test]
fn line_scopes_count_only_complete_hits_in_original_lines() {
    let dir = workspace();
    let root = dir.path();
    let path = root.join("conf");
    let before = "\u{feff}port=80\r\nport=80 旧80\nport=80\r\nport=80";
    fs::write(&path, before).unwrap();
    let single = [
        "edit",
        "conf",
        "--lines",
        "2",
        "--old",
        "80",
        "--new",
        "81",
        "--expect-matches",
        "2",
    ];
    let p = run(
        root,
        &[&single[..], &["--dry-run", "--show-changes"]].concat(),
    );
    assert_eq!(p["change_count"], 2);
    assert_eq!(fs::read(&path).unwrap(), before.as_bytes());
    let batch = json!([
        {"lines":"2","old":"80","new":"81","expect_matches":2},
        {"lines":"3-4","old":"80\r\nport","new":"82\r\nport"},
        {"lines":"4","old":"80","new":"83"},
        {"lines":"1","old":"port","new":"端口"}
    ])
    .to_string();
    let args = ["edit", "conf", "--edits", batch.as_str()];
    let p = run(root, &[&args[..], &["--dry-run"]].concat());
    assert_eq!(p["change_count"], 5);
    let out = run(
        root,
        &[
            &args[..],
            &["--if-plan", p["plan"].as_str().unwrap(), "--verify"],
        ]
        .concat(),
    );
    assert_eq!(out["verified"], true);
    assert_eq!(
        fs::read(&path).unwrap(),
        "\u{feff}端口=80\r\nport=81 旧81\nport=82\r\nport=83".as_bytes()
    );
}

#[test]
fn scoped_pair_shorthand_matches_the_explicit_batch_across_blocks() {
    let dir = workspace();
    let root = dir.path();
    for wide in [true, false] {
        let encode = |s: &str| {
            if wide {
                s.encode_utf16()
                    .flat_map(u16::to_le_bytes)
                    .collect::<Vec<_>>()
            } else {
                s.as_bytes().to_vec()
            }
        };
        let prefix = format!(
            "\u{feff}abc xy\r\n{}",
            "z".repeat((if wide { 131072 } else { 262144 }) - 9)
        );
        let before = format!("{prefix}abc xy\nabc xy");
        fs::write(root.join("f"), encode(&before)).unwrap();
        let args = [
            "edit",
            "f",
            "--lines",
            "2",
            "--replace",
            "abc",
            "xy",
            "--replace",
            "xy",
            "🙂",
        ];
        let p = run(root, &[&args[..], &["--dry-run"]].concat());
        let long = run(
            root,
            &[
                "edit",
                "f",
                "--dry-run",
                "--edits",
                r#"[{"lines":"2","old":"abc","new":"xy"},{"lines":"2","old":"xy","new":"🙂"}]"#,
            ],
        );
        assert_eq!(p["plan"], long["plan"]);
        run(
            root,
            &[
                &args[..],
                &["--if-plan", p["plan"].as_str().unwrap(), "--verify"],
            ]
            .concat(),
        );
        assert_eq!(
            fs::read(root.join("f")).unwrap(),
            encode(&format!("{prefix}xy 🙂\nabc xy"))
        );
    }
}

#[test]
fn scoped_edits_reject_missing_lines_cross_boundary_hits_and_overlap_without_writes() {
    let dir = workspace();
    let root = dir.path();
    let before = "alpha\nalpha\nomega\n";
    fs::write(root.join("a"), before).unwrap();
    let v = run(root, &["inspect", "a"])["version"]
        .as_str()
        .unwrap()
        .to_owned();
    for (step, code, exit) in [
        (
            json!({"lines":"3-4","old":"omega","new":"x"}),
            "INVALID_ARGUMENT",
            2,
        ),
        (
            json!({"lines":"2","old":"alpha\nomega","new":"x"}),
            "MATCH_COUNT",
            4,
        ),
        (json!({"lines":"2-3","old":"omega","new":"x"}), "OVERLAP", 4),
        (
            json!({"lines":"1-2","old":"alpha","new":"x"}),
            "MATCH_COUNT",
            4,
        ),
        (
            json!({"lines":"0","old":"x","new":"y"}),
            "INVALID_ARGUMENT",
            2,
        ),
    ] {
        let batch = json!([{"lines":"3","old":"omega","new":"y"},step]).to_string();
        let result = fail(
            root,
            &[
                "edit",
                "a",
                "--edits",
                &batch,
                "--if-version",
                &v,
                "--backup",
                "saved",
            ],
            exit,
        );
        assert_eq!(result["error"]["code"], code, "{result}");
        if code != "OVERLAP" {
            assert_eq!(result["error"]["edit_index"], 2, "{result}");
        }
        assert_eq!(fs::read_to_string(root.join("a")).unwrap(), before);
        assert!(!root.join("saved").exists());
    }
}

#[test]
fn all_matches_counts_occurrences_inside_selected_lines_and_requires_review() {
    let d = workspace();
    let r = d.path();
    let path = r.join("flags");
    let original = "v1 v1\rv1\nv1 v1 v2\nv1 v2\r\nv1";
    fs::write(&path, original).unwrap();
    let args = &[
        "edit",
        "flags",
        "--lines",
        "2-3",
        "--all-matches",
        "--replace",
        "v1",
        "v2",
        "--replace",
        "v2",
        "v3",
    ][..];
    let preview = run(r, &[args, &["--dry-run", "--show-changes"]].concat());
    assert_eq!(preview["change_count"], 5);
    let ver = preview["previous_version"].as_str().unwrap();
    let opts = [args, &["--if-version", ver]].concat();
    assert_eq!(fail(r, &opts, 2)["error"]["code"], "INVALID_ARGUMENT");
    assert_eq!(fs::read_to_string(&path).unwrap(), original);
    let result = run(
        r,
        &[
            args,
            &["--if-plan", preview["plan"].as_str().unwrap(), "--verify"],
        ]
        .concat(),
    );
    assert_eq!(result["change_count"], 5);
    assert_eq!(result["verified"], true);
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "v1 v1\rv1\nv2 v2 v3\nv2 v3\r\nv1"
    );
}

#[test]
fn all_literal_matches_keep_zero_overlap_guard_and_total_range_limit() {
    let d = workspace();
    let r = d.path();
    for (body, term, exit, code) in [
        ("xxx".to_string(), "xx", 4, "OVERLAP"),
        ("xxx".to_string(), "none", 4, "MATCH_COUNT"),
        ("z".repeat(4097), "z", 3, "INPUT_LIMIT"),
    ] {
        fs::write(r.join("a"), &body).unwrap();
        let out = fail(
            r,
            &[
                "edit",
                "a",
                "--old",
                term,
                "--new",
                "y",
                "--all-matches",
                "--dry-run",
            ],
            exit,
        );
        assert_eq!(out["error"]["code"], code);
        assert_eq!(fs::read_to_string(r.join("a")).unwrap(), body);
    }
    fs::write(r.join("a"), "xx").unwrap();
    let old = &["edit", "a", "--old", "x", "--new", "z", "--dry-run"][..];
    assert_eq!(fail(r, old, 4)["error"]["code"], "MATCH_COUNT");
    let multi = run(r, &[old, &["--all-matches"]].concat());
    assert_eq!(multi["change_count"], 2);
    for opts in [
        &["--old", "x", "--new", "z", "--expect-matches", "2"][..],
        &["--lines", "1", "--delete"],
        &["--bytes", "0:1", "--text", "f"],
        &["--edits", r#"[{"old":"x","new":"y"}]"#],
        &[
            "--old",
            "x",
            "--new",
            "z",
            "--paragraphs",
            "1",
            "--as",
            "docx",
        ],
    ] {
        let bad = [&["edit", "a", "--all-matches", "--dry-run"][..], opts].concat();
        assert!(!cmd(r, &bad).output().unwrap().status.success(), "{opts:?}");
    }
    let p = fail(
        r,
        &[
            "edit",
            "a",
            "--replace",
            "x",
            "X",
            "--replace",
            "missing",
            "M",
            "--all-matches",
            "--dry-run",
        ],
        4,
    );
    assert_eq!(p["error"]["edit_index"], 2);
}

#[test]
fn ambiguous_literal_suggests_narrowing_the_original_lines_without_revealing_content() {
    let d = workspace();
    fs::write(
        d.path().join("data"),
        "private_test_match\nprivate_test_match\n",
    )
    .unwrap();
    let fault = decode(
        &cmd(
            d.path(),
            &[
                "edit",
                "data",
                "--old",
                "private_test_match",
                "--new",
                "x",
                "--dry-run",
            ],
        )
        .output()
        .unwrap(),
        4,
    );
    assert_eq!(fault["error"]["code"], "MATCH_COUNT");
    assert!(fault["error"]["message"]
        .as_str()
        .unwrap()
        .contains("lines"));
    assert!(!fault.to_string().contains("private_test_match"));
}

#[test]
fn literal_preview_reports_original_lines_across_utf16_and_block_boundaries() {
    let d = workspace();
    let root = d.path();
    let original = format!(
        "start\r\n{}界xOLD\r\nOLD\nignored\rOLD",
        "z".repeat(262_131)
    );
    for (name, bytes) in [
        ("a.txt", original.as_bytes().to_vec()),
        (
            "b.txt",
            [
                vec![0xff, 0xfe],
                original.encode_utf16().flat_map(u16::to_le_bytes).collect(),
            ]
            .concat(),
        ),
    ] {
        fs::write(root.join(name), &bytes).unwrap();
        let op = &[
            "edit",
            name,
            "--replace",
            "OLD",
            "fresh",
            "--all-matches",
            "--dry-run",
        ][..];
        let seen = run(root, &[op, &["--show-changes"]].concat());
        let changes = seen["changes"].as_array().unwrap();
        assert_eq!(
            changes
                .iter()
                .map(|c| c["line"].clone())
                .collect::<Vec<_>>(),
            vec![json!(2), json!(3), json!(4)]
        );
        let narrow = run(root, &[op, &["--lines", "2-3", "--show-changes"]].concat());
        assert_eq!(narrow["changes"], json!(&changes[..2]));
        let hidden = run(root, &[op, &["--compact"]].concat());
        assert!(hidden.get("changes").is_none());
        assert_eq!(hidden["spans"].as_array().unwrap().len(), 3);
        assert_eq!(seen["plan"], hidden["plan"]);
        assert_eq!(fs::read(root.join(name)).unwrap(), bytes);
    }
}
