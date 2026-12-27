mod common;
use common::*;
use serde_json::json;
use std::fs;

#[test]
fn pointer_skips_large_subtrees_only_after_validation_and_keeps_last_key() {
    let tmp = workspace();
    let root = tmp.path();
    let file = root.join("large.json");
    let body = r#"{"skip":"[\"{{{{]","n":1.25e-2,"v":"\u6210\u529f"},"#.repeat(3000);
    let prefix = format!(
        r#"{{"jobs":[{body}{{"n":10000000000000000000000}}],"a/b":{{"~":false}},"a/b":{{"~":true}},"":null"#
    );
    fs::write(&file, format!("{prefix}}}")).unwrap();
    for (p, v) in [
        ("/a~1b/~0", json!(true)),
        ("/", json!(null)),
        ("/jobs/6/v", json!("成功")),
        (
            "/jobs/3000/n",
            serde_json::from_str("10000000000000000000000").unwrap(),
        ),
    ] {
        let out = run(root, &["read", "large.json", "--path", p]);
        assert_eq!(out["items"][0]["value"], v);
    }
    for p in ["/jobs/00", "/jobs/+1", "/jobs/3001", "/jobs/-", "/missing"] {
        let out = decode(
            &cmd(root, &["read", "large.json", "--path", p])
                .output()
                .unwrap(),
            3,
        );
        assert_eq!(out["error"]["code"], "NOT_FOUND");
    }
    let too_deep = format!("{}1{}", "[".repeat(128), "]".repeat(128));
    for bad in [
        r#""\uD800""#,
        r#""\udc00""#,
        r#""\u123x""#,
        "[1,]",
        r#"{"x":1,}"#,
        &too_deep,
    ] {
        fs::write(&file, format!(r#"{prefix},"bad":{bad}}}"#)).unwrap();
        let out = decode(
            &cmd(root, &["read", "large.json", "--path", "/a~1b/~0"])
                .output()
                .unwrap(),
            3,
        );
        assert_eq!(out["error"]["code"], "INVALID_DATA");
    }
    // A later duplicate key may remove an earlier match entirely.
    fs::write(&file, format!(r#"{prefix},"a/b":{{}}}}"#)).unwrap();
    let out = decode(
        &cmd(root, &["read", "large.json", "--path", "/a~1b/~0"])
            .output()
            .unwrap(),
        3,
    );
    assert_eq!(out["error"]["code"], "NOT_FOUND");
}

#[test]
fn jsonl_filters_check_duplicates_escapes_and_nonscalars_before_skipping() {
    let w = workspace();
    let data = concat!(
        "{\"x\":3,\"x\":8,\"id\":1}\n",
        "{\"x\":8,\"x\":2,\"id\":2}\n",
        "{\"x\":[],\"id\":3}\n",
        "{\"x\":null,\"id\":4}\n",
        "{\"id\":5,\"other\":{\"x\":8}}\n",
        "{\"\\u0078\":\"8.00001\",\"id\":6}\n",
        "{\"x\":8.1,\"id\":{\"tag\":\"yes\"}}\n",
        "{\"x\":8.2,\"id\":9,\"id\":8}\n"
    );
    let body = decode(
        &pipe(
            w.path(),
            &[
                "query", "-", "--as", "jsonl", "--where", "x > 7", "--where", "x <= 8.2",
                "--select", "id",
            ],
            data.as_bytes(),
        ),
        0,
    );
    assert_eq!(
        body["items"],
        json!([
            {"at":{"row":1},"value":{"id":1}},
            {"at":{"row":6},"value":{"id":6}},
            {"at":{"row":7},"value":{"id":{"tag":"yes"}}},
            {"at":{"row":8},"value":{"id":8}}
        ])
    );
}

#[test]
fn jsonl_rejects_malformed_unselected_fields_and_out_of_range_records() {
    let w = workspace();
    let deep = format!("{}null{}", "[".repeat(130), "]".repeat(130));
    for bad in [
        r#""\udc00""#,
        r#""\uD800""#,
        r#""\q""#,
        r#"{"bad":[1,]}"#,
        "01",
        "1e+",
        &deep,
    ] {
        let data = format!("{{\"id\":1,\"extra\":{bad}}}\n{{\"id\":2}}\n");
        for range in ["1-2", "2"] {
            let body = decode(
                &pipe(
                    w.path(),
                    &[
                        "query", "-", "--as", "jsonl", "--where", "id = 2", "--rows", range,
                        "--select", "id",
                    ],
                    data.as_bytes(),
                ),
                3,
            );
            assert_eq!(body["error"]["code"], "INVALID_DATA");
            assert!(body["error"]["message"].as_str().unwrap().contains("row 1"));
        }
    }
    let wrong_kind = b"[]\n{\"id\":2}\n";
    let args = ["query", "-", "--as", "jsonl", "--where", "id = 2"];
    assert_eq!(
        decode(&pipe(w.path(), &args, wrong_kind), 3)["error"]["code"],
        "INVALID_DATA"
    );
    let mut range = args.to_vec();
    range.extend(["--rows", "2"]);
    assert_eq!(
        decode(&pipe(w.path(), &range, wrong_kind), 0)["items"][0]["at"]["row"],
        2
    );
}

#[test]
fn delimited_filters_use_decoded_fields_and_keep_physical_endings() {
    let t = workspace();
    let root = t.path();
    for (name, sep) in [("events.csv", ","), ("events.tsv", "\t")] {
        let data = [
            "id|state|detail|n|empty",
            "0|skip|normal|19|",
            "1|\"ok\"|\"hello|\"\"quoted\"\"\r\n世界 🌏\"|+2.0e1|",
            "2|skip|\"one\ntwo\"|3|z",
            "3|ok|\"\"\"end\"\"\"|00030|",
        ]
        .join("\r\n")
        .replace('|', sep);
        fs::write(root.join(name), data).unwrap();
        let args = [
            "query",
            name,
            "--where",
            "n >= 20.0",
            "--where",
            "state = ok",
            "--select",
            "empty,detail,id",
            "--limit",
            "1",
        ];
        let first = run(root, &args);
        assert_eq!(first["state"], "more");
        assert_eq!(
            first["items"],
            json!([{"at":{"row":2},"value":{
                "detail":format!("hello{sep}\"quoted\"\r\n世界 🌏"), "empty":"", "id":"1"
            }}])
        );
        let mut next = args.to_vec();
        next.extend(["--cursor", first["next"].as_str().unwrap()]);
        let last = run(root, &next);
        assert_eq!(last["state"], "done");
        assert_eq!(
            last["items"],
            json!([{"at":{"row":4},"value":{
                "detail":"\"end\"", "empty":"", "id":"3"
            }}])
        );
        let found = run(
            root,
            &[
                "search",
                name,
                "--view",
                "records",
                "--contains",
                "one\ntwo",
            ],
        );
        assert_eq!(found["items"][0]["at"]["row"], 3);
    }
}

#[test]
fn skipped_columns_and_rows_still_validate_all_delimited_data() {
    let w = workspace();
    let root = w.path();
    let args = [
        "query", "-", "--as", "csv", "--rows", "2", "--where", "id = 9", "--select", "id",
    ];
    for bad in [
        &b"id,a,b\n1,\"bad\"x,ok\n9,a,b\n"[..],
        b"id,a,b\n1,a,b,c\n9,a,b\n",
        b"id,a,b\n1,foo\"bar,ok\n9,a,b\n",
        b"id,a,b\n1,\xe4,\xb8\xad\n9,a,b\n",
        b"id,a,b\n1,\"\xe4\",\"\xb8\xad\"\n9,a,b\n",
        b"id,a,b\n1,\xff,ok\n9,a,b\n",
        b"id,a,b\n1,\"a\n9,a,b\n",
    ] {
        let result = decode(&pipe(root, &args, bad), 3);
        assert_eq!(result["error"]["code"], "INVALID_DATA");
    }
    let too_many = format!("id\n{}\n", ",".repeat(65_536));
    let result = decode(&pipe(root, &args, too_many.as_bytes()), 3);
    assert_eq!(result["error"]["code"], "INPUT_LIMIT");
}

#[test]
fn delimited_quote_boundaries_are_independent_of_io_buffer_size() {
    let t = workspace();
    let root = t.path();
    let intro = "a,b,c\nid,\"";
    let long = "x".repeat(65_535 - intro.len());
    let text = format!("{intro}{long}\"\"跨块\r\n尾\",ok\r\n2,single,ok");
    let mut query = vec!["query", "-", "--as", "csv", "--select", "b"];
    let body = decode(&pipe(root, &query, text.as_bytes()), 5);
    assert_eq!(body["items"], json!([]));
    assert_eq!(body["fragment"]["at"]["row"], 1);
    query.extend(["--max-bytes", "131072"]);
    let full = decode(&pipe(root, &query, text.as_bytes()), 0);
    assert_eq!(
        full["items"][0]["value"]["b"],
        format!("{long}\"跨块\r\n尾")
    );
    assert_eq!(full["items"][1]["value"]["b"], "single");
}

#[test]
fn typed_filter_guidance_matches_the_record_format_on_the_first_attempt() {
    let d = workspace();
    let p = d.path();
    for file in ["jobs.csv", "jobs.tsv", "jobs.jsonl"] {
        let text = if file.ends_with(".jsonl") {
            r#"{"status":"failed"}"#
        } else {
            "status\nfailed\n"
        };
        fs::write(p.join(file), text).unwrap();
        for cond in ["status===failed", "status!==failed"] {
            let err = decode(
                &cmd(p, &["query", file, "--where", cond, "--count"])
                    .output()
                    .unwrap(),
                2,
            );
            let message = err["error"]["message"].as_str().unwrap();
            if file.ends_with(".jsonl") {
                assert!(message.contains("Quote JSON strings"), "{err}");
            } else {
                assert!(message.contains("Use = or !="), "{err}");
            }
        }
    }
}
