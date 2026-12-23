mod common;
use common::*;
use serde_json::{json, Value};
use std::fs;

#[test]
fn inspect_fields_discovers_typed_json_pointers_without_returning_values() {
    let w = workspace();
    let r = w.path();
    let rows = [
        json!({"note":"do-not-return","enabled":false,"http.status":"shadow","http":{"status":503},"a/b":[{"~x":null}]}),
        json!({"enabled":"false","http":{"status":204}}),
        json!({"extra":123456789,"enabled":null}),
    ];
    let raw = rows.iter().map(|v| format!("{v}\r\n")).collect::<String>();
    let wide: Vec<u8> = std::iter::once(0xfeffu16)
        .chain(raw.encode_utf16())
        .flat_map(u16::to_be_bytes)
        .collect();
    fs::write(r.join("trace.jsonl"), wide).unwrap();
    let plain = run(r, &["inspect", "trace.jsonl"]);
    assert!(plain.get("fields").is_none());
    let page = run(
        r,
        &["inspect", "trace.jsonl", "--fields", "--sample-rows", "2"],
    );
    assert_eq!(page["state"], "done");
    assert_eq!(page["coverage"], "sample");
    assert_eq!(page["rows_sampled"], 2);
    assert_eq!(page["truncated"], false);
    assert_eq!(page["version"], plain["version"]);
    assert_eq!(page["encoding"], "utf-16be");
    assert_eq!(page["pointers"], true);
    assert_eq!(page["fields"]["/http/status"], json!(["number"]));
    assert_eq!(page["fields"]["/http.status"], json!(["string"]));
    assert_eq!(page["fields"]["/a~1b/0/~0x"], json!(["null"]));
    assert_eq!(page["fields"]["/enabled"], json!(["boolean", "string"]));
    assert!(page["fields"].get("/extra").is_none());
    assert!(!page.to_string().contains("do-not-return"));
    let all = run(r, &["inspect", "trace.jsonl", "--fields"]);
    assert_eq!(all["coverage"], "all");
    assert_eq!(all["rows_sampled"], 3);
    assert_eq!(all["fields"]["/extra"], json!(["number"]));
    assert_eq!(
        all["fields"]["/enabled"],
        json!(["boolean", "null", "string"])
    );
    let hit = run(
        r,
        &[
            "query",
            "trace.jsonl",
            "--pointers",
            "--where",
            "/http/status >= 500",
            "--select",
            "/enabled",
        ],
    );
    assert_eq!(hit["items"][0]["value"], json!({"/enabled":false}));
}

#[test]
fn header_only_discovery_does_not_scan_the_body_and_documents_use_the_same_pointer_escapes() {
    let w = workspace();
    let r = w.path();
    let csv = "\"id,ref\",\"full\r\nname\",~\r\n\"bad-body";
    let result = decode(
        &pipe(
            r,
            &["inspect", "-", "--as", "csv", "--fields"],
            csv.as_bytes(),
        ),
        0,
    );
    assert_eq!(result["coverage"], "header");
    assert_eq!(result["pointers"], false);
    assert_eq!(
        result["fields"],
        json!({"id,ref":["string"],"full\r\nname":["string"],"~":["string"]})
    );
    let dup = decode(
        &pipe(r, &["inspect", "-", "--as", "tsv", "--fields"], b"x\tx\n"),
        3,
    );
    assert_eq!(dup["error"]["code"], "INVALID_DATA");
    fs::write(
        r.join("settings.json"),
        r#"{"users":[{"name":"PRIVATE"}],"a~/":10}"#,
    )
    .unwrap();
    let doc = run(r, &["inspect", "settings.json", "--fields"]);
    assert_eq!(doc["coverage"], "document");
    assert_eq!(doc["fields"]["/users/0/name"], json!(["string"]));
    assert_eq!(doc["fields"]["/a~0~1"], json!(["number"]));
    assert!(!doc.to_string().contains("PRIVATE"));
    for args in [
        vec!["settings.json", "--sample-rows", "2"],
        vec!["settings.json", "--fields", "--sample-rows", "2"],
        vec![".", "--fields"],
    ] {
        let output = cmd(r, &["inspect"]).args(&args).output().unwrap();
        assert_eq!(decode(&output, 2)["error"]["code"], "INVALID_ARGUMENT");
    }
}

#[test]
fn a_bounded_field_list_reports_omissions_and_respects_partial_scans() {
    let w = workspace();
    let r = w.path();
    let fields = (0..250)
        .map(|i| (format!("field{i:03}"), json!("not echoed")))
        .collect::<serde_json::Map<_, _>>();
    fs::write(r.join("many.jsonl"), format!("{}\n", Value::Object(fields))).unwrap();
    let out = cmd(
        r,
        &[
            "inspect",
            "many.jsonl",
            "--fields",
            "--max-bytes",
            "512",
            "--max-tokens",
            "128",
        ],
    )
    .output()
    .unwrap();
    let sample = decode(&out, 0);
    assert!(out.stdout.len() <= 512);
    assert!(
        tiktoken_rs::o200k_base()
            .unwrap()
            .encode_ordinary(std::str::from_utf8(&out.stdout).unwrap())
            .len()
            <= 128
    );
    assert_eq!(sample["truncated"], true);
    assert!(!sample["fields"].as_object().unwrap().is_empty());
    assert!(!sample.to_string().contains("not echoed"));
    let cut = decode(
        &pipe(
            r,
            &[
                "inspect",
                "-",
                "--as",
                "jsonl",
                "--fields",
                "--max-scan-bytes",
                "11",
            ],
            b"{\"id\":1}\n{\"secret\":2}\n",
        ),
        5,
    );
    assert_eq!(cut["state"], "partial");
    assert_eq!(cut["coverage"], "sample");
    assert_eq!(cut["rows_sampled"], 1);
    assert_eq!(cut["fields"], json!({"/id":["number"]}));
    let capped = decode(
        &pipe(
            r,
            &[
                "inspect",
                "-",
                "--as",
                "jsonl",
                "--fields",
                "--sample-rows",
                "1",
            ],
            b"{\"id\":1}\nmalformed\n",
        ),
        0,
    );
    assert_eq!(capped["coverage"], "sample");
    let bad = decode(
        &pipe(
            r,
            &["inspect", "-", "--as", "jsonl", "--fields"],
            b"{\"id\":1}\nmalformed\n",
        ),
        3,
    );
    assert_eq!(bad["error"]["code"], "INVALID_DATA");
}

#[test]
fn bounded_fields_distinguish_structural_limits_from_output_limits() {
    let w = workspace();
    let r = w.path();
    fs::write(r.join("nested.json"), r#"[{"a":1},{},{},{"hidden":true}]"#).unwrap();
    let full = run(
        r,
        &[
            "inspect",
            "nested.json",
            "--fields",
            "--max-bytes",
            "1048576",
        ],
    );
    assert_eq!(full["truncated"], true);
    assert_eq!(full["truncation_reasons"], json!(["array_limit"]));
    assert!(full["fields"].get("/3/hidden").is_none());
    assert_eq!(
        run(r, &["read", "nested.json", "--path", "/3/hidden"])["items"][0]["value"],
        true
    );
    fs::write(
        r.join("shape.json"),
        serde_json::to_string(&json!({
            "many":(0..330).map(|i|(format!("k{i:03}"),json!(i))).collect::<serde_json::Map<_,_>>(),
            "deep": {"a":{"b":{"c":{"d":{"e":{"f":{"g":{"h":{"i":{"j":{"k":{"l":1}}}}}}}}}}}},
            ("L".repeat(513)):true
        }))
        .unwrap(),
    )
    .unwrap();
    let m = run(
        r,
        &["inspect", "shape.json", "--fields", "--max-bytes", "580"],
    );
    assert_eq!(m["truncated"], true);
    assert!(!m["fields"].as_object().unwrap().is_empty());
    let reasons = m["truncation_reasons"].as_array().unwrap();
    for label in ["budget", "depth_limit", "field_limit", "path_limit"] {
        assert!(reasons.contains(&json!(label)), "{m}");
    }
    fs::write(r.join("small.json"), r#"{"x":1}"#).unwrap();
    let complete = run(r, &["inspect", "small.json", "--fields"]);
    assert_eq!(complete["truncated"], false);
    assert!(complete.get("truncation_reasons").is_none());
}

#[test]
fn strict_json_aliases_are_available_without_an_override() {
    let w = workspace();
    let r = w.path();
    let source = r#"{"cells":[{"cell_type":"code","source":["x=1"]}]}"#;
    for name in ["demo.ipynb", "a.geojson", "sample.HAR"] {
        fs::write(r.join(name), source).unwrap();
        let meta = run(r, &["inspect", name]);
        assert_eq!(meta["format"], "json");
        assert!(meta["views"].as_array().unwrap().contains(&json!("node")));
        let fields = run(r, &["inspect", name, "--fields"]);
        assert_eq!(fields["fields"]["/cells/0/source/0"], json!(["string"]));
        assert!(!fields.to_string().contains("x=1"));
        let val = run(
            r,
            &["read", name, "--path", "/cells/0/source/0", "--offsets"],
        );
        assert_eq!(val["items"][0]["value"], "x=1");
        let text = run(r, &["inspect", name, "--as", "text"]);
        assert_eq!(text["format"], "text");
    }
}

#[test]
fn document_errors_suggest_a_working_view_instead_of_claiming_configs_are_corrupt() {
    let w = workspace();
    let r = w.path();
    for (name, source, format) in [
        ("Cargo.toml", "[package]\nname = 'ok'\n", "TOML"),
        ("ci.YML", "package:\n  name: ok\n", "YAML"),
        ("ci.yaml", "package:\n  name: ok\n", "YAML"),
        ("settings.jsonc", "{\n// comment\n\"ok\": true\n}", "JSONC"),
    ] {
        fs::write(r.join(name), source).unwrap();
        for args in [
            vec!["read", name, "--path", "/package"],
            vec!["read", name, "--path", "/package", "--offsets"],
            vec!["inspect", name, "--fields"],
            vec!["query", name, "--array", "/package"],
            vec!["write", "never", "--from", name, "--path", "/package"],
        ] {
            let err = decode(&cmd(r, &args).output().unwrap(), 3);
            assert_eq!(err["error"]["code"], "UNSUPPORTED", "{args:?}");
            let msg = err["error"]["message"].as_str().unwrap();
            assert!(
                msg.contains(format) && msg.contains("lines"),
                "{args:?}: {msg}"
            );
            assert!(!r.join("never").exists());
        }
        assert_eq!(run(r, &["read", name, "--lines", "1"])["state"], "done");
    }
    fs::write(r.join("also.yaml"), r#"{"a":1}"#).unwrap();
    assert_eq!(
        run(r, &["read", "also.yaml", "--path", "/a"])["items"][0]["value"],
        1
    );
    fs::write(r.join("tsconfig.json"), "{\n// note\n\"a\":true,}").unwrap();
    let bad = decode(
        &cmd(r, &["read", "tsconfig.json", "--path", "/a"])
            .output()
            .unwrap(),
        3,
    );
    assert_eq!(bad["error"]["code"], "INVALID_DATA");
    let m = bad["error"]["message"].as_str().unwrap();
    assert!(m.contains("line 2") && m.contains("comments"), "{m}");
}
