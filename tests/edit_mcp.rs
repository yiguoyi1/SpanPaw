mod common;
use common::*;
use serde_json::{json, Value};
use std::{fs, path::Path};

fn rpc(p: &Path, flags: &[&str], calls: &[(&str, Value)]) -> Vec<Value> {
    rpc_in(p, ".", flags, calls)
}

fn rpc_in(p: &Path, root: &str, flags: &[&str], calls: &[(&str, Value)]) -> Vec<Value> {
    let mut args = vec!["mcp", "--root", root];
    args.extend_from_slice(flags);
    let mut frames = vec![
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"tests","version":"1"}}}),
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
    ];
    for (n, (name, a)) in calls.iter().enumerate() {
        frames.push(json!({"jsonrpc":"2.0","id":n+3,"method":"tools/call","params":{"name":name,"arguments":a}}));
    }
    let bytes = frames
        .iter()
        .map(|frame| format!("{frame}\n"))
        .collect::<String>();
    let out = pipe(p, &args, bytes.as_bytes());
    assert!(out.status.success(), "{out:?}");
    let responses: Vec<Value> = std::str::from_utf8(&out.stdout)
        .unwrap()
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect();
    assert_eq!(responses.len(), calls.len() + 2);
    responses
}
fn tool<'a>(r: &'a [Value], name: &str) -> Option<&'a Value> {
    r[1]["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["name"] == name)
}

#[test]
fn revision_grants_only_advertise_available_preview_fields() {
    let d = workspace();
    let p = d.path();
    fs::create_dir(p.join("out")).unwrap();
    let write = rpc(
        p,
        &["--write-root", "out", "--allow-edit", "--tools", "write"],
        &[],
    );
    let guide = write[0]["result"]["instructions"].as_str().unwrap();
    let props = &tool(&write, "io_write").unwrap()["inputSchema"]["properties"];
    assert!(tool(&write, "io_edit").is_none());
    for key in ["dry_run", "if_plan", "show_changes"] {
        assert_eq!(guide.contains(key), props.get(key).is_some(), "{guide}");
    }
    let edit = rpc(
        p,
        &["--write-root", "out", "--allow-edit", "--tools", "edit"],
        &[],
    );
    assert!(edit[0]["result"]["instructions"]
        .as_str()
        .unwrap()
        .contains("show_changes"));
    let create = rpc(p, &["--write-root", "out", "--tools", "write"], &[]);
    let description = tool(&create, "io_write").unwrap()["description"]
        .as_str()
        .unwrap();
    assert!(!description.contains(".. Only create"), "{description}");
}

#[test]
fn edit_hint_round_trips_the_inspected_text_encoding() {
    let w = workspace();
    let p = w.path();
    fs::create_dir(p.join("out")).unwrap();
    fs::write(p.join("out/a.ini"), b"city=old\r\n").unwrap();
    let flags = ["--write-root", "out", "--allow-edit"];
    let replies = rpc(
        p,
        &flags,
        &[(
            "io_inspect",
            json!({
                "resource":"out/a.ini", "encoding":"gbk","edit_hints":true
            }),
        )],
    );
    let info = &replies[2]["result"]["structuredContent"];
    let mut edit = info["edit_hint"]["preview"].clone();
    edit["old"] = "old".into();
    edit["new"] = "北京".into();
    let preview = rpc(p, &flags, &[("io_edit", edit)]);
    let change = &preview[2]["result"]["structuredContent"];
    assert_eq!(change["encoding"], "gbk", "{change}");
    assert_eq!(change["result_bytes"], 11);
    assert_eq!(fs::read(p.join("out/a.ini")).unwrap(), b"city=old\r\n");
}

#[test]
fn existing_permissions_stay_create_only_and_disabled_calls_cannot_mutate() {
    let w = workspace();
    let p = w.path();
    fs::create_dir(p.join("out")).unwrap();
    fs::write(p.join("out/a"), "safe").unwrap();
    let v = run(p, &["inspect", "out/a"])["version"].clone();
    let requests = [
        (
            "io_edit",
            json!({"resource":"out/a","old":"safe","new":"new","if_version":v}),
        ),
        (
            "io_write",
            json!({"resource":"out/a","mode":"append","text":"bad","if_version":v}),
        ),
        (
            "io_write",
            json!({"resource":"out/a","mode":"replace","text":"bad","dry_run":true}),
        ),
    ];
    for opts in [&[][..], &["--write-root", "out"][..]] {
        let r = rpc(p, opts, &requests);
        assert!(tool(&r, "io_edit").is_none());
        if !opts.is_empty() {
            let w = tool(&r, "io_write").unwrap();
            assert_eq!(w["annotations"]["destructiveHint"], false);
            let props = &w["inputSchema"]["properties"];
            assert_eq!(props["mode"]["enum"], json!(["create"]));
            assert!(props.get("if_version").is_none());
            assert!(props.get("backup").is_none());
        }
        for out in &r[2..] {
            assert!(
                out["error"].is_object() || out["result"]["isError"] == true,
                "{out}"
            );
        }
    }
    assert_eq!(fs::read(p.join("out/a")).unwrap(), b"safe");
    for flags in [
        &["mcp", "--root", ".", "--allow-edit"][..],
        &[
            "mcp",
            "--root",
            ".",
            "--write-root",
            "out",
            "--tools",
            "edit",
        ][..],
    ] {
        assert!(!cmd(p, flags).output().unwrap().status.success());
    }
}

#[test]
fn opt_in_updates_are_scoped_discoverable_and_invalidate_stale_reads() {
    let w = workspace();
    let p = w.path();
    fs::create_dir(p.join("out")).unwrap();
    fs::write(p.join("out/a"), "before\n2\n3\n").unwrap();
    fs::write(p.join("else"), "before").unwrap();
    let once = run(p, &["read", "out/a", "--lines", "1-3", "--limit", "1"]);
    let v = once["version"].clone();
    let plan = run(
        p,
        &[
            "edit",
            "out/a",
            "--old",
            "before",
            "--new",
            "after",
            "--dry-run",
        ],
    );
    let args = ["--write-root", "out", "--allow-edit"];
    let r = rpc(
        p,
        &args,
        &[
            (
                "io_edit",
                json!({"resource":"else","old":"before","new":"bad","dry_run":true}),
            ),
            (
                "io_edit",
                json!({"resource":"out/a","old":"before","new":"bad","if_version":v,"backup":"outside"}),
            ),
            (
                "io_edit",
                json!({"resource":"out/a","edits":[{"old":"before","new":"after"}],"dry_run":true}),
            ),
            (
                "io_edit",
                json!({"resource":"out/a","old":"before","new":"after","if_plan":plan["plan"]}),
            ),
            (
                "io_read",
                json!({"resource":"out/a","lines":"1-3","limit":1,"cursor":once["next"]}),
            ),
            (
                "io_write",
                json!({"resource":"out/a","text":"dup","mode":"append","if_version":v}),
            ),
            ("io_read", json!({"resource":"out/a","lines":"1"})),
            (
                "io_edit",
                json!({"resource":"out/a","old":"after","new":"x".repeat(65537),"dry_run":true}),
            ),
            (
                "io_edit",
                json!({"resource":"out/a","lines":"1","text":"oops","if_version":v,"dry_run":"false"}),
            ),
        ],
    );
    for name in ["io_edit", "io_write"] {
        let desc = tool(&r, name).unwrap();
        assert_eq!(desc["annotations"]["readOnlyHint"], false);
        assert_eq!(desc["annotations"]["destructiveHint"], true);
        assert!(desc["description"].as_str().unwrap().contains("out"));
    }
    assert_eq!(
        tool(&r, "io_write").unwrap()["inputSchema"]["properties"]["mode"]["enum"],
        json!(["create", "replace", "append"])
    );
    for i in [2, 3, 6, 7, 9, 10] {
        assert_eq!(r[i]["result"]["isError"], true, "{}", r[i]);
    }
    assert_eq!(r[4]["result"]["structuredContent"]["plan"], plan["plan"]);
    assert_eq!(
        r[5]["result"]["structuredContent"]["committed"], true,
        "{}",
        r[5]
    );
    assert_eq!(
        r[8]["result"]["structuredContent"]["items"][0]["value"],
        "after"
    );
    let v2 = r[5]["result"]["structuredContent"]["version"].clone();
    let r = rpc(
        p,
        &args,
        &[(
            "io_write",
            json!({"resource":"out/a","mode":"append","if_version":v2,"text":"ok"}),
        )],
    );
    assert_eq!(r[2]["result"]["structuredContent"]["committed"], true);
    assert_eq!(fs::read(p.join("out/a")).unwrap(), b"after\n2\n3\nok");
    assert_eq!(fs::read(p.join("else")).unwrap(), b"before");
    assert!(!p.join("outside").exists());
    let config = cmd(
        p,
        &[
            "mcp",
            "--root",
            ".",
            "--write-root",
            "out",
            "--allow-edit",
            "--tools",
            "inspect,edit",
            "--print-config",
        ],
    )
    .output()
    .unwrap();
    assert!(config.status.success(), "{config:?}");
    let config: Value = serde_json::from_slice(&config.stdout).unwrap();
    assert!(config["mcpServers"]["spanpaw"]["args"]
        .as_array()
        .unwrap()
        .contains(&json!("--allow-edit")));
    let r = rpc(
        p,
        &[
            "--write-root",
            "out",
            "--allow-edit",
            "--tools",
            "inspect,edit",
        ],
        &[],
    );
    assert_eq!(r[1]["result"]["tools"].as_array().unwrap().len(), 2);
    assert!(tool(&r, "io_edit").is_some());
    assert!(tool(&r, "io_write").is_none());
}

#[test]
fn candidates_use_the_read_root_for_input_and_the_write_root_for_output() {
    let w = workspace();
    let p = w.path();
    fs::create_dir(p.join("out")).unwrap();
    fs::write(p.join("in"), "old").unwrap();
    let r = rpc(
        p,
        &["--write-root", "out", "--allow-edit"],
        &[
            (
                "io_edit",
                json!({"resource":"in","old":"old","new":"new","output":"out/copy"}),
            ),
            (
                "io_edit",
                json!({"resource":"in","old":"old","new":"bad","output":"else"}),
            ),
            (
                "io_edit",
                json!({"resource":"in","old":"old","new":"bad","output":"out/../outside"}),
            ),
            (
                "io_edit",
                json!({"resource":"in","old":"old","new":"bad","output":"-"}),
            ),
            (
                "io_edit",
                json!({"resource":"in","old":"old","new":"bad","output":"out/copy"}),
            ),
        ],
    );
    assert_eq!(r[2]["result"]["structuredContent"]["committed"], true);
    for v in &r[3..] {
        assert_eq!(v["result"]["isError"], true, "{v}");
    }
    assert_eq!(fs::read(p.join("in")).unwrap(), b"old");
    assert_eq!(fs::read(p.join("out/copy")).unwrap(), b"new");
    assert_eq!(fs::read_dir(p).unwrap().count(), 2);
}

#[test]
fn ambiguous_write_frames_do_not_create_a_file() {
    let dir = workspace();
    let p = dir.path();
    fs::create_dir(p.join("out")).unwrap();
    let init = json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"tests","version":"1"}}});
    let ready = json!({"jsonrpc":"2.0","method":"notifications/initialized"});
    let write = r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"io_write","arguments":{"resource":"out/a","resour\u0063e":"out/b","text":"ambiguous"}}}"#;
    let out = pipe(
        p,
        &["mcp", "--root", ".", "--write-root", "out"],
        format!("{init}\n{ready}\n{write}\n").as_bytes(),
    );
    assert!(out.status.success(), "{out:?}");
    let last: Value = serde_json::from_str(
        std::str::from_utf8(&out.stdout)
            .unwrap()
            .lines()
            .last()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(last["error"]["code"], -32600, "{last}");
    assert_eq!(fs::read_dir(p.join("out")).unwrap().count(), 0);
}

#[test]
fn line_insertion_is_discoverable_and_works_with_an_original_range() {
    let dir = workspace();
    let p = dir.path();
    fs::create_dir(p.join("out")).unwrap();
    fs::write(p.join("log"), b"prefix\nsuffix").unwrap();
    let result = rpc(
        p,
        &["--write-root", "out", "--allow-edit", "--tools", "edit"],
        &[(
            "io_edit",
            json!({"resource":"log","lines":"2","insert":"before","text":"middle","output":"out/log"}),
        )],
    );
    let props = &tool(&result, "io_edit").unwrap()["inputSchema"]["properties"];
    assert_eq!(props["insert"]["enum"], json!(["before", "after"]));
    assert_eq!(
        props["edits"]["items"]["properties"]["insert"]["enum"],
        props["insert"]["enum"]
    );
    assert_eq!(result[2]["result"]["structuredContent"]["change_count"], 1);
    assert_eq!(
        fs::read(p.join("out/log")).unwrap(),
        b"prefix\nmiddle\nsuffix"
    );
    assert_eq!(fs::read(p.join("log")).unwrap(), b"prefix\nsuffix");
}

#[test]
fn native_create_and_edit_follow_mcp_grants_and_cli_plans() {
    let d = workspace();
    let p = d.path();
    fs::create_dir(p.join("out")).unwrap();
    let creates = [
        (
            "io_write",
            json!({"resource":"out/report.docx","text":"草稿\n只读段"}),
        ),
        (
            "io_write",
            json!({"resource":"out/report.pdf","text":"交付 200"}),
        ),
        (
            "io_write",
            json!({"resource":"out/report.pptx","text":"第一张\u{c}第二张"}),
        ),
        (
            "io_write",
            json!({"resource":"out/report.xlsx","sheet":"表","json":"[[\"编号\",200]]"}),
        ),
        (
            "io_write",
            json!({"resource":"out/pixel.png","json":"{\"size\":[6,8]}"}),
        ),
        (
            "io_write",
            json!({"resource":"out/archive.zip","member":"a.txt","text":"draft"}),
        ),
        (
            "io_write",
            json!({"resource":"out/list.txt.gz","text":"draft\n"}),
        ),
    ];
    let read_only = rpc(p, &[], &creates);
    assert!(tool(&read_only, "io_write").is_none());
    assert_eq!(fs::read_dir(p.join("out")).unwrap().count(), 0);
    let created = rpc(p, &["--write-root", "out"], &creates);
    for r in &created[2..] {
        assert_eq!(r["result"]["structuredContent"]["committed"], true, "{r}");
    }
    let doc = fs::read(p.join("out/report.docx")).unwrap();
    let v = created[2]["result"]["structuredContent"]["version"].clone();
    let denied = rpc(
        p,
        &["--write-root", "out"],
        &[
            (
                "io_write",
                json!({"resource":"out/report.docx","if_version":v,"mode":"append","text":"blocked"}),
            ),
            (
                "io_write",
                json!({"resource":"elsewhere.xlsx","json":"[[123]]"}),
            ),
        ],
    );
    for r in &denied[2..] {
        assert_eq!(r["result"]["isError"], true, "{r}");
    }
    let flags = ["--write-root", "out", "--allow-edit"];
    let edits = [
        (
            "io_edit",
            json!({"resource":"out/report.docx","paragraphs":"1","text":"定稿","dry_run":true}),
        ),
        (
            "io_edit",
            json!({"resource":"out/report.pdf","pages":"1","old":"200","new":"503","output":"out/result.pdf"}),
        ),
        (
            "io_edit",
            json!({"resource":"out/report.pptx","slides":"2","old":"第二","new":"末尾","output":"out/result.pptx"}),
        ),
        (
            "io_edit",
            json!({"resource":"out/report.xlsx","edits":[{"sheet":"表","cells":"B1","json":"201"},{"cells":"B2","text":"=2+3"}],"output":"out/result.xlsx"}),
        ),
        (
            "io_edit",
            json!({"resource":"out/pixel.png","json":"{\"rotate\":90}","output":"out/result.webp"}),
        ),
        (
            "io_edit",
            json!({"resource":"out/archive.zip","member":"a.txt","old":"draft","new":"done","output":"out/result.zip"}),
        ),
        (
            "io_edit",
            json!({"resource":"out/list.txt.gz","old":"draft","new":"done","output":"out/result.gz"}),
        ),
    ];
    let r = rpc(p, &flags, &edits);
    for row in &r[3..] {
        assert_eq!(
            row["result"]["structuredContent"]["committed"], true,
            "{row}"
        );
    }
    let preview = &r[2]["result"]["structuredContent"];
    assert_eq!(preview["committed"], false);
    assert!(!preview.to_string().contains("草稿"));
    assert_eq!(doc, fs::read(p.join("out/report.docx")).unwrap());
    let cli = run(
        p,
        &[
            "edit",
            "out/report.docx",
            "--paragraphs",
            "1",
            "--text",
            "定稿",
            "--dry-run",
        ],
    );
    assert_eq!(cli["plan"], preview["plan"]);
    let result = rpc(
        p,
        &flags,
        &[
            (
                "io_edit",
                json!({"resource":"out/report.docx","paragraphs":"1","text":"定稿","if_plan":cli["plan"]}),
            ),
            (
                "io_read",
                json!({"resource":"out/report.docx","paragraphs":"1"}),
            ),
            (
                "io_read",
                json!({"resource":"out/result.xlsx","cells":"B1:B2"}),
            ),
            (
                "io_read",
                json!({"resource":"out/result.zip","member":"a.txt"}),
            ),
            (
                "io_edit",
                json!({"resource":"out/report.docx","paragraphs":"1","text":"越界","output":"outside.docx"}),
            ),
            (
                "io_edit",
                json!({"resource":"out/report.docx","paragraphs":"1","text":"过期","if_version":v}),
            ),
        ],
    );
    assert_eq!(result[2]["result"]["structuredContent"]["committed"], true);
    assert_eq!(
        result[3]["result"]["structuredContent"]["items"][0]["value"],
        "定稿"
    );
    assert_eq!(
        result[4]["result"]["structuredContent"]["items"][0]["value"]["B"],
        201
    );
    assert_eq!(
        result[4]["result"]["structuredContent"]["items"][1]["value"]["B"],
        "=2+3"
    );
    assert_eq!(
        result[5]["result"]["structuredContent"]["items"][0]["value"],
        "done"
    );
    for row in &result[6..] {
        assert_eq!(row["result"]["isError"], true, "{row}");
    }
    assert!(!p.join("outside.docx").exists() && !p.join("elsewhere.xlsx").exists());
}

#[test]
fn large_byte_lists_use_one_original_and_one_commit_on_cli_and_mcp() {
    let w = workspace();
    let p = w.path();
    fs::create_dir(p.join("out")).unwrap();
    let path = p.join("out/data.bin");
    let original = vec![b'a'; 8192];
    fs::write(&path, &original).unwrap();
    let v = run(p, &["inspect", "out/data.bin"])["version"].clone();
    let patches = (0..1000)
        .rev()
        .map(|i| json!({"bytes":format!("{}:{}",i*2,i*2+1),"text":"Z"}))
        .collect::<Vec<_>>();
    let preview = decode(
        &pipe(
            p,
            &["edit", "out/data.bin", "--edits", "-", "--dry-run"],
            &serde_json::to_vec(&patches).unwrap(),
        ),
        0,
    );
    assert_eq!(preview["change_count"], 1000);
    assert_eq!(fs::read(&path).unwrap(), original);
    let flags = ["--write-root", "out", "--allow-edit"];
    let mut overlaps = patches.clone();
    overlaps.push(patches[0].clone());
    let mut mixed = patches.clone();
    mixed[0] = json!({"lines":"1","text":"bad"});
    let calls = [
        (
            "io_edit",
            json!({"resource":"out/data.bin","if_version":v,"edits":overlaps}),
        ),
        (
            "io_edit",
            json!({"resource":"out/data.bin","if_version":v,"edits":mixed}),
        ),
        (
            "io_edit",
            json!({"resource":"out/data.bin","if_plan":preview["plan"],"edits":patches}),
        ),
        (
            "io_edit",
            json!({"resource":"out/data.bin","if_version":v,"edits":patches}),
        ),
    ];
    let responses = rpc(p, &flags, &calls);
    let schema = &tool(&responses, "io_edit").unwrap()["inputSchema"]["properties"]["edits"];
    assert_eq!(schema["maxItems"], 4096);
    for n in [2, 3, 5] {
        assert_eq!(responses[n]["result"]["isError"], true, "{}", responses[n]);
    }
    let committed = &responses[4]["result"]["structuredContent"];
    assert_eq!(committed["committed"], true, "{}", responses[4]);
    assert_eq!(committed["change_count"], 1000);
    assert_eq!(committed["previous_version"], v);
    let mut expected = original;
    for i in 0..1000 {
        expected[i * 2] = b'Z';
    }
    assert_eq!(fs::read(&path).unwrap(), expected);
}

#[test]
fn byte_only_limit_is_finite_other_selectors_stay_at_sixty_four() {
    let w = workspace();
    let p = w.path();
    fs::write(p.join("x.bin"), vec![b'x'; 8192]).unwrap();
    let raw = (0..4097)
        .map(|i| json!({"bytes":format!("{}:{}",i,i+1),"text":"A"}))
        .collect::<Vec<_>>();
    let test = |value: &Value| {
        pipe(
            p,
            &["edit", "x.bin", "--edits", "-", "--dry-run"],
            &serde_json::to_vec(value).unwrap(),
        )
    };
    assert_eq!(decode(&test(&json!(raw[..4096])), 0)["change_count"], 4096);
    for list in [json!(raw), json!(vec![json!({"old":"x","new":"y"}); 65])] {
        assert!(!test(&list).status.success());
    }
    assert_eq!(fs::read(p.join("x.bin")).unwrap(), vec![b'x'; 8192]);
}

#[test]
fn receipt_tools_require_explicit_local_grants_and_survive_server_restarts() {
    let tmp = workspace();
    let root = tmp.path();
    for dir in ["files", "files/out", "receipts"] {
        fs::create_dir(root.join(dir)).unwrap();
    }
    let flags = [
        "--write-root",
        "out",
        "--receipt-dir",
        "receipts",
        "--tools",
        "read,write,status,pipeline",
    ];
    let input = json!({"resource":"out/a.txt","text":"only once","idempotency_key":"txn"});
    let status = json!({"idempotency_key":"txn","check":"out/a.txt"});
    let first = rpc_in(root, "files", &flags, &[("io_write", input.clone())]);
    assert_eq!(first[2]["result"]["structuredContent"]["committed"], true);
    for name in ["io_write", "io_pipeline", "io_status"] {
        assert!(
            tool(&first, name).unwrap()["inputSchema"]["properties"]["idempotency_key"].is_object()
        );
    }
    assert!(
        tool(&first, "io_read").unwrap()["inputSchema"]["properties"]["idempotency_key"].is_null()
    );
    let reconnected = rpc_in(
        root,
        "files",
        &flags,
        &[
            ("io_write", input.clone()),
            ("io_status", status.clone()),
            (
                "io_write",
                json!({"resource":"outside","text":"x","idempotency_key":"denied"}),
            ),
            (
                "io_write",
                json!({"resource":"out/y","text":"y","receipt_dir":"elsewhere","idempotency_key":"bad"}),
            ),
            (
                "io_write",
                json!({"resource":"out/a.txt","text":"new","idempotency_key":"txn"}),
            ),
        ],
    );
    assert_eq!(
        reconnected[2]["result"]["structuredContent"]["replayed"],
        true
    );
    assert_eq!(
        reconnected[3]["result"]["structuredContent"]["observed"]["state"],
        "version_matches"
    );
    assert_eq!(
        reconnected[4]["result"]["structuredContent"]["error"]["code"],
        "ACCESS_DENIED"
    );
    assert_eq!(reconnected[5]["result"]["isError"], true);
    assert_eq!(
        reconnected[6]["result"]["structuredContent"]["error"]["code"],
        "IDEMPOTENCY_CONFLICT"
    );
    let unkeyed = rpc_in(
        root,
        "files",
        &["--write-root", "out"],
        &[("io_status", status.clone()), ("io_write", input)],
    );
    assert!(tool(&unkeyed, "io_status").is_none());
    assert!(
        tool(&unkeyed, "io_write").unwrap()["inputSchema"]["properties"]["idempotency_key"]
            .is_null()
    );
    assert_eq!(unkeyed[2]["error"]["code"], -32602);
    assert_eq!(unkeyed[3]["result"]["isError"], true);
    let limited = rpc_in(
        root,
        "files",
        &[
            "--write-root",
            "out",
            "--receipt-dir",
            "receipts",
            "--tools",
            "write",
        ],
        &[("io_status", status.clone())],
    );
    assert!(tool(&limited, "io_status").is_none());
    assert_eq!(limited[2]["error"]["code"], -32602);
    let changed = rpc_in(
        root,
        "files",
        &["--write-root", "out", "--receipt-dir", "receipts"],
        &[("io_status", status)],
    );
    assert_eq!(
        changed[2]["result"]["structuredContent"]["error"]["code"],
        "ACCESS_DENIED"
    );
    assert!(!root.join("files/outside").exists() && !root.join("files/out/y").exists());
    assert_eq!(
        fs::read(root.join("files/out/a.txt")).unwrap(),
        b"only once"
    );
    for f in [
        vec!["--receipt-dir", "receipts"],
        vec!["--write-root", "out", "--tools", "write,status"],
        vec!["--write-root", "out", "--receipt-dir", "files/out"],
    ] {
        let out = cmd(root, &["mcp", "--root", "files", "--print-config"])
            .args(f)
            .output()
            .unwrap();
        assert!(!out.status.success());
    }
    let cfg = cmd(root, &["mcp", "--root", "files", "--print-config"])
        .args(flags)
        .output()
        .unwrap();
    assert!(cfg.status.success());
    let json: Value = serde_json::from_slice(&cfg.stdout).unwrap();
    let args = json["mcpServers"]["spanpaw"]["args"].as_array().unwrap();
    let n = args.iter().position(|v| v == "--receipt-dir").unwrap();
    assert_eq!(
        Path::new(args[n + 1].as_str().unwrap())
            .canonicalize()
            .unwrap(),
        root.join("receipts").canonicalize().unwrap()
    );
}

#[test]
fn replay_after_a_reviewed_cached_edit_needs_no_surviving_preview() {
    let tmp = workspace();
    let root = tmp.path();
    for dir in ["files", "files/out", "receipts"] {
        fs::create_dir(root.join(dir)).unwrap();
    }
    fs::write(root.join("files/out/a.txt"), b"before\n").unwrap();
    let flags = [
        "--write-root",
        "out",
        "--allow-edit",
        "--receipt-dir",
        "receipts",
        "--tools",
        "edit,status",
    ];
    let dry =
        json!({"resource":"out/a.txt","old":"before","new":"after","dry_run":true,"reuse":true});
    let preview = rpc_in(root, "files", &flags, &[("io_edit", dry.clone())]);
    let token = preview[2]["result"]["structuredContent"]["plan"]
        .as_str()
        .unwrap();
    let apply = json!({"resource":"out/a.txt","if_plan":token,"verify":true,"reuse":true,"idempotency_key":"commit"});
    let first = rpc_in(
        root,
        "files",
        &flags,
        &[("io_edit", dry), ("io_edit", apply.clone())],
    );
    let receipt = &first[3]["result"]["structuredContent"];
    assert_eq!(receipt["verified"], true, "{receipt}");
    assert_eq!(receipt["committed"], true);
    let mut stale = apply.clone();
    stale["idempotency_key"] = "no-preview".into();
    let retry = rpc_in(
        root,
        "files",
        &flags,
        &[("io_edit", apply), ("io_edit", stale)],
    );
    let replay = &retry[2]["result"]["structuredContent"];
    assert_eq!(replay["replayed"], true, "{replay}");
    assert_eq!(replay["version"], receipt["version"]);
    assert_eq!(replay["verified"], true);
    assert_eq!(
        retry[3]["result"]["structuredContent"]["error"]["code"],
        "PLAN_EXPIRED"
    );
    assert_eq!(fs::read(root.join("files/out/a.txt")).unwrap(), b"after\n");
    for item in fs::read_dir(root.join("receipts")).unwrap() {
        let text = fs::read_to_string(item.unwrap().path()).unwrap();
        assert!(!text.contains("before\\n") && !text.contains("after\\n") && !text.contains(token));
    }
}

#[test]
fn scoped_replacements_share_the_cli_mcp_and_pipeline_plan() {
    let dir = workspace();
    let root = dir.path();
    fs::create_dir(root.join("out")).unwrap();
    fs::write(root.join("out/settings"), "rate=5\nrate=5\n").unwrap();
    let p = run(
        root,
        &[
            "edit",
            "out/settings",
            "--dry-run",
            "--lines",
            "2",
            "--old",
            "5",
            "--new",
            "8",
        ],
    );
    let args = [
        "--tools",
        "edit,pipeline",
        "--write-root",
        "out",
        "--allow-edit",
    ];
    let r = rpc(
        root,
        &args,
        &[
            (
                "io_edit",
                json!({"resource":"out/settings","lines":"2","old":"5","new":"8","dry_run":true}),
            ),
            (
                "io_pipeline",
                json!({"steps":[{"id":"fix","op":"edit","resource":"out/settings","lines":"2","old":"5","new":"8","dry_run":true}]}),
            ),
            (
                "io_edit",
                json!({"resource":"out/settings","lines":"2","old":"5","new":"8","if_plan":p["plan"],"verify":true}),
            ),
        ],
    );
    assert_eq!(r[2]["result"]["structuredContent"]["plan"], p["plan"]);
    assert_eq!(
        r[3]["result"]["structuredContent"]["results"]["fix"]["plan"], p["plan"],
        "{}",
        r[3]
    );
    assert_eq!(r[4]["result"]["structuredContent"]["verified"], true);
    assert_eq!(
        fs::read_to_string(root.join("out/settings")).unwrap(),
        "rate=5\nrate=8\n"
    );
}

#[test]
fn all_matches_mcp_and_group_plan_require_approval_and_count_every_occurrence() {
    let d = workspace();
    let r = d.path();
    fs::write(r.join("a"), "old old\n").unwrap();
    let opts = [
        "--tools",
        "edit,pipeline",
        "--write-root",
        ".",
        "--allow-edit",
    ];
    let req = json!({"resource":"a","all_matches":true,"replace":[["old","new"]],"dry_run":true});
    let body = json!({"steps":[{"op":"edit","id":"many","resource":"a","all_matches":true,"old":"old","new":"new"}],"dry_run":true});
    let mut short = body.clone();
    short["summary"] = true.into();
    let res = rpc(
        r,
        &opts,
        &[
            ("io_edit", req),
            ("io_pipeline", body),
            ("io_pipeline", short),
        ],
    );
    let row = &res[4]["result"]["structuredContent"];
    assert_eq!(row["plan"], res[3]["result"]["structuredContent"]["plan"]);
    assert_eq!(
        row["results"]["many"],
        json!({"changed":true,"change_count":2,"resource":"a"})
    );
    assert_eq!(res[2]["result"]["structuredContent"]["change_count"], 2);
    assert_eq!(
        res[3]["result"]["structuredContent"]["results"]["many"]["change_count"],
        2
    );
    assert_eq!(fs::read_to_string(r.join("a")).unwrap(), "old old\n");
}

#[test]
fn reuse_a_group_requires_exact_ordered_paths_once_and_rechecks_every_original() {
    let w = workspace();
    let r = w.path();
    for f in ["a", "b"] {
        fs::write(r.join(f), "old\n").unwrap();
    }
    let opts = [
        "--tools",
        "edit,pipeline",
        "--write-root",
        ".",
        "--allow-edit",
    ];
    let dry = json!({"dry_run":true,"reuse":true,"steps":[
        {"id":"a","op":"edit","resource":"a","old":"old","new":"a1","backup":"copy","show_changes":true},
        {"id":"b","op":"edit","resource":"b","old":"old","new":"b1"}]});
    let first = rpc(r, &opts, &[("io_pipeline", dry.clone())]);
    let p = &first[2]["result"]["structuredContent"];
    assert!(p["plan"].is_string(), "{p}");
    assert_eq!(
        tool(&first, "io_pipeline").unwrap()["inputSchema"]["properties"]["reuse"]["type"],
        "boolean"
    );
    let apply = json!({"if_plan":p["plan"],"reuse":true,"summary":true,"steps":[
        {"id":"a","op":"edit","resource":"a","backup":"copy"},
        {"id":"b","op":"edit","resource":"b"}]});
    let mut missing = apply.clone();
    missing["steps"][0]
        .as_object_mut()
        .unwrap()
        .remove("backup");
    let mut reorder = apply.clone();
    reorder["steps"].as_array_mut().unwrap().swap(0, 1);
    let mut new = apply.clone();
    new["steps"][1]["new"] = "other".into();
    let mut rename = apply.clone();
    rename["steps"][1]["resource"] = "a".into();
    let mut shorter = apply.clone();
    shorter["steps"].as_array_mut().unwrap().pop();
    let mut changed_id = apply.clone();
    changed_id["steps"][1]["id"] = "c".into();
    let cross = json!({"resource":"a","reuse":true,"if_plan":p["plan"]});
    let res = rpc(
        r,
        &opts,
        &[
            ("io_pipeline", apply.clone()),
            ("io_pipeline", dry),
            ("io_edit", cross),
            ("io_pipeline", missing),
            ("io_pipeline", reorder),
            ("io_pipeline", new),
            ("io_pipeline", rename),
            ("io_pipeline", shorter),
            ("io_pipeline", changed_id),
            ("io_pipeline", apply.clone()),
            ("io_pipeline", apply),
        ],
    );
    let row = |i: usize| &res[i]["result"]["structuredContent"];
    assert_eq!(row(2)["error"]["code"], "PLAN_EXPIRED");
    assert_eq!(row(3)["plan"], p["plan"]);
    assert!(row(4)["error"].is_object());
    for i in 5..11 {
        assert_eq!(row(i)["error"]["code"], "INVALID_ARGUMENT", "{}", row(i));
        assert_eq!(row(i)["committed"], json!([]));
    }
    assert_eq!(row(11)["committed"], json!(["a", "b"]), "{}", row(11));
    assert_eq!(row(11)["results"]["a"]["verified"], true);
    assert_eq!(row(11)["results"]["b"]["verified"], true);
    assert_eq!(row(12)["error"]["code"], "PLAN_EXPIRED");
    assert_eq!(fs::read(r.join("copy")).unwrap(), b"old\n");
    assert_eq!(fs::read(r.join("a")).unwrap(), b"a1\n");
    assert_eq!(fs::read(r.join("b")).unwrap(), b"b1\n");
}

#[test]
fn grouped_mcp_replay_survives_reconnect_without_storing_the_edit_text() {
    let w = workspace();
    let root = w.path();
    for dir in ["data", "data/out", "receipts"] {
        fs::create_dir(root.join(dir)).unwrap();
    }
    let flags = [
        "--write-root",
        "out",
        "--allow-edit",
        "--receipt-dir",
        "receipts",
        "--tools",
        "edit,pipeline,status",
    ];
    let a = root.join("data/out/a");
    fs::write(&a, "old\n").unwrap();
    let dry = json!({"dry_run":true,"reuse":true,"steps":[{"id":"one","op":"edit","resource":"out/a","old":"old","new":"new-value-example"}]});
    let preview = rpc_in(root, "data", &flags, &[("io_pipeline", dry.clone())]);
    let key = &preview[2]["result"]["structuredContent"]["plan"];
    assert!(key.is_string());
    let apply = json!({"steps":[{"id":"one","op":"edit","resource":"out/a"}],"if_plan":key,"reuse":true,"idempotency_key":"one-group"});
    let c = rpc_in(
        root,
        "data",
        &flags,
        &[("io_pipeline", dry), ("io_pipeline", apply.clone())],
    );
    assert_eq!(
        c[3]["result"]["structuredContent"]["committed"],
        json!(["one"])
    );
    let retry = rpc_in(root, "data", &flags, &[("io_pipeline", apply)]);
    assert_eq!(retry[2]["result"]["structuredContent"]["replayed"], true);
    assert_eq!(fs::read(a).unwrap(), b"new-value-example\n");
    for item in fs::read_dir(root.join("receipts")).unwrap() {
        let body = fs::read_to_string(item.unwrap().path()).unwrap();
        assert!(!body.contains("new-value-example"));
    }
}
