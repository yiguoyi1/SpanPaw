//! Guarded file updates. Every test uses a private directory.
mod common;
use common::*;
use std::{fs, path::Path};

fn version(p: &Path, file: &str) -> String {
    run(p, &["inspect", file])["version"]
        .as_str()
        .unwrap()
        .into()
}

fn rejected(p: &Path, args: &[&str], exit: i32, code: &str) {
    let v = decode(&cmd(p, args).output().unwrap(), exit);
    assert_eq!(v["error"]["code"], code, "{v}");
    assert_eq!(v["committed"], false, "{v}");
}

#[test]
fn replace_requires_a_review_and_returns_a_reusable_version() {
    let d = workspace();
    let p = d.path();
    let r = run(p, &["write", "a", "--text", "old"]);
    let orig = r["version"].as_str().unwrap();
    rejected(p, &["write", "a", "--text", "new"], 4, "EXISTS");
    rejected(
        p,
        &["write", "a", "--mode", "replace", "--text", "new"],
        2,
        "INVALID_ARGUMENT",
    );
    rejected(
        p,
        &[
            "write",
            "a",
            "--mode",
            "replace",
            "--text",
            "new",
            "--if-version",
            "stale",
        ],
        4,
        "VERSION_CONFLICT",
    );
    rejected(
        p,
        &[
            "write",
            "a",
            "--mode",
            "replace",
            "--text",
            "new",
            "--if-version",
            orig,
            "--expect-bytes",
            "2",
        ],
        3,
        "INVALID_DATA",
    );
    assert_eq!(fs::read(p.join("a")).unwrap(), b"old");
    let done = run(
        p,
        &[
            "write",
            "a",
            "--mode",
            "replace",
            "--text",
            "new",
            "--if-version",
            orig,
        ],
    );
    assert_eq!(done["bytes_written"], 3);
    assert_eq!(done["previous_bytes"], 3);
    assert_eq!(done["previous_version"], orig);
    assert_eq!(done["mode"], "replace");
    assert_eq!(done["changed"], true);
    assert_eq!(done["committed"], true);
    assert_eq!(done["version"], version(p, "a"));
    assert_ne!(done["version"], orig);
    assert_eq!(fs::read(p.join("a")).unwrap(), b"new");
    rejected(
        p,
        &[
            "write",
            "a",
            "--mode",
            "append",
            "--text",
            "X",
            "--if-version",
            orig,
        ],
        4,
        "VERSION_CONFLICT",
    );
    assert_eq!(fs::read(p.join("a")).unwrap(), b"new");
    assert_eq!(fs::read_dir(p).unwrap().count(), 1);
}

#[test]
fn dry_run_binds_exact_source_target_and_content_even_with_preserved_timestamp() {
    let d = workspace();
    let p = d.path();
    fs::write(p.join("a"), "keep").unwrap();
    fs::write(p.join("payload"), "data").unwrap();
    let first = version(p, "a");
    let mut args = vec![
        "write",
        "a",
        "--mode",
        "append",
        "--from",
        "payload",
        "--max-input-bytes",
        "4",
        "--expect-bytes",
        "8",
        "--dry-run",
    ];
    let check = run(p, &args);
    assert_eq!(check["committed"], false);
    assert_eq!(check["dry_run"], true);
    assert_eq!(check["previous_version"], first);
    assert_eq!(check["bytes_written"], 0);
    assert_eq!(check["result_bytes"], 8);
    let plan = check["plan"].as_str().unwrap();
    assert_eq!(fs::read(p.join("a")).unwrap(), b"keep");
    assert_eq!(fs::read_dir(p).unwrap().count(), 2);
    let path = p.join("a");
    let t = fs::metadata(&path).unwrap().modified().unwrap();
    fs::write(&path, "KEPT").unwrap();
    fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(t)
        .unwrap();
    assert_eq!(first, version(p, "a"));
    args.pop();
    args.extend(["--if-plan", plan]);
    rejected(p, &args, 4, "PLAN_CONFLICT");
    assert_eq!(fs::read(&path).unwrap(), b"KEPT");
    let check2 = run(
        p,
        &[
            "write",
            "a",
            "--mode",
            "append",
            "--from",
            "payload",
            "--dry-run",
        ],
    );
    let plan2 = check2["plan"].as_str().unwrap();
    rejected(
        p,
        &[
            "write",
            "a",
            "--mode",
            "append",
            "--text",
            "xxxx",
            "--if-plan",
            plan2,
        ],
        4,
        "PLAN_CONFLICT",
    );
    let ok = run(
        p,
        &[
            "write",
            "a",
            "--mode",
            "append",
            "--from",
            "payload",
            "--if-plan",
            plan2,
        ],
    );
    assert_eq!(ok["bytes_written"], 8);
    assert_eq!(ok["input_bytes"], 4);
    assert_eq!(ok["committed"], true);
    assert_eq!(fs::read(&path).unwrap(), b"KEPTdata");
    rejected(
        p,
        &[
            "write",
            "a",
            "--mode",
            "append",
            "--from",
            "payload",
            "--if-plan",
            plan2,
        ],
        4,
        "PLAN_CONFLICT",
    );
    assert_eq!(fs::read(&path).unwrap(), b"KEPTdata");
}

#[test]
fn preflight_creation_and_validate_before_publication() {
    let d = workspace();
    let p = d.path();
    let dry = run(p, &["write", "a", "--text", "你好", "--dry-run"]);
    assert_eq!(dry["committed"], false);
    assert_eq!(dry["result_bytes"], 6);
    assert!(!p.join("a").exists());
    let plan = dry["plan"].as_str().unwrap();
    rejected(
        p,
        &["write", "other", "--text", "你好", "--if-plan", plan],
        4,
        "PLAN_CONFLICT",
    );
    run(p, &["write", "a", "--text", "你好", "--if-plan", plan]);
    let v = version(p, "a");
    rejected(
        p,
        &[
            "write",
            "a",
            "--mode",
            "append",
            "--if-version",
            &v,
            "--text",
            "hello",
            "--max-input-bytes",
            "4",
        ],
        3,
        "INPUT_LIMIT",
    );
    rejected(
        p,
        &[
            "write",
            "a",
            "--mode",
            "append",
            "--if-version",
            &v,
            "--text",
            "hello",
            "--max-bytes",
            "140",
        ],
        2,
        "BUDGET_TOO_SMALL",
    );
    rejected(
        p,
        &[
            "write",
            "a",
            "--mode",
            "replace",
            "--if-version",
            &v,
            "--text",
            "hello",
            "--max-tokens",
            "43",
        ],
        2,
        "BUDGET_TOO_SMALL",
    );
    assert_eq!(fs::read(p.join("a")).unwrap(), "你好".as_bytes());
    assert_eq!(version(p, "a"), v);
    assert_eq!(fs::read_dir(p).unwrap().count(), 1);
    let dry = run(p, &["write", "folder", "--kind", "directory", "--dry-run"]);
    assert_eq!(dry["committed"], false);
    assert!(!p.join("folder").exists());
}

#[test]
fn no_op_does_not_churn_versions_or_create_backups() {
    let d = workspace();
    let p = d.path();
    fs::write(p.join("f"), [0, 1, 255]).unwrap();
    let v = version(p, "f");
    for (mode, arg) in [("replace", "AAH/"), ("append", "")] {
        let result = run(
            p,
            &[
                "write",
                "f",
                "--mode",
                mode,
                "--if-version",
                &v,
                "--base64",
                arg,
                "--backup",
                "orig",
            ],
        );
        assert_eq!(result["committed"], false);
        assert_eq!(result["changed"], false);
        assert_eq!(result["bytes_written"], 0);
        assert_eq!(result["version"], v);
        assert_eq!(v, version(p, "f"));
        assert!(!p.join("orig").exists());
    }
    let result = run(
        p,
        &[
            "write",
            "f",
            "--mode",
            "replace",
            "--if-version",
            &v,
            "--base64",
            "/wA=",
            "--backup",
            "orig",
        ],
    );
    assert_eq!(result["backup"], "orig");
    assert_eq!(result["backup_version"], version(p, "orig"));
    assert_eq!(fs::read(p.join("orig")).unwrap(), [0, 1, 255]);
    assert_eq!(fs::read(p.join("f")).unwrap(), [255, 0]);
    let v = version(p, "f");
    rejected(
        p,
        &[
            "write",
            "f",
            "--mode",
            "append",
            "--if-version",
            &v,
            "--text",
            "Q",
            "--backup",
            "orig",
        ],
        4,
        "EXISTS",
    );
    assert_eq!(fs::read(p.join("orig")).unwrap(), [0, 1, 255]);
    assert_eq!(fs::read(p.join("f")).unwrap(), [255, 0]);
    assert_eq!(fs::read_dir(p).unwrap().count(), 2);
}

#[test]
fn stdin_and_range_updates_stage_every_byte_before_publish() {
    let d = workspace();
    let p = d.path();
    fs::write(p.join("a"), b"before").unwrap();
    fs::write(p.join("b"), b"abc\r\nX\r\nY").unwrap();
    let v = version(p, "a");
    let args = [
        "write",
        "a",
        "--mode",
        "replace",
        "--if-version",
        &v,
        "--from",
        "-",
        "--expect-bytes",
        "4",
    ];
    let bad = decode(&pipe(p, &args, b"abc"), 3);
    assert_eq!(bad["committed"], false);
    assert_eq!(fs::read(p.join("a")).unwrap(), b"before");
    let ok = decode(&pipe(p, &args, b"abc\n"), 0);
    assert_eq!(ok["bytes_written"], 4);
    let v = version(p, "a");
    run(
        p,
        &[
            "write",
            "a",
            "--mode",
            "append",
            "--if-version",
            &v,
            "--from",
            "b",
            "--lines",
            "2",
        ],
    );
    assert_eq!(fs::read(p.join("a")).unwrap(), b"abc\nX\r\n");
    assert_eq!(fs::read_dir(p).unwrap().count(), 2);
}

#[test]
fn hard_links_and_read_only_destinations_are_not_silently_replaced() {
    let d = workspace();
    let p = d.path();
    fs::write(p.join("file"), b"data").unwrap();
    fs::hard_link(p.join("file"), p.join("other")).unwrap();
    let v = version(p, "file");
    rejected(
        p,
        &[
            "write",
            "file",
            "--mode",
            "replace",
            "--if-version",
            &v,
            "--text",
            "new",
        ],
        3,
        "UNSUPPORTED",
    );
    fs::write(p.join("ro"), b"data").unwrap();
    let ro = p.join("ro");
    let original = fs::metadata(&ro).unwrap().permissions();
    let mut perms = original.clone();
    perms.set_readonly(true);
    fs::set_permissions(&ro, perms).unwrap();
    let v = version(p, "ro");
    let result = cmd(
        p,
        &[
            "write",
            "ro",
            "--mode",
            "replace",
            "--if-version",
            &v,
            "--text",
            "new",
        ],
    )
    .output()
    .unwrap();
    fs::set_permissions(&ro, original).unwrap();
    assert_eq!(decode(&result, 3)["error"]["code"], "ACCESS_DENIED");
    for f in ["file", "other", "ro"] {
        assert_eq!(fs::read(p.join(f)).unwrap(), b"data");
    }
}

#[test]
fn two_simultaneous_writers_from_one_version_can_only_commit_once() {
    use std::process::Stdio;
    let d = workspace();
    let p = d.path();
    fs::write(p.join("f"), vec![b'a'; 1024 * 1024]).unwrap();
    let v = version(p, "f");
    let children: Vec<_> = (0..6)
        .map(|i| {
            cmd(
                p,
                &[
                    "write",
                    "f",
                    "--mode",
                    "append",
                    "--if-version",
                    &v,
                    "--text",
                    &i.to_string(),
                ],
            )
            .stdout(Stdio::piped())
            .spawn()
            .unwrap()
        })
        .collect();
    let mut successes = 0;
    for child in children {
        let out = child.wait_with_output().unwrap();
        if out.status.success() {
            successes += 1;
        } else {
            assert_eq!(decode(&out, 4)["error"]["code"], "VERSION_CONFLICT");
        }
    }
    assert_eq!(successes, 1);
    assert_eq!(fs::metadata(p.join("f")).unwrap().len(), 1024 * 1024 + 1);
    assert_eq!(fs::read_dir(p).unwrap().count(), 1);
}

#[cfg(unix)]
#[test]
fn executable_permissions_survive() {
    use std::os::unix::fs::PermissionsExt;
    let d = workspace();
    let p = d.path();
    fs::write(p.join("run"), b"hello").unwrap();
    fs::set_permissions(p.join("run"), fs::Permissions::from_mode(0o751)).unwrap();
    let v = version(p, "run");
    run(
        p,
        &[
            "write",
            "run",
            "--mode",
            "append",
            "--if-version",
            &v,
            "--text",
            "!",
        ],
    );
    assert_eq!(
        fs::metadata(p.join("run")).unwrap().permissions().mode() & 0o777,
        0o751
    );
}

#[test]
fn text_updates_keep_the_existing_marker_and_never_append_a_second_one() {
    let d = workspace();
    let p = d.path();
    for (name, enc, marker) in [
        ("le", "utf-16le", &[255u8, 254][..]),
        ("be", "utf-16be", &[254, 255][..]),
        ("u8", "utf-8", &[239, 187, 191][..]),
    ] {
        let encoded = |s: &str| {
            let mut b = marker.to_vec();
            if enc == "utf-8" {
                b.extend_from_slice(s.as_bytes());
            } else {
                b.extend(s.encode_utf16().flat_map(|u| {
                    if enc == "utf-16le" {
                        u.to_le_bytes()
                    } else {
                        u.to_be_bytes()
                    }
                }));
            }
            b
        };
        let created = run(
            p,
            &[
                "write",
                name,
                "--text",
                "测\r\n",
                "--encoding",
                enc,
                "--bom",
            ],
        );
        assert_eq!(fs::read(p.join(name)).unwrap(), encoded("测\r\n"));
        let done = run(
            p,
            &[
                "write",
                name,
                "--mode",
                "append",
                "--text",
                "试🐾",
                "--if-version",
                created["version"].as_str().unwrap(),
            ],
        );
        assert_eq!(done["encoding"], enc);
        assert_eq!(fs::read(p.join(name)).unwrap(), encoded("测\r\n试🐾"));
        let v = done["version"].as_str().unwrap();
        rejected(
            p,
            &[
                "write",
                name,
                "--mode",
                "append",
                "--if-version",
                v,
                "--text",
                "x",
                "--encoding",
                "gbk",
            ],
            3,
            "INVALID_DATA",
        );
        run(
            p,
            &[
                "write",
                name,
                "--mode",
                "replace",
                "--if-version",
                v,
                "--text",
                "新",
            ],
        );
        assert_eq!(fs::read(p.join(name)).unwrap(), encoded("新"));
    }
}

#[test]
fn legacy_text_must_round_trip_and_incomplete_units_cannot_be_appended_to() {
    let d = workspace();
    let p = d.path();
    let a = run(
        p,
        &["write", "legacy", "--text", "中文", "--encoding", "gbk"],
    );
    assert_eq!(
        fs::read(p.join("legacy")).unwrap(),
        [0xd6, 0xd0, 0xce, 0xc4]
    );
    let v = a["version"].as_str().unwrap();
    rejected(
        p,
        &[
            "write",
            "legacy",
            "--mode",
            "append",
            "--if-version",
            v,
            "--text",
            "x",
        ],
        3,
        "INVALID_DATA",
    );
    rejected(
        p,
        &[
            "write",
            "legacy",
            "--mode",
            "append",
            "--if-version",
            v,
            "--text",
            "🐾",
            "--encoding",
            "gbk",
        ],
        3,
        "INVALID_DATA",
    );
    run(
        p,
        &[
            "write",
            "legacy",
            "--mode",
            "append",
            "--if-version",
            v,
            "--text",
            "中",
            "--encoding",
            "gbk",
        ],
    );
    assert_eq!(
        fs::read(p.join("legacy")).unwrap(),
        [0xd6, 0xd0, 0xce, 0xc4, 0xd6, 0xd0]
    );
    for original in [
        &[255u8, 254, 65][..],
        &[0xfe, 0xff, 0xd8, 0x20][..],
        &[65, 0, 66][..],
        &[b'a', 255][..],
    ] {
        fs::write(p.join("bad"), original).unwrap();
        let v = version(p, "bad");
        rejected(
            p,
            &[
                "write",
                "bad",
                "--mode",
                "append",
                "--if-version",
                &v,
                "--text",
                "x",
            ],
            3,
            "INVALID_DATA",
        );
        assert_eq!(fs::read(p.join("bad")).unwrap(), original);
    }
    rejected(
        p,
        &["write", "no", "--base64", "YQ==", "--bom"],
        2,
        "INVALID_ARGUMENT",
    );
    rejected(
        p,
        &[
            "write",
            "no",
            "--text",
            "hi",
            "--encoding",
            "windows-1252",
            "--bom",
        ],
        2,
        "INVALID_ARGUMENT",
    );
    assert!(!p.join("no").exists());
}

#[test]
fn a_preview_cannot_be_replayed_in_another_working_directory() {
    let a = workspace();
    let b = workspace();
    let plan = run(a.path(), &["write", "report", "--text", "ok", "--dry-run"]);
    rejected(
        b.path(),
        &[
            "write",
            "report",
            "--text",
            "ok",
            "--if-plan",
            plan["plan"].as_str().unwrap(),
        ],
        4,
        "PLAN_CONFLICT",
    );
    assert!(!b.path().join("report").exists());
}

#[cfg(windows)]
#[test]
fn ntfs_metadata_and_named_streams_are_not_discarded() {
    let d = workspace();
    let p = d.path();
    fs::write(p.join("log"), "ok").unwrap();
    if fs::write(p.join("log:note"), b"keep").is_err() {
        return;
    }
    let v = version(p, "log");
    rejected(
        p,
        &[
            "write",
            "log",
            "--text",
            "change",
            "--mode",
            "replace",
            "--if-version",
            &v,
        ],
        3,
        "UNSUPPORTED",
    );
    assert_eq!(fs::read(p.join("log")).unwrap(), b"ok");
    assert_eq!(fs::read(p.join("log:note")).unwrap(), b"keep");
}

#[test]
fn an_unencodable_preview_or_conflicting_backup_leaves_nothing_behind() {
    let d = workspace();
    let p = d.path();
    fs::write(p.join("log"), "ok").unwrap();
    let v = version(p, "log");
    rejected(
        p,
        &[
            "write",
            "log",
            "--text",
            "new",
            "--mode",
            "append",
            "--if-version",
            &v,
            "--backup",
            "log",
        ],
        4,
        "EXISTS",
    );
    rejected(
        p,
        &[
            "write",
            "log",
            "--text",
            "new",
            "--mode",
            "replace",
            "--if-version",
            &v,
            "--backup",
            "before",
            "--max-bytes",
            "160",
        ],
        2,
        "BUDGET_TOO_SMALL",
    );
    assert_eq!(fs::read_dir(p).unwrap().count(), 1);
}

#[test]
fn both_versions_are_returned_to_restore_without_trusting_a_changed_backup() {
    let dir = workspace();
    let p = dir.path();
    fs::write(p.join("note"), b"original").unwrap();
    let old = version(p, "note");
    let edit = [
        "edit",
        "note",
        "--old",
        "original",
        "--new",
        "ready",
        "--backup",
        "note.bak",
        "--if-version",
        &old,
    ];
    let done = run(p, &edit);
    assert_eq!(done["backup_version"], version(p, "note.bak"));
    assert_ne!(done["backup_version"], old);
    let restore = [
        "write",
        "note",
        "--mode",
        "replace",
        "--from",
        "note.bak",
        "--if-source-version",
        done["backup_version"].as_str().unwrap(),
        "--if-version",
        done["version"].as_str().unwrap(),
    ];
    fs::write(p.join("note.bak"), b"substituted").unwrap();
    rejected(p, &restore, 4, "VERSION_CONFLICT");
    assert_eq!(fs::read(p.join("note")).unwrap(), b"ready");

    // Leave room for the old receipt but not for the backup version.
    let mut smaller = done.clone();
    smaller.as_object_mut().unwrap().remove("backup_version");
    let cap = (smaller.to_string().len() + 1).to_string();
    fs::write(p.join("test"), b"original").unwrap();
    rejected(
        p,
        &[
            "edit",
            "test",
            "--old",
            "original",
            "--new",
            "ready",
            "--backup",
            "test.bak",
            "--if-version",
            &version(p, "test"),
            "--max-bytes",
            &cap,
        ],
        2,
        "BUDGET_TOO_SMALL",
    );
    assert_eq!(fs::read(p.join("test")).unwrap(), b"original");
    assert!(!p.join("test.bak").exists());
    assert_eq!(fs::read_dir(p).unwrap().count(), 3);
}
