mod common;
use common::*;
use serde_json::{json, Value};
use std::fs;

fn encoded(s: &str, enc: &str) -> Vec<u8> {
    match enc {
        "utf-8" => s.as_bytes().to_owned(),
        "utf-16le" => s.encode_utf16().flat_map(u16::to_le_bytes).collect(),
        _ => s.encode_utf16().flat_map(u16::to_be_bytes).collect(),
    }
}

#[test]
fn ordinary_json_preserves_exact_nested_node_offsets_and_duplicate_key_semantics() {
    let w = workspace();
    let r = w.path();
    let prefix = "\u{feff} \r\n{ \"text\":\"中😀\", \"a/b\":1, \"a\\u002fb\": {\"~\": [3, ";
    let item = r#"{ "v" : "\u4e2d", "n" : 1e+3, "b": [false,null] }"#;
    let suffix = " \r\n ] } }\n";
    for enc in ["utf-8", "utf-16le", "utf-16be"] {
        let full = format!("{prefix}{item}{suffix}");
        let raw = encoded(&full, enc);
        fs::write(r.join("d.json"), &raw).unwrap();
        let data = run(r, &["read", "d.json", "--path", "/a~1b/~0/1", "--offsets"]);
        let start = encoded(prefix, enc).len();
        let end = start + encoded(item, enc).len();
        assert_eq!(
            data["items"][0]["at"],
            json!({"path":"/a~1b/~0/1","start":start,"end":end})
        );
        assert_eq!(data["items"][0]["value"]["v"], "中");
        assert_eq!(raw[start..end], encoded(item, enc));
        let root = run(r, &["read", "d.json", "--path", "", "--offsets"]);
        let a = &root["items"][0]["at"];
        let span = a["start"].as_u64().unwrap() as usize..a["end"].as_u64().unwrap() as usize;
        assert_eq!(
            raw[span],
            encoded(full.trim_start_matches('\u{feff}').trim(), enc)
        );
        let miss = decode(
            &cmd(r, &["read", "d.json", "--path", "/a~1b/~0/01", "--offsets"])
                .output()
                .unwrap(),
            3,
        );
        assert_eq!(miss["error"]["code"], "NOT_FOUND");
    }
    for doc in [r#"{"a":{"b":1},"a":{}}"#, r#"{"a":1.0}"#] {
        let error = decode(
            &pipe(
                r,
                &["read", "-", "--path", "/a/b", "--offsets"],
                doc.as_bytes(),
            ),
            3,
        );
        assert_eq!(error["error"]["code"], "NOT_FOUND");
    }
}

#[test]
fn nested_array_queries_support_ranges_counts_projection_paging_and_exact_export() {
    let w = workspace();
    let r = w.path();
    let before =
        "\u{feff} {\"note\":\"中文😀\",\"a/b\": [\r\n  {\"id\":\"1\",\"r\":{\"ok\":\"false\"}},\n ";
    let hit = r#"{  "id":"2", "r" : { "ok" : false }, "huge": 9007199254740993, "log":"\u4e2d" }"#;
    let middle = ", {\"id\":\"3\",\"r\":{\"ok\":true}},";
    let last = "{\"id\":\"4\",\"r\":{\"ok\":false}}";
    for (i, enc) in ["utf-8", "utf-16le", "utf-16be"].into_iter().enumerate() {
        let doc = format!("{before}{hit}{middle}{last}\n ] }}");
        let raw = encoded(&doc, enc);
        fs::write(r.join("report.json"), &raw).unwrap();
        let common = [
            "--array",
            "/a~1b",
            "--pointers",
            "--where",
            "/r/ok === false",
        ];
        let mut args = vec!["query", "report.json"];
        args.extend(common);
        let mut count = args.clone();
        count.push("--count");
        assert_eq!(run(r, &count)["count"], 2);
        let mut proj = args.clone();
        proj.extend(["--limit", "1", "--offsets", "--select", "id,/r/ok,huge"]);
        let page = run(r, &proj);
        let start = encoded(before, enc).len();
        let end = start + encoded(hit, enc).len();
        assert_eq!(page["state"], "more");
        assert_eq!(
            page["items"][0]["value"],
            json!({"id":"2","/r/ok":false,"huge":9007199254740993u64})
        );
        assert_eq!(
            page["items"][0]["at"],
            json!({"row":2,"start":start,"end":end})
        );
        assert_eq!(&raw[start..end], encoded(hit, enc));
        proj.extend(["--cursor", page["next"].as_str().unwrap()]);
        let second = run(r, &proj);
        assert_eq!(second["state"], "done");
        assert_eq!(second["items"][0]["at"]["row"], 4);
        assert_eq!(second["items"][0]["value"], json!({"id":"4","/r/ok":false}));
        let mut range = args.clone();
        range.extend(["--rows", "2-3", "--locations"]);
        assert_eq!(
            run(r, &range)["items"],
            json!([{"at":{"row":2,"start":start,"end":end}}])
        );
        let dest = format!("selected-{i}.json");
        let mut write = vec!["write", &dest, "--from", "report.json"];
        write.extend(common);
        assert_eq!(
            decode(&cmd(r, &write).output().unwrap(), 4)["error"]["code"],
            "MATCH_COUNT"
        );
        assert!(!r.join(&dest).exists());
        write.extend([
            "--where",
            "id = 2",
            "--report-fields",
            "id",
            "--if-source-version",
            page["version"].as_str().unwrap(),
        ]);
        let receipt = run(r, &write);
        assert_eq!(receipt["matches"], 1);
        assert_eq!(receipt["value"], json!({"id":"2"}));
        assert_eq!(receipt["at"], page["items"][0]["at"]);
        assert_eq!(fs::read(r.join(&dest)).unwrap(), encoded(hit, enc));
    }
}

#[test]
fn root_array_and_malformed_or_truncated_documents_do_not_produce_false_hits() {
    let w = workspace();
    let r = w.path();
    let path = r.join("array.json");
    fs::write(&path, "[ {\"k\":1}, {\"k\":2} ]\n").unwrap();
    let res = run(r, &["query", "array.json", "--where", "k === 2"]);
    assert_eq!(res["items"][0]["at"]["row"], 2);
    let stdin = decode(
        &pipe(
            r,
            &["query", "-", "--array", "/events", "--count"],
            br#"{"events":[{"id":1}]}"#,
        ),
        0,
    );
    assert_eq!(stdin["count"], 1);
    let small = decode(
        &cmd(
            r,
            &["query", "array.json", "--max-scan-bytes", "12", "--count"],
        )
        .output()
        .unwrap(),
        5,
    );
    assert_eq!(small["exact"], false);
    let bad = decode(
        &cmd(r, &["query", "array.json", "--where", "oops = 7"])
            .output()
            .unwrap(),
        2,
    );
    assert_eq!(bad["error"]["code"], "FIELD_NOT_FOUND");
    for opts in [vec!["--array", "/0"], vec!["--array", "/404"]] {
        let p = cmd(r, &["query", "array.json"])
            .args(opts)
            .output()
            .unwrap();
        assert_eq!(decode(&p, 3)["state"], "error");
    }
    for opts in [
        vec!["--array", "bad"],
        vec!["--array", "/bad~1~"],
        vec!["--array", "/events", "--as", "csv"],
    ] {
        let p = cmd(r, &["query", "array.json"])
            .args(opts)
            .output()
            .unwrap();
        assert_eq!(decode(&p, 2)["error"]["code"], "INVALID_ARGUMENT");
    }
    let multi = decode(
        &cmd(
            r,
            &[
                "write",
                "no",
                "--from",
                "array.json",
                "--where",
                "k > 0",
                "--all-matches",
            ],
        )
        .output()
        .unwrap(),
        2,
    );
    assert_eq!(multi["committed"], false);
    assert!(!r.join("no").exists());
    for raw in [
        r#"[{"k":1},]"#,
        r#"[{"k":1}] trailing"#,
        r#"[{"k":1},{"unused":"\ud800"}]"#,
    ] {
        let p = pipe(
            r,
            &["query", "-", "--as", "json", "--first", "--where", "k = 1"],
            raw.as_bytes(),
        );
        assert_eq!(decode(&p, 3)["error"]["code"], "INVALID_DATA");
    }
    let empty = decode(
        &pipe(r, &["query", "-", "--as", "json", "--count"], b"[]"),
        0,
    );
    assert_eq!(empty["count"], 0);
    assert_eq!(empty["items"], Value::Array(vec![]));
}

#[test]
fn offsets_keep_unusual_literal_keys_and_scalar_boundaries() {
    let w = workspace();
    let r = w.path();
    let doc = r#" { "$serde_json::private::RawValue":"123", "rows":[0,null, true, -2.2e-03 ,"hi[,]:\"!",false,{"":[]}] } "#;
    fs::write(r.join("strange.json"), doc).unwrap();
    for (key, raw) in [
        ("/$serde_json::private::RawValue", r#""123""#),
        ("/rows/0", "0"),
        ("/rows/1", "null"),
        ("/rows/2", "true"),
        ("/rows/3", "-2.2e-03"),
        ("/rows/4", r#""hi[,]:\"!""#),
        ("/rows/5", "false"),
        ("/rows/6/", "[]"),
    ] {
        let data = run(r, &["read", "strange.json", "--path", key, "--offsets"]);
        let item = &data["items"][0];
        let at = &item["at"];
        let range = at["start"].as_u64().unwrap() as usize..at["end"].as_u64().unwrap() as usize;
        assert_eq!(&doc[range], raw);
        assert_eq!(item["value"], serde_json::from_str::<Value>(raw).unwrap());
    }
    let err = decode(
        &pipe(r, &["query", "-", "--as", "json"], br#"[{"a":true},123]"#),
        3,
    );
    assert_eq!(err["error"]["code"], "INVALID_DATA");
}

#[test]
fn literal_number_keys_keep_object_type_with_or_without_offsets() {
    let w = workspace();
    let r = w.path();
    let key = "$serde_json::private::Number";
    for raw in [
        r#"$serde_json::private::Number"#,
        r#"\u0024serde_json::private::Number"#,
        r#"$serde_\u006ason::private::Number"#,
    ] {
        let row = format!(
            r#"{{"x":{{ "{raw}" : "1"}},"cash":"$10","amount":12345678901234567890123456789}}"#
        );
        fs::write(r.join("row.jsonl"), &row).unwrap();
        fs::write(r.join("row.json"), &row).unwrap();
        fs::write(r.join("list.json"), format!("[{row}]")).unwrap();
        for name in ["row.jsonl", "list.json"] {
            let v = run(r, &["query", name, "--where", "x === 1", "--count"]);
            assert_eq!(v["count"], 0);
            assert_eq!(v["exact"], true);
            let v = run(
                r,
                &[
                    "query",
                    name,
                    "--pointers",
                    "--where",
                    &format!("/x/{key} === \"1\""),
                    "--select",
                    "cash,amount",
                ],
            );
            assert_eq!(v["items"][0]["value"]["cash"], "$10");
            assert_eq!(
                v["items"][0]["value"]["amount"].to_string(),
                "12345678901234567890123456789"
            );
        }
        for offsets in [false, true] {
            let path = format!("/x/{key}");
            let mut args = vec!["read", "row.json", "--path", path.as_str()];
            if offsets {
                args.push("--offsets");
            }
            let v = run(r, &args);
            assert_eq!(v["items"][0]["value"], "1");
            if offsets {
                let at = &v["items"][0]["at"];
                let start = at["start"].as_u64().unwrap() as usize;
                let end = at["end"].as_u64().unwrap() as usize;
                assert_eq!(&row[start..end], r#""1""#);
            }
        }
        // Check the actual wire bytes. A second arbitrary_precision Value
        // decode in this test would reintroduce the same key ambiguity.
        let out = cmd(r, &["read", "row.jsonl"]).output().unwrap();
        assert!(out.status.success());
        assert!(String::from_utf8(out.stdout)
            .unwrap()
            .contains(r#""x":{"$serde_json::private::Number":"1"}"#));
    }
}

#[test]
fn dollar_keys_and_values_survive_duplicate_keys_and_escaped_quotes() {
    let w = workspace();
    let r = w.path();
    let doc = r#"{"x":{"$serde_json::private::Number":"not a number","$$serde_json::private::Number":"$two","\u0024serde_json::private::Number":"one","$":"single","$cost":"\"$10","$$cost":"two","real":1.234567890123456789,"nested":[{"\u0024serde_json::private::Number":true}]}}"#;
    fs::write(r.join("d.json"), doc).unwrap();
    for (key, want) in [
        ("$serde_json::private::Number", json!("one")),
        ("$$serde_json::private::Number", json!("$two")),
        ("$", json!("single")),
        ("$cost", json!("\"$10")),
        ("$$cost", json!("two")),
        ("nested/0/$serde_json::private::Number", json!(true)),
    ] {
        let path = format!("/x/{key}");
        assert_eq!(
            run(r, &["read", "d.json", "--path", &path])["items"][0]["value"],
            want
        );
    }
    assert_eq!(
        run(r, &["read", "d.json", "--path", "/x/real"])["items"][0]["value"].to_string(),
        "1.234567890123456789"
    );
}

#[test]
fn sparse_array_filters_keep_physical_offsets_and_validate_the_whole_document() {
    let w = workspace();
    let r = w.path();
    let body = r#"{ "items" : [ {"n":9,"desc":"表格 ∑"} , {"n":8,"n":2} , {"\u006e":8,"v":"table"}, {"n":8,"list":[true,false]} ] }"#;
    let path = r.join("many.json");
    for wide in [false, true] {
        let bytes = if wide {
            [
                vec![0xff, 0xfe],
                body.encode_utf16().flat_map(u16::to_le_bytes).collect(),
            ]
            .concat()
        } else {
            body.as_bytes().to_vec()
        };
        std::fs::write(&path, &bytes).unwrap();
        let reply = run(
            r,
            &[
                "query",
                "many.json",
                "--array",
                "/items",
                "--where",
                "n === 8",
                "--offsets",
                "--select",
                "n",
                "--limit",
                "1",
            ],
        );
        assert_eq!(reply["items"][0]["at"]["row"], 3);
        let at = &reply["items"][0]["at"];
        let part =
            &bytes[at["start"].as_u64().unwrap() as usize..at["end"].as_u64().unwrap() as usize];
        let expect = r#"{"\u006e":8,"v":"table"}"#;
        if wide {
            assert_eq!(
                part,
                expect
                    .encode_utf16()
                    .flat_map(u16::to_le_bytes)
                    .collect::<Vec<_>>()
            );
        } else {
            assert_eq!(part, expect.as_bytes());
        }
        let cursor = reply["next"].as_str().unwrap();
        let tail = run(
            r,
            &[
                "query",
                "many.json",
                "--array",
                "/items",
                "--where",
                "n === 8",
                "--offsets",
                "--select",
                "n",
                "--cursor",
                cursor,
            ],
        );
        assert_eq!(tail["items"][0]["at"]["row"], 4);
        let n = run(
            r,
            &[
                "query",
                "many.json",
                "--array",
                "/items",
                "--where",
                "n === 8",
                "--count",
            ],
        );
        assert_eq!(n["count"], 2);
    }
    std::fs::write(&path, r#"[{"n":7},{"n":8,"ignored":[1,]}]"#).unwrap();
    let v = decode(
        &cmd(r, &["query", "many.json", "--where", "n === 7", "--first"])
            .output()
            .unwrap(),
        3,
    );
    assert_eq!(v["error"]["code"], "INVALID_DATA");
}
