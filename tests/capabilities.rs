mod common;
use common::{cmd, decode, pipe, run, workspace};
use serde_json::{json, Value};
use std::{fs, path::Path};

fn call(root: &Path, opts: &[&str], arguments: Value) -> (Value, Value) {
    let mut launch = vec!["mcp", "--root", "."];
    launch.extend_from_slice(opts);
    let wire = [
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25"}}),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
        json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"io_inspect","arguments":arguments}})
    ].map(|v|v.to_string()).join("\n")+"\n";
    let out = pipe(root, &launch, wire.as_bytes());
    assert!(out.status.success(), "{out:?}");
    let mut answers = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .collect::<Vec<_>>();
    (
        answers[1]["result"]["tools"][0]["inputSchema"]["properties"].take(),
        answers[2]["result"]["structuredContent"].take(),
    )
}

#[test]
fn discovery_is_opt_in_composes_with_fields_and_obeys_the_wire_budget() {
    let r = Path::new(env!("CARGO_MANIFEST_DIR"));
    let book = "examples/traffic.xlsx";
    let basic = run(r, &["inspect", book]);
    assert!(basic.get("operations").is_none());
    let more = run(
        r,
        &["inspect", book, "--capabilities", "--max-tokens", "350"],
    );
    for (key, val) in basic.as_object().unwrap() {
        assert_eq!(more[key], *val);
    }
    let ops = &more["operations"];
    assert!(ops["read"].as_array().unwrap().contains(&json!("cells")));
    assert!(ops["query"].as_array().unwrap().contains(&json!("sheet")));
    assert_eq!(ops["pipeline"]["query"], json!(["count", "sheet"]));
    assert_eq!(ops["pipeline"]["read"], json!(["bytes"]));
    assert!(ops["pipeline"].get("edit").is_none());
    assert!(ops["edit"]["selectors"]
        .as_array()
        .unwrap()
        .contains(&json!("cells")));
    assert_eq!(ops["edit"]["target"], "original_or_output");
    assert_eq!(
        ops["edit"]["guards"],
        json!(["dry_run", "if_plan", "verify"])
    );
    assert!(more["limits"]
        .as_array()
        .unwrap()
        .contains(&json!("one_sheet")));
    let together = run(
        r,
        &[
            "inspect",
            book,
            "--fields",
            "--sheet",
            "Services",
            "--capabilities",
        ],
    );
    assert_eq!(together["sheet"], "Services");
    assert!(together["fields"].get("error_rate").is_some());
    assert_eq!(together["operations"], *ops);
    let small = cmd(
        r,
        &["inspect", book, "--capabilities", "--max-bytes", "215"],
    )
    .output()
    .unwrap();
    assert!(small.stdout.len() <= 215);
    assert_eq!(decode(&small, 2)["error"]["code"], "BUDGET_TOO_SMALL");
    let (_, plain) = call(r, &[], json!({"resource":book,"capabilities":false}));
    assert_eq!(plain, basic);
}

#[test]
fn discovery_reports_real_selectors_without_opening_or_echoing_rows() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let result = run(
        root,
        &[
            "inspect",
            "examples/jobs.csv",
            "examples/traffic.jsonl",
            "examples/settings.json",
            "examples/incident.docx",
            "examples/incident.pptx",
            "examples/incident.pdf",
            "examples/incident.zip",
            "examples/traffic.jsonl.gz",
            "examples/brand/spanpaw-cover.png",
            "examples",
            "--capabilities",
        ],
    );
    let items = result["items"].as_array().unwrap();
    assert_eq!(items.len(), 10);
    for (item, selector) in items.iter().zip([
        "rows",
        "rows",
        "path",
        "paragraphs",
        "slides",
        "pages",
        "entries",
        "bytes",
        "image",
        "entries",
    ]) {
        let ops = &item["operations"];
        assert!(
            ops["read"].as_array().unwrap().contains(&json!(selector)),
            "{item}"
        );
        assert!(
            ops.get("query").is_some()
                == matches!(
                    item["format"].as_str(),
                    Some("jsonl" | "csv" | "json" | "zip")
                ),
            "{item}"
        );
    }
    assert_eq!(
        items[0]["operations"]["pipeline"]["query"],
        json!(["count", "ref"])
    );
    assert!(items[1]["operations"]["query"]
        .as_array()
        .unwrap()
        .contains(&json!("pointers")));
    assert!(items[2]["limits"]
        .as_array()
        .unwrap()
        .contains(&json!("query_object_array")));
    let zip = &items[6];
    assert!(zip["limits"]
        .as_array()
        .unwrap()
        .contains(&json!("query_requires_sheet_or_member")));
    assert!(zip["operations"]["pipeline"].get("query").is_none());
    assert!(zip["operations"]["query"]
        .as_array()
        .unwrap()
        .contains(&json!("sheet")));
    for item in &items[3..7] {
        assert_eq!(item["operations"]["pipeline"]["search"], json!(["count"]));
        assert!(item["operations"]["pipeline"].get("edit").is_none());
    }
    assert!(items[7]["operations"]["inspect"]
        .as_array()
        .unwrap()
        .contains(&json!("member")));
    assert!(items[8]["operations"].get("search").is_none());
    assert!(items[9]["operations"].get("pipeline").is_none());
    let picked = run(
        root,
        &[
            "inspect",
            "examples/incident.zip",
            "--member",
            "reports/traffic.xlsx",
            "--capabilities",
        ],
    );
    assert_eq!(
        picked["operations"]["pipeline"]["query"],
        json!(["count", "sheet", "member"])
    );
    for key in ["read", "write", "edit", "diff", "inspect"] {
        assert!(picked["operations"]["pipeline"].get(key).is_none(), "{key}");
    }
    assert!(picked["operations"].get("diff").is_none());
    assert!(picked["operations"].get("write").is_none());
    assert_eq!(picked["limits"][0], "member_offsets");
    let tmp = workspace();
    let r = tmp.path();
    fs::write(
        r.join("log.jsonl"),
        "{\"secret\":\"private-value\"}\nnot-validated\n",
    )
    .unwrap();
    let d = run(r, &["inspect", "log.jsonl", "--capabilities"]);
    assert!(!d.to_string().contains("private-value"));
    assert!(d["operations"]["read"]
        .as_array()
        .unwrap()
        .contains(&json!("since")));
    fs::write(r.join("sample.bin"), [0, 1, 255]).unwrap();
    let bin = run(r, &["inspect", "sample.bin", "--capabilities"]);
    assert!(bin["operations"].get("search").is_none());
    assert_eq!(bin["operations"]["pipeline"]["read"], json!(["bytes"]));
    let stdin = decode(
        &pipe(r, &["inspect", "-", "--as", "jsonl", "--capabilities"], b""),
        0,
    );
    assert!(stdin["operations"].get("pipeline").is_none());
    assert!(stdin["operations"].get("edit").is_none());
    assert!(stdin["operations"].get("diff").is_none());
    assert!(stdin["operations"].get("query").is_some());
}

#[test]
fn discovery_filters_tools_and_write_targets_even_in_mcp_batch_workers() {
    let tmp = workspace();
    let r = tmp.path();
    fs::create_dir(r.join("out")).unwrap();
    for file in ["source.jsonl", "out/events.jsonl"] {
        fs::write(r.join(file), "{\"x\":1}\n").unwrap();
    }
    let args = json!({"resource":"source.jsonl","capabilities":true});
    let (schema, read_only) = call(r, &[], args.clone());
    assert_eq!(schema["capabilities"]["type"], "boolean");
    let ops = &read_only["operations"];
    for k in ["pipeline", "write", "edit"] {
        assert!(ops.get(k).is_none());
    }
    let list = vec!["source.jsonl"; 12];
    let (_, batch) = call(
        r,
        &["--tools", "inspect,query,pipeline"],
        json!({"resource":list,"capabilities":true}),
    );
    assert_eq!(batch["items"].as_array().unwrap().len(), 12);
    for item in batch["items"].as_array().unwrap() {
        let ops = &item["operations"];
        assert!(ops.get("query").is_some());
        assert_eq!(ops["pipeline"]["query"], json!(["count", "ref"]));
        for key in ["read", "search", "edit", "write", "diff"] {
            assert!(ops.get(key).is_none());
            assert!(ops["pipeline"].get(key).is_none());
        }
    }
    let opts = [
        "--tools",
        "inspect,read,write,edit,pipeline",
        "--write-root",
        "out",
        "--allow-edit",
    ];
    let (_, both) = call(
        r,
        &opts,
        json!({"resource":["source.jsonl","out/events.jsonl"],"capabilities":true}),
    );
    let outside = &both["items"][0]["operations"];
    let inside = &both["items"][1]["operations"];
    assert_eq!(outside["edit"]["target"], "output_only");
    assert!(outside["pipeline"].get("edit").is_none());
    assert!(outside["write"].get("update").is_none());
    assert_eq!(inside["edit"]["target"], "original_or_output");
    assert!(inside["pipeline"].get("edit").is_some());
    assert!(inside["write"]["update"]
        .as_array()
        .unwrap()
        .contains(&json!("append")));
    let only_write = [
        "--tools",
        "inspect,write",
        "--write-root",
        "out",
        "--allow-edit",
    ];
    let (limited, one) = call(r, &only_write, args);
    assert!(limited.get("edit_hints").is_none());
    assert!(one["operations"].get("edit").is_none());
    assert_eq!(
        call(
            r,
            &only_write,
            json!({"resource":"source.jsonl","edit_hints":true})
        )
        .1["error"]["code"],
        "ACCESS_DENIED"
    );
    assert_eq!(fs::read_dir(r.join("out")).unwrap().count(), 1);
}

#[test]
fn worksheet_fields_keep_coverage_and_never_suggest_an_invalid_encoding() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    for extra in [vec![], vec!["--capabilities"]] {
        let mut args = vec!["inspect", "examples/traffic.xlsx", "--fields"];
        args.extend(extra);
        let got = run(root, &args);
        assert!(got.get("encoding").is_none(), "{got}");
        for (key, expected) in [
            ("sheet_count", json!(2)),
            ("sheets_not_scanned", json!(1)),
            ("visibility", json!("visible")),
            ("formula_mode", json!("cached")),
        ] {
            assert_eq!(got[key], expected, "{key}");
        }
    }
    let utf = run(
        root,
        &[
            "inspect",
            "examples/windows-jobs.csv",
            "--fields",
            "--capabilities",
        ],
    );
    assert_eq!(utf["encoding"], "utf-16le");
    assert!(!utf["operations"]["read"]
        .as_array()
        .unwrap()
        .contains(&json!("since")));
    let (_, inner) = call(
        root,
        &[],
        json!({"resource":"examples/incident.zip","member":"reports/traffic.xlsx",
        "sheet":"Services","fields":true,"capabilities":true}),
    );
    assert_eq!(inner["sheets_not_scanned"], 1);
    assert!(inner.get("encoding").is_none());
    assert!(inner["operations"].get("edit").is_none());
}

#[test]
fn unsupported_table_requests_recommend_an_actual_route_on_both_entry_points() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    for (file, route) in [
        ("examples/incident.pdf", "search"),
        ("examples/incident.docx", "search"),
        ("examples/incident.pptx", "search"),
        ("examples/brand/spanpaw-cover.png", "max_edge"),
    ] {
        let direct = decode(&cmd(root, &["query", file, "--count"]).output().unwrap(), 3);
        let body = json!({"steps":[{"id":"q","op":"query","resource":file,"count":true}]});
        let via_plan = decode(
            &pipe(root, &["pipeline", "--stdin"], body.to_string().as_bytes()),
            3,
        );
        for reply in [direct, via_plan] {
            assert_eq!(reply["error"]["code"], "UNSUPPORTED", "{file}");
            assert!(
                reply["error"]["message"].as_str().unwrap().contains(route),
                "{reply}"
            );
        }
    }
    let info = run(
        root,
        &["inspect", "examples/incident.pdf", "--capabilities"],
    );
    assert!(info["operations"]["read"]
        .as_array()
        .unwrap()
        .contains(&json!("ocr")));
    assert!(info["limits"]
        .as_array()
        .unwrap()
        .contains(&json!("ocr_requires_backend")));
}

#[test]
fn capability_hints_do_not_point_edits_outside_the_grant_or_mix_views() {
    let tmp = workspace();
    let r = tmp.path();
    fs::create_dir(r.join("allowed")).unwrap();
    fs::write(r.join("input.txt"), "one\n").unwrap();
    let (_, v) = call(
        r,
        &["--write-root", "allowed", "--allow-edit"],
        json!({
            "resource":"input.txt","capabilities":true,"edit_hints":true
        }),
    );
    assert_eq!(v["operations"]["edit"]["target"], "output_only");
    assert_eq!(v["edit_hint"]["write_root"], "allowed");
    assert!(v["edit_hint"]["next"].as_str().unwrap().contains("output"));
    assert!(v["edit_hint"].get("preview").is_none());
    fs::copy("examples/incident.pdf", r.join("data.bin")).unwrap();
    let renamed = run(r, &["inspect", "data.bin", "--capabilities"]);
    assert!(renamed["operations"]["pipeline"].get("search").is_none());
    assert!(renamed["operations"]["search"]
        .as_array()
        .unwrap()
        .contains(&json!("view")));
    assert!(renamed["limits"]
        .as_array()
        .unwrap()
        .contains(&json!("search_view_pages")));
    let pipe_hint = decode(&pipe(r, &["inspect", "-", "--capabilities"], b"abc"), 0);
    assert_eq!(pipe_hint["limits"][0], "no_resume");
    assert!(pipe_hint["operations"].get("write").is_none());
}

#[test]
fn contract_packed_views_match_executable_views_and_tool_access() {
    let r = Path::new(env!("CARGO_MANIFEST_DIR"));
    let x = "examples/traffic.xlsx";
    let book = run(r, &["inspect", x, "--capabilities"]);
    assert_eq!(
        book["packed_views"],
        json!({
            "read":["records"], "query":["records"], "search":["records"], "diff":["bytes"]
        })
    );
    for (op, tail) in [
        ("read", vec![]),
        ("search", vec!["--contains", "web"]),
        ("query", vec![]),
    ] {
        let mut args = vec![op, x, "--view", "records", "--packed", "--limit", "1"];
        args.extend(tail);
        let row = run(r, &args);
        assert_eq!(row["columns"], json!(["row", "value"]));
        assert_eq!(row["items"].as_array().unwrap().len(), 1);
    }
    let (_, partial) = call(
        r,
        &["--tools", "inspect,query"],
        json!({
            "resource":x,"capabilities":true
        }),
    );
    assert_eq!(partial["packed_views"], json!({"query":["records"]}));
    assert!(partial["operations"].get("pipeline").is_none());
    let (_, notes) = call(
        r,
        &["--tools", "inspect,read"],
        json!({
            "resource":"examples/incident.pdf","capabilities":true
        }),
    );
    assert!(notes.get("packed_views").is_none());
    let (_, list) = call(
        r,
        &["--tools", "inspect,read,search"],
        json!({
            "resource":["examples/build.log","examples/jobs.csv"],"capabilities":true
        }),
    );
    assert_eq!(
        list["items"][0]["packed_views"],
        json!({"read":["lines"],"search":["lines"]})
    );
    assert_eq!(
        list["items"][1]["packed_views"]["read"],
        json!(["lines", "records"])
    );
    let bad = decode(&cmd(r, &["read", x, "--packed"]).output().unwrap(), 2);
    assert!(
        bad["error"]["message"]
            .as_str()
            .unwrap()
            .contains("view records"),
        "{bad}"
    );
    assert!(run(r, &["inspect", x]).get("packed_views").is_none());
}

#[test]
fn local_discovery_explains_scope_and_group_review_for_supported_targets_only() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let caps = run(
        root,
        &[
            "inspect",
            "examples/canary/routes.ini",
            "--capabilities",
            "--edit-hints",
        ],
    );
    let ops = &caps["operations"];
    assert!(ops["search"]
        .as_array()
        .unwrap()
        .contains(&json!("context")));
    assert_eq!(
        ops["edit"]["literal_scope"],
        json!(["lines", "expect_matches", "all_matches"])
    );
    assert_eq!(ops["edit"]["group_review"]["max_files"], 16);
    assert_eq!(ops["edit"]["group_review"]["summary"], true);
    assert_eq!(ops["edit"]["group_review"]["verify"], true);
    assert!(ops["pipeline"]["edit"]
        .as_array()
        .unwrap()
        .contains(&json!("if_version")));
    assert!(caps["edit_hint"]["note"]
        .as_str()
        .unwrap()
        .contains("lines"));
    let book = run(
        root,
        &["inspect", "examples/traffic.xlsx", "--capabilities"],
    );
    assert!(book["operations"]["edit"].get("literal_scope").is_none());
    assert!(book["operations"]["edit"].get("group_review").is_none());
    let dir = run(root, &["inspect", "examples/canary", "--capabilities"]);
    assert_eq!(dir["operations"]["search"]["context"], true);
    assert_eq!(dir["operations"]["search"]["count"], true);
    let rows = run(
        root,
        &[
            "search",
            "examples/canary",
            "-g",
            "*.{ini,csv}",
            "-e",
            "blue",
            "--count",
        ],
    );
    assert_eq!(rows["count"], 4);
    assert_eq!(rows["files"], 2);
}

#[test]
fn discovered_zip_worksheet_edits_require_an_explicit_member_only_for_editors() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let args = json!({"resource":"examples/incident.zip","fields":true,"sheet":"Requests","capabilities":true});
    let editors = ["--write-root", "examples", "--allow-edit"];
    let (_, picked) = call(root, &editors, args.clone());
    let requires_member = |info: &Value| {
        info["limits"]
            .as_array()
            .unwrap()
            .contains(&json!("edit_requires_member"))
    };
    assert_eq!(picked["member"], "reports/traffic.xlsx");
    assert!(requires_member(&picked), "{picked}");
    let (_, read_only) = call(root, &[], args);
    assert!(!requires_member(&read_only));
    assert!(read_only["operations"].get("edit").is_none());
    let direct = run(
        root,
        &["inspect", "examples/traffic.xlsx", "--capabilities"],
    );
    assert!(!requires_member(&direct));
}

#[test]
fn zip_discovery_states_field_requirements_and_obeys_the_tools_granted() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let file = "examples/incident.zip";
    let inspect = ["--tools", "inspect"];
    let (_, info) = call(root, &inspect, json!({"resource":file,"capabilities":true}));
    let limits = info["limits"].as_array().unwrap();
    assert!(
        limits.contains(&json!("fields_require_sheet_or_member")),
        "{info}"
    );
    assert!(!limits.contains(&json!("query_requires_sheet_or_member")));
    assert!(info["operations"].get("query").is_none());
    let (_, no_choice) = call(root, &inspect, json!({"resource":file,"fields":true}));
    assert_eq!(no_choice["error"]["code"], "UNSUPPORTED");
    let m = no_choice["error"]["message"].as_str().unwrap();
    assert!(
        m.contains("sheet") && m.contains("member") && !m.contains("--") && !m.contains("io_read"),
        "{m}"
    );
    let (_, fields) = call(
        root,
        &inspect,
        json!({"resource":file,"fields":true,"sheet":"Requests"}),
    );
    assert_eq!(fields["fields"]["status"], json!(["number"]));
    let (_, wrong) = call(
        root,
        &inspect,
        json!({"resource":file,"fields":true,"sheet":"guess"}),
    );
    let m = wrong["error"]["message"].as_str().unwrap();
    assert!(
        !m.contains("sheets view") && !m.contains("io_read") && !m.contains("--"),
        "{m}"
    );
    assert_eq!(wrong["error"]["choices"]["values"][0], "Requests");
    let e = decode(
        &cmd(root, &["inspect", file, "--fields"]).output().unwrap(),
        3,
    );
    let m = e["error"]["message"].as_str().unwrap();
    assert!(m.contains("--sheet") && m.contains("--member"), "{m}");
    let logs = run(
        root,
        &[
            "inspect",
            file,
            "--fields",
            "--member",
            "logs/traffic.jsonl",
        ],
    );
    assert_eq!(logs["fields"]["/http/status"], json!(["number"]));
    let yes = run(root, &["query", file, "--sheet", "Requests", "--count"]);
    assert_eq!(yes["count"], 24);
    let no = decode(&cmd(root, &["query", file, "--count"]).output().unwrap(), 2);
    assert_eq!(no["error"]["code"], "INVALID_ARGUMENT");
}

#[test]
fn search_options_cover_unpacked_lines_and_distinguish_stdin() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    for (file, member) in [
        ("examples/incident.zip", "logs/traffic.jsonl"),
        ("examples/traffic.jsonl.gz", "traffic.jsonl"),
    ] {
        let (_, hint) = call(
            root,
            &[],
            json!({"resource":file,"member":member,"capabilities":true}),
        );
        let options = hint["operations"]["search"].as_array().unwrap();
        for key in ["snippet", "context"] {
            assert!(options.contains(&json!(key)), "{hint}");
        }
        let reply = run(
            root,
            &[
                "search",
                file,
                "--member",
                member,
                "--contains",
                "web",
                "--snippet",
                "5",
                "--context",
                "1",
            ],
        );
        let first = &reply["items"][0];
        assert_eq!(first["truncated"], true, "{reply}");
        assert_eq!(first["context"]["before"].as_array().unwrap().len(), 1);
    }
    let hint = decode(
        &pipe(
            root,
            &["inspect", "-", "--as", "text", "--capabilities"],
            b"web server\n",
        ),
        0,
    );
    let options = hint["operations"]["search"].as_array().unwrap();
    assert!(options.contains(&json!("snippet")));
    assert!(!options.contains(&json!("context")));
    let reply = decode(
        &pipe(
            root,
            &["search", "-", "--contains", "web", "--snippet", "3"],
            b"web server\n",
        ),
        0,
    );
    assert_eq!(reply["items"][0]["truncated"], true, "{reply}");
}

#[test]
fn workbook_row_copy_guidance_distinguishes_records_from_cells() {
    let w = workspace();
    let root = w.path();
    fs::write(
        root.join("data.XLSX"),
        include_bytes!("../examples/traffic.xlsx"),
    )
    .unwrap();
    for (option, value) in [("--rows", "22"), ("--where", "status=500")] {
        let out = cmd(
            root,
            &[
                "write",
                "out.csv",
                "--from",
                "data.XLSX",
                option,
                value,
                "--dry-run",
            ],
        )
        .output()
        .unwrap();
        let reply = decode(&out, 3);
        assert_eq!(reply["error"]["code"], "UNSUPPORTED", "{reply}");
        let msg = reply["error"]["message"].as_str().unwrap();
        assert!(
            msg.contains("XLSX") && msg.contains("read") && msg.contains("query"),
            "{msg}"
        );
        assert!(!root.join("out.csv").exists());
    }
    let help = cmd(root, &["help", "--agent", "write", "--rows"])
        .output()
        .unwrap();
    let text = String::from_utf8(help.stdout).unwrap();
    assert!(
        text.contains("JSONL") && text.contains("read") && text.contains("XLSX"),
        "{text}"
    );
    let copy = run(root, &["write", "copy.xlsx", "--from", "data.XLSX"]);
    assert_eq!(copy["committed"], true);
    assert_eq!(
        fs::read(root.join("copy.xlsx")).unwrap(),
        fs::read(root.join("data.XLSX")).unwrap()
    );
    fs::write(root.join("table.xlsx"), "k,v\n1,A\n2,B\n").unwrap();
    run(
        root,
        &[
            "write",
            "row.csv",
            "--from",
            "table.xlsx",
            "--as",
            "csv",
            "--rows",
            "2",
        ],
    );
    assert_eq!(fs::read(root.join("row.csv")).unwrap(), b"2,B\n");
}

#[test]
fn edit_templates_do_not_discard_read_only_interpretations() {
    let w = workspace();
    let r = w.path();
    fs::write(r.join("name.csv"), b"\xef\xbb\xbfid,yes\n").unwrap();
    fs::copy("examples/incident.zip", r.join("docs.jar")).unwrap();
    for resources in [
        json!({"resource":"name.csv","no_header":true,"bom_as_data":true}),
        json!({"resource":"docs.jar","member":"reports/traffic.xlsx"}),
    ] {
        let mut req = resources;
        req["edit_hints"] = true.into();
        req["capabilities"] = true.into();
        let (_, info) = call(
            r,
            &[
                "--allow-edit",
                "--write-root",
                ".",
                "--tools",
                "inspect,edit,pipeline",
            ],
            req,
        );
        assert!(info["edit_hint"]["next"].is_string(), "{info}");
        assert!(info["edit_hint"].get("preview").is_none());
        assert!(info["operations"].get("edit").is_none());
        assert!(info["operations"]["pipeline"].get("edit").is_none());
    }
    let basic = run(r, &["inspect", "name.csv", "--edit-hints"]);
    assert_eq!(basic["edit_hint"]["preview"]["dry_run"], true);
}

#[test]
fn named_pdf_by_signature_gets_a_usable_format_in_the_edit_template() {
    let w = workspace();
    let r = w.path();
    fs::copy("examples/incident.pdf", r.join("report.bin")).unwrap();
    let info = run(
        r,
        &["inspect", "report.bin", "--edit-hints", "--capabilities"],
    );
    assert_eq!(info["edit_hint"]["preview"]["as"], "pdf");
    assert!(info["operations"]["edit"]["selectors"]
        .as_array()
        .unwrap()
        .contains(&json!("as")));
    let draft = run(
        r,
        &[
            "edit",
            "report.bin",
            "--as",
            "pdf",
            "--pages",
            "1",
            "--old",
            "SPANPAW",
            "--new",
            "REVIEW",
            "--dry-run",
        ],
    );
    assert_eq!(draft["change_count"], 1);
}

#[test]
fn inspect_guidance_separates_field_options_from_edit_templates() {
    let r = Path::new(env!("CARGO_MANIFEST_DIR"));
    for (key, value) in [
        ("sheet", json!("Requests")),
        ("fields", json!(true)),
        ("sample_rows", json!(3)),
        ("max_scan_bytes", json!(1000)),
    ] {
        let mut req = json!({"resource":"examples/incident.zip","edit_hints":true});
        req[key] = value;
        let (_, v) = call(r, &["--allow-edit", "--write-root", "examples"], req);
        assert_eq!(v["error"]["code"], "INVALID_ARGUMENT");
        let msg = v["error"]["message"].as_str().unwrap();
        assert!(msg.contains("edit_hints") && msg.contains(key), "{msg}");
        if key == "sheet" {
            assert!(msg.contains("member"), "{msg}");
        }
    }
}
