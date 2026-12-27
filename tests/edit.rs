mod common;
use common::*;
use serde_json::json;
use std::{fs, path::Path};

fn setup(file: &str, bytes: impl AsRef<[u8]>) -> (tempfile::TempDir, String) {
    let d = workspace();
    fs::write(d.path().join(file), bytes).unwrap();
    let v = run(d.path(), &["inspect", file])["version"]
        .as_str()
        .unwrap()
        .to_owned();
    (d, v)
}
fn reject(p: &Path, args: &[&str], exit: i32, code: &str) {
    let v = decode(&cmd(p, args).output().unwrap(), exit);
    assert_eq!(v["error"]["code"], code, "{v}");
    assert_eq!(v["committed"], false, "{v}");
}

#[cfg(windows)]
#[test]
fn sharing_violation_reports_a_busy_file_without_claiming_the_version_changed() {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ;

    let tmp = workspace();
    let root = tmp.path();
    let path = root.join("busy.txt");
    fs::write(&path, b"one\n").unwrap();
    let mut args = vec!["edit", "busy.txt", "--old", "one", "--new", "two"];
    args.push("--dry-run");
    let preview = run(root, &args);
    args.pop();
    args.extend(["--if-plan", preview["plan"].as_str().unwrap(), "--verify"]);
    let handle = fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(&path)
        .unwrap();
    let blocked = decode(&cmd(root, &args).output().unwrap(), 4);
    assert_eq!(blocked["committed"], false);
    assert_eq!(blocked["error"]["code"], "VERSION_CONFLICT");
    let message = blocked["error"]["message"].as_str().unwrap();
    assert!(message.contains("in use"), "{message}");
    assert_eq!(fs::read(&path).unwrap(), b"one\n");
    drop(handle);
    let result = run(root, &args);
    assert_eq!(result["verified"], true);
    assert_eq!(fs::read(path).unwrap(), b"two\n");
}

#[cfg(windows)]
#[test]
fn sharing_violation_at_install_keeps_the_backup_and_reports_the_busy_file() {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{FILE_SHARE_READ, FILE_SHARE_WRITE};
    let (tmp, _) = setup("busy.txt", b"red\n");
    let root = tmp.path();
    let mut args = vec![
        "edit",
        "busy.txt",
        "--old",
        "red",
        "--new",
        "blue",
        "--backup",
        "busy.bak",
        "--dry-run",
    ];
    let pre = run(root, &args);
    args.pop();
    args.extend(["--if-plan", pre["plan"].as_str().unwrap(), "--verify"]);
    let _open = fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .open(root.join("busy.txt"))
        .unwrap();
    let denied = decode(&cmd(root, &args).output().unwrap(), 4);
    assert_eq!(denied["error"]["code"], "VERSION_CONFLICT");
    assert!(denied["error"]["message"]
        .as_str()
        .unwrap()
        .contains("in use"));
    assert_eq!(denied["committed"], false);
    assert_eq!(denied["backup"], "busy.bak");
    assert_eq!(fs::read(root.join("busy.txt")).unwrap(), b"red\n");
    assert_eq!(fs::read(root.join("busy.bak")).unwrap(), b"red\n");
}

#[test]
fn review_exact_ranges_without_leaking_values_then_apply_once() {
    let source = "\u{feff}机密=abcd\r\nport=8080\r\nend";
    let (d, v) = setup("demo.ini", source);
    let p = d.path();
    let start = source.find("8080").unwrap();
    let mut args = vec![
        "edit",
        "demo.ini",
        "--old",
        "8080",
        "--new",
        "9090",
        "--dry-run",
    ];
    let plan = run(p, &args);
    assert_eq!(plan["previous_version"], v);
    assert_eq!(plan["change_count"], 1);
    assert_eq!(plan["changes"][0]["start"], start);
    assert_eq!(plan["changes"][0]["end"], start + 4);
    assert_eq!(plan["changes"][0]["insert_bytes"], 4);
    assert!(!plan.to_string().contains("abcd"));
    assert!(plan["changes"][0].get("before").is_none());
    assert_eq!(plan["committed"], false);
    assert_eq!(fs::read_to_string(p.join("demo.ini")).unwrap(), source);
    args.push("--show-changes");
    let detailed = run(p, &args);
    assert_eq!(detailed["changes"][0]["before"], "8080");
    assert_eq!(detailed["changes"][0]["after"], "9090");
    assert_eq!(plan["plan"], detailed["plan"]);
    args.truncate(6);
    reject(p, &args, 2, "INVALID_ARGUMENT");
    let key = plan["plan"].as_str().unwrap();
    args.extend(["--if-plan", key]);
    let applied = run(p, &args);
    assert_eq!(applied["state"], "done");
    assert_eq!(applied["committed"], true);
    assert_eq!(
        applied["version"],
        run(p, &["inspect", "demo.ini"])["version"]
    );
    assert_eq!(
        fs::read_to_string(p.join("demo.ini")).unwrap(),
        source.replace("8080", "9090")
    );
    reject(
        p,
        &[
            "edit",
            "demo.ini",
            "--old",
            "9090",
            "--new",
            "0",
            "--if-version",
            &v,
        ],
        4,
        "VERSION_CONFLICT",
    );
}

#[test]
fn require_an_explicit_count_and_never_cascade_replacements() {
    let (d, v) = setup("a", "cat dog cat");
    let p = d.path();
    for word in ["cat", "missing"] {
        reject(
            p,
            &[
                "edit",
                "a",
                "--old",
                word,
                "--new",
                "hello",
                "--if-version",
                &v,
            ],
            4,
            "MATCH_COUNT",
        );
    }
    reject(
        p,
        &["edit", "a", "--old", "", "--new", "v", "--if-version", &v],
        2,
        "INVALID_ARGUMENT",
    );
    let edits = r#"[{"old":"cat","new":"dog","expect_matches":2},{"old":"dog","new":"🐾"}]"#;
    let done = run(
        p,
        &[
            "edit",
            "a",
            "--edits",
            edits,
            "--if-version",
            &v,
            "--backup",
            "orig",
        ],
    );
    assert_eq!(done["change_count"], 3);
    assert_eq!(fs::read_to_string(p.join("a")).unwrap(), "dog 🐾 dog");
    assert_eq!(fs::read_to_string(p.join("orig")).unwrap(), "cat dog cat");
}

#[test]
fn line_replacement_preserves_bom_local_newlines_and_final_line_state() {
    for little in [false, true] {
        let wide = |s: &str| {
            s.encode_utf16()
                .flat_map(|n| {
                    if little {
                        n.to_le_bytes()
                    } else {
                        n.to_be_bytes()
                    }
                })
                .collect::<Vec<_>>()
        };
        let (d, v) = setup("win.txt", wide("\u{feff}甲\r\n乙🐾\r\n丙\r\n丁"));
        let p = d.path();
        let edits = json!([
            {"lines":"4","text":"END"},
            {"lines":"1","text":"one\ntwo"},
            {"lines":"2-3","delete":true}
        ]);
        let done = decode(
            &pipe(
                p,
                &["edit", "win.txt", "--edits", "-", "--if-version", &v],
                edits.to_string().as_bytes(),
            ),
            0,
        );
        assert_eq!(done["change_count"], 3);
        assert_eq!(
            done["encoding"],
            if little { "utf-16le" } else { "utf-16be" }
        );
        assert_eq!(
            fs::read(p.join("win.txt")).unwrap(),
            wide("\u{feff}one\r\ntwo\r\nEND")
        );
    }
}

#[test]
fn json_pointer_splices_only_existing_nodes_and_refuses_duplicate_keys() {
    let source =
        "\u{feff}{ \"a/b\" : [{\"~v\" : 1.00e+05}], \"other\" : [1,  2], \"label\" : \"旧\" }\r\n";
    let (d, v) = setup("settings.json", source);
    let p = d.path();
    reject(
        p,
        &[
            "edit",
            "settings.json",
            "--path",
            "/missing",
            "--json",
            "1",
            "--if-version",
            &v,
        ],
        3,
        "NOT_FOUND",
    );
    reject(
        p,
        &[
            "edit",
            "settings.json",
            "--path",
            "/other",
            "--json",
            "01",
            "--if-version",
            &v,
        ],
        3,
        "INVALID_DATA",
    );
    let patch = json!([{"path":"/a~1b/0/~0v","json":"9876543210987654321098765"},{"path":"/label","text":"新\"值"}]);
    run(
        p,
        &[
            "edit",
            "settings.json",
            "--edits",
            &patch.to_string(),
            "--if-version",
            &v,
        ],
    );
    assert_eq!(
        fs::read_to_string(p.join("settings.json")).unwrap(),
        source
            .replace("1.00e+05", "9876543210987654321098765")
            .replace("旧", "新\\\"值")
    );
    let original = r#"{"a":{"b":1},"\u0061":{"b":2}}"#;
    let (d, v) = setup("dup", original);
    reject(
        d.path(),
        &[
            "edit",
            "dup",
            "--path",
            "/a/b",
            "--json",
            "3",
            "--if-version",
            &v,
        ],
        4,
        "AMBIGUOUS_PATH",
    );
    assert_eq!(fs::read_to_string(d.path().join("dup")).unwrap(), original);
}

#[test]
fn byte_offsets_are_original_half_open_positions_even_when_lengths_change() {
    let (d, v) = setup("data.bin", [0xff, 15, 0, 23, 54]);
    let p = d.path();
    let patches = r#"[{"bytes":"5:5","base64":"AAE="},{"bytes":"1:2","delete":true},{"bytes":"2:4","base64":"BA=="}]"#;
    let r = run(
        p,
        &[
            "edit",
            "data.bin",
            "--edits",
            patches,
            "--if-version",
            &v,
            "--expect-bytes",
            "5",
        ],
    );
    assert_eq!(r["bytes_written"], 5);
    assert_eq!(fs::read(p.join("data.bin")).unwrap(), [255, 4, 54, 0, 1]);
}

#[test]
fn an_invalid_or_overlapping_step_and_a_tiny_reply_leave_every_byte_alone() {
    let (d, v) = setup("f", "alpha\nbravo\ncharlie\n");
    let p = d.path();
    for (patch, exit, code) in [
        (
            r#"[{"lines":"1","text":"ok"},{"old":"alpha","new":"no"}]"#,
            4,
            "OVERLAP",
        ),
        (
            r#"[{"lines":"1","text":"ok"},{"lines":"9","delete":true}]"#,
            2,
            "INVALID_ARGUMENT",
        ),
        (
            r#"[{"old":"alpha","new":"ok"},{"old":"no","new":"?"}]"#,
            4,
            "MATCH_COUNT",
        ),
        (
            r#"[{"bytes":"1:2","text":"a"},{"bytes":"1:1","text":"b"}]"#,
            4,
            "OVERLAP",
        ),
        (
            r#"[{"old":"alpha","new":"ok","other":1}]"#,
            2,
            "INVALID_ARGUMENT",
        ),
        (
            r#"[{"path":"/a","json":"true","lines":"1"}]"#,
            2,
            "INVALID_ARGUMENT",
        ),
        (
            r#"[{"lines":"2","text":"ok","delete":true}]"#,
            2,
            "INVALID_ARGUMENT",
        ),
        (
            r#"[{"bytes":"1:2","text":"ok"},{"lines":"2","delete":true}]"#,
            2,
            "INVALID_ARGUMENT",
        ),
        ("[]", 2, "INVALID_ARGUMENT"),
    ] {
        reject(
            p,
            &[
                "edit",
                "f",
                "--edits",
                patch,
                "--if-version",
                &v,
                "--backup",
                "b",
            ],
            exit,
            code,
        );
    }
    reject(
        p,
        &[
            "edit",
            "f",
            "--lines",
            "2",
            "--text",
            "hi",
            "--if-version",
            &v,
            "--max-bytes",
            "130",
            "--backup",
            "b",
        ],
        2,
        "BUDGET_TOO_SMALL",
    );
    reject(
        p,
        &[
            "edit",
            "f",
            "--bytes",
            "0:1",
            "--text",
            "hi",
            "--if-version",
            &v,
            "--max-input-bytes",
            "1",
        ],
        3,
        "INPUT_LIMIT",
    );
    assert_eq!(
        fs::read_to_string(p.join("f")).unwrap(),
        "alpha\nbravo\ncharlie\n"
    );
    assert_eq!(fs::read_dir(p).unwrap().count(), 1);
}

#[test]
fn non_unicode_legacy_files_reject_unrepresentable_edits() {
    let (d, v) = setup("legacy", [0x80, b'x', b'\n']);
    let p = d.path();
    reject(
        p,
        &[
            "edit",
            "legacy",
            "--encoding",
            "windows-1252",
            "--old",
            "x",
            "--new",
            "猫",
            "--if-version",
            &v,
        ],
        3,
        "INVALID_DATA",
    );
    run(
        p,
        &[
            "edit",
            "legacy",
            "--encoding",
            "windows-1252",
            "--old",
            "€",
            "--new",
            "é",
            "--if-version",
            &v,
        ],
    );
    assert_eq!(fs::read(p.join("legacy")).unwrap(), [0xe9, b'x', b'\n']);
}

#[test]
fn output_creates_a_reviewable_candidate_even_from_read_only_input() {
    let (d, v) = setup("source.json", r#"{"timeout":30,"rest":1.20}"#);
    let p = d.path();
    let initial = fs::metadata(p.join("source.json")).unwrap().permissions();
    let mut readonly = initial.clone();
    readonly.set_readonly(true);
    fs::set_permissions(p.join("source.json"), readonly).unwrap();
    let draft = cmd(
        p,
        &[
            "edit",
            "source.json",
            "--path",
            "/timeout",
            "--json",
            "45",
            "--output",
            "proposed.json",
            "--dry-run",
        ],
    )
    .output()
    .unwrap();
    let plan: serde_json::Value = serde_json::from_slice(&draft.stdout).unwrap();
    let ok = cmd(
        p,
        &[
            "edit",
            "source.json",
            "--path",
            "/timeout",
            "--json",
            "45",
            "--output",
            "proposed.json",
            "--if-plan",
            plan["plan"].as_str().unwrap_or("missing"),
        ],
    )
    .output()
    .unwrap();
    fs::set_permissions(p.join("source.json"), initial).unwrap();
    let draft = decode(&draft, 0);
    assert_eq!(draft["resource"], "proposed.json");
    assert_eq!(draft["source"]["resource"], "source.json");
    assert_eq!(draft["source"]["version"], v);
    let result = decode(&ok, 0);
    assert_eq!(result["committed"], true);
    assert_eq!(
        result["version"],
        run(p, &["inspect", "proposed.json"])["version"]
    );
    assert_eq!(
        fs::read_to_string(p.join("source.json")).unwrap(),
        r#"{"timeout":30,"rest":1.20}"#
    );
    assert_eq!(
        fs::read_to_string(p.join("proposed.json")).unwrap(),
        r#"{"timeout":45,"rest":1.20}"#
    );
    reject(
        p,
        &[
            "edit",
            "source.json",
            "--path",
            "/timeout",
            "--json",
            "1",
            "--output",
            "proposed.json",
        ],
        4,
        "EXISTS",
    );
    reject(
        p,
        &[
            "edit",
            "source.json",
            "--path",
            "/timeout",
            "--json",
            "8",
            "--output",
            "source.json",
        ],
        4,
        "EXISTS",
    );
    reject(
        p,
        &[
            "edit",
            "source.json",
            "--path",
            "/timeout",
            "--json",
            "1",
            "--output",
            "xx",
            "--if-version",
            "bad",
        ],
        4,
        "VERSION_CONFLICT",
    );
    reject(
        p,
        &[
            "edit",
            "source.json",
            "--path",
            "/timeout",
            "--json",
            "1",
            "--output",
            "xx",
            "--backup",
            "yy",
        ],
        2,
        "INVALID_ARGUMENT",
    );
    let same = run(
        p,
        &[
            "edit",
            "source.json",
            "--path",
            "/timeout",
            "--json",
            "30",
            "--output",
            "identical",
        ],
    );
    assert_eq!(same["committed"], true);
    assert_eq!(
        fs::read(p.join("identical")).unwrap(),
        fs::read(p.join("source.json")).unwrap()
    );
}

#[test]
fn non_unique_substrings_can_overlap_and_a_small_preview_keeps_the_guard() {
    let (d, v) = setup("overlap", "ababa");
    reject(
        d.path(),
        &[
            "edit",
            "overlap",
            "--old",
            "aba",
            "--new",
            "C",
            "--if-version",
            &v,
        ],
        4,
        "MATCH_COUNT",
    );
    assert_eq!(fs::read(d.path().join("overlap")).unwrap(), b"ababa");
    let (d, _) = setup("short", "X".repeat(120));
    let p = d.path();
    let out = cmd(
        p,
        &[
            "edit",
            "short",
            "--old",
            "X",
            "--new",
            "Y",
            "--expect-matches",
            "120",
            "--dry-run",
            "--max-bytes",
            "450",
        ],
    )
    .output()
    .unwrap();
    let plan = decode(&out, 0);
    assert!(out.stdout.len() <= 450);
    assert_eq!(plan["change_count"], 120);
    assert!(plan["plan"].is_string());
    assert_eq!(
        plan["changes_omitted"].as_u64().unwrap()
            + plan["changes"].as_array().unwrap().len() as u64,
        120
    );
    assert_eq!(fs::read(p.join("short")).unwrap(), b"X".repeat(120));
}

#[test]
fn text_beyond_the_json_limit_crosses_chunk_edges_without_a_whole_line_buffer() {
    use std::io::{Read, Seek, SeekFrom, Write};
    let w = workspace();
    let p = w.path();
    let path = p.join("large.log");
    let mut file = fs::File::create(&path).unwrap();
    let block = vec![b'z'; 256 * 1024];
    file.write_all(&block[..block.len() - 2]).unwrap();
    file.write_all("🦀甲\r\nchange me\r\n".as_bytes()).unwrap();
    for _ in 0..128 {
        file.write_all(&block).unwrap();
    }
    file.write_all(b"\nuntouched").unwrap();
    let orig = file.metadata().unwrap().len();
    drop(file);
    let edits = r#"[{"old":"z🦀甲","new":"Z中"},{"lines":"2","text":"new\nrow"}]"#;
    let draft = run(
        p,
        &[
            "edit",
            "large.log",
            "--edits",
            edits,
            "--output",
            "candidate.log",
            "--dry-run",
            "--show-changes",
        ],
    );
    assert_eq!(draft["changes"][0]["start"], block.len() - 3);
    assert_eq!(draft["changes"][1]["before"], "change me\r\n");
    let result = run(
        p,
        &[
            "edit",
            "large.log",
            "--edits",
            edits,
            "--output",
            "candidate.log",
            "--if-plan",
            draft["plan"].as_str().unwrap(),
        ],
    );
    assert_eq!(result["bytes_written"], draft["result_bytes"]);
    let mut out = fs::File::open(p.join("candidate.log")).unwrap();
    out.seek(SeekFrom::Start((block.len() - 3) as u64)).unwrap();
    let expected = "Z中\r\nnew\r\nrow\r\nzz".as_bytes();
    let mut bytes = vec![0; expected.len()];
    out.read_exact(&mut bytes).unwrap();
    assert_eq!(bytes, expected);
    out.seek(SeekFrom::End(-10)).unwrap();
    let mut tail = String::new();
    out.read_to_string(&mut tail).unwrap();
    assert_eq!(tail, "\nuntouched");
    assert_eq!(fs::metadata(&path).unwrap().len(), orig);
}

#[test]
fn editing_must_not_create_json_the_reader_cannot_reopen() {
    let original = r#"{"meta":{"settings":42}}"#;
    let (dir, v) = setup("test.json", original);
    let p = dir.path();
    let deep = format!("{}1{}", "[".repeat(126), "]".repeat(126));
    for value in [&deep[..], r#"{"route":[{"a":1,"\u0061":2}]}"#] {
        reject(
            p,
            &[
                "edit",
                "test.json",
                "--path",
                "/meta/settings",
                "--json",
                value,
                "--if-version",
                &v,
            ],
            3,
            "INVALID_DATA",
        );
        assert_eq!(fs::read_to_string(p.join("test.json")).unwrap(), original);
    }
    let valid = format!("{}1{}", "[".repeat(125), "]".repeat(125));
    run(
        p,
        &[
            "edit",
            "test.json",
            "--path",
            "/meta/settings",
            "--json",
            &valid,
            "--if-version",
            &v,
        ],
    );
    assert_eq!(
        fs::read_to_string(p.join("test.json")).unwrap(),
        original.replace("42", &valid)
    );
}

#[test]
fn refuse_repeated_keys_in_an_edit_list_before_touching_the_file() {
    let (dir, v) = setup("a", "one two");
    let patch = r#"[{"old":"one","\u006fld":"two","new":"three"}]"#;
    let out = cmd(
        dir.path(),
        &["edit", "a", "--edits", patch, "--if-version", &v],
    )
    .output()
    .unwrap();
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    assert_eq!(fs::read(dir.path().join("a")).unwrap(), b"one two");
}

#[test]
fn insert_around_unterminated_and_bom_marked_lines_without_retyping_them() {
    for (source, expected) in [
        (
            "first\r\nsecond\r\nthird",
            "zero\r\nfirst\r\nsecond\r\nthird\r\nfourth\r\nfifth",
        ),
        (
            "\u{feff}first\nsecond\nthird\n",
            "\u{feff}zero\nfirst\nsecond\nthird\nfourth\nfifth\n",
        ),
    ] {
        let (dir, v) = setup("input", source);
        let p = dir.path();
        let patch = r#"[{"lines":"3","insert":"after","text":"fourth\nfifth\n"},{"lines":"1","insert":"before","text":"zero"}]"#;
        let preview = run(
            p,
            &[
                "edit",
                "input",
                "--edits",
                patch,
                "--dry-run",
                "--show-changes",
            ],
        );
        let first = &preview["changes"][0];
        let last = &preview["changes"][1];
        assert_eq!(first["insert"], "before");
        assert_eq!(
            first["start"],
            if source.starts_with('\u{feff}') { 3 } else { 0 }
        );
        assert_eq!(first["start"], first["end"]);
        assert_eq!(first["before"], "");
        assert_eq!(last["insert"], "after");
        assert_eq!(last["start"], source.len());
        assert_eq!(last["start"], last["end"]);
        run(
            p,
            &[
                "edit",
                "input",
                "--edits",
                patch,
                "--if-version",
                &v,
                "--if-plan",
                preview["plan"].as_str().unwrap(),
            ],
        );
        assert_eq!(fs::read_to_string(p.join("input")).unwrap(), expected);
    }
}

#[test]
fn insertion_checks_encoding_selectors_and_shared_boundaries() {
    let wide = |s: &str| {
        s.encode_utf16()
            .flat_map(u16::to_be_bytes)
            .collect::<Vec<_>>()
    };
    let source = wide("\u{feff}标题\r\n猫🐾\r\n结束");
    let (dir, v) = setup("note", &source);
    let p = dir.path();
    run(
        p,
        &[
            "edit", "note", "--lines", "1-2", "--insert", "after", "--text", "一\n二", "--output",
            "new",
        ],
    );
    assert_eq!(
        fs::read(p.join("new")).unwrap(),
        wide("\u{feff}标题\r\n猫🐾\r\n一\r\n二\r\n结束")
    );
    for extra in [
        vec!["--lines", "2", "--insert", "after", "--delete"],
        vec!["--lines", "2", "--insert", "start", "--text", "?"],
        vec!["--bytes", "2:2", "--insert", "after", "--text", "?"],
        vec!["--insert", "after", "--old", "猫", "--new", "狗"],
        vec!["--lines", "4", "--insert", "after", "--text", "?"],
    ] {
        let mut args = vec!["edit", "note", "--if-version", &v];
        args.extend(extra);
        reject(p, &args, 2, "INVALID_ARGUMENT");
    }
    let same =
        r#"[{"lines":"1","insert":"after","text":"a"},{"lines":"2","insert":"before","text":"b"}]"#;
    reject(
        p,
        &["edit", "note", "--edits", same, "--if-version", &v],
        4,
        "OVERLAP",
    );
    assert_eq!(fs::read(p.join("note")).unwrap(), source);
}

#[test]
fn structured_edits_keep_the_result_within_the_json_reader_limit() {
    // Pad with insignificant whitespace so a one-byte increase crosses the
    // limit without materializing millions of data items.
    for (body, opts) in [
        (r#"{"a":1}"#, vec![]),
        (r#"[{"id":1,"a":1}]"#, vec!["--where", "id === 1"]),
    ] {
        let mut data = body.as_bytes().to_vec();
        data.resize(32 * 1024 * 1024, b' ');
        let (dir, v) = setup("doc.json", &data);
        let p = dir.path();
        let mut cmd = vec![
            "edit",
            "doc.json",
            "--path",
            "/a",
            "--json",
            "10",
            "--backup",
            "before",
            "--if-version",
            &v,
        ];
        cmd.extend(opts);
        reject(p, &cmd, 3, "INPUT_LIMIT");
        assert_eq!(fs::read(p.join("doc.json")).unwrap(), data);
        assert!(!p.join("before").exists());
    }
}

#[cfg(windows)]
fn set_fixture_attributes(path: &Path, flags: u32) {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::SetFileAttributesW;
    let wide: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: the test path is terminated and live through the call.
    assert_ne!(unsafe { SetFileAttributesW(wide.as_ptr(), flags) }, 0);
}

#[cfg(windows)]
#[test]
fn windows_edits_and_backups_preserve_file_indexing_independently_of_parent() {
    use std::os::windows::fs::MetadataExt;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_NORMAL as NORMAL, FILE_ATTRIBUTE_NOT_CONTENT_INDEXED as EXCLUDED,
    };
    let excluded = |p: &Path| fs::metadata(p).unwrap().file_attributes() & EXCLUDED != 0;
    for parent in [NORMAL, EXCLUDED] {
        for original in [NORMAL, EXCLUDED] {
            let w = workspace();
            let root = w.path();
            set_fixture_attributes(root, parent);
            let target = root.join("config.ini");
            fs::write(&target, b"port=8080\n").unwrap();
            set_fixture_attributes(&target, original);
            let expected = original == EXCLUDED;
            assert_eq!(excluded(root), parent == EXCLUDED);
            assert_eq!(excluded(&target), expected);
            let mut edit = vec![
                "edit",
                "config.ini",
                "--old",
                "8080",
                "--new",
                "9090",
                "--backup",
                "saved.ini",
                "--dry-run",
            ];
            let preview = run(root, &edit);
            assert_eq!(preview["committed"], false);
            assert!(!root.join("saved.ini").exists());
            assert_eq!(excluded(&target), expected);
            assert_eq!(fs::read(&target).unwrap(), b"port=8080\n");
            edit.pop();
            edit.extend(["--if-plan", preview["plan"].as_str().unwrap(), "--verify"]);
            let receipt = run(root, &edit);
            assert_eq!(receipt["verified"], true);
            assert_eq!(receipt["committed"], true);
            assert_eq!(fs::read(&target).unwrap(), b"port=9090\n");
            assert_eq!(fs::read(root.join("saved.ini")).unwrap(), b"port=8080\n");
            assert_eq!(
                excluded(&target),
                expected,
                "parent={parent}, file={original}"
            );
            assert_eq!(excluded(&root.join("saved.ini")), expected);
            assert_eq!(fs::read_dir(root).unwrap().count(), 2);
        }
    }
}

#[cfg(windows)]
#[test]
fn windows_unindexed_does_not_grant_permission_to_discard_other_metadata() {
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_NOT_CONTENT_INDEXED,
    };
    let w = workspace();
    let root = w.path();
    fs::write(root.join("hidden"), b"").unwrap();
    set_fixture_attributes(
        &root.join("hidden"),
        FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_NOT_CONTENT_INDEXED,
    );
    reject(
        root,
        &[
            "write",
            "hidden",
            "--mode",
            "append",
            "--text",
            "x",
            "--dry-run",
        ],
        3,
        "UNSUPPORTED",
    );
    assert!(fs::read(root.join("hidden")).unwrap().is_empty());
}

#[cfg(windows)]
#[test]
fn windows_inherited_exclusion_survives_create_and_both_append_strategies() {
    use std::os::windows::fs::MetadataExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NOT_CONTENT_INDEXED as EXCLUDED;
    let w = workspace();
    let root = w.path();
    let dir = root.join("scratch");
    fs::create_dir(&dir).unwrap();
    set_fixture_attributes(&dir, EXCLUDED);
    let file = dir.join("events.log");
    let excluded = || fs::metadata(&file).unwrap().file_attributes() & EXCLUDED != 0;
    let mut receipt = run(root, &["write", "scratch/events.log", "--text", "one\n"]);
    assert!(excluded());
    for strategy in ["staged", "direct"] {
        receipt = run(
            root,
            &[
                "write",
                "scratch/events.log",
                "--mode",
                "append",
                "--strategy",
                strategy,
                "--text",
                "row\n",
                "--if-version",
                receipt["version"].as_str().unwrap(),
            ],
        );
        assert_eq!(receipt["committed"], true);
        assert!(excluded(), "{strategy}");
    }
    assert_eq!(fs::read(file).unwrap(), b"one\nrow\nrow\n");
}
