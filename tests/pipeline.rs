mod common;
use common::{cmd, decode, pipe, run, workspace};
use serde_json::{json, Value};
use std::{fs, path::Path};

fn plan(root: &Path, body: &Value, exit: i32) -> Value {
    decode(
        &pipe(root, &["pipeline", "--stdin"], body.to_string().as_bytes()),
        exit,
    )
}

const FIRST: &[u8] = b" { \"status\" : 503, \"id\":9007199254740993, \"raw\":\"\\u0041\" }\r\n";
const LAST: &[u8] = b"{\"status\":500,\"raw\":\"private-token\"}";
fn traffic(root: &Path) {
    fs::write(
        root.join("traffic.jsonl"),
        [FIRST, b"{\"status\":204}\n", LAST].concat(),
    )
    .unwrap();
}

fn example() -> Value {
    json!({"steps":[
        {"id":"errors","op":"query","resource":"traffic.jsonl","where":["status >= 500"],"return":"ref"},
        {"id":"export","op":"write","from_ref":"errors","resource":"failed.jsonl"},
        {"id":"verify","op":"query","resource":"failed.jsonl","count":true}
    ],"return":["export","verify"]})
}

#[test]
fn original_plan_and_verified_round_trip() {
    let tmp = workspace();
    let root = tmp.path();
    traffic(root);
    let body = example();
    fs::write(root.join("workflow.json"), body.to_string()).unwrap();
    let v = run(root, &["pipeline", "--file", "workflow.json"]);
    assert_eq!(v["op"], "pipeline");
    assert_eq!(v["state"], "done");
    assert_eq!(v["completed"], 3);
    assert_eq!(v["committed"], json!(["export"]));
    assert!(v["results"].get("errors").is_none());
    assert_eq!(v["results"]["verify"]["count"], 2);
    assert_eq!(v["results"]["verify"]["exact"], true);
    assert_eq!(
        v["results"]["verify"]["version"],
        v["results"]["export"]["version"]
    );
    assert_eq!(v["results"]["export"]["committed"], true);
    assert!(!v.to_string().contains("private-token"));
    assert_eq!(
        fs::read(root.join("failed.jsonl")).unwrap(),
        [FIRST, LAST].concat()
    );
    let err = plan(root, &body, 4);
    assert_eq!(err["failed"], "export");
    assert_eq!(err["error"]["code"], "EXISTS");
    assert_eq!(err["committed"], json!([]));
}

#[test]
fn count_and_version_refs_bind_the_output_and_selection() {
    let tmp = workspace();
    let root = tmp.path();
    traffic(root);
    let mut body = example();
    body.as_object_mut().unwrap().remove("return");
    body["steps"][0]["expect_count"] = 2.into();
    body["steps"][2]["expect_count"] = "errors".into();
    body["steps"][2]["if_version_ref"] = "export".into();
    body["steps"][2]["where"] = json!(["status >= 500"]);
    let v = plan(root, &body, 0);
    assert_eq!(v["results"].as_object().unwrap().len(), 1);
    assert_eq!(v["results"]["verify"]["count"], 2);
    body["steps"][0]["if_version"] = "wrong".into();
    let v = plan(root, &body, 4);
    assert_eq!(v["failed"], "errors");
    assert_eq!(v["error"]["code"], "VERSION_CONFLICT");
}

#[test]
fn two_exports_share_disjoint_physical_records_and_keep_csv_headers() {
    let tmp = workspace();
    let root = tmp.path();
    let header = b"\xef\xbb\xbfid,msg\r\n";
    let matched = b"1,\"a\r\nb\"\r\n";
    let last = b"2,\"c\"\"d\"";
    fs::write(
        root.join("log.csv"),
        [header.as_slice(), matched, b"0,NO\r\n", last].concat(),
    )
    .unwrap();
    let body = json!({"steps":[
        {"id":"s","op":"query","resource":"log.csv","where":["id>0"],"return":"ref"},
        {"id":"one","op":"write","resource":"one.csv","from_ref":"s"},
        {"id":"two","op":"write","resource":"two.csv","from_ref":"s","include_header":false},
        {"id":"verify","op":"query","resource":"one.csv","count":true,"expect_count":"s","if_version_ref":"one"}
    ],"return":["s","verify"]});
    let v = plan(root, &body, 0);
    assert_eq!(v["results"]["s"]["ranges"], 2);
    assert_eq!(v["results"]["s"]["count"], 2);
    assert_eq!(v["committed"], json!(["one", "two"]));
    assert_eq!(
        fs::read(root.join("one.csv")).unwrap(),
        [header.as_slice(), matched, last].concat()
    );
    assert_eq!(
        fs::read(root.join("two.csv")).unwrap(),
        [matched.as_slice(), last].concat()
    );
}

#[test]
fn failure_before_and_after_publish_are_distinct_and_stop_the_plan() {
    let tmp = workspace();
    let root = tmp.path();
    traffic(root);
    let mut body = example();
    body["steps"][0]["expect_count"] = 3.into();
    let v = plan(root, &body, 4);
    assert_eq!(v["error"]["code"], "MATCH_COUNT");
    assert_eq!(v["committed"], json!([]));
    assert!(!root.join("failed.jsonl").exists());
    body["steps"][0]["expect_count"] = 2.into();
    body["steps"][2]["expect_count"] = 1.into();
    body["steps"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"never","op":"write","from_ref":"errors","resource":"never.jsonl"}));
    let v = plan(root, &body, 5);
    assert_eq!(v["state"], "partial");
    assert_eq!(v["error"]["code"], "MATCH_COUNT");
    assert_eq!(v["failed"], "verify");
    assert_eq!(v["completed"], 2);
    assert_eq!(v["committed"], json!(["export"]));
    assert_eq!(
        fs::read(root.join("failed.jsonl")).unwrap(),
        [FIRST, LAST].concat()
    );
    assert!(!root.join("never.jsonl").exists());
}

#[test]
fn preflight_rejects_unexecutable_plans_without_creating_earlier_files() {
    let tmp = workspace();
    let root = tmp.path();
    traffic(root);
    for bad in [
        json!({"id":"x","op":"pipeline","steps":[]}),
        json!({"id":"x","op":"edit","resource":"traffic.jsonl","edits":[{"bytes":"1:5","text":"xy"},{"bytes":"3:6","text":"z"}],"if_plan":"wrong"}),
        json!({"id":"x","op":"read","resource":"traffic.jsonl","path":"/bad~2","return":"ref"}),
        json!({"id":"x","op":"query","resource":"traffic.jsonl","array":"not-a-pointer","count":true}),
        json!({"id":"x","op":"edit","resource":"traffic.jsonl","edits":[{"bytes":"0:1","delete":true},{"lines":"2-2","text":"x"}],"if_plan":"wrong"}),
        json!({"id":"x","op":"edit","resource":"traffic.jsonl","edits":[{"path":"bad","text":"x"}],"if_plan":"wrong"}),
        json!({"id":"x","op":"edit","resource":"traffic.jsonl","edits":[{"path":"/a~1b/c","text":"x"},{"path":"/a~1b","text":"y"}],"if_plan":"wrong"}),
        json!({"id":"x","op":"edit","resource":"traffic.jsonl","edits":[{"path":"","text":"x"},{"path":"/y","text":"y"}],"if_plan":"wrong"}),
        json!({"id":"x","op":"shell","resource":"anything"}),
        json!({"id":"x","op":"write","resource":"other","from_ref":"future"}),
        json!({"id":"x","op":"write","resource":"other","from_ref":"verify"}),
        json!({"id":"x","op":"write","resource":"other","from_ref":"errors","mode":"replace"}),
        json!({"id":"verify","op":"query","resource":"traffic.jsonl","count":true}),
        json!({"id":"x","op":"query","resource":"-","count":true}),
        json!({"id":"x","op":"query","resource":"traffic.jsonl","where":["bad"],"count":true}),
        json!({"id":"x","op":"query","resource":"traffic.jsonl","count":true,"max_tokens":50}),
        json!({"id":"x","op":"edit","resource":"traffic.jsonl","old":"a","new":"b"}),
        json!({"id":"x","op":"edit","resource":"traffic.jsonl","old":"a","new":"b","if_version_ref":"errors"}),
    ] {
        let mut body = example();
        body["steps"].as_array_mut().unwrap().push(bad);
        let out = pipe(root, &["pipeline", "--stdin"], body.to_string().as_bytes());
        assert!(!out.status.success(), "{body}");
        assert!(!root.join("failed.jsonl").exists(), "{body}");
    }
    for invalid in [
        json!({"steps":[]}),
        json!({"steps":vec![example()["steps"][0].clone();17]}),
        json!({"steps":example()["steps"],"return":["oops"]}),
        json!({"steps":example()["steps"],"unknown":true}),
    ] {
        plan(root, &invalid, 2);
        assert!(!root.join("failed.jsonl").exists());
    }
    let raw = example()
        .to_string()
        .replace("\"op\":\"write\"", r#""op":"read","o\u0070":"write""#);
    assert!(!pipe(root, &["pipeline", "--stdin"], raw.as_bytes())
        .status
        .success());
    assert!(!root.join("failed.jsonl").exists());
}

#[test]
fn bounded_selection_never_exports_a_prefix_or_spills_values() {
    let tmp = workspace();
    let root = tmp.path();
    traffic(root);
    for (key, limit, exit, code) in [
        ("max_ranges", 1, 3, "INPUT_LIMIT"),
        ("max_scan_bytes", FIRST.len(), 5, "SCAN_LIMIT"),
        (
            "max_scan_bytes",
            fs::metadata(root.join("traffic.jsonl")).unwrap().len() as usize,
            5,
            "SCAN_LIMIT",
        ),
        ("max_bytes", 75, 2, "BUDGET_TOO_SMALL"),
        ("max_tokens", 35, 2, "BUDGET_TOO_SMALL"),
    ] {
        let mut body = example();
        body[key] = limit.into();
        let v = plan(root, &body, exit);
        assert_eq!(v["error"]["code"], code);
        assert!(!root.join("failed.jsonl").exists());
    }
    let mut body = example();
    body["steps"][0]["where"] = json!(["status < 0"]);
    let v = plan(root, &body, 4);
    assert_eq!(v["error"]["code"], "MATCH_COUNT");
    assert!(!root.join("failed.jsonl").exists());
    fs::write(root.join("traffic.jsonl"), [FIRST, b"broken\n"].concat()).unwrap();
    let v = plan(root, &example(), 3);
    assert_eq!(v["error"]["code"], "INVALID_DATA");
    assert!(!root.join("failed.jsonl").exists());
}

#[test]
fn line_search_and_exact_binary_slices_are_internal_refs() {
    let tmp = workspace();
    let root = tmp.path();
    fs::write(root.join("data.log"), b"skip\nFAIL 1\r\nFAIL 2\nend").unwrap();
    fs::write(root.join("data.bin"), [0, 255, 254, 253, 0]).unwrap();
    let body = json!({"steps":[
        {"id":"hits","op":"search","resource":"data.log","contains":"FAIL","return":"ref","expect_count":2},
        {"id":"lines","op":"write","resource":"fail.log","from_ref":"hits"},
        {"id":"range","op":"read","resource":"data.bin","bytes":"1:4","return":"ref"},
        {"id":"blob","op":"write","resource":"fail.bin","from_ref":"range","expect_bytes":3}
    ],"return":["hits","range"]});
    let v = plan(root, &body, 0);
    assert_eq!(v["results"]["hits"]["ranges"], 1);
    assert_eq!(
        fs::read(root.join("fail.log")).unwrap(),
        b"FAIL 1\r\nFAIL 2\n"
    );
    assert_eq!(fs::read(root.join("fail.bin")).unwrap(), [255, 254, 253]);
}

#[test]
fn preview_is_separate_from_commit_and_stale_refs_stop_after_edit() {
    let tmp = workspace();
    let root = tmp.path();
    fs::write(root.join("log.txt"), b"pending\r\n").unwrap();
    let mut edit = json!({"id":"fix","op":"edit","resource":"log.txt","old":"pending","new":"done","dry_run":true,"backup":"original.txt"});
    let preview = plan(root, &json!({"steps":[edit]}), 0);
    assert_eq!(preview["committed"], json!([]));
    assert!(!root.join("original.txt").exists());
    let token = preview["results"]["fix"]["plan"].as_str().unwrap();
    edit.as_object_mut().unwrap().remove("dry_run");
    edit["if_plan"] = token.into();
    let v = plan(
        root,
        &json!({"steps":[
            {"id":"before","op":"search","resource":"log.txt","contains":"pending","return":"ref"},
            edit,
            {"id":"stale","op":"write","resource":"stale.txt","from_ref":"before"}
        ]}),
        5,
    );
    assert_eq!(v["error"]["code"], "VERSION_CONFLICT");
    assert_eq!(v["committed"], json!(["fix"]));
    assert_eq!(fs::read(root.join("original.txt")).unwrap(), b"pending\r\n");
    assert_eq!(fs::read(root.join("log.txt")).unwrap(), b"done\r\n");
    assert!(!root.join("stale.txt").exists());
}

#[test]
fn cli_plan_limits_only_tighten_and_both_sources_are_exclusive() {
    let tmp = workspace();
    let root = tmp.path();
    traffic(root);
    let mut body = example();
    body["max_bytes"] = 8192.into();
    let out = pipe(
        root,
        &["pipeline", "--stdin", "--max-bytes", "64"],
        body.to_string().as_bytes(),
    );
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.len() <= 64);
    assert!(!root.join("failed.jsonl").exists());
    assert!(
        !cmd(root, &["pipeline", "--stdin", "--file", "workflow.json"])
            .output()
            .unwrap()
            .status
            .success()
    );
}

#[test]
fn verify_bytes_catches_the_right_count_in_the_wrong_order() {
    let tmp = workspace();
    let root = tmp.path();
    traffic(root);
    fs::write(root.join("reordered.jsonl"), [LAST, b"\n", FIRST].concat()).unwrap();
    let mut body = example();
    body["steps"].as_array_mut().unwrap().push(json!({
        "id":"bytes","op":"diff","resource":"failed.jsonl","from_ref":"errors",
        "expect_equal":true,"if_version_ref":"export"
    }));
    body["return"] = json!(["bytes"]);
    let v = plan(root, &body, 0);
    assert_eq!(v["results"]["bytes"]["equal"], true);
    let same_len = fs::read(root.join("failed.jsonl")).unwrap();
    let changed = String::from_utf8(same_len).unwrap().replace("503", "502");
    fs::write(root.join("reordered.jsonl"), changed).unwrap();
    let v = plan(
        root,
        &json!({"steps":[example()["steps"][0],
            {"id":"size","op":"inspect","resource":"reordered.jsonl"},
            {"id":"count","op":"query","resource":"reordered.jsonl","count":true,"expect_count":"errors"},
            {"id":"compare","op":"diff","resource":"reordered.jsonl","from_ref":"errors",
            "if_version_ref":"size","expect_equal":true}
        ]}),
        4,
    );
    assert_eq!(v["error"]["code"], "CONTENT_MISMATCH");
    assert_eq!(v["failed"], "compare");
}

fn session(root: &Path, opts: &[&str], body: &Value) -> Vec<Value> {
    let mut args = vec!["mcp", "--root", "."];
    args.extend_from_slice(opts);
    let input=[
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25"}}),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
        json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"io_pipeline","arguments":body}})
    ].map(|v|v.to_string()).join("\n")+"\n";
    let out = pipe(root, &args, input.as_bytes());
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect()
}

#[test]
fn mcp_pipeline_is_opt_in_and_cannot_grant_itself_tools_or_writes() {
    let tmp = workspace();
    let root = tmp.path();
    traffic(root);
    fs::create_dir(root.join("out")).unwrap();
    let mut body = example();
    let res = session(root, &[], &body);
    assert_eq!(res[2]["error"]["code"], -32602);
    let res = session(root, &["--tools", "query,pipeline"], &body);
    assert_eq!(res[1]["result"]["tools"][1]["name"], "io_pipeline");
    assert_eq!(res[2]["result"]["isError"], true);
    assert_eq!(
        res[2]["result"]["structuredContent"]["error"]["code"],
        "ACCESS_DENIED"
    );
    let opts = [
        "--tools",
        "query,write,pipeline",
        "--write-root",
        "out",
        "--structured-only",
    ];
    let res = session(root, &opts, &body);
    assert_eq!(
        res[2]["result"]["structuredContent"]["error"]["code"],
        "ACCESS_DENIED"
    );
    assert!(!root.join("failed.jsonl").exists());
    body["steps"][1]["resource"] = "out/failed.jsonl".into();
    body["steps"][2]["resource"] = "out/failed.jsonl".into();
    let mut invalid = body.clone();
    invalid["steps"].as_array_mut().unwrap().push(
        json!({"op":"search","id":"late","resource":"traffic.jsonl","contains":"id","count":true}),
    );
    let res = session(root, &opts, &invalid);
    assert_eq!(
        res[2]["result"]["structuredContent"]["error"]["code"],
        "ACCESS_DENIED"
    );
    assert!(!root.join("out/failed.jsonl").exists());
    let res = session(root, &opts, &body);
    assert_eq!(
        res[2]["result"]["structuredContent"]["results"]["verify"]["count"],
        2
    );
    assert_eq!(
        fs::read(root.join("out/failed.jsonl")).unwrap(),
        [FIRST, LAST].concat()
    );
    assert!(!res[2].to_string().contains("private-token"));
}

#[test]
fn selecting_a_table_range_and_rechecking_a_copy() {
    let tmp = workspace();
    let root = tmp.path();
    fs::write(root.join("items.tsv"), b"a\tb\n0\tbad\n1\tok\n2\tok\n").unwrap();
    fs::write(root.join("expected.tsv"), b"a\tb\n1\tok\n2\tok\n").unwrap();
    let steps = json!([
        {"id":"rows","op":"read","resource":"items.tsv","rows":"2-3","return":"ref"},
        {"id":"export","op":"write","resource":"chosen.tsv","from_ref":"rows"},
        {"id":"same","op":"diff","resource":"chosen.tsv","other":"expected.tsv","expect_equal":true}
    ]);
    let v = plan(root, &json!({"steps":steps}), 0);
    assert_eq!(v["results"]["same"]["equal"], true);
    let mut body = json!({"steps":[steps[0]]});
    body["steps"][0]["rows"] = "2-4".into();
    assert_eq!(plan(root, &body, 3)["error"]["code"], "INVALID_DATA");
}

#[test]
fn budget_covers_the_final_selection_before_the_first_commit() {
    let tmp = workspace();
    let root = tmp.path();
    traffic(root);
    // The internal write receipt alone fits 320 bytes. The requested write
    // receipt plus the proof of equality does not.
    let mut body = example();
    body["steps"][2] = json!({"id":"verify","op":"diff","resource":"failed.jsonl","from_ref":"errors","if_version_ref":"export","expect_equal":true});
    for (key, n) in [("max_bytes", 320), ("max_tokens", 105)] {
        let mut limited = body.clone();
        limited[key] = n.into();
        let out = pipe(
            root,
            &["pipeline", "--stdin"],
            limited.to_string().as_bytes(),
        );
        assert!(!root.join("failed.jsonl").exists(), "{out:?}");
        assert_eq!(decode(&out, 2)["error"]["code"], "BUDGET_TOO_SMALL");
    }
    // An unselected native receipt must not consume the response budget.
    body["max_bytes"] = 205.into();
    body["return"] = json!(["verify"]);
    let out = pipe(root, &["pipeline", "--stdin"], body.to_string().as_bytes());
    assert!(out.stdout.len() <= 205);
    assert_eq!(decode(&out, 0)["results"]["verify"]["equal"], true);
    assert!(root.join("failed.jsonl").exists());
}

#[test]
fn preview_records_then_commit_with_backup_and_verify_data_in_one_request() {
    let tmp = workspace();
    let root = tmp.path();
    traffic(root);
    let mut edit = json!({"id":"mark","op":"edit","resource":"traffic.jsonl","where":["status>=500"],"path":"/status","json":"502","expect_matches":2,"dry_run":true,"backup":"backup.jsonl"});
    let preview = plan(root, &json!({"steps":[edit]}), 0);
    let token = preview["results"]["mark"]["plan"].as_str().unwrap();
    edit.as_object_mut().unwrap().remove("dry_run");
    edit["if_plan"] = token.into();
    let mut wrong = edit.clone();
    wrong["json"] = "501".into();
    assert_eq!(
        plan(root, &json!({"steps":[wrong]}), 4)["error"]["code"],
        "PLAN_CONFLICT"
    );
    assert!(!root.join("backup.jsonl").exists());
    let body = json!({"steps":[edit,{"id":"verify","op":"query","resource":"traffic.jsonl","count":true,
        "where":["status=502"],"expect_count":2,"if_version_ref":"mark"}],"return":["mark","verify"]});
    let v = plan(root, &body, 0);
    assert_eq!(v["committed"], json!(["mark"]));
    assert!(v["results"]["mark"]["backup_version"].is_string());
    assert_eq!(v["results"]["verify"]["count"], 2);
    assert_eq!(
        v["results"]["mark"]["version"],
        v["results"]["verify"]["version"]
    );
    assert_eq!(
        fs::read(root.join("backup.jsonl")).unwrap(),
        [FIRST, b"{\"status\":204}\n", LAST].concat()
    );
}

#[test]
fn invalid_limit_inside_plan_cannot_disable_an_outer_cli_cap() {
    let tmp = workspace();
    let out = pipe(
        tmp.path(),
        &["pipeline", "--stdin", "--max-bytes", "32"],
        br#"{"steps":[],"max_bytes":"anything"}"#,
    );
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.len() <= 32, "{out:?}");
}

#[test]
fn edit_scan_cap_includes_a_shared_recheck_and_backup_pass() {
    let tmp = workspace();
    let root = tmp.path();
    fs::write(root.join("log.txt"), b"one OK\n").unwrap();
    let mut change = json!({"id":"fix","op":"edit","resource":"log.txt","old":"one","new":"two","dry_run":true,"backup":"b.txt"});
    let preview = plan(root, &json!({"steps":[change]}), 0);
    change.as_object_mut().unwrap().remove("dry_run");
    change["if_plan"] = preview["results"]["fix"]["plan"].clone();
    let v = plan(root, &json!({"steps":[change],"max_scan_bytes":23}), 5);
    assert_eq!(v["error"]["code"], "SCAN_LIMIT");
    assert!(!root.join("b.txt").exists());
    assert_eq!(fs::read(root.join("log.txt")).unwrap(), b"one OK\n");
    let v = plan(root, &json!({"steps":[change],"max_scan_bytes":24}), 0);
    assert_eq!(v["committed"], json!(["fix"]));
}

#[test]
fn count_groups_match_independent_requests_for_sparse_typed_and_nested_values() {
    let tmp = workspace();
    let root = tmp.path();
    let raw = concat!(
        "\u{feff}{\"x\":0,\"x\":1,\"m\":{\"v\":2},\"s\":\"中\"}\r\n",
        "{\"x\":\"1\",\"m\":{\"v\":null},\"s\":\"a\"}\n",
        "{\"x\":1.0,\"m\":{\"v\":3}}\r\n",
        "{\"x\":9007199254740993,\"m\":{\"v\":4}}\n",
        "{\"\\u0078\":null,\"s\":\"\\ud83d\\ude00\"}\n",
        "{}"
    );
    let flat = json!({"steps":[
        {"id":"all","op":"query","resource":"rows.ndjson","count":true},
        {"id":"number","op":"query","resource":"./rows.ndjson","where":["x === 1"],"count":true},
        {"id":"both","op":"query","resource":"rows.ndjson","where":["x = 1","s = 中"],"count":true},
        {"id":"null","op":"query","resource":"rows.ndjson","where":["x === null"],"count":true},
        {"id":"integer","op":"query","resource":"rows.ndjson","where":["x > 9007199254740992"],"count":true},
        {"id":"emoji","op":"query","resource":"rows.ndjson","where":["s = 😀"],"count":true},
        {"id":"last","op":"query","resource":"rows.ndjson","where":["x = 0"],"count":true}
    ],"return":["all","number","both","null","integer","emoji","last"]});
    let pointers = json!({"steps":[
        {"id":"first","op":"query","resource":"rows.ndjson","where":["/m/v >= 3"],"pointers":true,"count":true},
        {"id":"second","op":"query","resource":"rows.ndjson","where":["/m/v === null"],"pointers":true,"count":true}
    ],"return":["first","second"]});
    let mut mixed = pointers.clone();
    mixed["steps"][1]["where"] = json!(["/s = 中", "/m/v >= 2"]);
    for bytes in [
        raw.as_bytes().to_vec(),
        raw.encode_utf16().flat_map(u16::to_le_bytes).collect(),
    ] {
        fs::write(root.join("rows.ndjson"), bytes).unwrap();
        for (body, counts) in [
            (&flat, &[6, 2, 1, 1, 1, 1, 0][..]),
            (&pointers, &[2, 1]),
            (&mixed, &[2, 1]),
        ] {
            let result = plan(root, body, 0);
            let rpc = session(
                root,
                &["--tools", "query,pipeline", "--structured-only"],
                body,
            );
            assert_eq!(rpc[2]["result"]["structuredContent"], result);
            for (step, &n) in body["steps"].as_array().unwrap().iter().zip(counts) {
                let id = step["id"].as_str().unwrap();
                let solo = plan(root, &json!({"steps":[step]}), 0);
                assert_eq!(result["results"][id], solo["results"][id]);
                assert_eq!(result["results"][id]["count"], n, "{id}");
            }
        }
    }
}

#[test]
fn count_groups_stop_at_the_first_error_and_respect_the_scan_and_output_caps() {
    let tmp = workspace();
    let root = tmp.path();
    traffic(root);
    let len = fs::metadata(root.join("traffic.jsonl")).unwrap().len();
    let body = json!({"steps":[
        {"id":"one","op":"query","resource":"traffic.jsonl","where":["status >= 500"],"count":true},
        {"id":"two","op":"query","resource":"traffic.jsonl","count":true},
        {"id":"three","op":"query","resource":"traffic.jsonl","where":["status < 300"],"count":true}
    ],"return":["one","two","three"]});
    let all = plan(root, &body, 0);
    let mut tight = body.clone();
    tight["max_scan_bytes"] = json!(len * 3);
    assert_eq!(plan(root, &tight, 0), all);
    for (cap, failed) in [(len, "two"), (len * 3 - 1, "three")] {
        tight["max_scan_bytes"] = cap.into();
        let result = plan(root, &tight, 5);
        assert_eq!(result["failed"], failed);
        assert_eq!(result["error"]["code"], "SCAN_LIMIT");
    }
    let mut small = body.clone();
    small["max_bytes"] = all.to_string().len().into();
    let result = plan(root, &small, 2);
    assert_eq!(result["failed"], "three");
    assert_eq!(result["completed"], 2);

    let mut missing = body.clone();
    missing["steps"][1]["where"] = json!(["unknown = value"]);
    let out = plan(root, &missing, 2);
    assert_eq!(out["failed"], "two");
    assert_eq!(out["completed"], 1);
    assert_eq!(out["error"]["code"], "FIELD_NOT_FOUND");
    missing["steps"][0]["expect_count"] = json!(0);
    assert_eq!(plan(root, &missing, 4)["failed"], "one");
    fs::write(root.join("traffic.jsonl"), b"{\"status\":503}\n{INVALID}").unwrap();
    let out = plan(root, &missing, 3);
    assert_eq!(out["failed"], "one");
    assert_eq!(out["error"]["code"], "INVALID_DATA");

    let csv = json!({"steps":[
        {"id":"ok","op":"query","resource":"x.csv","where":["id > 0"],"count":true},
        {"id":"bad","op":"query","resource":"x.csv","where":["absent = x"],"count":true}
    ]});
    fs::write(root.join("x.csv"), "id\n1\n2\n").unwrap();
    assert_eq!(plan(root, &csv, 2)["failed"], "bad");
    fs::write(root.join("x.csv"), "id\n1,2\n").unwrap();
    assert_eq!(plan(root, &csv, 3)["failed"], "ok");
}

#[test]
fn independent_counts_preserve_errors_budget_guards_and_earlier_commits() {
    let tmp = workspace();
    let root = tmp.path();
    let log = format!("{}\r\n", "x".repeat(254)).repeat(4096);
    let table = format!(
        "v,note\n{}",
        format!("1,{}\n", "a".repeat(253)).repeat(2048)
    );
    let data = format!("{{\"n\":2,\"s\":\"{}\"}}\n", "b".repeat(240)).repeat(2048);
    fs::write(root.join("a.log"), &log).unwrap();
    fs::write(root.join("b.csv"), &table).unwrap();
    fs::write(root.join("c.jsonl"), &data).unwrap();
    fs::write(root.join("d.log"), &log).unwrap();
    let total = 2 * log.len() + table.len() + data.len();
    let steps = json!([
        {"id":"a","op":"search","resource":"a.log","contains":"xx","count":true},
        {"id":"b","op":"query","resource":"b.csv","where":["v = 1"],"count":true},
        {"id":"c","op":"query","resource":"c.jsonl","where":["n > 1"],"count":true},
        {"id":"d","op":"search","resource":"d.log","contains":"missing","count":true}
    ]);
    let mut body = json!({"steps":steps,"return":["d","c","b","a"],"max_scan_bytes":total});
    let out = plan(root, &body, 0);
    for (id, n) in [("a", 4096), ("b", 2048), ("c", 2048), ("d", 0)] {
        assert_eq!(out["results"][id]["count"], n);
        assert_eq!(out["results"][id]["exact"], true);
    }
    let rpc = session(
        root,
        &["--tools", "pipeline,search,query", "--structured-only"],
        &body,
    );
    assert_eq!(rpc[2]["result"]["structuredContent"], out);
    body["max_scan_bytes"] = (total - 1).into();
    let tight = plan(root, &body, 5);
    assert_eq!(tight["failed"], "d");
    assert_eq!(tight["error"]["code"], "SCAN_LIMIT");
    body["max_scan_bytes"] = total.into();
    body["steps"][2]["if_version"] = "stale".into();
    assert_eq!(plan(root, &body, 4)["error"]["code"], "VERSION_CONFLICT");
    body["steps"][0]["expect_count"] = json!(0);
    assert_eq!(plan(root, &body, 4)["failed"], "a");

    // The late error in b has priority over a quicker failure in c.
    fs::write(root.join("b.csv"), format!("{table}wrong\n")).unwrap();
    fs::write(root.join("c.jsonl"), format!("broken\n{data}")).unwrap();
    let failed = plan(root, &json!({"steps":steps}), 3);
    assert_eq!(failed["failed"], "b");
    assert_eq!(failed["completed"], 1);
    let mut mixed = vec![
        json!({"id":"original","op":"read","resource":"a.log","bytes":"0:4","return":"ref"}),
        json!({"id":"keep","op":"write","from_ref":"original","resource":"saved"}),
    ];
    mixed.extend(steps.as_array().unwrap().iter().cloned());
    mixed.push(json!({"id":"later","op":"write","from_ref":"original","resource":"never"}));
    let partial = plan(root, &json!({"steps":mixed}), 5);
    assert_eq!(partial["failed"], "b");
    assert_eq!(partial["committed"], json!(["keep"]));
    assert_eq!(partial["completed"], 3);
    assert_eq!(fs::read(root.join("saved")).unwrap(), b"xxxx");
    assert!(!root.join("never").exists());
}

#[test]
fn count_groups_cross_worker_windows_and_split_at_sixty_four_predicates() {
    let tmp = workspace();
    let root = tmp.path();
    let raw = format!("{{\"x\":1,\"f\":\"{}\"}}\r\n{{\"x\":2}}\n", "x".repeat(120));
    let n = 33000;
    let data = format!("\u{feff}{}{{\"x\":1}}", raw.repeat(n));
    assert!(data.len() > 4 << 20);
    fs::write(root.join("x.jsonl"), data).unwrap();
    let body = json!({"steps":[
        {"id":"a","op":"query","resource":"x.jsonl","count":true,"where":["x === 1"]},
        {"id":"b","op":"query","resource":"x.jsonl","count":true,"where":["x = 2"]},
        {"id":"all","op":"query","resource":"x.jsonl","count":true}
    ],"return":["a","b","all"]});
    let result = plan(root, &body, 0);
    assert_eq!(result["results"]["a"]["count"], n + 1);
    assert_eq!(result["results"]["b"]["count"], n);
    assert_eq!(result["results"]["all"]["count"], 2 * n + 1);
    fs::write(root.join("x.jsonl"), "{\"x\":1}\n{\"x\":2}\n").unwrap();
    let mut body = body;
    body["steps"][0]["where"] = json!(vec!["x > 0"; 63]);
    let result = plan(root, &body, 0);
    assert_eq!(result["results"]["a"]["count"], 2);
    assert_eq!(result["results"]["b"]["count"], 1);
    assert_eq!(result["results"]["all"]["count"], 2);
    body["steps"][1]["where"] = json!(["x > 1", "x < 3"]);
    assert_eq!(plan(root, &body, 0), result);
}

#[test]
fn unfiltered_count_still_requires_well_formed_json_objects() {
    let tmp = workspace();
    let root = tmp.path();
    let body = json!({"steps":[{"op":"query","resource":"check.jsonl","id":"n","count":true}]});
    for invalid in [
        "1",
        "[]",
        "{}x",
        r#"{"a":"\ud888"}"#,
        r#"{"a":"\uxxx0"}"#,
        "{\"a\":\"bad\tstring\"}",
        r#"{"a":{"b":[1,]}}"#,
        "{\"x\":0,}",
    ] {
        fs::write(root.join("check.jsonl"), format!("{{}}\n{invalid}\n")).unwrap();
        let out = plan(root, &body, 3);
        assert_eq!(out["error"]["code"], "INVALID_DATA", "{invalid}");
        assert_eq!(
            decode(
                &cmd(root, &["query", "check.jsonl", "--count"])
                    .output()
                    .unwrap(),
                3
            )["error"]["code"],
            "INVALID_DATA"
        );
    }
    let valid = concat!(
        " {}\r\n",
        r#"{"\u0061":"\ud83d\ude00"}"#,
        "\n",
        r#"{"$serde_json::private::Number":"x"}"#
    );
    fs::write(root.join("check.jsonl"), valid).unwrap();
    assert_eq!(plan(root, &body, 0)["results"]["n"]["count"], 3);
    assert_eq!(run(root, &["query", "check.jsonl", "--count"])["count"], 3);
}

#[test]
fn data_paths_and_oversize_instructions_never_escape() {
    let tmp = workspace();
    let root = tmp.path();
    traffic(root);
    let mut body = example();
    for bad in ["../out.jsonl", "-", "./../out.jsonl"] {
        body["steps"][1]["resource"] = bad.into();
        assert_eq!(plan(root, &body, 3)["error"]["code"], "ACCESS_DENIED");
    }
    let mut bytes = example().to_string().into_bytes();
    bytes.resize(1024 * 1024 + 1, b' ');
    assert_eq!(
        decode(&pipe(root, &["pipeline", "--stdin"], &bytes), 3)["error"]["code"],
        "INPUT_LIMIT"
    );
    assert!(!root.join("failed.jsonl").exists());
}

#[test]
fn only_real_source_offsets_round_trip_for_legacy_and_wide_text() {
    let tmp = workspace();
    let root = tmp.path();
    let mut utf16 = vec![0xff, 0xfe];
    utf16.extend(
        "key;note\r\n0;NO\r\n1;\"警报\r\n继续\"\r\n2;否\r\n3;终"
            .encode_utf16()
            .flat_map(u16::to_le_bytes),
    );
    fs::write(root.join("table.csv"), &utf16).unwrap();
    let mut expected = vec![0xff, 0xfe];
    expected.extend(
        "key;note\r\n1;\"警报\r\n继续\"\r\n3;终"
            .encode_utf16()
            .flat_map(u16::to_le_bytes),
    );
    let steps = json!([
        {"id":"sel","op":"query","resource":"table.csv","delimiter":";","where":["key!=0","key!=2"],"return":"ref"},
        {"id":"save","op":"write","from_ref":"sel","resource":"result.csv"},
        {"id":"n","op":"query","resource":"result.csv","delimiter":";","count":true,"expect_count":"sel"},
        {"id":"bytes","op":"diff","from_ref":"sel","resource":"result.csv","expect_equal":true}
    ]);
    plan(root, &json!({"steps":steps}), 0);
    assert_eq!(fs::read(root.join("result.csv")).unwrap(), expected);
    fs::write(root.join("price.log"), b"\x809\nskip\r\n\x8012\r\n").unwrap();
    let body = json!({"steps":[
        {"id":"hits","op":"search","resource":"price.log","contains":"€","encoding":"windows-1252","return":"ref"},
        {"id":"copy","op":"write","resource":"price.txt","from_ref":"hits"}
    ]});
    plan(root, &body, 0);
    assert_eq!(
        fs::read(root.join("price.txt")).unwrap(),
        b"\x809\n\x8012\r\n"
    );
}

#[test]
fn dry_run_and_external_if_plan_are_bound_to_selected_content_and_path() {
    let tmp = workspace();
    let root = tmp.path();
    traffic(root);
    let mut body = json!({"steps":[example()["steps"][0],example()["steps"][1]]});
    body["steps"][1]["dry_run"] = true.into();
    let v = plan(root, &body, 0);
    assert!(v["results"]["export"]["plan"].is_string());
    assert_eq!(v["committed"], json!([]));
    assert!(!root.join("failed.jsonl").exists());
    body["steps"][1].as_object_mut().unwrap().remove("dry_run");
    body["steps"][1]["if_plan"] = v["results"]["export"]["plan"].clone();
    let mut wrong = body.clone();
    wrong["steps"][1]["resource"] = "renamed.jsonl".into();
    assert_eq!(plan(root, &wrong, 4)["error"]["code"], "PLAN_CONFLICT");
    assert!(!root.join("renamed.jsonl").exists());
    plan(root, &body, 0);
    assert_eq!(
        fs::read(root.join("failed.jsonl")).unwrap(),
        [FIRST, LAST].concat()
    );
}

#[test]
fn an_explicit_plan_rejects_seventeenth_step_and_excess_fragmentation() {
    let tmp = workspace();
    let root = tmp.path();
    traffic(root);
    let mut list: Vec<_> = (0..16)
        .map(|i| json!({"id":format!("n{i}"),"op":"inspect","resource":"traffic.jsonl"}))
        .collect();
    assert_eq!(plan(root, &json!({"steps":list}), 0)["completed"], 16);
    list.push(json!({"id":"last","op":"inspect","resource":"traffic.jsonl"}));
    assert_eq!(
        plan(root, &json!({"steps":list}), 2)["error"]["code"],
        "INVALID_ARGUMENT"
    );
    let mut second = example()["steps"][0].clone();
    second["id"] = "same".into();
    let v = plan(
        root,
        &json!({"steps":[example()["steps"][0],second],"max_ranges":3}),
        3,
    );
    assert_eq!(v["failed"], "same");
    let v = plan(
        root,
        &json!({"steps":[example()["steps"][0]],"max_ranges":2}),
        0,
    );
    assert_eq!(v["results"]["errors"]["ranges"], 2);
}

#[test]
fn verification_inherits_the_written_layout_even_without_a_bom_or_extension() {
    let tmp = workspace();
    let root = tmp.path();
    let mut src = vec![0xff, 0xfe];
    src.extend(
        "name;status\r\nskip;200\r\na;500\r\nb;503"
            .encode_utf16()
            .flat_map(u16::to_le_bytes),
    );
    fs::write(root.join("log.csv"), src).unwrap();
    let body = json!({"steps":[
        {"id":"errors","op":"query","resource":"log.csv","delimiter":";","where":["status>=500"],"return":"ref"},
        {"id":"copy","op":"write","resource":"bare","from_ref":"errors","include_header":false},
        {"id":"next","op":"query","resource":"bare","where":["col2>=500"],"return":"ref","expect_count":"errors"},
        {"id":"second","op":"write","resource":"again","from_ref":"next"},
        {"id":"verify","op":"query","resource":"again","count":true,"expect_count":2},
        {"id":"override","op":"query","resource":"again","as":"csv","delimiter":";","no_header":false,"count":true,"expect_count":1}
    ],"return":["copy","verify","override"]});
    let v = plan(root, &body, 0);
    let info = &v["results"]["copy"];
    assert_eq!(info["encoding"], "utf-16le");
    assert_eq!(info["header"], false);
    assert_eq!(info["delimiter"], ";");
    assert_eq!(v["results"]["verify"]["count"], 2);
    assert_eq!(v["results"]["override"]["count"], 1);
    let raw = "a;500\r\nb;503"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect::<Vec<_>>();
    for path in ["bare", "again"] {
        assert_eq!(fs::read(root.join(path)).unwrap(), raw);
    }
    // The hint belongs to this request only.
    let retry = json!({"steps":[{"id":"q","op":"query","resource":"bare","count":true}]});
    assert_ne!(plan(root, &retry, 3)["state"], "done");
}

#[test]
fn a_log_excerpt_keeps_legacy_encoding_for_search_only_within_its_plan() {
    let tmp = workspace();
    let root = tmp.path();
    fs::write(root.join("cash.log"), b"ok\nEUR \x809\n").unwrap();
    let body = json!({"steps":[
        {"id":"hits","op":"search","resource":"cash.log","contains":"EUR","encoding":"windows-1252","return":"ref"},
        {"id":"save","op":"write","resource":"part.log","from_ref":"hits"},
        {"id":"verify","op":"search","resource":"part.log","contains":"€9","count":true,"expect_count":1}
    ]});
    assert_eq!(plan(root, &body, 0)["results"]["verify"]["count"], 1);
    let mut override_plan = body;
    override_plan["steps"][1]["resource"] = "other.log".into();
    override_plan["steps"][2]["resource"] = "other.log".into();
    override_plan["steps"][2]["encoding"] = "utf-8".into();
    let v = plan(root, &override_plan, 5);
    assert_eq!(v["failed"], "verify");
    assert_eq!(v["committed"], json!(["save"]));
}

#[test]
fn scattered_exports_reuse_bounded_bytes_but_proof_reopens_the_source() {
    let tmp = workspace();
    let root = tmp.path();
    let hit = b"ERROR selected\r\n";
    let mut raw = hit.to_vec();
    raw.extend(b"skip\n".repeat(65536));
    raw.extend(hit);
    fs::write(root.join("large.log"), &raw).unwrap();
    let selected = hit.repeat(2);
    let mut body = json!({"max_scan_bytes":raw.len()+2*selected.len(),"steps":[
        {"id":"hits","op":"search","resource":"large.log","contains":"ERROR","return":"ref"},
        {"id":"save","op":"write","resource":"first.log","from_ref":"hits"},
        {"id":"second","op":"write","resource":"second.log","from_ref":"hits"}
    ]});
    assert_eq!(plan(root, &body, 0)["committed"], json!(["save", "second"]));
    for name in ["first.log", "second.log"] {
        assert_eq!(fs::read(root.join(name)).unwrap(), selected);
    }
    body["steps"][1]["resource"] = "third.log".into();
    body["steps"][2] = json!({"id":"proof","op":"diff","resource":"third.log","from_ref":"hits","expect_equal":true});
    let v = plan(root, &body, 5);
    assert_eq!(v["error"]["code"], "SCAN_LIMIT");
    assert_eq!(v["failed"], "proof");
    assert_eq!(v["committed"], json!(["save"]));
}

#[test]
fn copying_above_the_small_buffer_limit_is_exact_across_refills() {
    let tmp = workspace();
    let root = tmp.path();
    let mut data = b"hit 1\r\n".to_vec();
    data.extend_from_slice(b"hit ");
    data.extend(vec![b'x'; 1024 * 1024 + 17]);
    data.extend_from_slice(b"\nhit end");
    let mut source = b"skipped\n".to_vec();
    source.extend(&data);
    fs::write(root.join("source.txt"), source).unwrap();
    let v = plan(
        root,
        &json!({"steps":[
            {"id":"lines","op":"search","resource":"source.txt","contains":"hit","return":"ref"},
            {"id":"write","op":"write","resource":"result.txt","from_ref":"lines"},
            {"id":"verify","op":"diff","resource":"result.txt","from_ref":"lines","expect_equal":true}
        ]}),
        0,
    );
    assert_eq!(v["results"]["verify"]["equal"], true);
    assert_eq!(fs::read(root.join("result.txt")).unwrap(), data);
}

#[test]
fn equivalent_relative_paths_share_output_versions_and_layout() {
    let tmp = workspace();
    let root = tmp.path();
    traffic(root);
    let mut body = example();
    body["steps"][1]["resource"] = "./first".into();
    body["steps"][2]["resource"] = "first".into();
    body["steps"][2]["if_version_ref"] = "export".into();
    body["steps"].as_array_mut().unwrap().extend([
        json!({"id":"copy","op":"write","resource":"second","from_ref":"errors"}),
        json!({"id":"both","op":"diff","resource":"first","other":"./second","expect_equal":true}),
    ]);
    body["return"] = json!(["verify", "both"]);
    let result = plan(root, &body, 0);
    assert_eq!(result["results"]["verify"]["count"], 2);
    assert_eq!(result["results"]["both"]["equal"], true);
    assert_eq!(
        result["results"]["verify"]["version"],
        result["results"]["both"]["version"]
    );
}

#[test]
fn equivalent_relative_paths_do_not_permit_duplicate_creates() {
    let tmp = workspace();
    let root = tmp.path();
    traffic(root);
    for step in [
        json!({"id":"again","op":"write","resource":"./failed.jsonl","from_ref":"errors"}),
        json!({"id":"again","op":"edit","resource":"traffic.jsonl","old":"503","new":"200","backup":"./failed.jsonl","if_plan":"existing"}),
    ] {
        let mut body = example();
        body["steps"].as_array_mut().unwrap().push(step);
        let err = plan(root, &body, 2);
        assert_eq!(err["state"], "error");
        assert!(!root.join("failed.jsonl").exists());
    }
}

#[test]
fn crlf_positions_bind_to_original_bytes_across_read_search_and_export() {
    let tmp = workspace();
    let root = tmp.path();
    // Reproduce the demo.cmd coordinates without relying on checkout EOL
    // settings, the current demo text, a shell, or any third-party program.
    let mut raw = Vec::new();
    for n in 0..36 {
        raw.extend(vec![b'a'; if n == 35 { 40 } else { 41 }]);
        raw.extend_from_slice(b"\r\n");
    }
    let last = b"exit /b %rc%\r\n";
    raw.extend_from_slice(last);
    let lf: Vec<_> = raw.iter().copied().filter(|&c| c != b'\r').collect();
    assert_eq!((raw.len(), lf.len()), (1561, 1524));
    assert_eq!(&lf[1511..], b"exit /b %rc%\n");
    assert_ne!(&raw[1511..1524], &lf[1511..]);

    fs::write(root.join("original.txt"), &raw).unwrap();
    let full = run(root, &["read", "original.txt", "--full", "--compact"]);
    assert_eq!(full["text"].as_str().unwrap().as_bytes(), raw);
    let line = run(
        root,
        &[
            "read",
            "original.txt",
            "--lines",
            "37",
            "--offsets",
            "--compact",
        ],
    );
    let hit = run(
        root,
        &[
            "search",
            "original.txt",
            "--contains",
            "exit /b",
            "--locations",
            "--compact",
        ],
    );
    for result in [&line, &hit] {
        assert_eq!(
            result["items"][0]["at"],
            json!({"line":37,"start":1547,"end":1561})
        );
        assert_eq!(result["version"], full["version"]);
    }
    let version = hit["version"].as_str().unwrap();
    let at = &hit["items"][0]["at"];
    let range = format!("{}:{}", at["start"], at["end"]);
    let saved = run(
        root,
        &[
            "write",
            "line.txt",
            "--from",
            "original.txt",
            "--bytes",
            &range,
            "--if-source-version",
            version,
        ],
    );
    assert_eq!(saved["bytes_written"], 14);
    assert_eq!(fs::read(root.join("line.txt")).unwrap(), last);

    let body = json!({"steps":[
        {"id":"hit","op":"search","resource":"original.txt","contains":"exit /b","return":"ref","expect_count":1,"if_version":version},
        {"id":"save","op":"write","resource":"evidence.txt","from_ref":"hit","expect_bytes":14},
        {"id":"proof","op":"diff","resource":"evidence.txt","from_ref":"hit","expect_equal":true}
    ]});
    assert_eq!(plan(root, &body, 0)["results"]["proof"]["equal"], true);
    assert_eq!(fs::read(root.join("evidence.txt")).unwrap(), last);
    fs::write(root.join("original.txt"), lf).unwrap();
    let stale = plan(root, &body, 4);
    assert_eq!(stale["failed"], "hit");
    assert_eq!(stale["error"]["code"], "VERSION_CONFLICT");
    assert_eq!(stale["committed"], json!([]));
}

#[test]
fn dense_selection_stages_large_exports_within_the_exact_copy_allowance() {
    let tmp = workspace();
    let root = tmp.path();
    let keep = format!(
        "{{\"http\":{{\"code\":503}},\"data\":\"{}\"}}\r\n",
        "a".repeat(4096 - 33)
    );
    let skip = keep.replace("503", "204");
    let source = format!("{keep}{skip}").repeat(520);
    let expected = keep.repeat(520);
    assert!(expected.len() > 1024 * 1024);
    fs::write(root.join("data.jsonl"), source.as_bytes()).unwrap();
    let mut body = json!({"steps":[
        {"id":"q","op":"query","resource":"data.jsonl","pointers":true,"where":["/http/code>=500","/http/code<600"],"expect_count":520,"return":"ref"},
        {"id":"w","op":"write","resource":"copy.jsonl","from_ref":"q","expect_bytes":expected.len()},
        {"id":"second","op":"write","resource":"second.jsonl","from_ref":"q"}
    ],"max_scan_bytes":source.len()+2*expected.len()});
    let v = plan(root, &body, 0);
    assert_eq!(v["committed"], json!(["w", "second"]));
    for path in ["copy.jsonl", "second.jsonl"] {
        assert_eq!(fs::read(root.join(path)).unwrap(), expected.as_bytes());
    }
    body["steps"][0]["expect_count"] = 519.into();
    body["steps"][1]["resource"] = "unwanted.jsonl".into();
    body["steps"][2]["resource"] = "missing.jsonl".into();
    assert_eq!(plan(root, &body, 4)["error"]["code"], "MATCH_COUNT");
    assert_eq!(fs::read_dir(root).unwrap().count(), 3);
    let malformed = source + "[1,2]\r\n";
    fs::write(root.join("data.jsonl"), malformed).unwrap();
    let output = pipe(root, &["pipeline", "--stdin"], body.to_string().as_bytes());
    assert!(!output.status.success());
    assert_eq!(fs::read_dir(root).unwrap().count(), 3);
}

#[test]
fn sparse_proof_skips_the_gap_between_distant_records() {
    let tmp = workspace();
    let root = tmp.path();
    let line = "ERROR start\r\n";
    let source = format!("{line}{}{line}", "normal\n".repeat(40000));
    fs::write(root.join("input.log"), source.as_bytes()).unwrap();
    let body = json!({"steps":[
        {"id":"q","op":"search","resource":"input.log","contains":"ERROR","return":"ref"},
        {"id":"w","op":"write","resource":"copy.log","from_ref":"q"},
        {"id":"d","op":"diff","resource":"copy.log","from_ref":"q","expect_equal":true}
    ],"max_scan_bytes":source.len()+3*line.len()*2});
    let v = plan(root, &body, 0);
    assert_eq!(v["results"]["d"]["equal"], true);
}

#[test]
fn staged_header_choices_preserve_multiline_utf16_with_no_spare_scan_bytes() {
    let tmp = workspace();
    let root = tmp.path();
    let wide = |s: &str| {
        s.encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>()
    };
    let header = wide("\u{feff}id,body\r\n");
    let keep = wide(&format!("1,\"🌱\r\n{}\"\r\n", "λ".repeat(4096)));
    let skip = wide("0,ignored\r\n");
    let selected = keep.repeat(160);
    let all = [header.clone(), [keep, skip].concat().repeat(160)].concat();
    fs::write(root.join("data.csv"), &all).unwrap();
    let body = json!({"max_scan_bytes":all.len()+2*selected.len()+header.len(),"steps":[
        {"id":"rows","op":"query","resource":"data.csv","where":["id=1"],"return":"ref","expect_count":160},
        {"id":"no","op":"write","from_ref":"rows","resource":"no.csv","include_header":false},
        {"id":"yes","op":"write","from_ref":"rows","resource":"yes.csv","include_header":true}
    ]});
    let result = plan(root, &body, 0);
    assert_eq!(result["committed"], json!(["no", "yes"]));
    assert_eq!(fs::read(root.join("no.csv")).unwrap(), selected);
    assert_eq!(
        fs::read(root.join("yes.csv")).unwrap(),
        [header, selected].concat()
    );
}

#[test]
fn staged_proof_only_needs_selected_bytes_even_with_small_gaps() {
    let tmp = workspace();
    let root = tmp.path();
    let hit = "ERROR discard no bytes\r\n";
    let raw = format!("{hit}unselected message\n").repeat(500);
    fs::write(root.join("traffic.log"), &raw).unwrap();
    let exact = raw.len() + 1500 * hit.len();
    let mut body = json!({"max_scan_bytes":exact,"steps":[
        {"id":"x","op":"search","resource":"traffic.log","contains":"ERROR","return":"ref"},
        {"id":"w","op":"write","resource":"copy.log","from_ref":"x"},
        {"id":"d","op":"diff","resource":"copy.log","from_ref":"x","expect_equal":true}
    ]});
    assert_eq!(plan(root, &body, 0)["results"]["d"]["equal"], true);
    body["max_scan_bytes"] = (exact - 1).into();
    body["steps"][1]["resource"] = "second.log".into();
    body["steps"][2]["resource"] = "second.log".into();
    let v = plan(root, &body, 5);
    assert_eq!(v["error"]["code"], "SCAN_LIMIT");
    assert_eq!(v["failed"], "d");
    assert_eq!(v["committed"], json!(["w"]));
}

#[test]
fn staged_writes_keep_preview_guards_and_fail_in_execution_order() {
    let tmp = workspace();
    let root = tmp.path();
    let payload = format!("hit {}\n", "x".repeat(4096)).repeat(300);
    fs::write(root.join("data.log"), &payload).unwrap();
    let mut body = json!({"steps":[
        {"id":"x","op":"search","resource":"data.log","contains":"hit","return":"ref"},
        {"id":"w","op":"write","resource":"copy.log","from_ref":"x","dry_run":true}
    ]});
    let preview = plan(root, &body, 0);
    let token = preview["results"]["w"]["plan"].as_str().unwrap();
    assert_eq!(preview["committed"], json!([]));
    assert_eq!(fs::read_dir(root).unwrap().count(), 1);
    body["steps"][1].as_object_mut().unwrap().remove("dry_run");
    body["steps"][1]["if_plan"] = token.into();
    let modified = payload.replacen('x', "y", 1);
    fs::write(root.join("data.log"), &modified).unwrap();
    assert_eq!(plan(root, &body, 4)["error"]["code"], "PLAN_CONFLICT");
    body["steps"][1].as_object_mut().unwrap().remove("if_plan");
    body["steps"][1]["expect_bytes"] = 123.into();
    assert_eq!(plan(root, &body, 3)["error"]["code"], "INVALID_DATA");
    assert_eq!(fs::read_dir(root).unwrap().count(), 1);
    body["steps"][1]["expect_bytes"] = payload.len().into();
    fs::write(root.join("existing.log"), b"original").unwrap();
    let existing = json!({"id":"existing","op":"write","from_ref":"x","resource":"existing.log"});
    body["steps"].as_array_mut().unwrap().insert(1, existing);
    let first = plan(root, &body, 4);
    assert_eq!(first["failed"], "existing");
    assert_eq!(first["error"]["code"], "EXISTS");
    assert_eq!(first["committed"], json!([]));
    assert_eq!(fs::read_dir(root).unwrap().count(), 2);
    body["steps"].as_array_mut().unwrap().swap(1, 2);
    let second = plan(root, &body, 5);
    assert_eq!(second["failed"], "existing");
    assert_eq!(second["error"]["code"], "EXISTS");
    assert_eq!(second["committed"], json!(["w"]));
    assert_eq!(
        fs::read(root.join("copy.log")).unwrap(),
        modified.as_bytes()
    );
    assert_eq!(fs::read(root.join("existing.log")).unwrap(), b"original");
    assert_eq!(fs::read_dir(root).unwrap().count(), 3);
}

#[test]
fn hidden_dependencies_survive_their_last_byte_consumer_and_ranges_stay_cumulative() {
    let tmp = workspace();
    let root = tmp.path();
    traffic(root);
    let spec = json!({"steps":[
        {"id":"all","op":"query","resource":"traffic.jsonl","return":"ref"},
        {"id":"one","op":"write","from_ref":"all","resource":"copy.jsonl"},
        {"id":"proof","op":"diff","resource":"copy.jsonl","from_ref":"all","expect_equal":true},
        {"id":"same","op":"inspect","resource":"traffic.jsonl","if_version_ref":"all"},
        {"id":"count","op":"query","resource":"traffic.jsonl","if_version_ref":"same","count":true,"expect_count":"all"},
        {"id":"final","op":"query","resource":"copy.jsonl","if_version_ref":"proof","count":true,"expect_count":"count"}
    ],"max_ranges":1});
    let result = plan(root, &spec, 0);
    assert_eq!(result["results"]["final"]["count"], 3);
    assert_eq!(result["committed"], json!(["one"]));
    assert_eq!(result["results"].as_object().unwrap().len(), 1);
    let over = json!({"steps":[
        {"id":"first","op":"query","resource":"traffic.jsonl","return":"ref"},
        {"id":"check","op":"diff","resource":"copy.jsonl","from_ref":"first","expect_equal":true},
        {"id":"second","op":"query","resource":"copy.jsonl","return":"ref"}
    ],"max_ranges":1});
    let stopped = plan(root, &over, 3);
    assert_eq!(stopped["failed"], "second");
}

#[test]
fn document_spans_export_an_array_then_one_object_without_reencoding() {
    let tmp = workspace();
    let root = tmp.path();
    let hit = r#"{ "id" : 9007199254740993, "price": 1.2300, "value":"\u4e2d😀" }"#;
    let array = format!("[\r\n {{\"id\": 0}},\r\n {hit}\r\n]");
    let doc = format!("\u{feff}{{\"note\":\"中文\", \"a/b\": {array}, \"other\":[1]}}");
    fn wide(text: &str) -> Vec<u8> {
        text.encode_utf16().flat_map(u16::to_le_bytes).collect()
    }
    fs::write(root.join("config.json"), wide(&doc)).unwrap();
    let body = json!({"steps":[
        {"id":"rows","op":"read","resource":"config.json","path":"/a~1b","return":"ref"},
        {"id":"saved","op":"write","resource":"without-extension","from_ref":"rows"},
        {"id":"count","op":"query","resource":"without-extension","count":true,"expect_count":2},
        {"id":"record","op":"query","resource":"without-extension","where":["id=9007199254740993"],"return":"ref"},
        {"id":"one","op":"write","resource":"one.json","from_ref":"record"},
        {"id":"same","op":"diff","resource":"one.json","from_ref":"record","expect_equal":true},
        {"id":"field","op":"read","resource":"one.json","path":"/price","return":"ref"},
        {"id":"price","op":"write","resource":"price.txt","from_ref":"field"}
    ],"return":["rows","count","record","one","same"]});
    let v = plan(root, &body, 0);
    assert_eq!(v["committed"], json!(["saved", "one", "price"]));
    assert_eq!(v["results"]["rows"]["bytes"], wide(&array).len());
    assert_eq!(v["results"]["count"]["count"], 2);
    assert_eq!(v["results"]["record"]["count"], 1);
    assert_eq!(v["results"]["one"]["encoding"], "utf-16le");
    assert_eq!(v["results"]["same"]["equal"], true);
    assert_eq!(
        fs::read(root.join("without-extension")).unwrap(),
        wide(&array)
    );
    assert_eq!(fs::read(root.join("one.json")).unwrap(), wide(hit));
    assert_eq!(fs::read(root.join("price.txt")).unwrap(), wide("1.2300"));
}

#[test]
fn counts_keep_array_paths_distinct_and_validate_every_element() {
    let tmp = workspace();
    let root = tmp.path();
    let path = root.join("mixed.dat");
    let data =
        r#"{"a/b":[{"x":1,"k":{"v":"中"}},{"\u0078":3,"k":{"v":null}},{}],"other":[{"x":3}]}"#;
    let body = json!({"steps":[
        {"id":"all","op":"query","resource":"mixed.dat","array":"/a~1b","count":true},
        {"id":"some","op":"query","resource":"mixed.dat","array":"/a~1b","where":["x > 0"],"count":true,"if_version_ref":"all"},
        {"id":"one","op":"query","resource":"mixed.dat","array":"/a~1b","pointers":true,"where":["/k/v = 中"],"count":true},
        {"id":"two","op":"query","resource":"mixed.dat","array":"/a~1b","pointers":true,"where":["/k/v === null","/x >= 3"],"count":true},
        {"id":"diff","op":"query","resource":"mixed.dat","array":"/other","pointers":true,"count":true}
    ],"return":["all","some","one","two","diff"]});
    for bytes in [
        data.as_bytes().to_vec(),
        format!("\u{feff}{data}")
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect(),
    ] {
        fs::write(&path, bytes).unwrap();
        let result = plan(root, &body, 0);
        let rpc = session(
            root,
            &["--tools", "query,pipeline", "--structured-only"],
            &body,
        );
        assert_eq!(rpc[2]["result"]["structuredContent"], result);
        for (id, n) in [("all", 3), ("some", 2), ("one", 1), ("two", 1), ("diff", 1)] {
            assert_eq!(result["results"][id]["count"], n, "{id}");
        }
        let mut missing = body.clone();
        missing["steps"][1]["where"] = json!(["absent = 1"]);
        assert_eq!(plan(root, &missing, 2)["failed"], "some");
    }
    for bad in [r#"{"a/b":[{"x":1},2]}"#, r#"{"a/b":[{"x":1},{}]} trailing"#] {
        fs::write(&path, bad).unwrap();
        let error = plan(root, &body, 3);
        assert_eq!(error["failed"], "all");
        assert_eq!(error["error"]["code"], "INVALID_DATA");
    }
}

#[test]
fn document_queries_count_many_but_never_concatenate_json_objects() {
    let tmp = workspace();
    let root = tmp.path();
    let doc = br#"{"rows":[{"ok":false,"id":1},{"ok":false,"id":2}]}"#;
    fs::write(root.join("source.dat"), doc).unwrap();
    let source = json!({"id":"s","op":"query","resource":"source.dat","array":"/rows","where":["ok === false"],"return":"ref"});
    let out = json!({"id":"save","op":"write","resource":"out.json","from_ref":"s"});
    let mut spec = json!({"steps":[source,out]});
    for filter in ["ok === false", "id = 0"] {
        spec["steps"][0]["where"] = json!([filter]);
        let v = plan(root, &spec, 4);
        assert_eq!(v["error"]["code"], "MATCH_COUNT");
        assert_eq!(v["failed"], "s");
        assert!(!root.join("out.json").exists());
    }
    spec["steps"][0]["where"] = json!(["id = 2"]);
    spec["max_scan_bytes"] = json!(doc.len() - 1);
    let limited = plan(root, &spec, 5);
    assert_eq!(limited["error"]["code"], "SCAN_LIMIT");
    assert!(!root.join("out.json").exists());
    spec.as_object_mut().unwrap().remove("max_scan_bytes");
    plan(root, &spec, 0);
    assert_eq!(
        fs::read(root.join("out.json")).unwrap(),
        br#"{"ok":false,"id":2}"#
    );
    let count = json!({"steps":[{"id":"n","op":"query","resource":"source.dat","array":"/rows","where":["ok === false"],"count":true}]});
    assert_eq!(plan(root, &count, 0)["results"]["n"]["count"], 2);
}

#[test]
fn grouped_byte_changes_use_one_reviewed_publication_and_keep_the_original() {
    let tmp = workspace();
    let root = tmp.path();
    let original = vec![b'A'; 2000];
    fs::write(root.join("input.bin"), &original).unwrap();
    let edits: Vec<_> = (0..1000)
        .map(|i| json!({"bytes":format!("{}:{}",2*i,2*i+1),"text":"B"}))
        .collect();
    let mut step = json!({"op":"edit","id":"update","resource":"input.bin","edits":edits,"backup":"before.bin","dry_run":true});
    let preview = plan(root, &json!({"steps":[step]}), 0);
    assert_eq!(preview["results"]["update"]["change_count"], 1000);
    assert_eq!(preview["committed"], json!([]));
    assert!(!root.join("before.bin").exists());
    step.as_object_mut().unwrap().remove("dry_run");
    step["if_plan"] = preview["results"]["update"]["plan"].clone();
    let mut changed = step.clone();
    changed["edits"][10]["text"] = "C".into();
    assert_eq!(
        plan(root, &json!({"steps":[changed]}), 4)["error"]["code"],
        "PLAN_CONFLICT"
    );
    assert_eq!(fs::read(root.join("input.bin")).unwrap(), original);
    let after = plan(
        root,
        &json!({"steps":[step,{"op":"diff","id":"verify","other":"before.bin","resource":"input.bin","expect_equal":false}]}),
        0,
    );
    assert_eq!(after["committed"], json!(["update"]));
    assert_eq!(after["results"]["verify"]["equal"], false);
    assert_eq!(
        fs::read(root.join("input.bin")).unwrap(),
        b"BA".repeat(1000)
    );
    assert_eq!(fs::read(root.join("before.bin")).unwrap(), original);
}

#[test]
fn edits_to_array_records_keep_preview_and_verify_the_saved_version() {
    let tmp = workspace();
    let root = tmp.path();
    let old = r#"{"items":[{"id":5,"flag":true},{"id":2,"flag":false}]}"#;
    fs::write(root.join("changes.json"), old).unwrap();
    let mut step = json!({"id":"replace","op":"edit","resource":"changes.json","array":"/items","where":["id = 5"],"path":"/flag","json":"false","dry_run":true});
    let preview = plan(root, &json!({"steps":[step]}), 0);
    step["if_plan"] = preview["results"]["replace"]["plan"].clone();
    step.as_object_mut().unwrap().remove("dry_run");
    let v = plan(
        root,
        &json!({"steps":[step,{"id":"count","op":"query","resource":"changes.json","array":"/items","where":["flag === false"],"count":true,"expect_count":2}],"return":["replace","count"]}),
        0,
    );
    assert_eq!(
        v["results"]["count"]["version"],
        v["results"]["replace"]["version"]
    );
    assert_eq!(
        fs::read_to_string(root.join("changes.json")).unwrap(),
        old.replace("true", "false")
    );
}

#[test]
fn shipped_json_workflows_export_then_only_preview_changes_to_the_copy() {
    let tmp = workspace();
    let root = tmp.path();
    let fixture = include_str!("../examples/settings.json");
    fs::create_dir(root.join("examples")).unwrap();
    fs::write(root.join("examples/settings.json"), fixture).unwrap();
    let extract = serde_json::from_str(include_str!("../examples/verified-json.json")).unwrap();
    let preview = serde_json::from_str(include_str!("../examples/preview-edits.json")).unwrap();
    let v = plan(root, &extract, 0);
    assert_eq!(v["committed"], json!(["save", "extract"]));
    assert_eq!(v["results"]["total"]["count"], 2);
    assert_eq!(v["results"]["proof"]["equal"], true);
    let target = fs::read_to_string(root.join("targets.json")).unwrap();
    let server = fs::read_to_string(root.join("server.json")).unwrap();
    assert!(fixture.contains(&target) && target.contains(&server));
    assert_eq!(
        serde_json::from_str::<Value>(&server).unwrap()["name"],
        "server"
    );
    let v = plan(root, &preview, 0);
    assert_eq!(v["committed"], json!([]));
    assert_eq!(v["results"]["update"]["change_count"], 2);
    assert_eq!(
        fs::read_to_string(root.join("targets.json")).unwrap(),
        target
    );
    assert!(!root.join("targets.before.json").exists());
}

#[test]
fn packed_literal_previews_in_a_plan_preserve_the_same_guards() {
    let tmp = workspace();
    let root = tmp.path();
    let file = root.join("guide");
    fs::write(&file, "dog cat").unwrap();
    let request = json!({"steps":[{"id":"review","op":"edit","resource":"guide",
        "replace":[["cat","paw"],["dog","cat"]],"dry_run":true,"compact":true}]});
    let preview = plan(root, &request, 0);
    let report = &preview["results"]["review"];
    assert_eq!(report["spans"], json!([[0, 3, 3], [4, 7, 3]]));
    assert_eq!(report["change_count"], 2);
    let explicit = run(
        root,
        &[
            "edit",
            "guide",
            "--dry-run",
            "--replace",
            "cat",
            "paw",
            "--replace",
            "dog",
            "cat",
        ],
    );
    assert_eq!(report["plan"], explicit["plan"]);
    let opts = [
        "--tools",
        "edit,pipeline",
        "--allow-edit",
        "--write-root",
        ".",
    ];
    let results = session(root, &opts, &request);
    assert_eq!(results[2]["result"]["structuredContent"], preview);
    let tool = results[1]["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["name"] == "io_pipeline")
        .unwrap();
    let props = &tool["inputSchema"]["properties"]["steps"]["items"]["properties"];
    assert_eq!(props["replace"]["items"]["maxItems"], 2);
    assert_eq!(props["compact"]["type"], "boolean");
    for key in ["reuse", "verify"] {
        let mut invalid = request.clone();
        invalid["steps"][0][key] = true.into();
        assert_eq!(plan(root, &invalid, 2)["error"]["code"], "INVALID_ARGUMENT");
        if key == "verify" {
            assert_eq!(props[key]["type"], "boolean");
        } else {
            assert!(props.get(key).is_none());
        }
    }
    assert_eq!(fs::read(&file).unwrap(), b"dog cat");
    let mut bad = request.clone();
    bad["steps"][0]["replace"][1][0] = json!("missing");
    let failure = plan(root, &bad, 4);
    assert_eq!(failure["failed"], "review");
    assert_eq!(failure["error"]["edit_index"], 2);
    let mut apply = request;
    apply["steps"][0].as_object_mut().unwrap().remove("dry_run");
    apply["steps"][0]["if_plan"] = report["plan"].clone();
    assert_eq!(plan(root, &apply, 0)["committed"], json!(["review"]));
    assert_eq!(fs::read(&file).unwrap(), b"cat paw");
}

#[test]
fn mcp_grouped_edit_requires_grants_and_pins_the_reviewed_backup() {
    let tmp = workspace();
    let root = tmp.path();
    fs::create_dir(root.join("out")).unwrap();
    let original = br#"{"a/b":"old","enabled":false}"#;
    let src = root.join("out/data.json");
    fs::write(&src, original).unwrap();
    let mut step = json!({"id":"save","op":"edit","resource":"out/data.json","backup":"out/old.json","dry_run":true,
        "edits":[{"path":"/a~1b","text":"new"},{"path":"/enabled","json":"true"}]});
    let params = json!({"steps":[step]});
    let create_only = ["--tools", "write,pipeline", "--write-root", "out"];
    let result = session(root, &create_only, &params);
    assert_eq!(
        result[2]["result"]["structuredContent"]["error"]["code"],
        "ACCESS_DENIED"
    );
    let opts = [
        "--tools",
        "inspect,edit,diff,pipeline",
        "--write-root",
        "out",
        "--allow-edit",
        "--structured-only",
    ];
    let mut too_big = params.clone();
    too_big["steps"][0]["edits"][0]["text"] = "x".repeat(65536).into();
    let result = session(root, &opts, &too_big);
    assert_eq!(
        result[2]["result"]["structuredContent"]["error"]["code"],
        "INPUT_LIMIT"
    );
    let mut outside = params.clone();
    outside["steps"][0]["backup"] = "outside.json".into();
    let result = session(root, &opts, &outside);
    assert_eq!(
        result[2]["result"]["structuredContent"]["error"]["code"],
        "ACCESS_DENIED"
    );
    let result = session(root, &opts, &params);
    let pre = &result[2]["result"]["structuredContent"];
    assert_eq!(pre["committed"], json!([]), "{pre}");
    assert_eq!(pre["results"]["save"]["change_count"], 2);
    assert!(!root.join("out/old.json").exists());
    assert_eq!(fs::read(&src).unwrap(), original);
    step.as_object_mut().unwrap().remove("dry_run");
    step["if_plan"] = pre["results"]["save"]["plan"].clone();
    let commit = json!({"steps":[step,{"id":"previous","op":"inspect","resource":"out/old.json","if_version_ref":"save"},
        {"id":"verify","op":"diff","resource":"out/data.json","other":"out/old.json","expect_equal":false}],
        "return":["save","previous","verify"]});
    let result = session(root, &opts, &commit);
    let v = &result[2]["result"]["structuredContent"];
    assert_eq!(v["committed"], json!(["save"]), "{v}");
    assert_eq!(v["results"]["verify"]["equal"], false);
    assert!(v["results"]["previous"]["version"].is_string());
    assert_eq!(
        v["results"]["previous"]["version"],
        v["results"]["save"]["backup_version"]
    );
    assert_eq!(fs::read(root.join("out/old.json")).unwrap(), original);
    assert_eq!(
        fs::read_to_string(&src).unwrap(),
        r#"{"a/b":"new","enabled":true}"#
    );
}

#[test]
fn known_byte_offsets_pay_for_preview_samples_and_no_selector_scan() {
    let tmp = workspace();
    let root = tmp.path();
    let old = vec![b'A'; 1024];
    fs::write(root.join("bytes.bin"), &old).unwrap();
    let mut edit = json!({"op":"edit","id":"e","resource":"bytes.bin","edits":[
        {"bytes":"510:710","text":"B"},{"bytes":"12:13","text":"C"}],
        "backup":"saved.bin","dry_run":true});
    let dry = plan(root, &json!({"steps":[edit],"max_scan_bytes":1024}), 0);
    edit["show_changes"] = true.into();
    let short = plan(root, &json!({"steps":[edit],"max_scan_bytes":1120}), 5);
    assert_eq!(short["error"]["code"], "SCAN_LIMIT");
    let shown = plan(root, &json!({"steps":[edit],"max_scan_bytes":1121}), 0);
    assert_eq!(dry["results"]["e"]["plan"], shown["results"]["e"]["plan"]);
    edit.as_object_mut().unwrap().remove("dry_run");
    edit.as_object_mut().unwrap().remove("show_changes");
    edit["if_plan"] = shown["results"]["e"]["plan"].clone();
    let short = plan(root, &json!({"steps":[edit],"max_scan_bytes":2047}), 5);
    assert_eq!(short["error"]["code"], "SCAN_LIMIT");
    assert!(!root.join("saved.bin").exists());
    assert_eq!(fs::read(root.join("bytes.bin")).unwrap(), old);
    let done = plan(root, &json!({"steps":[edit],"max_scan_bytes":2048}), 0);
    assert_eq!(done["committed"], json!(["e"]));
    assert_eq!(fs::read(root.join("saved.bin")).unwrap(), old);
    assert_eq!(
        fs::read(root.join("bytes.bin")).unwrap(),
        [&old[..12], b"C", &old[13..510], b"B", &old[710..]].concat()
    );
}

#[test]
fn filtered_windows_and_the_serial_tail_share_counts_and_byte_coordinates() {
    let tmp = workspace();
    let root = tmp.path();
    let row = format!("{{\"status\":200,\"tag\":\"{}\"}}\r\n", "a".repeat(98));
    let hit = b"{\"status\":201,\"status\":503,\"extra\":\"\\u0041\"}\r\n";
    let last = b"{\"status\":500}";
    let mut raw = b"\xef\xbb\xbf".to_vec();
    raw.extend_from_slice(hit);
    raw.extend_from_slice(row.repeat(37_000).as_bytes());
    raw.extend_from_slice(last);
    let path = root.join("in.jsonl");
    fs::write(&path, &raw).unwrap();
    let body = json!({"steps":[
        {"id":"f","op":"query","resource":"in.jsonl","where":["status >= 500"],"return":"ref","expect_count":2},
        {"id":"save","op":"write","from_ref":"f","resource":"hits.jsonl"},
        {"id":"verify","op":"diff","from_ref":"f","resource":"hits.jsonl","expect_equal":true}
    ],"return":["f","verify"]});
    let v = plan(root, &body, 0);
    assert_eq!(v["results"]["verify"]["equal"], true);
    assert_eq!(
        fs::read(root.join("hits.jsonl")).unwrap(),
        [&raw[..3], &hit[..], last].concat()
    );
    let count = run(
        root,
        &["query", "in.jsonl", "--where", "status>=500", "--count"],
    );
    assert_eq!(count["count"], 2);
    let saved = run(
        root,
        &[
            "write",
            "one.jsonl",
            "--from",
            "in.jsonl",
            "--where",
            "status=500",
            "--all-matches",
        ],
    );
    assert_eq!(saved["at"]["row"], 37_002);
    assert_eq!(saved["at"]["start"], raw.len() - last.len());
    assert_eq!(fs::read(root.join("one.jsonl")).unwrap(), last);
    // An error after a successful window reports its original row and
    // cannot create a partial file.
    raw.extend_from_slice(b"\n{\"bad\":1,}\n");
    fs::write(&path, raw).unwrap();
    let mut bad = body;
    bad["steps"][1]["resource"] = "none.jsonl".into();
    bad["steps"][2]["resource"] = "none.jsonl".into();
    let v = plan(root, &bad, 3);
    assert_eq!(v["error"]["code"], "INVALID_DATA");
    assert!(
        v["error"]["message"].as_str().unwrap().contains("37003"),
        "{v}"
    );
    assert!(!root.join("none.jsonl").exists());
}

#[test]
fn adjacent_copies_share_only_staging_and_preserve_ordered_failures() {
    for kib in [256, 1280] {
        let tmp = workspace();
        let root = tmp.path();
        let raw = format!("hit{}\r\n", "a".repeat(1019)).repeat(kib);
        fs::write(root.join("input.log"), &raw).unwrap();
        let mut body = json!({"steps":[
            {"id":"find","op":"search","resource":"input.log","contains":"hit","return":"ref"},
            {"id":"a","op":"write","resource":"a.log","from_ref":"find"},
            {"id":"b","op":"write","resource":"b.log","from_ref":"find"},
            {"id":"verify","op":"diff","resource":"a.log","other":"b.log","expect_equal":true}
        ], "return":["a","b","verify"]});
        body["steps"][1]["expect_bytes"] = 1.into();
        let early = plan(root, &body, 3);
        assert_eq!(early["failed"], "a");
        assert_eq!(early["committed"], json!([]));
        assert_eq!(fs::read_dir(root).unwrap().count(), 1);

        body["steps"][1]["expect_bytes"] = raw.len().into();
        body["steps"][2]["expect_bytes"] = 1.into();
        let partial = plan(root, &body, 5);
        assert_eq!(partial["failed"], "b");
        assert_eq!(partial["committed"], json!(["a"]));
        assert_eq!(fs::read(root.join("a.log")).unwrap(), raw.as_bytes());
        assert_eq!(fs::read_dir(root).unwrap().count(), 2);

        body["steps"][2]["expect_bytes"] = raw.len().into();
        let existing = plan(root, &body, 4);
        assert_eq!(existing["error"]["code"], "EXISTS");
        assert_eq!(existing["committed"], json!([]));
        assert_eq!(fs::read_dir(root).unwrap().count(), 2);

        body["steps"][1]["resource"] = "c.log".into();
        body["max_scan_bytes"] = (3 * raw.len() - 1).into();
        let limited = plan(root, &body, 5);
        assert_eq!(limited["committed"], json!(["a"]));
        assert_eq!(limited["failed"], "b");
        assert_eq!(limited["error"]["code"], "SCAN_LIMIT");
        assert_eq!(fs::read_dir(root).unwrap().count(), 3);

        body["steps"][1]["resource"] = "d.log".into();
        body["steps"][3]["resource"] = "d.log".into();
        body["max_scan_bytes"] = (5 * raw.len()).into();
        let ok = plan(root, &body, 0);
        assert_eq!(ok["committed"], json!(["a", "b"]));
        assert_eq!(ok["results"]["verify"]["equal"], true);
        assert_ne!(ok["results"]["a"]["version"], ok["results"]["b"]["version"]);
        for name in ["b.log", "c.log", "d.log"] {
            assert_eq!(fs::read(root.join(name)).unwrap(), raw.as_bytes());
        }
        assert_eq!(fs::read_dir(root).unwrap().count(), 5);
    }
}

#[test]
fn all_selected_receipts_keep_exact_wire_order_and_report_the_first_overflow() {
    let tmp = workspace();
    let root = tmp.path();
    traffic(root);
    let ids: Vec<_> = (0..16).rev().map(|n| format!("r{n:02}")).collect();
    let steps: Vec<_> = ids
        .iter()
        .map(|id| json!({"id":id,"op":"inspect","resource":"traffic.jsonl"}))
        .collect();
    let mut body = json!({"steps":steps,"return":ids});
    let full = plan(root, &body, 0);
    assert_eq!(full["results"].as_object().unwrap().len(), 16);
    let bytes = format!("{full}\n");
    body["max_bytes"] = bytes.len().into();
    let output = pipe(root, &["pipeline", "--stdin"], body.to_string().as_bytes());
    assert_eq!(output.stdout, bytes.as_bytes());
    body["max_bytes"] = (bytes.len() - 1).into();
    let short = plan(root, &body, 2);
    assert_eq!(short["completed"], 15);
    assert_eq!(short["failed"], "r00");
    assert_eq!(short["committed"], json!([]));
    assert!(short.get("results").is_none());
}

fn workbook_at(root: &Path) -> u64 {
    fs::copy("examples/traffic.xlsx", root.join("traffic.xlsx")).unwrap()
}

#[test]
fn logical_counts_check_different_schemas_and_keep_sheet_coverage_on_both_transports() {
    let tmp = workspace();
    let root = tmp.path();
    workbook_at(root);
    fs::copy("examples/traffic.jsonl", root.join("traffic.jsonl")).unwrap();
    let body = json!({"steps":[
        {"id":"log","op":"query","resource":"traffic.jsonl","pointers":true,
            "where":["/service = web","/http/status >= 500"],"count":true},
        {"id":"book","op":"inspect","resource":"traffic.xlsx"},
        {"id":"sheet","op":"query","resource":"traffic.xlsx","where":["service = web","status >= 500"],
            "count":true,"if_version_ref":"book","expect_count":"log"},
        {"id":"other","op":"search","resource":"traffic.xlsx","sheet":"Services",
            "contains":"error_rate","count":true,"if_version_ref":"sheet","expect_count":1},
        {"id":"services","op":"query","resource":"traffic.xlsx","sheet":"Services",
            "count":true,"if_version_ref":"other","expect_count":3}
    ],"return":["log","book","sheet","other","services"]});
    let v = plan(root, &body, 0);
    let direct = run(
        root,
        &[
            "query",
            "traffic.xlsx",
            "--where",
            "service = web",
            "--where",
            "status >= 500",
            "--count",
        ],
    );
    let result = &v["results"];
    assert_eq!(result["log"]["count"], 1);
    assert_eq!(result["sheet"]["view"], "records");
    for key in [
        "version",
        "count",
        "exact",
        "sheet",
        "visibility",
        "formula_mode",
        "sheet_count",
        "sheets_not_scanned",
    ] {
        assert_eq!(result["sheet"][key], direct[key], "{key}");
    }
    assert_eq!(result["sheet"]["sheet"], "Requests");
    assert_eq!(result["other"]["sheet"], "Services");
    assert_eq!(result["other"]["view"], "cells");
    assert_eq!(result["services"]["version"], result["book"]["version"]);
    assert!(result["sheet"].get("items").is_none());
    let mcp = session(root, &["--tools", "inspect,query,search,pipeline"], &body);
    assert_eq!(mcp[2]["result"]["structuredContent"], v);
    let desc = &mcp[1]["result"]["tools"][3];
    assert_eq!(
        desc["inputSchema"]["properties"]["steps"]["items"]["properties"]["sheet"]["type"],
        "string"
    );
    let limited = session(root, &["--tools", "inspect,query,pipeline"], &body);
    assert_eq!(
        limited[2]["result"]["structuredContent"]["error"]["code"],
        "ACCESS_DENIED"
    );
}

#[test]
fn logical_counts_require_full_scan_and_recheck_guards_in_step_order() {
    let tmp = workspace();
    let root = tmp.path();
    let size = workbook_at(root);
    let mut body = json!({"steps":[
        {"id":"web","op":"query","resource":"traffic.xlsx","where":["service = web","status >= 500"],"count":true},
        {"id":"errors","op":"query","resource":"traffic.xlsx","where":["status >= 500"],
            "if_version_ref":"web","count":true,"expect_count":6}
    ],"max_scan_bytes":2*size});
    let res = plan(root, &body, 0);
    assert_eq!(res["results"]["errors"]["sheet"], "Requests");
    assert_eq!(res["results"]["errors"]["count"], 6);
    body["max_scan_bytes"] = (2 * size - 1).into();
    let short = plan(root, &body, 5);
    assert_eq!(short["failed"], "errors");
    assert_eq!(short["error"]["code"], "SCAN_LIMIT");
    body["max_scan_bytes"] = (size - 1).into();
    assert_eq!(plan(root, &body, 5)["failed"], "web");
    body["max_scan_bytes"] = (2 * size).into();
    body["steps"][1]["expect_count"] = "web".into();
    assert_eq!(plan(root, &body, 4)["error"]["code"], "MATCH_COUNT");
    body["steps"][1]["where"] = json!(["missing = x"]);
    let error = plan(root, &body, 2);
    assert_eq!(error["failed"], "errors");
    assert_eq!(error["completed"], 1);
    body["steps"][0]["if_version"] = "stale".into();
    assert_eq!(plan(root, &body, 4)["error"]["code"], "VERSION_CONFLICT");
}

#[test]
fn logical_counts_reject_invented_ranges_before_any_publication() {
    let tmp = workspace();
    let root = tmp.path();
    workbook_at(root);
    traffic(root);
    for op in ["search", "query"] {
        let mut step = json!({"id":"bad","resource":"traffic.xlsx","op":op,"return":"ref"});
        if op == "search" {
            step["contains"] = "web".into();
        }
        let body = json!({"steps":[
            {"id":"row","op":"read","resource":"traffic.jsonl","lines":"1","return":"ref"},
            {"id":"out","op":"write","resource":"out.jsonl","from_ref":"row"},
            step
        ]});
        let error = plan(root, &body, 3);
        assert_eq!(error["error"]["code"], "UNSUPPORTED");
        assert!(error["error"]["message"]
            .as_str()
            .unwrap()
            .contains("count:true"));
        assert!(!root.join("out.jsonl").exists());
    }
    let raw = json!({"steps":[{"id":"magic","op":"read","resource":"traffic.xlsx",
        "bytes":"0:4","return":"ref"},{"id":"save","op":"write","resource":"raw","from_ref":"magic"}]});
    plan(root, &raw, 0);
    assert_eq!(fs::read(root.join("raw")).unwrap(), b"PK\x03\x04");
    let invalid = json!({"steps":[{"id":"bad","op":"query","resource":"traffic.jsonl","sheet":"Services","count":true}]});
    assert_eq!(plan(root, &invalid, 2)["error"]["code"], "INVALID_ARGUMENT");
}

#[test]
fn logical_counts_match_direct_document_search_including_textless_pages() {
    let tmp = workspace();
    let root = tmp.path();
    let mut steps = vec![];
    let mut expected = vec![];
    for (i, name) in [
        "incident.pdf",
        "incident.docx",
        "incident.pptx",
        "traffic.xlsx",
        "scanned-tickets.pdf",
    ]
    .iter()
    .enumerate()
    {
        fs::copy(Path::new("examples").join(name), root.join(name)).unwrap();
        let id = format!("doc{i}");
        steps.push(json!({"op":"search","id":id,"resource":name,"contains":"web","count":true}));
        let mut direct = run(root, &["search", name, "--contains", "web", "--count"]);
        for key in ["resource", "state", "items", "next", "v", "op"] {
            direct.as_object_mut().unwrap().remove(key);
        }
        expected.push((id, direct));
    }
    let ids = expected.iter().map(|e| &e.0).collect::<Vec<_>>();
    let answer = plan(root, &json!({"steps":steps,"return":ids}), 0);
    for (id, summary) in expected {
        assert_eq!(answer["results"][&id], summary, "{id}");
    }
    assert_eq!(answer["results"]["doc4"]["pages_without_text"], 3);
    assert_eq!(answer["results"]["doc4"]["text_only"], true);
}

#[test]
fn logical_counts_archive_versions_are_bound_to_the_exact_member() {
    let tmp = workspace();
    let root = tmp.path();
    let size = fs::copy("examples/incident.zip", root.join("incident.zip")).unwrap();
    let outer = run(root, &["inspect", "incident.zip"]);
    let member = "reports/traffic.xlsx";
    let direct = run(
        root,
        &[
            "query",
            "incident.zip",
            "--member",
            member,
            "--where",
            "status >= 500",
            "--count",
        ],
    );
    let len = run(root, &["inspect", "incident.zip", "--member", member])["size_bytes"]
        .as_u64()
        .unwrap();
    let mut body = json!({"steps":[
        {"id":"archive","op":"inspect","resource":"incident.zip"},
        {"id":"errors","op":"query","resource":"incident.zip","member":member,"where":["status >= 500"],
            "if_version_ref":"archive","count":true,"expect_count":6},
        {"id":"header","op":"search","resource":"incident.zip","member":member,"sheet":"Services",
            "contains":"error_rate","count":true,"if_version_ref":"errors","expect_count":1}
    ],"return":["errors","header"],"max_scan_bytes":(size+len)*2});
    let v = plan(root, &body, 0);
    for id in ["errors", "header"] {
        assert_eq!(v["results"][id]["member"], member);
        assert_eq!(v["results"][id]["version"], direct["version"]);
        assert_ne!(v["results"][id]["version"], outer["version"]);
    }
    assert_eq!(
        session(root, &["--tools", "inspect,query,search,pipeline"], &body)[2]["result"]
            ["structuredContent"],
        v
    );
    body["max_scan_bytes"] = ((size + len) * 2 - 1).into();
    let short = plan(root, &body, 5);
    assert_eq!(short["failed"], "header");
    assert_eq!(short["error"]["code"], "SCAN_LIMIT");
    body.as_object_mut().unwrap().remove("max_scan_bytes");
    body["steps"][2].as_object_mut().unwrap().remove("sheet");
    body["steps"][2]["member"] = "reports/incident.pdf".into();
    assert_eq!(plan(root, &body, 2)["error"]["code"], "INVALID_ARGUMENT");
    body["steps"][2]["if_version_ref"] = "archive".into();
    body["steps"][2]["contains"] = "web".into();
    body["steps"][2]["expect_count"] = 2.into();
    assert_eq!(plan(root, &body, 0)["results"]["header"]["page_count"], 2);
    body["steps"][1]
        .as_object_mut()
        .unwrap()
        .remove("if_version_ref");
    body["steps"][1]["if_version"] = direct["version"].clone();
    plan(root, &body, 0);
    body["steps"][1]["if_version"] = outer["version"].clone();
    assert_eq!(plan(root, &body, 4)["error"]["code"], "VERSION_CONFLICT");
    assert_eq!(fs::read_dir(root).unwrap().count(), 1);
}

#[test]
fn logical_counts_compressed_records_charge_the_stream_and_the_expansion() {
    let tmp = workspace();
    let root = tmp.path();
    let gzip = fs::copy("examples/traffic.jsonl.gz", root.join("traffic.jsonl.gz")).unwrap();
    let zip = fs::copy("examples/incident.zip", root.join("incident.zip")).unwrap();
    let len = fs::metadata("examples/traffic.jsonl").unwrap().len();
    let total = 2 * zip + gzip + 2 * len;
    let mut body = json!({"steps":[
        {"id":"names","op":"search","resource":"incident.zip","contains":"reports/","count":true,"expect_count":4},
        {"id":"gz","op":"query","resource":"traffic.jsonl.gz","pointers":true,
         "where":["/service = web","/http/status >= 500"],"count":true,"expect_count":1},
        {"id":"zip","op":"query","resource":"incident.zip","member":"logs/traffic.jsonl",
         "pointers":true,"where":["/service = web","/http/status >= 500"],"count":true,
         "if_version_ref":"names","expect_count":"gz"}
    ],"return":["gz","zip","names"],"max_scan_bytes":total});
    let v = plan(root, &body, 0);
    assert_eq!(v["results"]["names"]["view"], "entries");
    assert_eq!(v["results"]["gz"]["member"], "traffic.jsonl");
    assert_eq!(v["results"]["zip"]["member"], "logs/traffic.jsonl");
    assert_eq!(v["results"]["zip"]["view"], "records");
    body["max_scan_bytes"] = (total - 1).into();
    assert_eq!(plan(root, &body, 5)["failed"], "zip");
    body["max_scan_bytes"] = (zip + gzip + len - 1).into();
    assert_eq!(plan(root, &body, 5)["failed"], "gz");
    for path in ["traffic.jsonl.gz", "incident.zip"] {
        let bad = json!({"steps":[{"id":"x","op":"search","resource":path,"contains":"web","return":"ref"}]});
        assert_eq!(plan(root, &bad, 3)["error"]["code"], "UNSUPPORTED");
    }
    let missing = json!({"steps":[{"id":"x","op":"query","resource":"incident.zip","count":true}]});
    assert!(plan(root, &missing, 2)["error"]["message"]
        .as_str()
        .unwrap()
        .contains("member"));
}

#[test]
fn release_worksheet_budget_after_export_uses_the_actual_implicit_name() {
    let tmp = workspace();
    let root = tmp.path();
    workbook_at(root);
    fs::copy("examples/incident.zip", root.join("incident.zip")).unwrap();
    traffic(root);
    for (index, (file, caps)) in [
        ("traffic.xlsx", json!({})),
        ("traffic.xlsx", json!({"max_bytes":950,"max_tokens":400})),
        ("incident.zip", json!({"max_bytes":1300,"compact":true})),
    ]
    .iter()
    .enumerate()
    {
        let target = format!("new{index}.txt");
        let mut plan_args = caps.clone();
        plan_args["steps"] = json!([
            {"id":"src","op":"read","resource":"traffic.jsonl","lines":"1","return":"ref"},
            {"id":"out","op":"write","from_ref":"src","resource":target},
            {"id":"a","op":"query","resource":file,"count":true,"where":["status >= 500"]},
            {"id":"b","op":"query","resource":file,"count":true,"where":["status >= 500","service = web"],"if_version_ref":"a"}
        ]);
        plan_args["return"] = json!(["out", "a", "b"]);
        if *file == "incident.zip" {
            for i in [2, 3] {
                plan_args["steps"][i]["member"] = "reports/traffic.xlsx".into();
            }
        }
        let value = plan(root, &plan_args, 0);
        assert_eq!(value["committed"], json!(["out"]));
        let a = &value["results"]["a"];
        let b = &value["results"]["b"];
        assert_eq!(a["count"], 6);
        assert_eq!(b["count"], 1);
        assert_eq!(a["sheet"], "Requests");
        assert_eq!(a["sheets_not_scanned"], 1);
        if *file == "incident.zip" {
            assert_eq!(a["member"], "reports/traffic.xlsx");
            assert_eq!(b["source_ref"], "a");
        } else {
            assert_eq!(b["version"], a["version"]);
            assert_eq!(b["sheet"], "Requests");
        }
        assert_eq!(fs::read(root.join(target)).unwrap(), FIRST);
    }
}

#[test]
fn release_version_references_preserve_copy_layout_through_intermediate_steps() {
    let tmp = workspace();
    let root = tmp.path();
    for (i, (target, reference, separator)) in [
        ("subset.csv", "a", ","),
        ("selected.dat", "p", ";"),
        ("selected.csv", "a", ";"),
        ("subset.dat", "b", "\t"),
    ]
    .into_iter()
    .enumerate()
    {
        let file = format!("orig{i}.csv");
        let bytes = "job,result\r\n1,failed\r\n2,failed\r\n3,ok".replace(',', separator);
        fs::write(root.join(&file), bytes.as_bytes()).unwrap();
        let body = json!({"steps":[
            {"op":"query","resource":file,"id":"src","where":["result=failed"],"return":"ref","delimiter":separator},
            {"op":"write","resource":target,"id":"save","from_ref":"src","include_header":false},
            {"op":"query","resource":target,"count":true,"id":"a"},
            {"op":"inspect","resource":target,"id":"p"},
            {"op":"query","resource":target,"count":true,"id":"b","if_version_ref":"a"},
            {"op":"query","resource":target,"count":true,"id":"c","if_version_ref":reference,"where":["col2 = failed"]},
            {"op":"read","resource":target,"return":"ref","id":"one","if_version_ref":"c","rows":"1"},
            {"op":"write","resource":format!("line{i}.dat"),"id":"again","from_ref":"one"},
            {"op":"query","resource":format!("line{i}.dat"),"id":"last","count":true,"where":["col1 = 1"]}
        ],"return":["a","b","c","last"]});
        let results = plan(root, &body, 0)["results"].clone();
        for id in ["a", "b", "c"] {
            assert_eq!(results[id]["count"], 2, "{target}: {results}");
            assert_eq!(results[id]["version"], results["a"]["version"]);
            assert_eq!(results[id]["exact"], true);
        }
        assert_eq!(results["last"]["count"], 1);
        assert_eq!(
            fs::read(root.join(target)).unwrap(),
            "1,failed\r\n2,failed\r\n"
                .replace(',', separator)
                .as_bytes()
        );
        assert_eq!(
            fs::read(root.join(format!("line{i}.dat"))).unwrap(),
            "1,failed\r\n".replace(',', separator).as_bytes()
        );
    }
}

#[test]
fn release_preflight_invalid_layouts_report_zero_publications() {
    let tmp = workspace();
    let root = tmp.path();
    traffic(root);
    fs::write(root.join("data.csv"), "id,name\n1,yes\n").unwrap();
    fs::write(root.join("data.json"), "[{\"name\":\"yes\"}]").unwrap();
    for bad in [
        json!({"id":"bad","op":"query","resource":"data.csv","pointers":true,"count":true}),
        json!({"id":"bad","op":"read","resource":"data.json","rows":"1","return":"ref"}),
        json!({"id":"bad","op":"write","resource":"extra.txt","from_ref":"src","include_header":true}),
        json!({"id":"bad","op":"query","resource":"out.csv","pointers":true,"count":true}),
        json!({"id":"bad","op":"query","resource":"data.csv","count_by":"name"}),
    ] {
        let body = json!({"steps":[
           {"id":"src","op":"read","resource":"traffic.jsonl","lines":"1","return":"ref"},
           {"id":"rows","op":"query","resource":"data.csv","return":"ref"},
           {"id":"save","op":"write","resource":"out.csv","from_ref":"rows"},
           bad
        ]});
        let res = plan(root, &body, 2);
        assert_eq!(res["state"], "error");
        assert_eq!(res["completed"], 0);
        assert_eq!(res["committed"], json!([]));
        assert_eq!(res["error"]["code"], "INVALID_ARGUMENT");
        assert!(!root.join("out.csv").exists() && !root.join("extra.txt").exists());
    }
}

#[test]
fn release_record_edits_and_backups_reopen_with_the_reviewed_dialect() {
    let tmp = workspace();
    let root = tmp.path();
    for (i, encoding) in ["utf-8", "utf-16le", "utf-16be"].into_iter().enumerate() {
        let name = format!("in{i}.dat");
        let original = format!("before{i}.data");
        let encode = |s: &str| -> Vec<u8> {
            match encoding {
                "utf-8" => s.as_bytes().to_vec(),
                "utf-16le" => s.encode_utf16().flat_map(u16::to_le_bytes).collect(),
                _ => s.encode_utf16().flat_map(u16::to_be_bytes).collect(),
            }
        };
        let body = "1;open\r\n2;失败\r\n3;ok";
        fs::write(root.join(&name), encode(body)).unwrap();
        let mut patch = json!({"id":"save","op":"edit","resource":name,"as":"csv","delimiter":";",
            "encoding":encoding,"where":["col1=1"],"field":"col2","text":"完成","no_header":true,
            "backup":original,"dry_run":true});
        let receipt = plan(root, &json!({"steps":[patch]}), 0);
        patch.as_object_mut().unwrap().remove("dry_run");
        patch["if_plan"] = receipt["results"]["save"]["plan"].clone();
        patch["verify"] = true.into();
        let checks = json!({"steps":[patch,
            {"id":"all","op":"query","resource":name,"count":true,"expect_count":3},
            {"id":"via","op":"inspect","resource":original},
            {"id":"old","op":"query","resource":original,"where":["col2=open"],"if_version_ref":"via","count":true},
            {"id":"new","op":"query","resource":name,"where":["col2=完成"],"if_version_ref":"all","count":true},
            {"id":"explicit","op":"query","resource":name,"count":true,"no_header":false}
        ],"return":["save","all","old","new","explicit"]});
        let reply = plan(root, &checks, 0);
        assert_eq!(reply["committed"], json!(["save"]));
        let r = &reply["results"];
        assert_eq!(r["save"]["verified"], true);
        assert_eq!(r["save"]["backup_version"], r["old"]["version"]);
        assert_eq!(r["save"]["version"], r["new"]["version"]);
        assert_eq!(r["old"]["count"], 1);
        assert_eq!(r["new"]["count"], 1);
        assert_eq!(r["explicit"]["count"], 2);
        assert_eq!(
            fs::read(root.join(&name)).unwrap(),
            encode(&body.replace("open", "完成"))
        );
        assert_eq!(fs::read(root.join(&original)).unwrap(), encode(body));
    }
}

#[test]
fn release_plan_rejects_impossible_delimiters_before_publishing_a_file() {
    let tmp = workspace();
    let root = tmp.path();
    traffic(root);
    fs::copy("examples/traffic.jsonl.gz", root.join("traffic.jsonl.gz")).unwrap();
    for extra in [
        json!({"op":"query","resource":"traffic.jsonl","count":true,"delimiter":";"}),
        json!({"op":"query","resource":"traffic.jsonl.gz","count":true,"no_header":true}),
        json!({"op":"read","resource":"traffic.jsonl","rows":"1","return":"ref","delimiter":"tab"}),
    ] {
        let mut args = json!({"steps":[
            {"id":"src","op":"read","resource":"traffic.jsonl","lines":"1","return":"ref"},
            {"id":"out","op":"write","resource":"new.txt","from_ref":"src"},
            extra
        ]});
        args["steps"][2]["id"] = "bad".into();
        let value = plan(root, &args, 2);
        assert_eq!(value["error"]["code"], "INVALID_ARGUMENT");
        assert!(value["error"]["message"].as_str().unwrap().contains("CSV"));
        assert!(!root.join("new.txt").exists());
    }
    fs::write(root.join("raw.data"), "name;status\nweb;503\n").unwrap();
    let ok = json!({"steps":[
        {"id":"src","op":"read","resource":"raw.data","as":"csv","rows":"1","delimiter":";","return":"ref"},
        {"id":"save","op":"write","resource":"export.data","from_ref":"src","include_header":true},
        {"id":"reopen","op":"query","resource":"export.data","delimiter":";","where":["status >= 500"],"count":true}
    ]});
    assert_eq!(plan(root, &ok, 0)["results"]["reopen"]["count"], 1);
}

#[test]
fn logical_counts_reserve_coverage_before_installing_an_earlier_file() {
    let tmp = workspace();
    let root = tmp.path();
    traffic(root);
    workbook_at(root);
    let body = json!({"steps":[
        {"id":"row","op":"read","resource":"traffic.jsonl","lines":"1","return":"ref"},
        {"id":"save","op":"write","from_ref":"row","resource":"out.jsonl"},
        {"id":"review","op":"query","resource":"traffic.xlsx","count":true}
    ],"max_bytes":245});
    let v = plan(root, &body, 2);
    assert_eq!(v["error"]["code"], "BUDGET_TOO_SMALL");
    assert_eq!(v["committed"], json!([]));
    assert!(!root.join("out.jsonl").exists());
}

#[test]
fn compact_counts_reference_only_selected_identical_sources_and_remain_guardable() {
    let w = workspace();
    let root = w.path();
    let size = workbook_at(root);
    let mut body = json!({"steps":[
        {"id":"hidden","op":"query","resource":"traffic.xlsx","where":["status >= 500"],"count":true},
        {"id":"z","op":"query","resource":"traffic.xlsx","where":["status >= 500"],"count":true,"expect_count":"hidden"},
        {"id":"a","op":"query","resource":"./traffic.xlsx","where":["status >= 500","service = web"],"count":true,"if_version_ref":"z"},
        {"id":"b","op":"query","resource":"traffic.xlsx","where":["status >= 500"],"count":true,"if_version_ref":"a","expect_count":"z"},
        {"id":"other","op":"query","resource":"traffic.xlsx","sheet":"Services","count":true,"if_version_ref":"a"},
        {"id":"code","op":"search","resource":"traffic.xlsx","contains":"503","count":true,"expect_count":"b"}
    ],"return":["a","b","z","other","code"],"max_scan_bytes":size*6});
    let verbose = plan(root, &body, 0);
    assert!(verbose["results"]["b"].get("source_ref").is_none());
    let compact = decode(
        &pipe(
            root,
            &["pipeline", "--stdin", "--compact"],
            body.to_string().as_bytes(),
        ),
        0,
    );
    let r = &compact["results"];
    assert!(r.get("hidden").is_none());
    assert_eq!(r["a"], json!({"count":1,"exact":true,"source_ref":"z"}));
    assert_eq!(r["b"], json!({"count":6,"exact":true,"source_ref":"z"}));
    assert_eq!(r["z"], verbose["results"]["z"]);
    assert_eq!(r["code"], verbose["results"]["code"]);
    assert_eq!(r["other"]["sheet"], "Services");
    body["compact"] = true.into();
    let mcp = session(root, &["--tools", "query,search,pipeline"], &body);
    assert_eq!(mcp[2]["result"]["structuredContent"], compact);
    assert_eq!(
        mcp[1]["result"]["tools"][2]["inputSchema"]["properties"]["compact"]["type"],
        "boolean"
    );
    assert!(compact.to_string().len() + 150 < verbose.to_string().len());
    body["max_bytes"] = (compact.to_string().len() + 1).into();
    assert_eq!(plan(root, &body, 0), compact);
    body["max_bytes"] = compact.to_string().len().into();
    assert_eq!(plan(root, &body, 2)["error"]["code"], "BUDGET_TOO_SMALL");
    body.as_object_mut().unwrap().remove("max_bytes");
    body["compact"] = "true".into();
    assert_eq!(plan(root, &body, 2)["error"]["code"], "INVALID_ARGUMENT");
}

#[test]
fn compact_counts_keep_versions_when_origins_are_long_or_the_source_has_changed() {
    let w = workspace();
    let root = w.path();
    traffic(root);
    let name = "this_step_has_a_very_long_id";
    let body = json!({"compact":true,"steps":[
        {"id":name,"op":"query","resource":"traffic.jsonl","count":true},
        {"id":"copy","op":"query","resource":"traffic.jsonl","count":true,"expect_count":name},
        {"id":"again","op":"query","resource":"traffic.jsonl","count":true,"expect_count":name}
    ],"return":[name,"copy","again"]});
    let v = plan(root, &body, 0);
    assert!(v["results"]["copy"]["version"].is_string());
    assert_eq!(v["results"]["again"]["source_ref"], "copy");
    let mut modified = json!({"steps":[
        {"id":"one","op":"search","resource":"traffic.jsonl","contains":"status","count":true},
        {"id":"save","op":"edit","resource":"traffic.jsonl","replace":[["private-token","updated-value"]],"dry_run":true}
    ]});
    let preview = plan(root, &modified, 0);
    modified["steps"][1]
        .as_object_mut()
        .unwrap()
        .remove("dry_run");
    modified["steps"][1]["if_plan"] = preview["results"]["save"]["plan"].clone();
    let another = json!({"id":"two","op":"search","resource":"traffic.jsonl","contains":"status","count":true});
    modified["steps"].as_array_mut().unwrap().push(another);
    modified["return"] = json!(["one", "two"]);
    modified["compact"] = true.into();
    let v = plan(root, &modified, 0);
    assert_eq!(v["committed"], json!(["save"]));
    assert!(v["results"]["two"]["version"].is_string());
    assert_ne!(
        v["results"]["one"]["version"],
        v["results"]["two"]["version"]
    );
}

#[test]
fn contract_plan_hints_distinguish_direct_options_and_never_publish_on_rejection() {
    let tmp = workspace();
    let root = tmp.path();
    traffic(root);
    for (key, value, hint) in [
        ("count_by", json!("status"), "query"),
        ("--no-header", json!(true), "no_header"),
        (
            "private-argument-name",
            json!("secret-value"),
            "Unexpected option",
        ),
    ] {
        let mut bad = example();
        bad["steps"][2][key] = value;
        let f = plan(root, &bad, 2);
        assert_eq!(f["error"]["code"], "INVALID_ARGUMENT");
        let msg = f["error"]["message"].as_str().unwrap();
        assert!(msg.contains(hint) && msg.contains("verify"), "{f}");
        assert!(!msg.contains("private-argument-name") && !msg.contains("secret-value"));
        assert!(!root.join("failed.jsonl").exists());
    }
}

#[test]
fn contract_verify_pipeline_reserves_readback_before_edit_and_checks_each_result() {
    let tmp = workspace();
    let root = tmp.path();
    let file = root.join("first.txt");
    let next = root.join("second.txt");
    fs::write(&file, b"AAAA").unwrap();
    fs::write(&next, b"BBBB").unwrap();
    let mut request = json!({"steps":[
        {"id":"one","op":"edit","resource":"first.txt","backup":"first.bak","edits":[{"bytes":"0:1","text":"xy"}],"dry_run":true},
        {"id":"two","op":"edit","resource":"second.txt","edits":[{"bytes":"0:4","text":"xyAAA"}],"dry_run":true}
    ],"return":["one","two"]});
    let previews = plan(root, &request, 0);
    for (i, id) in ["one", "two"].iter().enumerate() {
        let step = &mut request["steps"][i];
        step.as_object_mut().unwrap().remove("dry_run");
        step["if_plan"] = previews["results"][*id]["plan"].clone();
        step["verify"] = true.into();
    }
    // Each commit charges two reads of 4 source bytes and one read of 5 result bytes.
    request["max_scan_bytes"] = 12.into();
    let low = plan(root, &request, 5);
    assert_eq!(low["error"]["code"], "SCAN_LIMIT");
    assert_eq!(low["committed"], json!([]));
    assert_eq!(fs::read(&file).unwrap(), b"AAAA");
    assert!(!root.join("first.bak").exists());
    let mut tiny = request.clone();
    tiny["max_scan_bytes"] = 100.into();
    tiny["max_bytes"] = 110.into();
    assert_eq!(plan(root, &tiny, 2)["error"]["code"], "BUDGET_TOO_SMALL");
    assert!(!root.join("first.bak").exists());
    assert_eq!(fs::read(&file).unwrap(), b"AAAA");
    request["max_scan_bytes"] = 26.into();
    let opts = [
        "--tools",
        "edit,pipeline",
        "--allow-edit",
        "--write-root",
        ".",
    ];
    let replies = session(root, &opts, &request);
    let done = &replies[2]["result"]["structuredContent"];
    assert_eq!(done["committed"], json!(["one", "two"]), "{done}");
    for id in ["one", "two"] {
        assert_eq!(done["results"][id]["verified"], true);
        assert_eq!(done["results"][id]["bytes_written"], 5);
    }
    assert_eq!(fs::read(&file).unwrap(), b"xyAAA");
    assert_eq!(fs::read(&next).unwrap(), b"xyAAA");
    assert_eq!(fs::read(root.join("first.bak")).unwrap(), b"AAAA");
}

#[test]
fn contract_verified_prefix_survives_later_conflict_and_unchanged_verify_is_charged() {
    let tmp = workspace();
    let root = tmp.path();
    fs::write(root.join("a"), b"old").unwrap();
    fs::write(root.join("b"), b"old").unwrap();
    let mut req = json!({"steps":[
        {"id":"a","op":"edit","resource":"a","edits":[{"bytes":"0:3","text":"new"}],"dry_run":true},
        {"id":"b","op":"edit","resource":"b","edits":[{"bytes":"0:3","text":"new"}],"dry_run":true}
    ],"return":["a","b"]});
    let preview = plan(root, &req, 0);
    for step in req["steps"].as_array_mut().unwrap() {
        step.as_object_mut().unwrap().remove("dry_run");
        step["if_plan"] = preview["results"][step["id"].as_str().unwrap()]["plan"].clone();
        step["verify"] = true.into();
    }
    fs::write(root.join("b"), b"BAD").unwrap();
    let error = plan(root, &req, 5);
    assert_eq!(error["failed"], "b");
    assert_eq!(error["committed"], json!(["a"]));
    assert_eq!(error["error"]["code"], "PLAN_CONFLICT");
    assert_eq!(fs::read(root.join("a")).unwrap(), b"new");
    assert_eq!(fs::read(root.join("b")).unwrap(), b"BAD");

    let mut one = json!({"steps":[{"id":"ok","op":"edit","resource":"a","edits":[{"bytes":"0:3","text":"new"}],"dry_run":true}]});
    let again = plan(root, &one, 0);
    let step = &mut one["steps"][0];
    step.as_object_mut().unwrap().remove("dry_run");
    step["if_plan"] = again["results"]["ok"]["plan"].clone();
    step["verify"] = true.into();
    one["max_scan_bytes"] = 8.into();
    assert_eq!(plan(root, &one, 5)["error"]["code"], "SCAN_LIMIT");
    one["max_scan_bytes"] = 9.into();
    let noop = plan(root, &one, 0);
    assert_eq!(noop["committed"], json!([]));
    assert_eq!(noop["results"]["ok"]["verified"], true);
}

#[test]
fn range_guard_stops_wrong_citations_before_any_export_even_for_identical_bytes() {
    let tmp = workspace();
    let root = tmp.path();
    fs::write(root.join("events.log"), b"dup\r\ndup\r\nnext\r\n").unwrap();
    let mut p = json!({"steps":[
        {"id":"picked","op":"read","resource":"events.log","bytes":"0:5","return":"ref"},
        {"id":"citation","op":"read","resource":"./events.log","lines":"2","return":"ref","expect_same_ranges":"picked"},
        {"id":"save","op":"write","resource":"saved.log","from_ref":"picked"},
        {"id":"verify","op":"diff","resource":"saved.log","from_ref":"picked","expect_equal":true}
    ]});
    let refused = plan(root, &p, 4);
    assert_eq!(refused["failed"], "citation");
    assert_eq!(refused["completed"], 1);
    assert_eq!(refused["error"]["code"], "RANGE_MISMATCH");
    assert_eq!(refused["committed"], json!([]));
    assert_eq!(fs::read_dir(root).unwrap().count(), 1);
    p["steps"][1]["lines"] = "1".into();
    let ok = plan(root, &p, 0);
    assert_eq!(ok["committed"], json!(["save"]));
    assert_eq!(ok["results"]["verify"]["equal"], true);
    assert_eq!(fs::read(root.join("saved.log")).unwrap(), b"dup\r\n");
}

#[test]
fn range_guard_compares_data_not_table_headers_or_item_counts() {
    let tmp = workspace();
    let root = tmp.path();
    fs::write(root.join("rows.csv"), b"id,note\r\n1,\"a\r\nb\"\r\n2,z\r\n").unwrap();
    let mut p = json!({"steps":[
        {"id":"physical","op":"read","resource":"rows.csv","lines":"2-3","return":"ref"},
        {"id":"logical","op":"query","resource":"rows.csv","where":["id=1"],"return":"ref","expect_same_ranges":"physical","expect_count":1},
        {"id":"save","op":"write","resource":"one.csv","from_ref":"logical"}
    ]});
    p["steps"][0]["lines"] = "2".into();
    assert_eq!(plan(root, &p, 4)["error"]["code"], "RANGE_MISMATCH");
    assert!(!root.join("one.csv").exists());
    p["steps"][0]["lines"] = "2-3".into();
    let ok = plan(root, &p, 0);
    assert_eq!(ok["committed"], json!(["save"]));
    assert_eq!(
        fs::read(root.join("one.csv")).unwrap(),
        b"id,note\r\n1,\"a\r\nb\"\r\n"
    );
}

#[test]
fn range_guard_cannot_use_counts_other_paths_or_silent_empty_proofs() {
    let tmp = workspace();
    let root = tmp.path();
    fs::write(root.join("a.txt"), b"abc\n").unwrap();
    fs::write(root.join("b.txt"), b"abc\n").unwrap();
    let p = json!({"steps":[
        {"id":"a","op":"read","resource":"a.txt","lines":"1","return":"ref"},
        {"id":"save","op":"write","resource":"no.txt","from_ref":"a"},
        {"id":"total","op":"search","resource":"a.txt","contains":"abc","count":true},
        {"id":"guard","op":"search","resource":"a.txt","contains":"abc","return":"ref","expect_same_ranges":"a"}
    ]});
    for (name, id) in [
        ("b.txt", "a"),
        ("a.txt", "total"),
        ("a.txt", "guard"),
        ("a.txt", "missing"),
    ] {
        let mut invalid = p.clone();
        invalid["steps"][3]["resource"] = name.into();
        invalid["steps"][3]["expect_same_ranges"] = id.into();
        let err = plan(root, &invalid, 2);
        assert_eq!(err["completed"], 0);
        assert_eq!(err["committed"], json!([]));
        assert!(!root.join("no.txt").exists());
    }
    let mut counting = p;
    counting["steps"][3]
        .as_object_mut()
        .unwrap()
        .remove("return");
    counting["steps"][3]["count"] = true.into();
    assert_eq!(plan(root, &counting, 2)["completed"], 0);
    assert!(!root.join("no.txt").exists());
    let empty = json!({"steps":[
        {"id":"first","op":"search","resource":"a.txt","contains":"never","return":"ref"},
        {"id":"second","op":"search","resource":"a.txt","contains":"absent","return":"ref","expect_same_ranges":"first"}
    ]});
    assert_eq!(plan(root, &empty, 4)["error"]["code"], "RANGE_MISMATCH");
}

#[test]
fn range_guard_handles_sparse_matches_in_read_only_mcp_without_extra_scans() {
    let tmp = workspace();
    let root = tmp.path();
    let bytes = b"{\"id\":1}\n{\"id\":2}\n{\"id\":1}\n";
    fs::write(root.join("e.jsonl"), bytes).unwrap();
    let mut p = json!({"steps":[
        {"id":"rows","op":"query","resource":"e.jsonl","where":["id=1"],"return":"ref"},
        {"id":"text","op":"search","resource":"e.jsonl","contains":":1","return":"ref","expect_same_ranges":"rows"}
    ],"max_scan_bytes":54,"max_ranges":4});
    let args = ["--tools", "query,search,pipeline", "--structured-only"];
    let out = session(root, &args, &p);
    let data = &out[2]["result"]["structuredContent"];
    assert_eq!(data["state"], "done", "{data}");
    assert_eq!(data["results"]["text"]["ranges"], 2);
    assert_eq!(data["committed"], json!([]));
    p["steps"][1]["contains"] = ":2".into();
    let wrong = session(root, &args, &p);
    assert_eq!(
        wrong[2]["result"]["structuredContent"]["error"]["code"],
        "RANGE_MISMATCH"
    );
    p["steps"][1]["contains"] = ":1".into();
    p["max_scan_bytes"] = 53.into();
    assert_eq!(plan(root, &p, 5)["error"]["code"], "SCAN_LIMIT");
    p["max_scan_bytes"] = 54.into();
    p["max_ranges"] = 3.into();
    assert_eq!(plan(root, &p, 3)["error"]["code"], "INPUT_LIMIT");
}

#[test]
fn group_review_is_opt_in_and_enforces_each_mcp_write_path() {
    let d = workspace();
    let root = d.path();
    fs::create_dir(root.join("out")).unwrap();
    for x in ["out/a", "out/b", "else"] {
        fs::write(root.join(x), "a").unwrap();
    }
    let args = [
        "--tools",
        "edit,pipeline",
        "--write-root",
        "out",
        "--allow-edit",
        "--structured-only",
    ];
    let mut body = json!({"steps":[
        {"id":"a","op":"edit","resource":"out/a","old":"a","new":"b"},
        {"id":"b","op":"edit","resource":"out/b","old":"a","new":"b"}
    ],"dry_run":true});
    let responses = session(root, &args, &body);
    let props = &responses[1]["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["name"] == "io_pipeline")
        .unwrap()["inputSchema"]["properties"];
    assert_eq!(props["dry_run"]["type"], "boolean");
    assert_eq!(props["if_plan"]["type"], "string");
    let preview = &responses[2]["result"]["structuredContent"];
    assert_eq!(preview, &plan(root, &body, 0));
    body.as_object_mut().unwrap().remove("dry_run");
    body["if_plan"] = preview["plan"].clone();
    let denied = session(root, &["--tools", "search,pipeline"], &body);
    assert_eq!(denied[2]["result"]["isError"], true);
    let mut bad = body.clone();
    bad["steps"][1]["resource"] = "else".into();
    let refused = session(root, &args, &bad);
    assert_eq!(refused[2]["result"]["isError"], true);
    for x in ["out/a", "out/b", "else"] {
        assert_eq!(fs::read_to_string(root.join(x)).unwrap(), "a");
    }
    let c = session(root, &args, &body);
    assert_eq!(
        c[2]["result"]["structuredContent"]["committed"],
        json!(["a", "b"])
    );
    assert_eq!(
        c[2]["result"]["structuredContent"]["results"]["b"]["verified"],
        true
    );
}
