mod common;
use common::*;
use serde_json::json;
use std::{fs, path::Path};

fn version(dir: &Path, file: &str) -> String {
    run(dir, &["inspect", file])["version"]
        .as_str()
        .unwrap()
        .to_owned()
}
fn reject(dir: &Path, args: &[&str], exit: i32, code: &str) {
    let r = decode(&cmd(dir, args).output().unwrap(), exit);
    assert_eq!(r["error"]["code"], code, "{r}");
    assert_eq!(r["committed"], false, "{r}");
}

#[test]
fn last_column_edits_leave_a_lone_cr_and_the_next_row_intact() {
    let w = workspace();
    let d = w.path();
    let path = d.join("a.csv");
    fs::write(&path, b"id,n\r1,old\r2,keep\r").unwrap();
    let args = [
        "edit", "a.csv", "--where", "id=1", "--field", "n", "--text", "new",
    ];
    let preview = run(d, &[&args[..], &["--dry-run"]].concat());
    let plan = preview["plan"].as_str().unwrap();
    run(d, &[&args[..], &["--if-plan", plan]].concat());
    assert_eq!(fs::read(&path).unwrap(), b"id,n\r1,new\r2,keep\r");
}

#[test]
fn csv_matching_uses_logical_rows_and_preserves_every_other_byte() {
    let d = workspace();
    let p = d.path();
    let content="\u{feff}id,name,note,keep\r\n1,cat,A,003.00\r\n2,\"a,b\r\nc\",\"old \"\"quote\"\"\",004.00\r\n3,dog,Z,005.00";
    fs::write(p.join("a.csv"), content).unwrap();
    let mut args = vec![
        "edit",
        "a.csv",
        "--where",
        "id = 2",
        "--field",
        "note",
        "--text",
        "中,\"x\"\r\n尾",
        "--dry-run",
        "--show-changes",
    ];
    let plan = run(p, &args);
    let start = content.find("\"old").unwrap();
    assert_eq!(plan["changes"][0]["start"], start);
    assert_eq!(plan["changes"][0]["row"], 2);
    assert_eq!(plan["change_count"], 1);
    assert!(!plan.to_string().contains("004.00"));
    assert_eq!(plan["committed"], false);
    args.truncate(8);
    args.extend(["--if-plan", plan["plan"].as_str().unwrap()]);
    run(p, &args);
    let expect = content.replace("\"old \"\"quote\"\"\"", "\"中,\"\"x\"\"\r\n尾\"");
    assert_eq!(fs::read(p.join("a.csv")).unwrap(), expect.as_bytes());
    let row = run(
        p,
        &[
            "query",
            "a.csv",
            "--where",
            "id = 2",
            "--select",
            "note,name",
        ],
    );
    assert_eq!(
        row["items"][0]["value"],
        json!({"note":"中,\"x\"\r\n尾","name":"a,b\r\nc"})
    );
}

#[test]
fn first_cell_round_trips_values_that_encode_as_byte_order_marks() {
    let tmp = workspace();
    let root = tmp.path();
    let path = root.join("table.csv");
    let source = "zero,1\nother,2\n";
    for (enc, value) in [
        ("utf-8", "\u{feff}red"),
        ("utf-16le", "\u{feff}red"),
        ("utf-16be", "\u{feff}red"),
        ("windows-1252", "ÿþnew"),
        ("windows-1252", "þÿnew"),
        ("windows-1252", "ï»¿new"),
    ] {
        let original = match enc {
            "utf-16le" => source.encode_utf16().flat_map(u16::to_le_bytes).collect(),
            "utf-16be" => source.encode_utf16().flat_map(u16::to_be_bytes).collect(),
            _ => source.as_bytes().to_vec(),
        };
        fs::write(&path, &original).unwrap();
        let mut args = vec![
            "edit",
            "table.csv",
            "--encoding",
            enc,
            "--no-header",
            "--where",
            "col2=1",
            "--field",
            "col1",
            "--text",
            value,
            "--dry-run",
        ];
        let plan = run(root, &args);
        assert_eq!(fs::read(&path).unwrap(), original);
        args.pop();
        args.extend(["--if-plan", plan["plan"].as_str().unwrap(), "--verify"]);
        assert_eq!(run(root, &args)["verified"], true);
        let read = run(
            root,
            &["query", "table.csv", "--encoding", enc, "--no-header"],
        );
        assert_eq!(read["items"][0]["value"]["col1"], value, "{enc}");
        assert_eq!(read["items"][1]["value"]["col1"], "other");
    }
}

#[test]
fn headerless_wide_rows_preserve_the_marker_even_when_editing_the_first_cell() {
    let d = workspace();
    let p = d.path();
    let wide = |s: &str| {
        s.encode_utf16()
            .flat_map(u16::to_be_bytes)
            .collect::<Vec<_>>()
    };
    fs::write(p.join("a.txt"), wide("\u{feff}a;2\r\nb;2\r\nc;1\n")).unwrap();
    let v = version(p, "a.txt");
    let mut args = vec![
        "edit",
        "a.txt",
        "--as",
        "csv",
        "--delimiter",
        ";",
        "--no-header",
        "--where",
        "col2 = 2",
        "--field",
        "col1",
        "--text",
        "欢;迎",
        "--if-version",
        &v,
    ];
    reject(p, &args, 4, "MATCH_COUNT");
    args.extend(["--expect-matches", "2"]);
    let output = run(p, &args);
    assert_eq!(output["change_count"], 2);
    assert_eq!(
        fs::read(p.join("a.txt")).unwrap(),
        wide("\u{feff}\"欢;迎\";2\r\n\"欢;迎\";2\r\nc;1\n")
    );
}

#[test]
fn jsonl_and_arrays_make_typed_selections_without_reserializing_siblings() {
    let d = workspace();
    let p = d.path();
    let first = r#"{"id":"2","note":"leave","x":{"state":0}}"#;
    let second = r#"{ "id":2,  "note":1.230E+07, "x":{"state":  7.000} }"#;
    for (name, content) in [
        ("a.jsonl", format!("{first}\r\n{second}\r\n")),
        ("a.json", format!("{{\n \"items\":[{first},\n{second}]}}\n")),
    ] {
        fs::write(p.join(name), &content).unwrap();
        let v = version(p, name);
        let mut args = vec![
            "edit",
            name,
            "--where",
            "id === 2",
            "--path",
            "/x/state",
            "--json",
            "false",
            "--if-version",
            &v,
        ];
        if name == "a.json" {
            args.extend(["--array", "/items"]);
        }
        let done = run(p, &args);
        assert_eq!(done["change_count"], 1);
        assert_eq!(
            fs::read_to_string(p.join(name)).unwrap(),
            content.replace("7.000", "false")
        );
    }
}

#[test]
fn incomplete_scans_bad_rows_unknown_columns_and_ambiguous_paths_never_commit() {
    let d = workspace();
    let p = d.path();
    let src = "id,pub\n1,aa\n2,bb\n";
    fs::write(p.join("in.csv"), src).unwrap();
    let v = version(p, "in.csv");
    let args = [
        "edit",
        "in.csv",
        "--where",
        "id = 1",
        "--field",
        "pub",
        "--text",
        "ok",
        "--if-version",
        &v,
    ];
    let mut capped = args.to_vec();
    capped.extend(["--max-scan-bytes", "7"]);
    reject(p, &capped, 3, "INPUT_LIMIT");
    reject(
        p,
        &[
            "edit",
            "in.csv",
            "--where",
            "id = 1",
            "--field",
            "missing",
            "--text",
            "x",
            "--if-version",
            &v,
        ],
        2,
        "INVALID_ARGUMENT",
    );
    reject(
        p,
        &[
            "edit",
            "in.csv",
            "--field",
            "pub",
            "--text",
            "x",
            "--if-version",
            &v,
        ],
        2,
        "INVALID_ARGUMENT",
    );
    reject(
        p,
        &[
            "edit",
            "in.csv",
            "--where",
            "id = 1",
            "--old",
            "a",
            "--new",
            "q",
            "--if-version",
            &v,
        ],
        2,
        "INVALID_ARGUMENT",
    );
    assert_eq!(fs::read_to_string(p.join("in.csv")).unwrap(), src);
    let broken = "id,pub\n1,aa\n2,\"unterminated\n";
    fs::write(p.join("bad.csv"), broken).unwrap();
    reject(
        p,
        &[
            "edit",
            "bad.csv",
            "--where",
            "id = 1",
            "--field",
            "pub",
            "--text",
            "ok",
            "--if-version",
            &version(p, "bad.csv"),
        ],
        3,
        "INVALID_DATA",
    );
    assert_eq!(fs::read_to_string(p.join("bad.csv")).unwrap(), broken);
    for content in [
        r#"{"id":1,"id":2,"value":"old"}"#,
        r#"{"id":2,"value":"old","value":"other"}"#,
    ] {
        fs::write(p.join("bad.jsonl"), content).unwrap();
        reject(
            p,
            &[
                "edit",
                "bad.jsonl",
                "--where",
                "id = 2",
                "--path",
                "/value",
                "--text",
                "ok",
                "--if-version",
                &version(p, "bad.jsonl"),
            ],
            4,
            "AMBIGUOUS_PATH",
        );
        assert_eq!(fs::read_to_string(p.join("bad.jsonl")).unwrap(), content);
    }
}

#[test]
fn duplicate_predicates_cannot_hide_a_second_candidate() {
    let dir = workspace();
    let p = dir.path();
    for (first, second, field) in [
        (
            r#"{"id":2,"id":3,"x":false}"#,
            r#"{"id":2,"x":false}"#,
            "id",
        ),
        (
            r#"{"id":2,"\u0069d":3,"x":false}"#,
            r#"{"id":2,"x":false}"#,
            "id",
        ),
        (
            r#"{"a":{"id":2,"id":3},"x":false}"#,
            r#"{"a":{"id":2},"x":false}"#,
            "/a/id",
        ),
    ] {
        for (name, body) in [
            ("items.jsonl", format!("{first}\n{second}\n")),
            ("items.json", format!("[{second},{first}]")),
        ] {
            fs::write(p.join(name), &body).unwrap();
            let filter = format!("{field} === 2");
            let v = version(p, name);
            let mut args = vec![
                "edit",
                name,
                "--where",
                &filter,
                "--path",
                "/x",
                "--json",
                "true",
                "--if-version",
                &v,
            ];
            if field.starts_with('/') {
                args.push("--pointers");
            }
            reject(p, &args, 4, "AMBIGUOUS_PATH");
            assert_eq!(fs::read_to_string(p.join(name)).unwrap(), body);
        }
    }
}

#[test]
fn jsonl_pointer_checks_accept_whitespace_and_rows_with_missing_fields() {
    let dir = workspace();
    let p = dir.path();
    let data = "{}\r\n {\"a\":{}}\n  {\"a\":{\"id\":2},\"x\":false} \t\r\n";
    fs::write(p.join("input.jsonl"), data).unwrap();
    let receipt = run(
        p,
        &[
            "edit",
            "input.jsonl",
            "--where",
            "/a/id === 2",
            "--pointers",
            "--path",
            "/x",
            "--json",
            "true",
            "--output",
            "new.jsonl",
        ],
    );
    assert_eq!(receipt["change_count"], 1);
    assert_eq!(
        fs::read_to_string(p.join("new.jsonl")).unwrap(),
        data.replace("false", "true")
    );
}

#[test]
fn modern_mcp_uses_the_same_typed_conditions_and_plan_as_cli() {
    let w = workspace();
    let p = w.path();
    fs::create_dir(p.join("out")).unwrap();
    let original = "{\"id\":\"2\",\"meta\":{\"x\":true}}\n{\"id\":2,\"meta\":{\"x\":true}}\n";
    fs::write(p.join("out/a.jsonl"), original).unwrap();
    let preview = run(
        p,
        &[
            "edit",
            "out/a.jsonl",
            "--where",
            "id === 2",
            "--path",
            "/meta/x",
            "--json",
            "false",
            "--dry-run",
        ],
    );
    let mut req = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{
        "_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}},
        "name":"io_edit","arguments":{"resource":"out/a.jsonl","where":[{"field":"id","op":"===","value":2}],
            "path":"/meta/x","json":"false","if_plan":preview["plan"]}}});
    let mut wire = format!("{req}\n");
    req["id"] = 2.into();
    req["params"]["arguments"]["where"][0]["value"] = "2".into();
    wire.push_str(&format!("{req}\n"));
    let out = pipe(
        p,
        &[
            "mcp",
            "--root",
            ".",
            "--write-root",
            "out",
            "--allow-edit",
            "--structured-only",
        ],
        wire.as_bytes(),
    );
    assert!(out.status.success(), "{out:?}");
    let frames = std::str::from_utf8(&out.stdout)
        .unwrap()
        .lines()
        .map(|s| serde_json::from_str::<serde_json::Value>(s).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(frames.len(), 2);
    assert_eq!(
        frames[0]["result"]["structuredContent"]["committed"], true,
        "{}",
        frames[0]
    );
    assert_eq!(
        frames[1]["result"]["structuredContent"]["error"]["code"],
        "PLAN_CONFLICT"
    );
    let after = fs::read_to_string(p.join("out/a.jsonl")).unwrap();
    assert_eq!(
        after,
        "{\"id\":\"2\",\"meta\":{\"x\":true}}\n{\"id\":2,\"meta\":{\"x\":false}}\n"
    );
}
