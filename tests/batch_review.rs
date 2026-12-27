//! One review covers every original. Revalidate the last file before the
//! first publication without promising rollback of an installed file.
mod common;
use common::*;
use serde_json::{json, Value};
use std::{fs, path::Path};

fn sample(root: &Path) -> Value {
    fs::write(
        root.join("server.ini"),
        "\u{feff}timeout=10\r\ntimeout=10\n",
    )
    .unwrap();
    fs::write(
        root.join("client.json"),
        r#"{"timeout": 10, "label":"old"}"#,
    )
    .unwrap();
    json!({"steps":[
        {"id":"server","op":"edit","resource":"server.ini","lines":"2","replace":[["10","20"]],"backup":"server.old","show_changes":true},
        {"id":"client","op":"edit","resource":"client.json","path":"/timeout","json":"20","backup":"client.old","show_changes":true}
    ]})
}
fn submit(root: &Path, body: &Value, args: &[&str], code: i32) -> Value {
    decode(
        &pipe(
            root,
            &[&["pipeline", "--stdin"][..], args].concat(),
            body.to_string().as_bytes(),
        ),
        code,
    )
}
fn untouched(root: &Path) {
    assert_eq!(
        fs::read_to_string(root.join("server.ini")).unwrap(),
        "\u{feff}timeout=10\r\ntimeout=10\n"
    );
    assert!(!root.join("server.old").exists());
    assert!(!root.join("client.old").exists());
}

#[test]
fn approval_locates_scoped_text_json_and_csv_once_and_still_verifies_each_file() {
    let d = workspace();
    let root = d.path();
    let mut plan = sample(root);
    let csv = b"pool,timeout\r\nstable,10\r\ncanary,10\r\n";
    fs::write(root.join("workers.csv"), csv).unwrap();
    plan["steps"].as_array_mut().unwrap().push(json!({
        "id":"pool","op":"edit","resource":"workers.csv",
        "where":["pool=canary"],"field":"timeout","text":"20","show_changes":true
    }));
    let p = submit(root, &plan, &["--dry-run"], 0);
    // One locator pass, two full plan passes, a final digest (or backup)
    // and the readback. Only the text locator samples a separate BOM.
    let len = |path: &str| fs::metadata(root.join(path)).unwrap().len();
    let total = len("server.ini") + len("client.json") + len("workers.csv");
    let cap = total * 5 + 3;
    assert_eq!(p["apply_scan_bytes"], cap);
    let approval = p["plan"].as_str().unwrap();
    let low = submit(
        root,
        &plan,
        &[
            "--if-plan",
            approval,
            "--max-scan-bytes",
            &(cap - 1).to_string(),
        ],
        5,
    );
    assert_eq!(low["committed"], json!([]));
    assert_eq!(low["error"]["code"], "SCAN_LIMIT");
    untouched(root);
    assert_eq!(fs::read(root.join("workers.csv")).unwrap(), csv);
    let ok = submit(
        root,
        &plan,
        &["--if-plan", approval, "--max-scan-bytes", &cap.to_string()],
        0,
    );
    assert_eq!(ok["committed"], json!(["server", "client", "pool"]));
    for key in ["server", "client", "pool"] {
        let entry = &ok["results"][key];
        assert_eq!(entry["verified"], true);
        assert_eq!(entry["change_count"], 1);
        for field in ["changes", "spans", "changes_omitted", "dry_run", "plan"] {
            assert!(entry.get(field).is_none(), "{entry}");
        }
    }
    assert_eq!(
        fs::read(root.join("workers.csv")).unwrap(),
        b"pool,timeout\r\nstable,10\r\ncanary,20\r\n"
    );
    assert_eq!(
        fs::read_to_string(root.join("server.old")).unwrap(),
        "\u{feff}timeout=10\r\ntimeout=10\n"
    );
    assert_eq!(
        fs::read_to_string(root.join("client.json")).unwrap(),
        r#"{"timeout": 20, "label":"old"}"#
    );
}

#[test]
fn large_expansion_falls_back_without_consuming_the_next_files_allowance() {
    let d = workspace();
    let root = d.path();
    fs::write(root.join("a.txt"), "x\n".repeat(1100)).unwrap();
    fs::write(root.join("b.txt"), "core").unwrap();
    let replacement = "z".repeat(1024);
    let plan = json!({"steps":[
        {"id":"big","op":"edit","resource":"a.txt","old":"x","new":replacement,"all_matches":true},
        {"id":"small","op":"edit","resource":"b.txt","old":"core","new":"test"}
    ],"summary":true});
    let p = submit(root, &plan, &["--dry-run"], 0);
    let bytes = 1100 * 1025;
    let cap = 5 * 2200 + 6 + bytes + 5 * 4 + 3;
    assert_eq!(p["apply_scan_bytes"], cap);
    let key = p["plan"].as_str().unwrap();
    let ok = submit(
        root,
        &plan,
        &["--if-plan", key, "--max-scan-bytes", &cap.to_string()],
        0,
    );
    assert_eq!(ok["committed"], json!(["big", "small"]));
    assert_eq!(ok["results"]["big"]["change_count"], 1100);
    assert_eq!(ok["results"]["small"]["verified"], true);
    assert_eq!(
        fs::read_to_string(root.join("a.txt")).unwrap(),
        format!("{replacement}\n").repeat(1100)
    );
    assert_eq!(fs::read(root.join("b.txt")).unwrap(), b"test");
}

#[test]
fn unchanged_file_plan_previews_every_step_and_verifies_every_approved_result() {
    let d = workspace();
    let r = d.path();
    let changes = sample(r);
    let path = r.join("fix.json");
    fs::write(&path, serde_json::to_vec(&changes).unwrap()).unwrap();
    let p = run(r, &["pipeline", "--file", "fix.json", "--dry-run"]);
    assert_eq!(p["dry_run"], true);
    assert_eq!(p["committed"], json!([]));
    assert_eq!(p["completed"], 2);
    let key = p["plan"].as_str().unwrap();
    assert_eq!(key.len(), 22);
    for id in ["server", "client"] {
        assert_eq!(p["results"][id]["change_count"], 1);
        assert_eq!(p["results"][id]["bytes_written"], 0);
        assert_eq!(p["results"][id]["changes"][0]["after"], "20");
        assert!(p["results"][id].get("plan").is_none());
    }
    untouched(r);
    let mut via_body = changes.clone();
    via_body["dry_run"] = true.into();
    assert_eq!(submit(r, &via_body, &[], 0), p);
    let max = p["apply_scan_bytes"].as_u64().unwrap();
    let short = submit(
        r,
        &changes,
        &["--if-plan", key, "--max-scan-bytes", &(max - 1).to_string()],
        5,
    );
    assert_eq!(short["committed"], json!([]));
    assert_eq!(short["error"]["code"], "SCAN_LIMIT");
    untouched(r);
    let c = run(
        r,
        &[
            "pipeline",
            "--file",
            "fix.json",
            "--if-plan",
            key,
            "--max-scan-bytes",
            &max.to_string(),
        ],
    );
    assert_eq!(c["committed"], json!(["server", "client"]));
    for id in ["server", "client"] {
        assert_eq!(c["results"][id]["verified"], true);
        assert_eq!(
            c["results"][id]["previous_version"],
            p["results"][id]["previous_version"]
        );
    }
    assert_eq!(
        fs::read_to_string(r.join("server.ini")).unwrap(),
        "\u{feff}timeout=10\r\ntimeout=20\n"
    );
    assert_eq!(
        fs::read_to_string(r.join("client.json")).unwrap(),
        r#"{"timeout": 20, "label":"old"}"#
    );
    assert_eq!(
        fs::read_to_string(r.join("server.old")).unwrap(),
        "\u{feff}timeout=10\r\ntimeout=10\n"
    );
    assert_eq!(
        fs::read_to_string(r.join("client.old")).unwrap(),
        r#"{"timeout": 10, "label":"old"}"#
    );
    assert_eq!(
        fs::read(&path).unwrap(),
        serde_json::to_vec(&changes).unwrap()
    );
}

#[test]
fn the_last_target_prevents_any_first_write_after_change_or_disappearing_selector() {
    let d = workspace();
    let r = d.path();
    let changes = sample(r);
    let p = submit(r, &changes, &["--dry-run"], 0);
    let key = p["plan"].as_str().unwrap();
    for body in [
        r#"{"timeout": 10, "label":"edited by someone else"}"#,
        r#"{"different":10}"#,
    ] {
        fs::write(r.join("client.json"), body).unwrap();
        let out = pipe(
            r,
            &["pipeline", "--stdin", "--if-plan", key],
            changes.to_string().as_bytes(),
        );
        assert!(!out.status.success());
        let v: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(v["committed"], json!([]));
        assert_eq!(v["completed"], 0);
        if body.contains("label") {
            assert_eq!(v["error"]["code"], "PLAN_CONFLICT");
        } else {
            assert_eq!(v["failed"], "client");
        }
        untouched(r);
        assert_eq!(fs::read_to_string(r.join("client.json")).unwrap(), body);
    }
}

#[test]
fn version_guard_covers_order_ids_paths_backup_and_edit_semantics() {
    let d = workspace();
    let r = d.path();
    let changes = sample(r);
    let p = submit(r, &changes, &["--dry-run"], 0);
    let key = p["plan"].as_str().unwrap();
    for i in 0..5 {
        let mut changed = changes.clone();
        match i {
            0 => changed["steps"].as_array_mut().unwrap().swap(0, 1),
            1 => changed["steps"][0]["id"] = "other".into(),
            2 => changed["steps"][1]["backup"] = "different".into(),
            3 => changed["steps"][0]["lines"] = "1".into(),
            _ => changed["steps"][1]["json"] = "99".into(),
        }
        let err = submit(r, &changed, &["--if-plan", key], 4);
        assert_eq!(err["error"]["code"], "PLAN_CONFLICT");
        assert_eq!(err["committed"], json!([]));
        untouched(r);
    }
    let tight = submit(r, &changes, &["--if-plan", key, "--max-bytes", "190"], 2);
    assert_eq!(tight["error"]["code"], "BUDGET_TOO_SMALL");
    untouched(r);
}

#[test]
fn group_mode_rejects_aliases_conflicting_guards_and_other_operations() {
    let d = workspace();
    let r = d.path();
    let changes = sample(r);
    for i in 0..10 {
        let mut body = changes.clone();
        match i {
            0 => body["steps"][1]["resource"] = "./server.ini".into(),
            1 => body["steps"][1]["backup"] = "./server.old".into(),
            2 => body["steps"][1]["dry_run"] = true.into(),
            3 => body["steps"][1]["if_plan"] = "fake".into(),
            4 => body["steps"][1]["verify"] = true.into(),
            5 => body["steps"][1] = json!({"op":"inspect","id":"read","resource":"client.json"}),
            6 => body["return"] = json!(["client"]),
            7 => body["if_plan"] = "fake".into(),
            8 => {
                body["steps"][1] =
                    json!({"op":"write","id":"save","resource":"client.txt","from_ref":"server"})
            }
            _ => body["dry_run"] = "false".into(),
        }
        let err = submit(r, &body, &["--dry-run"], 2);
        assert_eq!(err["error"]["code"], "INVALID_ARGUMENT", "{i} {err}");
        assert_eq!(err["committed"], json!([]));
        assert_eq!(err["completed"], 0);
        match i {
            2..=4 => assert_eq!(err["failed"], "client"),
            5 => assert_eq!(err["failed"], "read"),
            8 => assert_eq!(err["failed"], "save"),
            6 | 7 | 9 => assert!(err.get("failed").is_none()),
            _ => {}
        }
        untouched(r);
    }
    for id in [json!("server"), json!("not a step"), json!(""), Value::Null] {
        let mut body = changes.clone();
        body["steps"][1]["id"] = id;
        body["steps"][1]["verify"] = true.into();
        let err = submit(r, &body, &["--dry-run"], 2);
        assert!(err.get("failed").is_none(), "{err}");
        assert_eq!(err["committed"], json!([]));
    }
    let err = submit(r, &changes, &[], 2);
    assert_eq!(err["committed"], json!([]));
    let mut body = changes.clone();
    body["dry_run"] = false.into();
    assert_eq!(submit(r, &body, &[], 2)["committed"], json!([]));
    untouched(r);
}

#[test]
fn safe_noop_is_verified_without_publishing_or_backing_it_up() {
    let d = workspace();
    let r = d.path();
    let mut changes = sample(r);
    changes["steps"][1]["json"] = "10".into();
    let p = submit(r, &changes, &["--dry-run"], 0);
    let key = p["plan"].as_str().unwrap();
    let c = submit(r, &changes, &["--if-plan", key], 0);
    assert_eq!(c["committed"], json!(["server"]));
    assert_eq!(c["results"]["client"]["verified"], true);
    assert_eq!(c["results"]["client"]["changed"], false);
    assert!(!r.join("client.old").exists());
}

#[test]
fn repeated_path_cli_matches_an_explicit_plan_and_needs_separate_approval() {
    let d = workspace();
    let r = d.path();
    for p in ["a.cfg", "备 份.cfg"] {
        fs::write(r.join(p), "v1 dev\r\nv1 dev\r\n").unwrap();
    }
    let common = &[
        "pipeline",
        "a.cfg",
        "备 份.cfg",
        "--replace",
        "v1",
        "v2",
        "--replace",
        "dev",
        "prod",
        "--lines",
        "2",
    ][..];
    let preview = run(r, &[common, &["--dry-run", "--show-changes"]].concat());
    let explicit = json!({"steps":[
        {"id":"file1","op":"edit","resource":"a.cfg","lines":"2","replace":[["v1","v2"],["dev","prod"]]},
        {"id":"file2","op":"edit","resource":"备 份.cfg","lines":"2","replace":[["v1","v2"],["dev","prod"]]}
    ],"dry_run":true});
    let other = submit(r, &explicit, &[], 0);
    assert_eq!(preview["plan"], other["plan"]);
    assert_eq!(preview["results"]["file2"]["resource"], "备 份.cfg");
    assert_eq!(preview["results"]["file1"]["changes"][0]["after"], "v2");
    assert!(!cmd(r, common).output().unwrap().status.success());
    for p in ["a.cfg", "备 份.cfg"] {
        assert_eq!(
            fs::read_to_string(r.join(p)).unwrap(),
            "v1 dev\r\nv1 dev\r\n"
        );
    }
    let c = run(
        r,
        &[common, &["--if-plan", preview["plan"].as_str().unwrap()]].concat(),
    );
    assert_eq!(c["committed"], json!(["file1", "file2"]));
    for p in ["a.cfg", "备 份.cfg"] {
        assert_eq!(
            fs::read_to_string(r.join(p)).unwrap(),
            "v1 dev\r\nv2 prod\r\n"
        );
    }
}

#[test]
fn shorthand_rejects_mixed_inputs_and_reports_the_failed_file_without_leaking_content() {
    let d = workspace();
    let r = d.path();
    fs::write(r.join("a"), "private").unwrap();
    fs::write(r.join("b"), "different").unwrap();
    let err = decode(
        &cmd(
            r,
            &[
                "pipeline",
                "a",
                "b",
                "--replace",
                "private",
                "v2",
                "--dry-run",
            ],
        )
        .output()
        .unwrap(),
        4,
    );
    assert_eq!(err["failed"], "file2");
    assert_eq!(err["error"]["code"], "MATCH_COUNT");
    assert!(!err.to_string().contains("private"));
    for tail in [
        &["a", "b", "--dry-run"][..],
        &[
            "a",
            "--file",
            "b",
            "--replace",
            "private",
            "v2",
            "--dry-run",
        ],
        &["--stdin", "--replace", "private", "v2", "--dry-run"],
        &["a", "--replace", "private", "--dry-run"],
    ] {
        let out = pipe(r, &[&["pipeline"][..], tail].concat(), b"{}");
        assert!(!out.status.success(), "{tail:?}");
    }
    assert_eq!(fs::read_to_string(r.join("a")).unwrap(), "private");
}

#[test]
fn compact_review_keeps_paths_guards_and_backup_intent_without_repeating_metadata() {
    let d = workspace();
    let r = d.path();
    let mut body = sample(r);
    for s in body["steps"].as_array_mut().unwrap() {
        s.as_object_mut().unwrap().remove("show_changes");
    }
    let p = submit(r, &body, &["--dry-run"], 0);
    let short = submit(r, &body, &["--dry-run", "--compact"], 0);
    assert_eq!(short["plan"], p["plan"]);
    assert_eq!(short["results"]["client"]["planned_backup"], "client.old");
    assert_eq!(short["results"]["client"]["resource"], "client.json");
    assert_eq!(
        short["results"]["client"]["previous_version"],
        p["results"]["client"]["previous_version"]
    );
    assert!(short["results"]["client"]["spans"][0].is_array(), "{short}");
    assert!(short.to_string().len() < p.to_string().len());
    let approved = submit(r, &body, &["--if-plan", short["plan"].as_str().unwrap()], 0);
    assert_eq!(approved["results"]["server"]["verified"], true);
}

#[test]
fn single_group_can_guard_text_json_and_a_conditional_record_edit() {
    let d = workspace();
    let r = d.path();
    let mut body = sample(r);
    let csv = b"id,status\r\n1,active\r\n2,stale\r\n";
    fs::write(r.join("jobs.csv"), csv).unwrap();
    body["steps"].as_array_mut().unwrap().push(json!({"id":"jobs","op":"edit","resource":"jobs.csv","where":["status=stale"],"field":"status","text":"active","backup":"jobs.bak"}));
    let p = submit(r, &body, &["--dry-run"], 0);
    assert_eq!(p["results"]["jobs"]["change_count"], 1);
    let c = submit(r, &body, &["--if-plan", p["plan"].as_str().unwrap()], 0);
    assert_eq!(c["committed"], json!(["server", "client", "jobs"]));
    assert_eq!(c["results"]["jobs"]["verified"], true);
    assert_eq!(fs::read(r.join("jobs.bak")).unwrap(), csv);
    assert_eq!(
        fs::read(r.join("jobs.csv")).unwrap(),
        b"id,status\r\n1,active\r\n2,active\r\n"
    );
}

#[test]
fn repeated_terms_can_have_different_reviewed_counts_per_file() {
    let d = workspace();
    let r = d.path();
    fs::write(r.join("a"), "v1 v1\nv1").unwrap();
    fs::write(r.join("b"), "v1\nv1").unwrap();
    let common = &[
        "pipeline",
        "a",
        "b",
        "--replace",
        "v1",
        "v2",
        "--all-matches",
    ][..];
    let p = run(r, &[common, &["--dry-run", "--compact"]].concat());
    assert_eq!(p["results"]["file1"]["change_count"], 3);
    assert_eq!(p["results"]["file2"]["change_count"], 2);
    let key = p["plan"].as_str().unwrap();
    fs::write(r.join("b"), "v1 v1 v1").unwrap();
    let err = decode(
        &cmd(r, &[common, &["--if-plan", key]].concat())
            .output()
            .unwrap(),
        4,
    );
    assert_eq!(err["error"]["code"], "PLAN_CONFLICT");
    assert_eq!(err["committed"], json!([]));
    assert_eq!(fs::read_to_string(r.join("a")).unwrap(), "v1 v1\nv1");
    let p = run(r, &[common, &["--dry-run"]].concat());
    let c = run(
        r,
        &[common, &["--if-plan", p["plan"].as_str().unwrap()]].concat(),
    );
    assert_eq!(c["committed"], json!(["file1", "file2"]));
    assert_eq!(fs::read_to_string(r.join("b")).unwrap(), "v2 v2 v2");
}

#[test]
fn compact_group_retains_readbacks_and_recovery_without_echoing_preview_metadata() {
    let d = workspace();
    let root = d.path();
    let body = sample(root);
    let preview = submit(root, &body, &["--dry-run", "--compact"], 0);
    let result = submit(
        root,
        &body,
        &["--if-plan", preview["plan"].as_str().unwrap(), "--compact"],
        0,
    );
    assert_eq!(result["committed"], json!(["server", "client"]));
    for (id, backup) in [("server", "server.old"), ("client", "client.old")] {
        let info = &result["results"][id];
        assert_eq!(info["verified"], true);
        assert_eq!(info["change_count"], 1);
        assert_eq!(info["backup"], backup);
        assert!(info["backup_version"].is_string() && info["version"].is_string());
        assert!(info["resource"].is_string());
        assert!(info.get("previous_version").is_none() && info.get("previous_bytes").is_none());
        assert!(info.get("mode").is_none() && info.get("encoding").is_none());
    }
}

#[test]
fn carry_the_file_version_from_a_tree_hit_into_a_group_before_approval() {
    let d = workspace();
    let r = d.path();
    for name in ["a.conf", "b.conf"] {
        fs::write(r.join(name), "id=demo\nport=80\n").unwrap();
    }
    let locate = || {
        let hits = run(
            r,
            &["search", ".", "-g", "*.conf", "-e", "port=80", "--offsets"],
        );
        let steps:Vec<_>=hits["items"].as_array().unwrap().iter().enumerate().map(|(i,hit)|{
            json!({"id":format!("c{i}"),"op":"edit","resource":hit["at"]["path"],
                "lines":hit["at"]["line"].to_string(),"if_version":hit["version"],"old":"port=80","new":"port=81"})
        }).collect();
        json!({"steps":steps})
    };
    let body = locate();
    let p = submit(r, &body, &["--dry-run"], 0);
    let mut unpinned = body.clone();
    unpinned["steps"][1]
        .as_object_mut()
        .unwrap()
        .remove("if_version");
    let err = submit(r, &unpinned, &["--if-plan", p["plan"].as_str().unwrap()], 4);
    assert_eq!(err["error"]["code"], "PLAN_CONFLICT");
    assert_eq!(err["committed"], json!([]));
    fs::write(r.join("b.conf"), "id=updated\nport=80\n").unwrap();
    let err = submit(r, &body, &["--dry-run"], 4);
    assert_eq!(err["error"]["code"], "VERSION_CONFLICT");
    assert_eq!(err["failed"], "c1");
    assert_eq!(err["committed"], json!([]));
    assert_eq!(fs::read(r.join("a.conf")).unwrap(), b"id=demo\nport=80\n");
    let fresh = locate();
    let p = submit(r, &fresh, &["--dry-run"], 0);
    let c = submit(r, &fresh, &["--if-plan", p["plan"].as_str().unwrap()], 0);
    assert_eq!(c["committed"], json!(["c0", "c1"]));
    assert_eq!(
        fs::read(r.join("b.conf")).unwrap(),
        b"id=updated\nport=81\n"
    );
    // A file version never replaces an approved plan.
    let fresh = body["steps"][0].clone();
    let err = submit(r, &json!({"steps":[fresh]}), &[], 2);
    assert_eq!(err["error"]["code"], "INVALID_ARGUMENT");
}

#[test]
fn summary_keeps_the_review_binding_paths_counts_and_recovery() {
    let d = workspace();
    let r = d.path();
    let mut spec = sample(r);
    // An explicit request to see values must never disappear silently.
    let conflict = submit(r, &spec, &["--dry-run", "--summary"], 2);
    assert_eq!(conflict["error"]["code"], "INVALID_ARGUMENT");
    assert_eq!(conflict["failed"], "server");
    for s in spec["steps"].as_array_mut().unwrap() {
        s.as_object_mut().unwrap().remove("show_changes");
    }
    let full = submit(r, &spec, &["--dry-run"], 0);
    let short = submit(r, &spec, &["--dry-run", "--summary"], 0);
    assert_eq!(full["plan"], short["plan"]);
    assert_eq!(full["apply_scan_bytes"], short["apply_scan_bytes"]);
    assert!(short.to_string().len() < full.to_string().len());
    assert_eq!(
        short["results"]["server"],
        json!({
           "resource":"server.ini","changed":true,"change_count":1,"planned_backup":"server.old"
        })
    );
    assert_eq!(short["results"]["client"]["planned_backup"], "client.old");
    untouched(r);
    let key = short["plan"].as_str().unwrap();
    let c = submit(r, &spec, &["--if-plan", key, "--summary"], 0);
    assert_eq!(c["committed"], json!(["server", "client"]));
    for (id, name) in [("server", "server.ini"), ("client", "client.json")] {
        let row = &c["results"][id];
        assert_eq!(row["resource"], name);
        assert_eq!(row["verified"], true);
        assert_eq!(row["change_count"], 1);
        assert_eq!(row["backup"], short["results"][id]["planned_backup"]);
        assert!(row["version"].is_string() && row["backup_version"].is_string());
        assert!(row.get("previous_version").is_none());
    }
}

#[test]
fn summary_is_only_for_group_review_and_fits_a_small_budget() {
    let d = workspace();
    let r = d.path();
    let mut spec = json!({"steps":[]});
    for i in 0..8 {
        let name = format!("x{i}.ini");
        fs::write(r.join(&name), "old\n".repeat(i + 2)).unwrap();
        spec["steps"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":format!("f{i}"),"op":"edit","resource":name,
            "old":"old","new":"new","all_matches":true}));
    }
    let mut bad = spec.clone();
    bad["summary"] = "true".into();
    assert_eq!(submit(r, &bad, &["--dry-run"], 2)["committed"], json!([]));
    let inspect = json!({"steps":[{"id":"a","op":"inspect","resource":"x0.ini"}],"summary":true});
    assert_eq!(
        submit(r, &inspect, &[], 2)["error"]["code"],
        "INVALID_ARGUMENT"
    );
    spec["summary"] = true.into();
    let p = submit(r, &spec, &["--dry-run", "--max-bytes", "900"], 0);
    assert_eq!(p["results"]["f7"]["change_count"], 9);
    assert_eq!(p["committed"], json!([]));
    let plan = p["plan"].as_str().unwrap();
    fs::write(r.join("x7.ini"), "old\n").unwrap();
    let c = submit(r, &spec, &["--if-plan", plan], 4);
    assert_eq!(c["error"]["code"], "PLAN_CONFLICT");
    assert_eq!(c["committed"], json!([]));
    assert_eq!(fs::read(r.join("x0.ini")).unwrap(), b"old\nold\n");
}

fn via_hits(root: &Path, hits: &Value, options: &[&str], code: i32) -> Value {
    let args = [
        &[
            "pipeline",
            "--from-search",
            "-",
            "--replace",
            "mode=old",
            "mode=new",
        ][..],
        options,
    ]
    .concat();
    decode(&pipe(root, &args, hits.to_string().as_bytes()), code)
}

#[test]
fn search_approval_preserves_the_explicit_encoding_for_ambiguous_bytes() {
    for style in ["--locations", "--compact"] {
        let d = workspace();
        let root = d.path();
        let path = root.join("a.ini");
        fs::write(&path, b"city=old\r\n").unwrap();
        let report = run(
            root,
            &[
                "search",
                ".",
                "-g",
                "*.ini",
                "-e",
                "old",
                "--encoding",
                "gbk",
                style,
            ],
        );
        let submit = |report: &Value, args: &[&str], code| {
            let mut command = vec![
                "pipeline",
                "--from-search",
                "-",
                "--replace",
                "old",
                "北京",
                "--compact",
            ];
            command.extend_from_slice(args);
            decode(&pipe(root, &command, report.to_string().as_bytes()), code)
        };
        let preview = submit(&report, &["--dry-run", "--show-changes"], 0);
        let approve = ["--if-plan", preview["plan"].as_str().unwrap()];
        let mut altered = report.clone();
        altered["encoding"] = "utf-8".into();
        assert_eq!(
            submit(&altered, &approve, 4)["error"]["code"],
            "PLAN_CONFLICT"
        );
        for invalid in [json!("not-a-codec"), Value::Null, json!(["gbk"])] {
            altered["encoding"] = invalid;
            assert_eq!(submit(&altered, &["--dry-run"], 2)["committed"], json!([]));
        }
        assert_eq!(fs::read(&path).unwrap(), b"city=old\r\n");
        let done = submit(&report, &approve, 0);
        assert_eq!(done["results"]["file1"]["encoding"], "gbk");
        assert_eq!(
            fs::read(&path).unwrap(),
            b"city=\xb1\xb1\xbe\xa9\r\n",
            "{done}"
        );
        assert_eq!(done["results"]["file1"]["verified"], true);
        assert_eq!(report["encoding"], "gbk");
        assert_eq!(preview["results"]["file1"]["encoding"], "gbk");
    }
}

#[test]
fn search_rows_group_by_file_pin_versions_and_only_edit_selected_lines() {
    let d = workspace();
    let root = d.path();
    let before = "\u{feff}prod mode=old\r\ncanary mode=old\r\ncanary mode=old\nmode=old";
    fs::write(root.join("a.conf"), before).unwrap();
    fs::write(root.join("中文.conf"), "canary mode=old").unwrap();
    fs::write(root.join("keep.conf"), "prod mode=old\n").unwrap();
    let hits = run(
        root,
        &["search", ".", "-g", "*.conf", "-e", "canary", "--locations"],
    );
    assert_eq!(hits["items"].as_array().unwrap().len(), 3);
    let preview = via_hits(root, &hits, &["--dry-run", "--show-changes"], 0);
    assert_eq!(preview["completed"], 2);
    assert_eq!(preview["committed"], json!([]));
    assert_eq!(preview["results"]["file1"]["resource"], "a.conf");
    assert_eq!(preview["results"]["file1"]["change_count"], 2);
    assert_eq!(preview["results"]["file2"]["resource"], "中文.conf");
    assert_eq!(preview["results"]["file1"]["changes"][0]["line"], 2);
    assert_eq!(preview["results"]["file1"]["changes"][1]["line"], 3);
    assert_eq!(preview["results"]["file2"]["changes"][0]["line"], 1);
    assert_eq!(fs::read_to_string(root.join("a.conf")).unwrap(), before);
    // An ordinary explicit plan should give the same proof. The search
    // report is just a compact way to build one, never an approval.
    let pin = |i: usize| hits["items"][i]["version"].clone();
    let edit = |line: &str| json!({"lines":line,"old":"mode=old","new":"mode=new"});
    let explicit = json!({"steps":[
        {"id":"file1","op":"edit","resource":"a.conf","if_version":pin(0),"edits":[edit("2"),edit("3")]},
        {"id":"file2","op":"edit","resource":"中文.conf","if_version":pin(2),"edits":[edit("1")]}
    ]});
    assert_eq!(
        preview["plan"],
        submit(root, &explicit, &["--dry-run"], 0)["plan"]
    );
    let compact = run(
        root,
        &["search", ".", "-g", "*.conf", "-e", "canary", "--compact"],
    );
    assert_eq!(
        preview["plan"],
        via_hits(root, &compact, &["--dry-run", "--summary"], 0)["plan"]
    );
    let mut subset = hits.clone();
    subset["items"].as_array_mut().unwrap().remove(1);
    let key = preview["plan"].as_str().unwrap();
    let leftover = via_hits(root, &hits, &["--if-plan", key, "--show-changes"], 2);
    let message = leftover["error"]["message"].as_str().unwrap();
    assert!(
        message.contains("--show-changes") && message.contains("--if-plan"),
        "{message}"
    );
    assert!(!message.contains(key));
    assert_eq!(fs::read_to_string(root.join("a.conf")).unwrap(), before);
    let wrong = via_hits(root, &subset, &["--if-plan", key], 4);
    assert_eq!(wrong["error"]["code"], "PLAN_CONFLICT");
    assert_eq!(wrong["committed"], json!([]));
    fs::write(root.join("hits.json"), format!("\u{feff}{hits}")).unwrap();
    let applied = run(
        root,
        &[
            "pipeline",
            "--from-search",
            "hits.json",
            "--replace",
            "mode=old",
            "mode=new",
            "--if-plan",
            key,
        ],
    );
    assert_eq!(applied["committed"], json!(["file1", "file2"]));
    for id in ["file1", "file2"] {
        assert_eq!(applied["results"][id]["verified"], true);
    }
    assert_eq!(
        fs::read_to_string(root.join("a.conf")).unwrap(),
        before.replace("canary mode=old", "canary mode=new")
    );
    assert_eq!(
        fs::read(root.join("keep.conf")).unwrap(),
        b"prod mode=old\n"
    );
    assert_eq!(
        fs::read(root.join("中文.conf")).unwrap(),
        b"canary mode=new"
    );
}

#[test]
fn search_rows_reject_changes_after_search_and_ambiguous_matches_before_commit() {
    let d = workspace();
    let root = d.path();
    for name in ["a.conf", "b.conf"] {
        fs::write(root.join(name), "mode=old").unwrap();
    }
    let locate = || {
        run(
            root,
            &[
                "search",
                ".",
                "-g",
                "*.conf",
                "-e",
                "mode",
                "--locations",
                "--compact",
            ],
        )
    };
    let hits = locate();
    let preview = via_hits(root, &hits, &["--dry-run"], 0);
    fs::write(root.join("b.conf"), "mode=old mode=old").unwrap();
    for flags in [
        &["--dry-run"][..],
        &["--if-plan", preview["plan"].as_str().unwrap()],
    ] {
        let err = via_hits(root, &hits, flags, 4);
        assert_eq!(err["failed"], "file2");
        assert_eq!(err["error"]["code"], "VERSION_CONFLICT");
        assert_eq!(err["committed"], json!([]));
    }
    let err = via_hits(root, &locate(), &["--dry-run"], 4);
    assert_eq!(err["error"]["code"], "MATCH_COUNT");
    assert_eq!(err["committed"], json!([]));
    assert_eq!(fs::read(root.join("a.conf")).unwrap(), b"mode=old");
    assert_eq!(fs::read(root.join("b.conf")).unwrap(), b"mode=old mode=old");
}

#[test]
fn search_rows_reject_incomplete_unpinned_duplicate_or_malformed_selections() {
    let d = workspace();
    let root = d.path();
    fs::write(root.join("a.conf"), "mode=old\nmode=old").unwrap();
    let find = |flags: &[&str]| {
        run(
            root,
            &[&["search", ".", "-g", "*.conf", "-e", "mode"][..], flags].concat(),
        )
    };
    let valid = find(&["--locations"]);
    let reject = |page: &Value, flags: &[&str]| {
        let err = via_hits(root, page, flags, 2);
        assert_eq!(err["error"]["code"], "INVALID_ARGUMENT", "{err}");
        assert_eq!(err["completed"], 0);
        assert_eq!(err["committed"], json!([]));
    };
    for options in [
        &["--limit", "1"][..],
        &["--first"],
        &["--packed"],
        &["--count"],
    ] {
        reject(&find(options), &["--dry-run"]);
    }
    reject(&valid, &[]);
    reject(&valid, &["--dry-run", "--replace", "x", "y"]);
    for (ptr, value) in [
        ("/view", json!("records")),
        ("/op", json!("read")),
        ("/v", json!(2)),
        ("/state", json!("partial")),
        ("/next", json!("cursor")),
        ("/items", json!([])),
        ("/items/0/version", Value::Null),
        ("/items/0/at/line", json!(0)),
        ("/items/0/at/path", json!("../outside")),
        ("/items/0/at/path", json!("-")),
        ("/items/1/version", json!("mismatch")),
        ("/items/1/at/line", json!(1)),
    ] {
        let mut bad = valid.clone();
        *bad.pointer_mut(ptr).unwrap() = value;
        reject(&bad, &["--dry-run"]);
    }
    let mut missing = valid.clone();
    missing.as_object_mut().unwrap().remove("next");
    reject(&missing, &["--dry-run"]);
    let mut fragment = valid.clone();
    fragment["items"][1]["fragment"] = json!({"text":"x"});
    reject(&fragment, &["--dry-run"]);
    let mut payload = valid.clone();
    payload["steps"] = json!([{"id":"bad","op":"write","resource":"forbidden"}]);
    reject(&payload, &["--dry-run"]);
    assert!(!root.join("forbidden").exists());
    assert_eq!(
        fs::read(root.join("a.conf")).unwrap(),
        b"mode=old\nmode=old"
    );
}

#[test]
fn search_rows_enforce_file_line_and_input_limits_before_review() {
    let d = workspace();
    let root = d.path();
    fs::write(root.join("a.conf"), "mode=old\n".repeat(65)).unwrap();
    let locate = || {
        run(
            root,
            &[
                "search",
                ".",
                "-g",
                "*.conf",
                "-e",
                "mode",
                "--locations",
                "--limit",
                "128",
                "--max-bytes",
                "32768",
            ],
        )
    };
    let many = locate();
    assert_eq!(many["items"].as_array().unwrap().len(), 65);
    let too_many = |rows: &Value| {
        let err = via_hits(root, rows, &["--dry-run"], 3);
        assert_eq!(err["error"]["code"], "INPUT_LIMIT");
        assert_eq!(err["committed"], json!([]));
    };
    too_many(&many);
    let mut boundary = many.clone();
    boundary["items"].as_array_mut().unwrap().pop();
    let p = via_hits(root, &boundary, &["--dry-run", "--summary"], 0);
    assert_eq!(p["results"]["file1"]["change_count"], 64);
    fs::write(root.join("a.conf"), "mode=old").unwrap();
    for i in 0..16 {
        fs::write(root.join(format!("f{i}.conf")), "mode=old").unwrap();
    }
    too_many(&locate());
    let mut large = boundary;
    large["items"][0]["value"] = json!("x".repeat(1024 * 1024));
    too_many(&large);
}

#[test]
fn search_rows_never_ignore_an_extra_scope_or_replacement_policy() {
    let d = workspace();
    let root = d.path();
    fs::write(root.join("a.conf"), "mode=old").unwrap();
    let hits = run(
        root,
        &["search", ".", "-g", "*.conf", "-e", "mode", "--locations"],
    );
    let key = via_hits(root, &hits, &["--dry-run"], 0);
    let command = &[
        "pipeline",
        "--from-search",
        "-",
        "--replace",
        "mode=old",
        "mode=new",
    ][..];
    for extra in [
        &["--lines", "7"][..],
        &["--all-matches"],
        &["--file", "plan.json"],
        &["--stdin"],
        &["a.conf"],
    ] {
        for mode in [
            &["--dry-run"][..],
            &["--if-plan", key["plan"].as_str().unwrap()],
        ] {
            let out = pipe(
                root,
                &[command, extra, mode].concat(),
                hits.to_string().as_bytes(),
            );
            assert_eq!(decode(&out, 2)["error"]["code"], "INVALID_ARGUMENT");
        }
    }
    assert_eq!(fs::read(root.join("a.conf")).unwrap(), b"mode=old");
}

#[test]
fn search_rows_report_missing_replacement_without_echoing_the_report_name() {
    let d = workspace();
    let out = pipe(
        d.path(),
        &["pipeline", "--from-search", "private.json", "--dry-run"],
        b"",
    );
    let err = decode(&out, 2);
    let hint = err["error"]["message"].as_str().unwrap();
    assert!(
        hint.contains("--replace") && !hint.contains("private") && !hint.contains(":."),
        "{hint}"
    );
}

#[test]
fn a_final_tree_page_cannot_silently_approve_only_the_last_matches() {
    let d = workspace();
    let root = d.path();
    let src = "mode=old\n".repeat(64);
    fs::write(root.join("a.conf"), &src).unwrap();
    for compact in [false, true] {
        let mut lookup = vec!["search", ".", "-g", "*.conf", "-e", "mode", "--locations"];
        if compact {
            lookup.push("--compact");
        }
        let start = run(root, &lookup);
        assert_eq!(start["items"].as_array().unwrap().len(), 50);
        assert!(start.get("continued").is_none());
        assert_eq!(start["state"], "more");
        let tail = run(
            root,
            &[&lookup[..], &["--cursor", start["next"].as_str().unwrap()]].concat(),
        );
        assert_eq!(tail["items"].as_array().unwrap().len(), 14);
        assert_eq!(tail["state"], "done");
        assert_eq!(tail["continued"], true);
        let all = run(root, &[&lookup[..], &["--limit", "64"]].concat());
        assert!(all.get("continued").is_none());
        let approved = via_hits(root, &all, &["--dry-run", "--summary"], 0);
        assert_eq!(approved["results"]["file1"]["change_count"], 64);
        for report in [&start, &tail] {
            for args in [
                &["--dry-run"][..],
                &["--if-plan", approved["plan"].as_str().unwrap()],
            ] {
                let err = via_hits(root, report, args, 2);
                assert_eq!(err["error"]["code"], "INVALID_ARGUMENT");
                let hint = err["error"]["message"].as_str().unwrap();
                assert!(hint.contains("--limit") && hint.contains("--locations"));
                assert_eq!(err["completed"], 0);
                assert_eq!(err["committed"], json!([]));
            }
        }
        assert_eq!(fs::read_to_string(root.join("a.conf")).unwrap(), src);
    }
}

#[test]
fn report_rejections_explain_which_selection_to_redo() {
    let d = workspace();
    let root = d.path();
    fs::write(root.join("a.conf"), "mode=old\nmode=old").unwrap();
    for (opts, hint) in [
        (&["--first"][..], "--first"),
        (&["--packed"], "--packed"),
        (&["--count"], "--count"),
        (&["--max-scan-bytes", "2"], "--max-scan-bytes"),
    ] {
        let output = cmd(
            root,
            &[&["search", ".", "-g", "*.conf", "-e", "mode"][..], opts].concat(),
        )
        .output()
        .unwrap();
        let search = decode(&output, if opts[0] == "--max-scan-bytes" { 5 } else { 0 });
        let r = via_hits(root, &search, &["--dry-run"], 2);
        let why = r["error"]["message"].as_str().unwrap();
        assert!(why.contains(hint), "{why}");
        assert_eq!(r["committed"], json!([]));
    }
    let none = run(root, &["search", ".", "-g", "*.conf", "-e", "absent"]);
    let why = via_hits(root, &none, &["--dry-run"], 2);
    assert!(why["error"]["message"]
        .as_str()
        .unwrap()
        .contains("No matching lines"));
    assert_eq!(
        fs::read_to_string(root.join("a.conf")).unwrap(),
        "mode=old\nmode=old"
    );
}
