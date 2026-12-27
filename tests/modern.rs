mod common;

use common::{pipe, run, workspace};
use serde_json::{json, Value};
use std::{fs, path::Path};

const PROTOCOL: &str = "io.modelcontextprotocol/protocolVersion";
const CAPABILITIES: &str = "io.modelcontextprotocol/clientCapabilities";

fn modern(id: i32, method: &str, mut params: Value) -> Value {
    params["_meta"] = json!({
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientCapabilities": {}
    });
    json!({"jsonrpc":"2.0","id":id,"method":method,"params":params})
}

fn exchange(root: &Path, write: bool, frames: &[Value]) -> Vec<Value> {
    let mut args = vec!["mcp", "--root", "."];
    if write {
        args.extend(["--write-root", "out"]);
    }
    let wire = frames.iter().map(|v| format!("{v}\n")).collect::<String>();
    let out = pipe(root, &args, wire.as_bytes());
    assert!(out.status.success(), "{out:?}");
    assert!(out.stderr.is_empty());
    let replies: Vec<Value> = out
        .stdout
        .split(|b| *b == b'\n')
        .filter(|s| !s.is_empty())
        .map(|s| serde_json::from_slice(s).unwrap())
        .collect();
    let expected: Vec<_> = frames.iter().filter_map(|f| f.get("id")).collect();
    assert_eq!(replies.len(), expected.len(), "{replies:?}");
    for (reply, id) in replies.iter().zip(expected) {
        assert_eq!(reply["jsonrpc"], "2.0");
        assert_eq!(&reply["id"], id);
    }
    replies
}

#[test]
fn discover_and_list_are_usable_without_initialize_and_do_not_cache_permissions_publicly() {
    let w = workspace();
    let mut probe = modern(1, "server/discover", json!({}));
    probe["params"]["_meta"]["io.modelcontextprotocol/clientInfo"] =
        json!({"name":"test", "version":"1"});
    let replies = exchange(
        w.path(),
        false,
        &[probe, modern(2, "tools/list", json!({}))],
    );
    for reply in &replies {
        let r = &reply["result"];
        assert_eq!(r["resultType"], "complete", "{reply}");
        assert_eq!(r["cacheScope"], "private");
        assert!(r["ttlMs"].is_u64());
    }
    let discovered = &replies[0]["result"];
    assert!(discovered["supportedVersions"]
        .as_array()
        .unwrap()
        .contains(&json!("2026-07-28")));
    assert!(discovered["capabilities"]["tools"].is_object());
    let info = &discovered["_meta"]["io.modelcontextprotocol/serverInfo"];
    assert_eq!(info["name"], "spanpaw");
    assert_eq!(info["version"], env!("CARGO_PKG_VERSION"));
    let tools = replies[1]["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 5);
    assert!(tools
        .iter()
        .all(|t| t["annotations"]["readOnlyHint"] == true));
    assert!(tools.iter().all(|t| t["name"] != "io_write"));
}

#[test]
fn stateless_call_returns_cli_payload_and_enforces_each_requests_metadata() {
    let w = workspace();
    fs::write(w.path().join("a.csv"), "name,info\njo,\"a\nb\"\n").unwrap();
    let args = json!({"name":"io_query","arguments":{"resource":"a.csv","select":["name"],"offsets":true}});
    let mut missing = modern(2, "tools/call", args.clone());
    missing["params"]["_meta"]
        .as_object_mut()
        .unwrap()
        .remove(CAPABILITIES);
    let mut wrong = modern(3, "tools/call", args.clone());
    wrong["params"]["_meta"][PROTOCOL] = json!("2099-01-01");
    let bad = json!({"name":"io_read","arguments":{"resource":"missing.txt"}});
    let small = json!({"name":"io_read","arguments":{"resource":"a.csv","max_bytes":1}});
    let replies = exchange(
        w.path(),
        false,
        &[
            modern(1, "tools/call", args.clone()),
            missing,
            wrong,
            modern(4, "tools/call", bad),
            modern(5, "tools/call", small),
            modern(6, "tools/call", args),
        ],
    );
    let cli = run(
        w.path(),
        &["query", "a.csv", "--select", "name", "--offsets"],
    );
    assert_eq!(cli["items"][0]["value"], json!({"name":"jo"}));
    for i in [0, 5] {
        let r = &replies[i]["result"];
        assert_eq!(r["resultType"], "complete", "{}", replies[i]);
        assert_eq!(r["isError"], false);
        assert_eq!(r["structuredContent"], cli);
        assert_eq!(
            serde_json::from_str::<Value>(r["content"][0]["text"].as_str().unwrap()).unwrap(),
            cli
        );
    }
    assert_eq!(replies[1]["error"]["code"], -32602);
    let err = &replies[2]["error"];
    assert_eq!(err["code"], -32022);
    assert_eq!(err["data"]["requested"], "2099-01-01");
    assert!(err["data"]["supported"]
        .as_array()
        .unwrap()
        .contains(&json!("2026-07-28")));
    for i in [3, 4] {
        assert_eq!(replies[i]["result"]["resultType"], "complete");
        assert_eq!(replies[i]["result"]["isError"], true);
    }
    assert_eq!(
        replies[3]["result"]["structuredContent"]["error"]["code"],
        "NOT_FOUND"
    );
    assert_eq!(
        replies[4]["result"]["content"][0]["text"],
        "BUDGET_TOO_SMALL"
    );
}

#[test]
fn malformed_modern_calls_never_execute_even_in_a_legacy_session() {
    let w = workspace();
    fs::create_dir(w.path().join("out")).unwrap();
    let init = json!({"jsonrpc":"2.0","method":"initialize","id":1,"params":{"protocolVersion":"2025-11-25"}});
    let args = json!({"name":"io_write","arguments":{"resource":"out/leak","text":"no"}});
    let mut frames = vec![
        init,
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
    ];
    for (n,meta) in [
        json!({"io.modelcontextprotocol/clientCapabilities":{}}),
        json!({"io.modelcontextprotocol/protocolVersion":"2026-07-28"}),
        json!({"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":[]}),
        json!({"io.modelcontextprotocol/protocolVersion":3,"io.modelcontextprotocol/clientCapabilities":{}}),
        json!({"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{},"io.modelcontextprotocol/clientInfo":false}),
    ].into_iter().enumerate(){
        let mut req=modern(2+n as i32,"tools/call",args.clone());
        req["params"]["_meta"]=meta;
        frames.push(req);
    }
    frames.push(modern(7, "server/discover", json!({})));
    frames.push(json!({"jsonrpc":"2.0","method":"tools/list","id":8,"params":{"_meta":{"progressToken":"token"}}}));
    let r = exchange(w.path(), true, &frames);
    assert!(!w.path().join("out/leak").exists());
    for reply in &r[1..6] {
        assert_eq!(reply["error"]["code"], -32602, "{reply}");
    }
    assert_eq!(r[6]["result"]["resultType"], "complete");
    assert!(r[7]["result"].get("resultType").is_none());
    assert_eq!(r[7]["result"]["tools"].as_array().unwrap().len(), 6);
}

#[test]
fn discovery_is_not_a_handshake_and_legacy_fallback_still_works() {
    let w = workspace();
    let r = exchange(
        w.path(),
        false,
        &[
            json!({"id":1,"jsonrpc":"2.0","method":"server/discover","params":{}}),
            modern(2, "server/discover", json!({})),
            json!({"id":3,"jsonrpc":"2.0","method":"tools/list"}),
            json!({"id":4,"jsonrpc":"2.0","method":"initialize","params":{"protocolVersion":"2026-07-28"}}),
            json!({"id":5,"jsonrpc":"2.0","method":"tools/list"}),
            modern(6, "tools/list", json!({})),
            modern(7, "ping", json!({})),
            modern(8, "unknown/method", json!({})),
        ],
    );
    assert_eq!(r[0]["error"]["code"], -32602);
    assert_eq!(r[1]["result"]["resultType"], "complete");
    assert!(r[2].get("error").is_some());
    assert_eq!(r[3]["result"]["protocolVersion"], "2025-11-25");
    assert_eq!(r[4]["result"]["tools"], r[5]["result"]["tools"]);
    assert!(r[4]["result"].get("ttlMs").is_none());
    for reply in &r[6..] {
        assert_eq!(reply["error"]["code"], -32601);
    }
}

#[test]
fn modern_writes_are_opt_in_scoped_and_create_only() {
    let w = workspace();
    fs::create_dir(w.path().join("out")).unwrap();
    let args = json!({"name":"io_write","arguments":{"resource":"out/report","text":"original"}});
    let call = modern(1, "tools/call", args.clone());
    let rejected = exchange(w.path(), false, std::slice::from_ref(&call));
    assert_eq!(rejected[0]["error"]["code"], -32602);
    assert!(!w.path().join("out/report").exists());
    let mut again = modern(2, "tools/call", args.clone());
    again["params"]["arguments"]["text"] = json!("updated");
    let mut outside = modern(3, "tools/call", args);
    outside["params"]["arguments"]["resource"] = json!("blocked");
    let r = exchange(
        w.path(),
        true,
        &[call, again, outside, modern(4, "tools/list", json!({}))],
    );
    assert_eq!(r[0]["result"]["structuredContent"]["committed"], true);
    assert_eq!(
        r[1]["result"]["structuredContent"]["error"]["code"],
        "EXISTS"
    );
    assert_eq!(
        r[2]["result"]["structuredContent"]["error"]["code"],
        "ACCESS_DENIED"
    );
    assert_eq!(fs::read(w.path().join("out/report")).unwrap(), b"original");
    assert!(!w.path().join("blocked").exists());
    let write = r[3]["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "io_write")
        .unwrap();
    assert_eq!(write["annotations"]["readOnlyHint"], false);
    let props = &write["inputSchema"]["properties"];
    assert!(props.get("if_version").is_none());
    if let Some(mode) = props.get("mode") {
        assert_eq!(mode["enum"], json!(["create"]));
    }
}

#[test]
fn printed_config_launches_from_another_directory_with_only_the_requested_grants() {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let root = workspace();
    let read = root.path().join("数据 sample");
    fs::create_dir_all(read.join("out")).unwrap();
    fs::write(read.join("test.txt"), "OK\n").unwrap();
    for write in [false, true] {
        let mut args = vec!["mcp", "--root", "数据 sample", "--print-config"];
        if write {
            args.extend(["--write-root", "out"]);
        }
        let generated = common::cmd(root.path(), &args).output().unwrap();
        assert!(generated.status.success(), "{generated:?}");
        assert!(generated.stderr.is_empty());
        let config: Value = serde_json::from_slice(&generated.stdout).unwrap();
        let entry = &config["mcpServers"]["spanpaw"];
        let path = Path::new(entry["command"].as_str().unwrap());
        assert!(path.is_absolute());
        let args = entry["args"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| a.as_str().unwrap())
            .collect::<Vec<_>>();
        assert!(Path::new(args[2]).is_absolute());
        let other = workspace();
        let mut server = Command::new(path)
            .args(args)
            .current_dir(other.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        {
            let mut input = server.stdin.take().unwrap();
            writeln!(input, "{}", modern(1, "tools/list", json!({}))).unwrap();
            writeln!(
                input,
                "{}",
                modern(
                    2,
                    "tools/call",
                    json!({"name":"io_read","arguments":{"resource":"test.txt"}})
                )
            )
            .unwrap();
        }
        let response = server.wait_with_output().unwrap();
        assert!(response.status.success());
        let values: Vec<Value> = String::from_utf8(response.stdout)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(values.len(), 2);
        let tools = values[0]["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.iter().any(|t| t["name"] == "io_write"), write);
        assert_eq!(
            values[1]["result"]["structuredContent"]["items"][0]["value"],
            "OK"
        );
    }
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 1);
    assert_eq!(fs::read_dir(read.join("out")).unwrap().count(), 0);
}

#[test]
fn printed_config_does_not_bypass_root_validation() {
    let root = workspace();
    for args in [
        vec!["mcp", "--print-config"],
        vec!["mcp", "--print-config", "--root", "missing"],
        vec!["mcp", "--root", ".", "--print-config", "--write-root", ".."],
    ] {
        let out = common::cmd(root.path(), &args).output().unwrap();
        assert!(!out.status.success());
        assert!(out.stdout.is_empty(), "{out:?}");
    }
}

fn with_options(root: &Path, options: &[&str], frames: &[Value]) -> Vec<Value> {
    let mut args = vec!["mcp", "--root", "."];
    args.extend(options);
    let wire = frames.iter().map(|v| format!("{v}\n")).collect::<String>();
    let out = pipe(root, &args, wire.as_bytes());
    assert!(out.status.success(), "{out:?}");
    assert!(out.stderr.is_empty(), "{out:?}");
    String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect()
}

#[test]
fn discover_exposes_the_relative_creation_root_without_leaking_host_paths() {
    let w = workspace();
    let r = w.path();
    fs::create_dir_all(r.join("shared/reports 结果")).unwrap();
    let frames = [
        modern(1, "server/discover", json!({})),
        modern(2, "tools/list", json!({})),
        modern(
            3,
            "tools/call",
            json!({"name":"io_inspect","arguments":{"resource":"."}}),
        ),
        json!({"jsonrpc":"2.0","id":4,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"tests","version":"1"}}}),
        modern(
            5,
            "tools/call",
            json!({"name":"io_write","arguments":{"resource":"shared/no.txt","text":"no"}}),
        ),
    ];
    let writable = "shared/reports 结果";
    let res = with_options(r, &["--write-root", writable], &frames);
    for i in [0, 3] {
        assert!(res[i]["result"]["instructions"]
            .as_str()
            .unwrap()
            .contains(writable));
    }
    let tool = res[1]["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "io_write")
        .unwrap();
    assert!(tool["description"].as_str().unwrap().contains(writable));
    assert_eq!(
        tool["inputSchema"]["properties"]["resource"]["examples"][0],
        "shared/reports 结果/result.bin"
    );
    assert_eq!(
        res[2]["result"]["structuredContent"]["write_root"],
        writable
    );
    assert!(!json!(res)
        .to_string()
        .contains(r.file_name().unwrap().to_str().unwrap()));
    assert_eq!(
        res[4]["result"]["structuredContent"]["error"]["code"],
        "ACCESS_DENIED"
    );
    assert!(!r.join("shared/no.txt").exists());

    let ro = with_options(r, &[], &frames);
    assert!(!json!(ro).to_string().contains(writable));
    assert!(ro[2]["result"]["structuredContent"]
        .get("write_root")
        .is_none());
    let root_write = with_options(r, &["--write-root", "."], &frames[..3]);
    assert_eq!(
        root_write[2]["result"]["structuredContent"]["write_root"],
        "."
    );
}

#[test]
fn mcp_restricted_tools_and_single_copy_results_are_opt_in_and_enforced() {
    let w = workspace();
    let r = w.path();
    fs::write(r.join("a.jsonl"), "{\"a\":false}\n").unwrap();
    fs::create_dir(r.join("out")).unwrap();
    let args =
        json!({"name":"io_query","arguments":{"resource":"a.jsonl","where":["a === false"]}});
    let frames = [
        modern(1, "tools/list", json!({})),
        modern(2, "tools/call", args.clone()),
        modern(
            3,
            "tools/call",
            json!({"name":"io_read","arguments":{"resource":"a.jsonl"}}),
        ),
        modern(
            4,
            "tools/call",
            json!({"name":"io_query","arguments":{"resource":"a.jsonl","where":["missing = 1"]}}),
        ),
        json!({"jsonrpc":"2.0","id":5,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"tests","version":"1"}}}),
        json!({"jsonrpc":"2.0","id":6,"method":"tools/call","params":args}),
        json!({"jsonrpc":"2.0","id":7,"method":"tools/list"}),
    ];
    let options = ["--tools", "query", "--structured-only"];
    let res = with_options(r, &options, &frames);
    let tools = &res[0]["result"]["tools"];
    assert_eq!(tools.as_array().unwrap().len(), 1);
    assert_eq!(tools[0]["name"], "io_query");
    assert_eq!(res[6]["result"]["tools"], *tools);
    assert_eq!(res[2]["error"]["code"], -32602);
    for i in [1, 3, 5] {
        assert_eq!(res[i]["result"]["content"], json!([]));
    }
    assert_eq!(res[3]["result"]["isError"], true);
    assert_eq!(
        res[3]["result"]["structuredContent"]["error"]["code"],
        "FIELD_NOT_FOUND"
    );
    assert_eq!(
        res[1]["result"]["structuredContent"]["items"][0]["value"],
        json!({"a":false})
    );
    assert_eq!(
        res[1]["result"]["structuredContent"],
        res[5]["result"]["structuredContent"]
    );

    let cfg = common::cmd(
        r,
        &[
            "mcp",
            "--root",
            ".",
            "--tools",
            "query,write",
            "--write-root",
            "out",
            "--structured-only",
            "--print-config",
        ],
    )
    .output()
    .unwrap();
    assert!(cfg.status.success());
    let cfg: Value = serde_json::from_slice(&cfg.stdout).unwrap();
    let args = &cfg["mcpServers"]["spanpaw"]["args"];
    for val in [
        "--tools",
        "query,write",
        "--write-root",
        "out",
        "--structured-only",
    ] {
        assert!(args.as_array().unwrap().contains(&json!(val)));
    }
    let ro = with_options(r, &["--tools", "io_query"], &frames[..2]);
    assert_eq!(ro[1]["result"]["content"].as_array().unwrap().len(), 1);
    assert_eq!(
        ro[1]["result"]["structuredContent"],
        res[1]["result"]["structuredContent"]
    );

    for extra in [
        vec!["--tools", "read,write"],
        vec!["--tools", "sample"],
        vec!["--tools", "read,query,"],
        vec!["--tools", "read,io_read"],
        vec!["--tools", "typo"],
        vec!["--write-root", "out", "--tools", "query"],
    ] {
        let mut args = vec!["mcp", "--root", ".", "--print-config"];
        args.extend(extra);
        let out = common::cmd(r, &args).output().unwrap();
        assert!(!out.status.success(), "{args:?}");
        assert!(out.stdout.is_empty(), "{args:?}");
    }
}

#[test]
fn printed_profiles_target_the_requested_clients_without_touching_config_files() {
    let w = workspace();
    let r = w.path();
    let path = r.join("输入 目录");
    fs::create_dir(&path).unwrap();
    fs::create_dir(path.join("out")).unwrap();
    let cmd_args = [
        "mcp",
        "--root",
        "输入 目录",
        "--print-config",
        "--tools",
        "query,write",
        "--write-root",
        "out",
        "--structured-only",
    ];
    let as_json = common::cmd(r, &cmd_args).output().unwrap();
    let standard: Value = serde_json::from_slice(&as_json.stdout).unwrap();
    let launch = &standard["mcpServers"]["spanpaw"];
    for profile in ["vscode", "codex", "claude"] {
        let output = common::cmd(r, &cmd_args)
            .args(["--client", profile])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        if profile == "codex" {
            let config = String::from_utf8(output.stdout).unwrap();
            let lines: Vec<_> = config.lines().collect();
            assert_eq!(lines.len(), 3);
            assert_eq!(lines[0], "[mcp_servers.spanpaw]");
            for (i, key) in [(1, "command"), (2, "args")] {
                let (name, rhs) = lines[i].split_once(" = ").unwrap();
                assert_eq!(name, key);
                assert_eq!(serde_json::from_str::<Value>(rhs).unwrap(), launch[key]);
            }
        } else {
            let config: Value = serde_json::from_slice(&output.stdout).unwrap();
            if profile == "vscode" {
                assert_eq!(config["servers"]["spanpaw"]["type"], "stdio");
                for key in ["command", "args"] {
                    assert_eq!(config["servers"]["spanpaw"][key], launch[key]);
                }
            } else {
                assert_eq!(config, standard);
            }
        }
    }
    assert_eq!(fs::read_dir(r).unwrap().count(), 1);
    assert_eq!(fs::read_dir(&path).unwrap().count(), 1);
    for extra in [
        vec!["--client", "codex"],
        vec!["--client", "unsupported", "--print-config"],
    ] {
        let mut args = vec!["mcp", "--root", "."];
        args.extend(extra);
        let result = pipe(r, &args, b"");
        assert!(!result.status.success());
    }
}

#[test]
fn tool_discovery_keeps_query_semantics_while_bounding_setup_overhead() {
    let w = workspace();
    let r = w.path();
    fs::create_dir(r.join("out")).unwrap();
    let enc = tiktoken_rs::o200k_base().unwrap();
    let listing = modern(1, "tools/list", json!({}));
    for (args, limit) in [
        (vec![], 2500),
        (vec!["--write-root", "out"], 3200),
        (vec!["--write-root", "out", "--allow-edit"], 4096),
        (vec!["--tools", "query"], 680),
    ] {
        let frames = with_options(r, &args, std::slice::from_ref(&listing));
        let wire = format!("{}\n", frames[0]);
        let count = enc.encode_ordinary(&wire).len();
        assert!(count <= limit, "{args:?}: {count} > {limit}");
        let tools = frames[0]["result"]["tools"].as_array().unwrap();
        let query = tools
            .iter()
            .find(|tool| tool["name"] == "io_query")
            .unwrap();
        let p = &query["inputSchema"]["properties"];
        assert!(p["where"]["description"].as_str().unwrap().contains("==="));
        assert!(p["pointers"]["description"]
            .as_str()
            .unwrap()
            .contains("/http/status"));
        assert!(p["max_tokens"]["description"]
            .as_str()
            .unwrap()
            .contains("o200k_base"));
        assert!(p["range"]["properties"].get("start").is_none());
        assert!(p["range"]["properties"]["first"].is_object());
        if let Some(write) = tools.iter().find(|t| t["name"] == "io_write") {
            let member = &write["inputSchema"]["properties"]["member"]["description"];
            assert!(member.as_str().unwrap_or_default().contains("Destination"));
        }
    }
    let help = String::from_utf8(pipe(r, &["write", "--help"], b"").stdout).unwrap();
    assert!(help
        .lines()
        .any(|line| line.contains("--member") && line.contains("Destination")));
}

#[test]
fn spanpaw_is_the_cli_and_mcp_server_name() {
    let w = workspace();
    let version = pipe(w.path(), &["--version"], b"");
    assert!(version.status.success());
    assert_eq!(
        String::from_utf8(version.stdout).unwrap().trim(),
        concat!("spanpaw ", env!("CARGO_PKG_VERSION"))
    );
    let help = String::from_utf8(pipe(w.path(), &["--help"], b"").stdout).unwrap();
    assert!(help.contains("SpanPaw |"));
    assert!(help
        .lines()
        .any(|line| line.contains("spanpaw") && line.contains(" inspect ")));
    let replies = exchange(w.path(), false, &[modern(1, "server/discover", json!({}))]);
    assert_eq!(
        replies[0]["result"]["_meta"]["io.modelcontextprotocol/serverInfo"]["name"],
        "spanpaw"
    );
}

#[test]
fn agent_help_is_a_short_executable_reference() {
    let dir = workspace();
    let root = dir.path();
    let out = common::cmd(root, &["help", "--agent"]).output().unwrap();
    assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
    let help = String::from_utf8(out.stdout).unwrap();
    let count = tiktoken_rs::o200k_base_singleton()
        .encode_ordinary(&help)
        .len();
    assert!((300..=500).contains(&count), "{count} tokens");
    for word in [
        "more",
        "partial",
        "--cursor",
        "--if-plan",
        "--max-tokens",
        "--replace",
        "--packed",
        "--verify",
        "--receipt-dir",
        "--from-search",
        "--idempotency-key",
    ] {
        assert!(help.contains(word), "missing {word}");
    }
    // Use the portable layout. Do not mask a broken template by duplicating
    // fixtures in the working directory or invoking each command elsewhere.
    let examples = root.join("examples");
    fs::create_dir_all(examples.join("brand")).unwrap();
    let bundled = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
    for file in [
        "build.log",
        "jobs.csv",
        "incident.pdf",
        "incident.docx",
        "incident.pptx",
        "traffic.xlsx",
        "new.conf",
        "old.conf",
        "incident.zip",
        "settings.json",
        "traffic.jsonl",
        "overlapping-counts.json",
        "verified-export.json",
        "brand/spanpaw-cover.png",
    ] {
        fs::copy(bundled.join(file), examples.join(file)).unwrap();
    }
    assert!(help.contains("spanpaw pipeline --file examples/verified-export.json"));
    let mut checked = 0;
    assert!(help.contains("help --agent query --where"));
    assert!(help.contains("help --agent mcp"));
    assert!(!help.contains("--contains=--count"));
    assert!(help.contains("read examples/incident.zip --cells Requests!C22"));
    assert!(help.contains("Write only with permission."));
    assert!(help.contains("read examples/settings.json --path /targets/0/name"));
    assert!(help.contains("query examples/settings.json --array /targets --count"));
    for args in help.lines().filter_map(|l| l.strip_prefix("spanpaw ")) {
        let parts: Vec<_> = args
            .split_ascii_whitespace()
            .map(|word| word.trim_matches('"'))
            .collect();
        let body = run(root, &parts);
        assert_ne!(body["state"], "error", "{args}");
        if parts.contains(&"examples/incident.zip") {
            assert_eq!(body["member"], "reports/traffic.xlsx");
            assert_eq!(body["sheet"], "Requests");
            assert_eq!(body["items"][0]["value"]["C"], 503);
        }
        if parts.contains(&"--path") {
            assert_eq!(body["items"][0]["value"], "desktop");
        }
        if parts.contains(&"--array") {
            assert_eq!(body["count"], 2);
            assert_eq!(body["exact"], true);
        }
        if parts.contains(&"--count-by") {
            assert_eq!(body["count"], 3);
            assert_eq!(body["distinct"], 3);
            assert_eq!(body["exact"], true);
        }
        if parts.contains(&"--glob") {
            assert_eq!(body["items"][0]["at"]["path"], "examples/build.log");
            assert_eq!(body["items"][0]["at"]["line"], 4);
            assert!(body["items"][0]["context"]["before"].is_array());
        }
        if parts[0] == "pipeline" && parts.contains(&"--dry-run") {
            assert_eq!(body["completed"], 2);
            assert_eq!(body["committed"], json!([]));
            assert!(body["plan"].is_string());
        } else if parts.contains(&"examples/overlapping-counts.json") {
            assert_eq!(body["completed"], 3);
            assert_eq!(body["committed"], json!([]));
            let counts = &body["results"];
            for (id, n) in [("failed", 6), ("recent", 2), ("web", 1)] {
                assert_eq!(counts[id]["count"], n);
                assert_eq!(counts[id]["exact"], true);
                assert_eq!(counts[id]["version"], counts["failed"]["version"]);
            }
        } else if parts[0] == "pipeline" {
            assert_eq!(body["results"]["verify"]["equal"], true);
            assert_eq!(body["results"]["export"]["matches"], 6);
            assert_eq!(fs::metadata(root.join("failed.jsonl")).unwrap().len(), 321);
        }
        if parts[0] == "edit" {
            assert_eq!(body["change_count"], 2);
            assert_eq!(body["committed"], false);
            assert!(body["plan"].is_string());
        }
        checked += 1;
    }
    assert_eq!(checked, 22);
    assert!(help
        .lines()
        .any(|l| l.starts_with("spanpaw search ") && l.matches("examples/").count() >= 2));
    assert!(!examples.join("failed.jsonl").exists());
    assert_eq!(
        fs::read(root.join("copy.log")).unwrap(),
        fs::read(examples.join("build.log")).unwrap()
    );
    for args in [&["help", "read"][..], &["--help"]] {
        let out = common::cmd(root, args).output().unwrap();
        assert!(out.status.success());
        assert!(String::from_utf8_lossy(&out.stdout).contains("Usage:"));
    }
    assert!(!common::cmd(root, &["help", "--agent", "extra"])
        .output()
        .unwrap()
        .status
        .success());
}

#[test]
fn discovery_guidance_matches_the_active_tools_and_their_grants() {
    let w = workspace();
    let r = w.path();
    fs::create_dir(r.join("out")).unwrap();
    for (args, can_batch, plans, granted) in [
        (vec![], true, false, false),
        (vec!["--tools", "query"], false, false, false),
        (vec!["--tools", "read,search,pipeline"], true, true, false),
        (
            vec!["--write-root", "out", "--allow-edit", "--tools", "write"],
            false,
            false,
            true,
        ),
        (
            vec![
                "--write-root",
                "out",
                "--tools",
                "query,diff,write,pipeline",
            ],
            false,
            true,
            true,
        ),
        (
            vec![
                "--write-root",
                "out",
                "--allow-edit",
                "--tools",
                "inspect,edit",
            ],
            true,
            false,
            true,
        ),
    ] {
        let frames = [
            modern(1, "server/discover", json!({})),
            json!({"jsonrpc":"2.0","id":2,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"tests","version":"1"}}}),
            modern(3, "tools/list", json!({})),
        ];
        let res = with_options(r, &args, &frames);
        let guide = res[0]["result"]["instructions"].as_str().unwrap();
        assert_eq!(guide, res[1]["result"]["instructions"].as_str().unwrap());
        assert_eq!(guide.contains("io_pipeline"), plans, "{args:?}: {guide}");
        assert_eq!(guide.contains("array"), can_batch, "{guide}");
        assert_eq!(guide.contains("\"out\""), granted, "{guide}");
        assert!(guide.contains("structuredContent"), "{guide}");
        let tools = res[2]["result"]["tools"].as_array().unwrap();
        let writes = tools
            .iter()
            .any(|t| t["name"] == "io_write" || t["name"] == "io_edit");
        assert_eq!(guide.contains("/http/status"), writes, "{guide}");
        let paged = tools
            .iter()
            .any(|t| t["inputSchema"]["properties"].get("cursor").is_some());
        for (key, term) in [
            ("strategy", "direct append"),
            ("since", "checkpoint"),
            ("member", "member"),
            ("no_header", "col1"),
            ("where", "outer spaces"),
            ("resource", "resource"),
        ] {
            let enabled = tools
                .iter()
                .any(|t| t["inputSchema"]["properties"].get(key).is_some());
            assert_eq!(guide.contains(term), enabled, "{args:?}: {term}: {guide}");
        }
        for term in ["partial", "cursor", "next"] {
            assert_eq!(guide.contains(term), paged, "{args:?}: {term}: {guide}");
        }
        for tool in tools {
            let name = tool["name"].as_str().unwrap();
            let props = &tool["inputSchema"]["properties"];
            if name == "io_pipeline" {
                assert!(tool["description"].as_str().unwrap().contains("return"));
                assert_eq!(tool["annotations"]["readOnlyHint"], !granted);
            } else if name == "io_edit" {
                assert!(tool["description"].as_str().unwrap().contains("dry_run"));
                assert!(tool["description"].as_str().unwrap().contains("if_plan"));
            } else if name == "io_write" && !args.contains(&"--allow-edit") {
                assert_eq!(props["mode"]["enum"], json!(["create"]));
                assert!(!tool["description"].as_str().unwrap().contains("replace"));
            }
        }
    }
}

#[test]
fn query_help_only_advertises_live_record_overrides() {
    let w = workspace();
    let list = exchange(w.path(), false, &[modern(1, "tools/list", json!({}))]);
    let tools = list[0]["result"]["tools"].as_array().unwrap();
    let schema = tools
        .iter()
        .find(|tool| tool["name"] == "io_query")
        .unwrap();
    let formats = schema["inputSchema"]["properties"]["as"]["enum"]
        .as_array()
        .unwrap();
    let help = String::from_utf8(pipe(w.path(), &["query", "--help"], b"").stdout).unwrap();
    let line = help
        .lines()
        .skip_while(|s| !s.contains("--as <"))
        .take(2)
        .collect::<String>();
    for (name, content) in [
        ("csv", "k,v\na,1\n"),
        ("tsv", "k\tv\na\t1\n"),
        ("jsonl", "{\"k\":\"a\",\"v\":1}\n"),
        ("json", "[{\"k\":\"a\",\"v\":1}]"),
    ] {
        assert!(
            formats.contains(&json!(name)) && line.contains(name),
            "{name}: {line}"
        );
        fs::write(w.path().join("data.dat"), content).unwrap();
        let body = run(w.path(), &["query", "data.dat", "--as", name, "--count"]);
        assert_eq!(body["count"], 1);
        assert_eq!(body["exact"], true);
    }
    for bad in ["text", "binary"] {
        assert!(
            !line.contains(bad) && !formats.contains(&json!(bad)),
            "{line}"
        );
    }
}

#[test]
fn range_and_flag_mistakes_show_an_applicable_correction() {
    let w = workspace();
    fs::write(w.path().join("a.txt"), "alpha\nbeta\n").unwrap();
    for (args, hint) in [
        (vec!["read", "a.txt", "--lines", "1:5"], "lines"),
        (vec!["read", "a.txt", "--lines", "0"], "1-3"),
        (vec!["read", "a.txt", "--bytes", "2-5"], "0:8"),
        (
            vec![
                "edit",
                "a.txt",
                "--lines",
                "0:1",
                "--text",
                "private",
                "--dry-run",
            ],
            "1-3",
        ),
        (vec!["read", "a.txt", "--limit", "private"], "--limit"),
        (
            vec!["read", "a.txt", "--max_tokens=private"],
            "--max-tokens",
        ),
        (
            vec!["query", "a.txt", "--contains", "private"],
            "search --contains",
        ),
        (vec!["read", "a.txt", "--where", "private"], "query --where"),
    ] {
        let reply = pipe(w.path(), &args, b"");
        assert_eq!(reply.status.code(), Some(2), "{args:?}");
        let v: Value = serde_json::from_slice(&reply.stdout).unwrap();
        let msg = v["error"]["message"].as_str().unwrap();
        assert!(msg.contains(hint) && !msg.contains("private"), "{msg}");
    }
    assert_eq!(fs::read(w.path().join("a.txt")).unwrap(), b"alpha\nbeta\n");
}

#[test]
fn mcp_corrections_use_wire_types_and_enabled_option_names_only() {
    let w = workspace();
    fs::write(w.path().join("a.csv"), "name,city\nA,X\n").unwrap();
    for (arg, hint) in [
        (json!({"max-tokens":128}), "max_tokens"),
        (json!({"--no-header":true}), "no_header"),
        (json!({"select":{"private":true}}), "array of strings"),
        (json!({"where":false}), "array"),
        (json!({"rows":1.5}), "integer"),
        (json!({"rows":"1:3"}), "1-3"),
        (json!({"limit":"12"}), "integer"),
        (json!({"packed":"true"}), "boolean"),
        (json!({"secret-private":true}), "io_query inputSchema"),
    ] {
        let mut args = arg;
        args["resource"] = "a.csv".into();
        let frame = modern(1, "tools/call", json!({"name":"io_query","arguments":args}));
        let reply = exchange(w.path(), false, &[frame]);
        let v = &reply[0]["result"]["structuredContent"];
        let msg = v["error"]["message"].as_str().unwrap();
        assert!(msg.contains(hint) && !msg.contains("private"), "{msg}");
    }
}

#[test]
fn invalid_options_point_to_the_right_reference_without_echoing_values() {
    let w = workspace();
    for (args, hint) in [
        (
            vec!["inspect", "jobs.csv", "--unknown"],
            "spanpaw help inspect",
        ),
        (
            vec!["--root", "read", "query", "rows.csv", "--column", "private"],
            "spanpaw help query",
        ),
        (
            vec!["--root=edit", "read", "log", "--oops", "private"],
            "spanpaw help read",
        ),
        (vec!["bogus", "edit"], "spanpaw help --agent"),
    ] {
        let reply = pipe(w.path(), &args, b"");
        assert_eq!(reply.status.code(), Some(2));
        let body: Value = serde_json::from_slice(&reply.stdout).unwrap();
        let message = body["error"]["message"].as_str().unwrap();
        assert!(
            message.contains(hint) && !message.contains("private"),
            "{message}"
        );
    }
    let capped = pipe(
        w.path(),
        &["inspect", "jobs.csv", "--unknown", "--max-bytes", "150"],
        b"",
    );
    assert!(capped.stdout.len() <= 150);
    let body: Value = serde_json::from_slice(&capped.stdout).unwrap();
    assert!(body["error"]["message"]
        .as_str()
        .unwrap()
        .contains("--unknown"));

    let reply = exchange(
        w.path(),
        false,
        &[modern(
            1,
            "tools/call",
            json!({"name":"io_inspect","arguments":{"resource":"jobs.csv","unknown":true}}),
        )],
    );
    let error = &reply[0]["result"]["structuredContent"]["error"];
    assert_eq!(error["code"], "INVALID_ARGUMENT");
    assert!(
        error["message"]
            .as_str()
            .unwrap()
            .contains("io_inspect inputSchema"),
        "{error}"
    );
}

#[path = "modern/first_use.rs"]
mod first_use;

#[test]
fn tool_schema_limits_search_ranges_and_write_rows_to_their_actual_scope() {
    let w = workspace();
    fs::create_dir(w.path().join("out")).unwrap();
    let replies = exchange(w.path(), true, &[modern(1, "tools/list", json!({}))]);
    let tools = replies[0]["result"]["tools"].as_array().unwrap();
    let field = |name: &str, key: &str| {
        tools.iter().find(|tool| tool["name"] == name).unwrap()["inputSchema"]["properties"][key]
            ["description"]
            .as_str()
            .unwrap_or("")
    };
    let range = field("io_search", "range");
    for view in ["lines", "records", "slides"] {
        assert!(range.contains(view), "{range:?}");
    }
    let rows = field("io_write", "rows");
    for kind in ["CSV", "TSV", "JSONL"] {
        assert!(rows.contains(kind), "{rows:?}");
    }
}
