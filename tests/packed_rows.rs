mod common;

use base64::{engine::general_purpose::STANDARD, Engine};
use common::*;
use serde_json::{json, Value};
use std::fs;

#[test]
fn packed_range_keeps_physical_numbers_offsets_and_encoding() {
    let dir = workspace();
    let root = dir.path();
    let raw = [0xff, 0xfe]
        .into_iter()
        .chain(
            "ignored\r\n文档\r\n\n🦀"
                .encode_utf16()
                .flat_map(u16::to_le_bytes),
        )
        .collect::<Vec<_>>();
    fs::write(root.join("a.txt"), raw).unwrap();
    let plain = run(
        root,
        &["read", "a.txt", "--lines", "2-4", "--offsets", "--compact"],
    );
    let v = run(
        root,
        &[
            "read",
            "a.txt",
            "--lines",
            "2-4",
            "--offsets",
            "--packed",
            "--compact",
        ],
    );
    assert_eq!(v["columns"], json!(["line", "start", "end", "value"]));
    assert_eq!(
        v["items"],
        json!([[2, 20, 28, "文档"], [3, 28, 30, ""], [4, 30, 34, "🦀"]])
    );
    assert_eq!(v["version"], plain["version"]);
    assert!(plain.get("columns").is_none());
    for (row, normal) in v["items"]
        .as_array()
        .unwrap()
        .iter()
        .zip(plain["items"].as_array().unwrap())
    {
        assert_eq!(
            *row,
            json!([
                normal["at"]["line"],
                normal["at"]["start"],
                normal["at"]["end"],
                normal["value"]
            ])
        );
    }
    let m = run(
        root,
        &[
            "search",
            "a.txt",
            "--contains",
            "文",
            "--locations",
            "--packed",
        ],
    );
    assert_eq!(m["columns"], json!(["line", "start", "end"]));
    assert_eq!(m["items"], json!([[2, 20, 28]]));
    assert!(!m.to_string().contains("文档"));
    let rev = run(
        root,
        &["read", "a.txt", "--reverse", "--packed", "--limit", "1"],
    );
    assert_eq!(rev["columns"], json!(["from_end", "start", "end", "value"]));
    assert_eq!(rev["items"], json!([[1, 30, 34, "🦀"]]));
    assert_eq!(rev["state"], "more");
}

#[test]
fn packed_pages_resume_at_exact_items_only_with_the_original_layout() {
    let dir = workspace();
    let root = dir.path();
    let source = (1..=50)
        .map(|n| format!("fn f{n}() {{}}\n"))
        .collect::<String>();
    fs::write(root.join("src"), source).unwrap();
    let plain = run(root, &["read", "src", "--compact", "--max-bytes", "500"]);
    let args = &["read", "src", "--compact", "--packed", "--max-bytes", "500"][..];
    let mut result = run(root, args);
    assert!(result["items"].as_array().unwrap().len() > plain["items"].as_array().unwrap().len());
    let cursor = result["next"].as_str().unwrap();
    let wrong = decode(
        &pipe(root, &["read", "src", "--compact", "--cursor", cursor], b""),
        4,
    );
    assert_eq!(wrong["error"]["code"], "STALE_CURSOR");
    let mut rows = Vec::new();
    for _ in 0..50 {
        assert_eq!(result["first_line"], rows.len() + 1);
        assert!(result.get("columns").is_none());
        assert!(result.to_string().len() < 500);
        rows.extend(result["items"].as_array().unwrap().iter().cloned());
        if result["state"] == "done" {
            break;
        }
        let next = result["next"].as_str().unwrap();
        result = run(root, &[args, &["--cursor", next]].concat());
    }
    assert_eq!(rows.len(), 50);
    for (i, row) in rows.iter().enumerate() {
        let n = i + 1;
        assert_eq!(*row, json!(format!("fn f{n}() {{}}")));
    }
}

#[test]
fn long_packed_lines_reassemble_as_strings_with_tiny_changing_budgets() {
    let dir = workspace();
    let root = dir.path();
    let line = "📄\t中\"\\ab".repeat(55);
    fs::write(root.join("a"), format!("{line}\r\nend")).unwrap();
    for compact in [false, true] {
        let mut next = None::<String>;
        let mut bytes = Vec::new();
        let mut rows = Vec::new();
        for i in 0..35 {
            let cap = if i % 2 == 0 { "372" } else { "425" };
            let mut args = vec!["read", "a", "--packed", "--max-bytes", cap];
            if compact {
                args.push("--compact");
            }
            if let Some(c) = &next {
                args.extend(["--cursor", c]);
            }
            let out = pipe(root, &args, b"");
            assert!(out.stdout.len() <= cap.parse().unwrap());
            let body = decode(&out, 0);
            assert_eq!(body["first_line"], rows.len() + 1);
            if let Some(f) = body.get("fragment") {
                assert_eq!(f["offset"], bytes.len());
                assert_eq!(f["at"]["line"], 1);
                if compact {
                    bytes.extend_from_slice(f["text"].as_str().unwrap().as_bytes());
                } else {
                    bytes.extend(STANDARD.decode(f["data_b64"].as_str().unwrap()).unwrap());
                }
                if f["last"] == true {
                    rows.push(serde_json::from_slice::<Value>(&bytes).unwrap());
                    bytes.clear();
                }
            } else {
                rows.extend(body["items"].as_array().unwrap().iter().cloned());
            }
            if body["state"] == "done" {
                break;
            }
            next = Some(body["next"].as_str().unwrap().to_owned());
        }
        assert!(bytes.is_empty());
        assert_eq!(rows, vec![json!(line), json!("end")]);
    }
}

#[test]
fn selected_values_keep_request_order_in_json_arrays_workbooks_and_delimited_rows() {
    let dir = workspace();
    let p = dir.path();
    fs::write(
        p.join("a.json"),
        r#"[{"n":4,"a":{"b":null}},{"n":5,"a":{"b":false}}]"#,
    )
    .unwrap();
    let args = [
        "query",
        "a.json",
        "--pointers",
        "--select",
        "/n,/a/b",
        "--packed",
        "--compact",
        "--limit",
        "1",
    ];
    let a = run(p, &args);
    assert_eq!(a["value_fields"], json!(["/n", "/a/b"]));
    assert_eq!(a["items"], json!([[1, [4, null]]]));
    let b = run(
        p,
        &[&args[..], &["--cursor", a["next"].as_str().unwrap()]].concat(),
    );
    assert_eq!(b["value_fields"], a["value_fields"]);
    assert_eq!(b["items"], json!([[2, [5, false]]]));
    fs::write(p.join("d.csv"), "a,b,c\n1,,003\n").unwrap();
    let csv = run(
        p,
        &[
            "query",
            "d.csv",
            "--packed",
            "--select",
            "c,b,a",
            "--offsets",
        ],
    );
    assert_eq!(csv["value_fields"], json!(["c", "b", "a"]));
    assert_eq!(csv["items"], json!([[1, 6, 13, ["003", "", "1"]]]));
    let workbook = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/traffic.xlsx");
    fs::copy(workbook, p.join("x.xlsx")).unwrap();
    let excel = run(
        p,
        &[
            "query",
            "x.xlsx",
            "--select",
            "status,request",
            "--packed",
            "--first",
        ],
    );
    assert_eq!(excel["value_fields"], json!(["status", "request"]));
    assert_eq!(excel["items"], json!([[2, [503, 0]]]));
    assert_eq!(excel["sheet"], "Requests");
    assert_eq!(excel["sheets_not_scanned"], 1);
    let loc = run(
        p,
        &["query", "x.xlsx", "--packed", "--locations", "--limit", "1"],
    );
    assert_eq!(loc["columns"], json!(["row"]));
    assert_eq!(loc["items"], json!([[2]]));
    assert!(loc.get("value_fields").is_none());
}

#[test]
fn records_preserve_missing_fields_null_and_column_names_that_look_like_metadata() {
    let dir = workspace();
    let p = dir.path();
    let raw = "{\"row\":\"a\",\"x\":null}\n{\"row\":\"b\"}\n{\"row\":\"c\",\"x\":[true,5]}\n";
    fs::write(p.join("a.jsonl"), raw).unwrap();
    let q = run(p, &["query", "a.jsonl", "--select", "row,x", "--packed"]);
    assert_eq!(q["columns"], json!(["row", "value"]));
    assert_eq!(q["value_fields"], json!(["row", "x"]));
    assert_eq!(
        q["items"],
        json!([[1,["a",null]],[2,{"row":"b"}],[3,["c",[true,5]]]])
    );
    let raw = run(p, &["query", "a.jsonl", "--packed"]);
    assert!(raw.get("value_fields").is_none());
    assert_eq!(raw["items"][0], json!([1,{"row":"a","x":null}]));
    let csv = b"id,value\r\n7,\"a\r\nb\"\r\n";
    fs::write(p.join("a.csv"), csv).unwrap();
    let tab = run(p, &["query", "a.csv", "--offsets", "--packed", "--compact"]);
    assert_eq!(tab["columns"], json!(["row", "start", "end", "value"]));
    assert_eq!(
        tab["items"],
        json!([[1,10,csv.len(),{"id":"7","value":"a\r\nb"}]])
    );
    let a = run(
        p,
        &[
            "search",
            "a.csv",
            "--view",
            "records",
            "--contains",
            "7",
            "--locations",
            "--packed",
        ],
    );
    assert_eq!(a["items"], json!([[1, 10, csv.len()]]));
    let b = run(p, &["read", "a.jsonl", "--packed", "--rows", "2"]);
    assert_eq!(b["items"], json!([[2,{"row":"b"}]]));
}

#[test]
fn packed_works_in_a_batch_and_mcp_and_reports_empty_partial_and_invalid_views() {
    let dir = workspace();
    let p = dir.path();
    fs::write(p.join("a"), "ok\nERROR!\n").unwrap();
    fs::write(p.join("b"), "ready\n").unwrap();
    let group = run(
        p,
        &[
            "search",
            "a",
            "b",
            "--contains",
            "ERROR",
            "--packed",
            "--compact",
        ],
    );
    assert_eq!(group["items"][0]["columns"], json!(["line", "value"]));
    assert_eq!(group["items"][0]["items"], json!([[2, "ERROR!"]]));
    assert_eq!(group["items"][1]["items"], json!([]));
    let partial = decode(
        &pipe(p, &["read", "a", "--packed", "--max-scan-bytes", "4"], b""),
        5,
    );
    assert_eq!(partial["state"], "partial");
    assert_eq!(partial["first_line"], 1);
    assert_eq!(partial["items"], json!(["ok"]));
    let bytes = decode(&pipe(p, &["read", "-", "--packed"], b"one\ntwo\n"), 2);
    assert_eq!(bytes["error"]["code"], "INVALID_ARGUMENT");
    let input = decode(
        &pipe(
            p,
            &["read", "-", "--view", "lines", "--packed"],
            b"one\ntwo\n",
        ),
        0,
    );
    assert_eq!(input["first_line"], 1);
    assert_eq!(input["items"], json!(["one", "two"]));
    let cli = run(p, &["read", "a", "--lines", "2", "--packed"]);
    let frames = [
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"test","version":"1"}}}),
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"io_read","arguments":{"resource":"a","lines":"2","packed":true}}}),
    ];
    let body = frames.iter().map(|m| format!("{m}\n")).collect::<String>();
    let mcp = pipe(p, &["mcp", "--root", "."], body.as_bytes());
    let answer: Value = serde_json::from_str(
        std::str::from_utf8(&mcp.stdout)
            .unwrap()
            .lines()
            .last()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(answer["result"]["structuredContent"], cli);
    assert_eq!(cli["first_line"], 2);
    assert_eq!(cli["items"], json!(["ERROR!"]));
    for flags in [
        &["read", "a", "--full"][..],
        &["read", "a", "--bytes", "1:3"],
        &["read", "a", "--view", "entries"],
        &["search", "a", "--contains", "x", "--count"],
        &["search", "a", "--contains", "ok", "--snippet", "2"],
        &[
            "search",
            "a",
            "--contains",
            "ok",
            "--first",
            "--context",
            "1",
        ],
        &["query", "a", "--count-by", "x"],
    ] {
        let out = pipe(p, &[flags, &["--packed"]].concat(), b"");
        assert_eq!(
            decode(&out, 2)["error"]["code"],
            "INVALID_ARGUMENT",
            "{flags:?}"
        );
    }
}

#[test]
fn consecutive_reads_have_one_absolute_anchor_even_after_resuming_a_batch() {
    let temp = workspace();
    let root = temp.path();
    let mut body = "before\r\n".repeat(98);
    body.push_str("\r\n100 🦀\n\t101\r\nend");
    fs::write(root.join("log"), body).unwrap();
    fs::write(root.join("small"), "short").unwrap();
    let opts = ["--lines", "99-101", "--packed", "--compact"];
    let args = [&["read", "log", "small"][..], &opts, &["--limit", "2"]].concat();
    let batch = decode(&pipe(root, &args, b""), 5);
    assert_eq!(batch["state"], "partial");
    let a = &batch["items"][0];
    let b = &batch["items"][1];
    assert_eq!(a["first_line"], 99);
    assert_eq!(a["items"], json!(["", "100 🦀"]));
    assert_eq!(a["state"], "more");
    assert_eq!(b["items"], json!([]));
    assert!(b["first_line"].is_null());
    let next = a["next"].as_str().unwrap();
    let last = run(
        root,
        &[&["read", "log"][..], &opts, &["--cursor", next]].concat(),
    );
    assert_eq!(last["first_line"], 101);
    assert_eq!(last["items"], json!(["\t101"]));
    assert_eq!(last["version"], a["version"]);
    assert_eq!(last["state"], "done");
    let positions = run(root, &["search", "log", "--contains", "1", "--packed"]);
    assert_eq!(positions["columns"], json!(["line", "value"]));
    assert!(positions.get("first_line").is_none());
    assert_eq!(positions["items"], json!([[100, "100 🦀"], [101, "\t101"]]));
    let reversed = run(
        root,
        &["read", "log", "--packed", "--reverse", "--limit", "1"],
    );
    assert!(reversed.get("first_line").is_none());
}
