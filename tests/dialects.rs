mod common;
use common::*;
use serde_json::json;
use std::fs;

#[test]
fn headerless_discovery_hides_values_and_counts_the_first_logical_row() {
    let temp = workspace();
    let root = temp.path();
    let data = b"private,503\r\npublic,200\r\n";
    fs::write(root.join("rows.csv"), data).unwrap();
    let info = run(root, &["inspect", "rows.csv", "--fields", "--no-header"]);
    assert_eq!(info["header"], false);
    assert_eq!(info["delimiter"], ",");
    assert_eq!(info["coverage"], "first_row");
    assert_eq!(info["fields"], json!({"col1":["string"],"col2":["string"]}));
    assert!(!info.to_string().contains("private"));
    let count = run(root, &["query", "rows.csv", "--no-header", "--count"]);
    assert_eq!(count["count"], 2);
    assert_eq!(count["exact"], true);
    assert_eq!(count["header"], false);
    let default = run(root, &["query", "rows.csv", "--count"]);
    assert_eq!(default["header"], true);
    assert_eq!(default["count"], 1);
    let first = decode(
        &pipe(
            root,
            &[
                "query",
                "-",
                "--as",
                "csv",
                "--no-header",
                "--where",
                "col2 >= 500",
                "--select",
                "col1",
                "--offsets",
                "--first",
            ],
            data,
        ),
        0,
    );
    assert_eq!(
        first["items"],
        json!([{"at":{"row":1,"start":0,"end":13},"value":{"col1":"private"}}])
    );
}

#[test]
fn single_column_ambiguity_does_not_silently_change_the_dialect() {
    let temp = workspace();
    let root = temp.path();
    fs::write(root.join("events.csv"), "name;status\r\na;200\r\nb;503\r\n").unwrap();
    for args in [
        vec!["inspect", "events.csv", "--fields"],
        vec!["query", "events.csv", "--count"],
    ] {
        let reply = run(root, &args);
        assert_eq!(reply["delimiter"], ",");
        assert_eq!(reply["header"], true);
        assert_eq!(reply["delimiter_hint"], ";");
    }
    let default = run(root, &["read", "events.csv", "--rows", "1"]);
    assert_eq!(default["items"][0]["value"], json!({"name;status":"a;200"}));
    let err = decode(
        &cmd(root, &["query", "events.csv", "--where", "status >= 500"])
            .output()
            .unwrap(),
        2,
    );
    assert!(err["error"]["message"]
        .as_str()
        .unwrap()
        .contains("delimiter"));
    let out = run(
        root,
        &[
            "query",
            "events.csv",
            "--delimiter",
            ";",
            "--where",
            "status >= 500",
            "--count-by",
            "name",
            "--compact",
        ],
    );
    assert_eq!(out["items"], json!([{"value":"b","count":1}]));
    assert_eq!(out["delimiter"], ";");
    assert_eq!(out["header"], true);
    fs::write(root.join("one.csv"), "\"title;name\"\nvalue\n").unwrap();
    let one = run(root, &["inspect", "one.csv", "--fields"]);
    assert!(one.get("delimiter_hint").is_none());
}

#[test]
fn quoted_custom_delimiters_keep_original_header_rows_and_byte_ranges() {
    let temp = workspace();
    let root = temp.path();
    let header = "name;status;message\r\n";
    let row = "\"api;test\";503;\"first\r\nsecond\"\r\n";
    fs::write(
        root.join("test.csv"),
        format!("{header}{row}worker;200;ok\n"),
    )
    .unwrap();
    let f = run(
        root,
        &["inspect", "test.csv", "--fields", "--delimiter", ";"],
    );
    assert_eq!(
        f["fields"],
        json!({"name":["string"],"status":["string"],"message":["string"]})
    );
    let receipt = run(
        root,
        &[
            "write",
            "saved.csv",
            "--from",
            "test.csv",
            "--delimiter",
            ";",
            "--where",
            "status >= 500",
            "--report-fields",
            "name",
            "--include-header",
        ],
    );
    assert_eq!(receipt["value"], json!({"name":"api;test"}));
    assert_eq!(
        receipt["at"],
        json!({"row":1,"start":header.len(),"end":header.len()+row.len()})
    );
    assert_eq!(
        fs::read_to_string(root.join("saved.csv")).unwrap(),
        format!("{header}{row}")
    );
    let h = run(
        root,
        &[
            "search",
            "test.csv",
            "--view",
            "records",
            "--delimiter",
            ";",
            "--contains",
            "second",
            "--locations",
        ],
    );
    assert_eq!(h["items"][0]["at"], receipt["at"]);
}

#[test]
fn headerless_cursors_bind_the_delimiter_and_include_row_one() {
    let temp = workspace();
    let root = temp.path();
    fs::write(root.join("rows.csv"), "first|1\nnext|2\nthird|3\n").unwrap();
    let args = [
        "read",
        "rows.csv",
        "--no-header",
        "--delimiter",
        "|",
        "--limit",
        "1",
        "--offsets",
    ];
    let a = run(root, &args);
    assert_eq!(a["items"][0]["value"], json!({"col1":"first","col2":"1"}));
    let cursor = a["next"].as_str().unwrap();
    let b = run(root, &[&args[..], &["--cursor", cursor]].concat());
    assert_eq!(b["items"][0]["at"], json!({"row":2,"start":8,"end":15}));
    for extra in [
        vec!["--delimiter", "|"],
        vec!["--delimiter", ";", "--no-header"],
    ] {
        let result = cmd(root, &["read", "rows.csv", "--offsets", "--cursor", cursor])
            .args(extra)
            .output()
            .unwrap();
        assert_eq!(decode(&result, 4)["error"]["code"], "STALE_CURSOR");
    }
    let e = run(
        root,
        &[
            "write",
            "row",
            "--from",
            "rows.csv",
            "--no-header",
            "--delimiter",
            "|",
            "--rows",
            "1",
        ],
    );
    assert_eq!(e["at"], json!({"row":1,"start":0,"end":8}));
    assert_eq!(fs::read(root.join("row")).unwrap(), b"first|1\n");
}

#[test]
fn headerless_preview_handles_long_multiline_utf16_without_rereading_the_stream() {
    let temp = workspace();
    let r = temp.path();
    let first = format!("\"{}\r\n中|文\"|503\r\n", "x".repeat(40000));
    let encode = |s: &str| {
        s.encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>()
    };
    let original = encode(&format!("\u{feff}{first}"));
    let mut data = original.clone();
    data.extend(encode("next|200\r\n"));
    fs::write(r.join("wide.csv"), &data).unwrap();
    let cap = data.len().to_string();
    let common = ["--no-header", "--delimiter", "|", "--max-scan-bytes", &cap];
    let query = run(
        r,
        &[
            &[
                "query",
                "wide.csv",
                "--where",
                "col2 >= 500",
                "--select",
                "col2",
                "--offsets",
            ][..],
            &common,
        ]
        .concat(),
    );
    assert_eq!(
        query["items"][0]["at"],
        json!({"row":1,"start":0,"end":original.len()})
    );
    assert_eq!(query["items"][0]["value"], json!({"col2":"503"}));
    let receipt = run(
        r,
        &[
            &[
                "write",
                "copy",
                "--from",
                "wide.csv",
                "--where",
                "col2 >= 500",
            ][..],
            &common,
        ]
        .concat(),
    );
    assert_eq!(receipt["matches"], 1);
    assert_eq!(fs::read(r.join("copy")).unwrap(), original);
    let stdin = decode(
        &pipe(
            r,
            &[
                "query",
                "-",
                "--as",
                "csv",
                "--no-header",
                "--delimiter",
                "|",
                "--count",
            ],
            &data,
        ),
        0,
    );
    assert_eq!(stdin["count"], 2);
    let cutoff = decode(
        &cmd(
            r,
            &[
                "query",
                "wide.csv",
                "--no-header",
                "--delimiter",
                "|",
                "--count",
                "--max-scan-bytes",
                "65536",
            ],
        )
        .output()
        .unwrap(),
        5,
    );
    assert_eq!(cutoff["exact"], false);
    assert_eq!(cutoff["count"], 0);
}

#[test]
fn no_header_does_not_hide_invalid_rows_or_allow_incompatible_options() {
    let temp = workspace();
    let r = temp.path();
    fs::write(r.join("rows.csv"), "x,x\nok,2\nwrong\n").unwrap();
    fs::write(r.join("data.json"), "[{\"id\":1}]").unwrap();
    fs::write(r.join("raw.txt"), "one;two\n").unwrap();
    let bad = decode(
        &cmd(r, &["query", "rows.csv", "--no-header", "--count"])
            .output()
            .unwrap(),
        3,
    );
    assert_eq!(bad["error"]["code"], "INVALID_DATA");
    for args in [
        vec!["read", "rows.csv", "--no-header", "--lines", "1"],
        vec!["inspect", "data.json", "--no-header"],
        vec!["inspect", ".", "--no-header"],
        vec!["read", "raw.txt", "--delimiter", ";"],
        vec!["query", "data.json", "--delimiter", ";"],
        vec!["query", "rows.csv", "--delimiter", "\""],
        vec!["query", "rows.csv", "--delimiter", "\n"],
        vec!["query", "rows.csv", "--delimiter", "||"],
        vec![
            "search",
            "rows.csv",
            "--no-header",
            "--contains",
            "ok",
            "--view",
            "lines",
        ],
        vec![
            "write",
            "refused",
            "--from",
            "rows.csv",
            "--rows",
            "1",
            "--no-header",
            "--include-header",
        ],
        vec![
            "write",
            "refused",
            "--from",
            "data.json",
            "--where",
            "id = 1",
            "--delimiter",
            ";",
        ],
        vec!["write", "refused", "--from", "rows.csv", "--no-header"],
        vec![
            "write",
            "refused",
            "--from",
            "rows.csv",
            "--contains",
            "ok",
            "--delimiter",
            ";",
        ],
    ] {
        let v = decode(&cmd(r, &args).output().unwrap(), 2);
        assert_eq!(v["error"]["code"], "INVALID_ARGUMENT", "{args:?}");
        assert!(!r.join("refused").exists());
    }
    let tab = decode(
        &pipe(
            r,
            &[
                "query",
                "-",
                "--as",
                "csv",
                "--delimiter",
                "tab",
                "--no-header",
                "--select",
                "col2",
            ],
            b"a\tb\n",
        ),
        0,
    );
    assert_eq!(tab["items"][0]["value"], json!({"col2":"b"}));
}

#[test]
fn partial_counts_retain_the_known_table_settings_even_before_the_first_row_ends() {
    let w = workspace();
    let r = w.path();
    fs::write(r.join("rows.csv"), "api;503\nweb;200\n").unwrap();
    for selection in [vec!["--count"], vec!["--count-by", "col2"]] {
        for cap in ["0", "2", "8"] {
            let out = cmd(
                r,
                &[
                    "query",
                    "rows.csv",
                    "--as",
                    "csv",
                    "--no-header",
                    "--delimiter",
                    ";",
                    "--compact",
                    "--max-scan-bytes",
                    cap,
                ],
            )
            .args(&selection)
            .output()
            .unwrap();
            let reply = decode(&out, 5);
            assert_eq!(reply["exact"], false);
            assert_eq!(reply["state"], "partial");
            assert_eq!(reply["count"], if cap == "8" { 1 } else { 0 });
            assert_eq!(reply["header"], false);
            assert_eq!(reply["delimiter"], ";");
            assert!(reply.get("delimiter_hint").is_none());
        }
    }
    let default = decode(
        &cmd(
            r,
            &["query", "rows.csv", "--count", "--max-scan-bytes", "2"],
        )
        .output()
        .unwrap(),
        5,
    );
    assert_eq!(default["header"], true);
    assert_eq!(default["delimiter"], ",");
    let text = decode(
        &cmd(
            r,
            &[
                "search",
                "rows.csv",
                "--contains",
                "web",
                "--count",
                "--max-scan-bytes",
                "2",
            ],
        )
        .output()
        .unwrap(),
        5,
    );
    assert!(text.get("header").is_none());
}

#[test]
fn empty_headerless_files_have_no_synthetic_data_rows() {
    let w = workspace();
    let r = w.path();
    for data in [&b""[..], b"\xef\xbb\xbf", b"\xff\xfe", b"\xfe\xff"] {
        fs::write(r.join("empty.csv"), data).unwrap();
        let meta = run(r, &["inspect", "empty.csv", "--no-header", "--fields"]);
        assert_eq!(meta["coverage"], "empty");
        assert_eq!(meta["fields"], json!({}));
        let n = run(r, &["query", "empty.csv", "--no-header", "--count"]);
        assert_eq!(n["count"], 0);
        assert_eq!(n["exact"], true);
    }
}
