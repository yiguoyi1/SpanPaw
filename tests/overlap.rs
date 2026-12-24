mod common;

use common::{cmd, pipe, workspace};
use serde_json::{json, Value};
use std::{collections::BTreeMap, fs};

fn call(id: Value, name: &str, args: Value) -> Value {
    json!({"jsonrpc":"2.0","id":id,"method":"tools/call",
        "params":{"name":name,"arguments":args}})
}

fn replies(output: &std::process::Output) -> BTreeMap<String, Value> {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stderr.is_empty());
    let mut seen = BTreeMap::new();
    for line in output
        .stdout
        .split(|&b| b == b'\n')
        .filter(|s| !s.is_empty())
    {
        let msg: Value = serde_json::from_slice(line).unwrap();
        assert_eq!(msg["jsonrpc"], "2.0");
        let id = msg["id"].to_string();
        assert!(seen.insert(id, msg).is_none(), "duplicate response id");
    }
    seen
}

#[test]
fn overlapping_requests_keep_ids_grants_and_handshake_at_arrival() {
    let dir = workspace();
    let root = dir.path();
    fs::write(root.join("log.txt"), "ERROR 45\r\nok\r\n".repeat(40_000)).unwrap();
    fs::write(root.join("small.txt"), "alpha-小\nbeta\n").unwrap();
    fs::write(root.join("large.txt"), "q 一\n".repeat(8_000)).unwrap();
    let expected = common::run(root, &["read", "small.txt", "--full"]);
    let mut frames = vec![
        call(
            json!(-2),
            "io_read",
            json!({"resource":"small.txt","full":true}),
        ),
        call(
            json!(-1),
            "io_search",
            json!({"resource":"log.txt","contains":"ERROR","count":true}),
        ),
        json!({"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-11-25"}}),
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
        json!({"jsonrpc":"2.0","id":"discover","method":"tools/list"}),
        call(
            json!("blocked"),
            "io_write",
            json!({"resource":"new.txt","text":"no"}),
        ),
        call(
            json!("step"),
            "io_pipeline",
            json!({"steps":[
            {"id":"new","op":"read","resource":"small.txt","lines":"1","return":"ref"},
            {"id":"write","op":"write","resource":"new.txt","from_ref":"new"}]}),
        ),
        call(
            json!("disabled"),
            "io_query",
            json!({"resource":"small.txt","count":true}),
        ),
        call(
            json!("path"),
            "io_read",
            json!({"resource":"../other","full":true}),
        ),
    ];
    for n in 0..20 {
        frames.push(call(json!(n*10+1),"io_pipeline",json!({"steps":[
            {"id":"hits","op":"search","resource":"log.txt","contains":"ERROR","count":true,"expect_count":40000}
        ]})));
        frames.push(call(
            json!(format!("{n}\"\n读")),
            "io_read",
            json!({"resource":"small.txt","full":true}),
        ));
        frames.push(call(
            json!(n * 10 + 3),
            "io_inspect",
            json!({"resource":"small.txt"}),
        ));
        frames.push(call(
            json!(n * 10 + 4),
            "io_read",
            json!({"resource":"large.txt","bytes":"0:15000","max_bytes":26000}),
        ));
        frames.push(call(
            json!(n * 10 + 5),
            "io_read",
            json!({"resource":"large.txt","lines":"1-3000","max_bytes":82000}),
        ));
        frames.push(call(
            json!(n * 10 + 6),
            "io_search",
            json!({"resource":"log.txt","contains":"ERROR","count":true}),
        ));
        let mut modern = call(
            json!(n * 10 + 7),
            "io_read",
            json!({"resource":"small.txt","lines":"1"}),
        );
        modern["params"]["_meta"] = json!({"io.modelcontextprotocol/protocolVersion":"2026-07-28",
                                       "io.modelcontextprotocol/clientCapabilities":{}});
        frames.push(modern);
        frames.push(call(
            json!(n * 10 + 8),
            "io_read",
            json!({"resource":"small.txt","lines":"1-2","packed":true,"compact":true}),
        ));
    }
    let wire = frames.iter().map(|v| format!("{v}\n")).collect::<String>();
    for structured in [false, true] {
        let mut opts = vec![
            "mcp",
            "--root",
            ".",
            "--tools",
            "inspect,read,search,pipeline",
        ];
        if structured {
            opts.push("--structured-only");
        }
        let before = replies(&pipe(root, &opts, wire.as_bytes()));
        opts.push("--parallel-reads");
        let after = replies(&pipe(root, &opts, wire.as_bytes()));
        assert_eq!(after.len(), frames.len() - 1);
        for (k, v) in before {
            assert_eq!(after[&k], v, "response id {k}");
        }
        for id in ["-2", "-1", "\"blocked\"", "\"disabled\""] {
            assert_eq!(after[id]["error"]["code"], -32602);
        }
        assert_eq!(after["\"step\""]["result"]["isError"], true);
        assert_eq!(after["\"path\""]["result"]["isError"], true);
        assert_eq!(
            after["1"]["result"]["structuredContent"]["results"]["hits"]["count"],
            40000
        );
        assert_eq!(after["7"]["result"]["resultType"], "complete");
        let id = json!("0\"\n读").to_string();
        assert_eq!(after[&id]["result"]["structuredContent"], expected);
        let packed = &after["8"]["result"]["structuredContent"];
        assert_eq!(packed["first_line"], 1);
        assert_eq!(packed["items"], json!(["alpha-小", "beta"]));
        assert!(!root.join("new.txt").exists());
    }
}

#[test]
fn read_overlap_is_an_explicit_read_only_profile_and_round_trips_configuration() {
    let dir = workspace();
    for flags in [
        vec!["--write-root", "."],
        vec!["--allow-edit", "--write-root", "."],
        vec!["--tools", "read,write"],
    ] {
        let mut args = vec!["mcp", "--root", ".", "--parallel-reads"];
        args.extend(flags);
        let result = pipe(dir.path(), &args, b"");
        assert_eq!(result.status.code(), Some(2));
    }
    let config = cmd(
        dir.path(),
        &[
            "mcp",
            "--root",
            ".",
            "--structured-only",
            "--parallel-reads",
            "--print-config",
            "--tools",
            "read,search",
        ],
    )
    .output()
    .unwrap();
    assert!(config.status.success());
    let config: Value = serde_json::from_slice(&config.stdout).unwrap();
    let args = config["mcpServers"]["spanpaw"]["args"].as_array().unwrap();
    assert!(args.contains(&json!("--parallel-reads")));
    assert!(args.contains(&json!("--structured-only")));
    assert!(!args.contains(&json!("--write-root")));
}

#[test]
fn a_failed_background_reply_exits_even_while_the_input_pipe_is_still_open() {
    use std::{
        io::{BufRead, BufReader, Write},
        process::Stdio,
        time::{Duration, Instant},
    };
    let dir = workspace();
    fs::write(dir.path().join("events.log"), b"INFO\nERROR\n").unwrap();
    let mut child = cmd(dir.path(), &["mcp", "--root", ".", "--parallel-reads"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap());
    let init = json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25"}});
    writeln!(input, "{init}").unwrap();
    let mut line = String::new();
    output.read_line(&mut line).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&line).unwrap()["id"], 1);
    drop(output);
    let request = call(
        json!(2),
        "io_search",
        json!({"resource":"events.log","contains":"ERROR","count":true}),
    );
    writeln!(input, "{request}").unwrap();
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            assert_eq!(status.code(), Some(5));
            break;
        }
        if Instant::now() >= until {
            let _ = child.kill();
            let _ = child.wait();
            panic!("stdout failed and stdin stayed open");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn bad_input_does_not_steal_the_next_request_or_relax_tool_checks() {
    let dir = workspace();
    fs::write(dir.path().join("a.txt"), b"record\n").unwrap();
    let frames = [
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25"}}),
        call(
            json!(2),
            "io_search",
            json!({"resource":"a.txt","contains":"record","count":true}),
        ),
        call(
            json!(3),
            "io_read",
            json!({"resource":"a.txt","bytes":"0:6"}),
        ),
        call(json!(4), "io_inspect", json!({"resource":"a.txt"})),
    ];
    let mut wire = format!("{}\n{}\n", frames[0], frames[1]);
    wire.push_str("{malformed\n");
    wire.push_str(&" ".repeat(1024 * 1024 + 1));
    wire.push('\n');
    wire.push_str(r#"{"jsonrpc":"2.0","id":99,"method":"tools/call","params":{"name":"io_pipeline","arguments":{"steps":[],"steps":[]}}}"#);
    wire.push_str(&format!("\n{}\n{}", frames[2], frames[3]));
    let raw = pipe(
        dir.path(),
        &[
            "mcp",
            "--root",
            ".",
            "--tools",
            "read,search,pipeline",
            "--parallel-reads",
        ],
        wire.as_bytes(),
    );
    assert!(raw.status.success());
    let replies: Vec<Value> = raw
        .stdout
        .split(|&b| b == b'\n')
        .filter(|line| !line.is_empty())
        .map(|line| serde_json::from_slice(line).unwrap())
        .collect();
    assert_eq!(replies.len(), 7);
    let mut errors: Vec<_> = replies
        .iter()
        .filter(|v| v["id"].is_null())
        .map(|v| v["error"]["code"].as_i64().unwrap())
        .collect();
    errors.sort_unstable();
    assert_eq!(errors, [-32700, -32600, -32600]);
    let reply = |id: i32| replies.iter().find(|v| v["id"] == id).unwrap();
    assert_eq!(reply(2)["result"]["structuredContent"]["count"], 1);
    assert_eq!(reply(3)["result"]["structuredContent"]["state"], "done");
    assert_eq!(reply(4)["error"]["code"], -32602);
}
