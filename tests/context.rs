mod common;
use common::*;
use serde_json::{json, Value};
use std::fs;

fn encode(s: &str, code: u8) -> Vec<u8> {
    match code {
        1 => s.encode_utf16().flat_map(u16::to_le_bytes).collect(),
        2 => s.encode_utf16().flat_map(u16::to_be_bytes).collect(),
        _ => s.as_bytes().to_vec(),
    }
}

#[test]
fn first_and_latest_context_use_source_order_and_raw_file_positions() {
    let w = workspace();
    let r = w.path();
    let lines = [
        "\u{feff}head\r\n",
        "中文 ERROR 01\n",
        "\n",
        "next\r\n",
        "before\n",
        "中文😀 ERROR 02\r\n",
        "尾行",
    ];
    for enc in 0..3 {
        let data = encode(&lines.concat(), enc);
        fs::write(r.join("app.log"), &data).unwrap();
        for (rev, range, saved) in [(false, 0..4, "first"), (true, 3..7, "last")] {
            let mut args = vec![
                "search",
                "app.log",
                "--contains",
                "ERROR",
                "--context",
                "2",
                "--first",
                "--compact",
            ];
            if rev {
                args.push("--reverse");
            }
            let page = run(r, &args);
            let item = &page["items"][0];
            let block = &item["context"];
            assert_eq!(page["state"], "done");
            assert_eq!(
                block["before"],
                if rev {
                    json!(["next", "before"])
                } else {
                    json!(["head"])
                }
            );
            assert_eq!(
                block["after"],
                if rev {
                    json!(["尾行"])
                } else {
                    json!(["", "next"])
                }
            );
            let key = if rev { "from_end" } else { "line" };
            assert_eq!(item["at"][key], 2);
            let line = if rev { 5 } else { 1 };
            assert_eq!(item["value"], lines[line].trim_end());
            for (pos, expected) in [
                (block, lines[range].concat()),
                (&item["at"], lines[line].to_string()),
                (&item["hit"], "ERROR".to_owned()),
            ] {
                let start = pos["start"].as_u64().unwrap() as usize;
                let end = pos["end"].as_u64().unwrap() as usize;
                assert_eq!(&data[start..end], encode(&expected, enc));
            }
            let name = format!("{saved}-{enc}.log");
            let span = format!("{}:{}", block["start"], block["end"]);
            run(
                r,
                &[
                    "write",
                    &name,
                    "--from",
                    "app.log",
                    "--bytes",
                    &span,
                    "--if-source-version",
                    page["version"].as_str().unwrap(),
                ],
            );
            let first = if rev { 3 } else { 0 };
            assert_eq!(
                fs::read(r.join(name)).unwrap(),
                encode(&lines[first..first + 4].concat(), enc)
            );
        }
    }
}

#[test]
fn context_fragments_can_resume_either_direction_and_allow_short_center_text() {
    let w = workspace();
    let r = w.path();
    let prefix = "a".repeat(580);
    let suffix = "测".repeat(110);
    let data = format!("prefix\n{prefix}\na long needle here!\r\n{suffix}\nz\n");
    fs::write(r.join("log"), data.as_bytes()).unwrap();
    for rev in [false, true] {
        let mut args = vec![
            "search",
            "log",
            "--contains",
            "needle",
            "--context",
            "1",
            "--first",
            "--snippet",
            "2",
            "--compact",
        ];
        if rev {
            args.push("--reverse");
        }
        let all = run(r, &args);
        let item = &all["items"][0];
        assert_eq!(item["value"], "g needle h");
        assert_eq!(item["truncated"], true);
        assert_eq!(item["context"]["before"], json!([prefix]));
        assert_eq!(item["context"]["after"], json!([suffix]));
        let mut result = String::new();
        let mut token = String::new();
        for _ in 0..40 {
            let mut c = cmd(r, &args);
            c.args(["--max-bytes", "370"]);
            if !token.is_empty() {
                c.args(["--cursor", &token]);
            }
            let output = c.output().unwrap();
            let page = decode(&output, 0);
            assert!(output.stdout.len() <= 370);
            assert_eq!(page["fragment"]["at"], item["at"]);
            assert_eq!(page["fragment"]["offset"], result.len());
            result.push_str(page["fragment"]["text"].as_str().unwrap());
            if page["state"] == "done" {
                break;
            }
            token = page["next"].as_str().unwrap().to_owned();
        }
        assert_eq!(serde_json::from_str::<Value>(&result).unwrap(), *item);
    }
}

#[test]
fn context_honors_scan_caps_and_rejects_incompatible_or_unbounded_requests() {
    let w = workspace();
    let r = w.path();
    let source = format!("{}start\nERROR\nfinal\n", "old\n".repeat(45000));
    fs::write(r.join("file"), source.as_bytes()).unwrap();
    let args = [
        "search",
        "file",
        "--contains",
        "ERROR",
        "--first",
        "--reverse",
        "--context",
        "1",
    ];
    let limited = decode(
        &cmd(r, &args)
            .args(["--max-scan-bytes", "64"])
            .output()
            .unwrap(),
        0,
    );
    assert_eq!(limited["items"][0]["context"]["before"], json!(["start"]));
    let partial = decode(
        &cmd(r, &args)
            .args(["--max-scan-bytes", "18"])
            .output()
            .unwrap(),
        5,
    );
    assert_eq!(partial["state"], "partial");
    assert_eq!(partial["items"], json!([]));
    let empty = run(
        r,
        &[
            "search",
            "file",
            "--contains",
            "absent",
            "--first",
            "--context",
            "2",
        ],
    );
    assert_eq!(empty["items"], json!([]));
    let base = ["search", "file", "--contains", "ERROR"];
    for opts in [
        vec!["--context", "2", "--count"],
        vec!["--first", "--context", "0"],
        vec!["--first", "--context", "51"],
        vec!["--first", "--context", "1", "--rows", "1"],
        vec!["--first", "--context", "1", "--lines", "3-8"],
        vec!["--first", "--context", "1", "--locations"],
    ] {
        let p = cmd(r, &base).args(opts).output().unwrap();
        assert_eq!(decode(&p, 2)["error"]["code"], "INVALID_ARGUMENT");
    }
    let pipe = pipe(
        r,
        &[
            "search",
            "-",
            "--contains",
            "ERROR",
            "--first",
            "--context",
            "1",
        ],
        b"ERROR\n",
    );
    assert_eq!(decode(&pipe, 2)["error"]["code"], "INVALID_ARGUMENT");
}

#[test]
fn large_neighbors_are_bounded_and_evicted_without_silently_clipping_a_block() {
    let w = workspace();
    let r = w.path();
    let large = "a".repeat(4 * 1024 * 1024 + 48);
    let mut log = format!("{large}\n{large}\nERROR\n");
    fs::write(r.join("file"), &log).unwrap();
    let args = [
        "search",
        "file",
        "--contains",
        "ERROR",
        "--first",
        "--context",
        "2",
        "--compact",
    ];
    let over = decode(&cmd(r, &args).output().unwrap(), 3);
    assert_eq!(over["error"]["code"], "INPUT_LIMIT");
    log.truncate(log.len() - 6);
    log.push_str("cleared\nok\nERROR\n");
    fs::write(r.join("file"), &log).unwrap();
    let page = run(r, &args);
    assert_eq!(
        page["items"][0]["context"]["before"],
        json!(["cleared", "ok"])
    );
    assert_eq!(page["items"][0]["context"]["after"], json!([]));
}

#[test]
fn top_level_help_points_to_packaged_files_and_runnable_examples() {
    let w = workspace();
    let r = w.path();
    let output = cmd(r, &["--help"]).output().unwrap();
    assert!(output.status.success());
    let help = String::from_utf8(output.stdout).unwrap();
    for word in [
        "--context",
        "--member",
        "--cells",
        "--slides",
        "--count-by",
        "--array",
        "--report-fields",
        "--save-next",
        "--print-config",
    ] {
        assert!(help.contains(word), "Missing {word} in CLI help");
    }
    fs::create_dir_all(r.join("examples/canary")).unwrap();
    let canary = ["routes.ini", "deploy.json", "workers.csv", "review.json"];
    for name in canary {
        let path = format!("examples/canary/{name}");
        fs::copy(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(&path),
            r.join(path),
        )
        .unwrap();
    }
    for name in [
        "build.log",
        "traffic.jsonl",
        "settings.json",
        "incident.pdf",
        "incident.docx",
        "incident.pptx",
        "incident.zip",
        "traffic.xlsx",
        "traffic.jsonl.gz",
        "jobs.csv",
        "gallery.jsonl",
        "old.conf",
        "new.conf",
        "overlapping-counts.json",
        "cross-format-counts.json",
        "verified-export.json",
    ] {
        let path = format!("examples/{name}");
        fs::copy(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(&path),
            r.join(path),
        )
        .unwrap();
    }
    // Portable users do not need to put the kit on PATH.
    let bin = if cfg!(windows) {
        "spanpaw.exe"
    } else {
        "spanpaw"
    };
    fs::copy(env!("CARGO_BIN_EXE_spanpaw"), r.join(bin)).unwrap();
    let check_examples = |help: &str, command: Option<&str>| {
        let examples: Vec<_> = help
            .lines()
            .filter_map(|s| s.trim_start().split_once(' '))
            .filter(|(program, _)| program.ends_with("spanpaw") || program.ends_with("spanpaw.exe"))
            .collect();
        assert!(
            examples.len() >= if command.is_some() { 1 } else { 12 },
            "Missing runnable example in {command:?}"
        );

        for (program, line) in examples {
            assert!(
                std::path::Path::new(program).starts_with("."),
                "Portable command would require PATH: {program} {line}"
            );
            let mut args = vec![];
            for (index, part) in line.split('"').enumerate() {
                if index % 2 == 1 {
                    args.push(part);
                } else {
                    args.extend(part.split_whitespace());
                }
            }
            if let Some(op) = command {
                let command_args = match args.as_slice() {
                    ["--root", dir, rest @ ..] => {
                        assert_eq!(*dir, "examples/canary", "unexpected example root");
                        assert!(rest.contains(&"--dry-run"), "rooted example must preview");
                        rest
                    }
                    rest => rest,
                };
                assert_eq!(command_args[0], op, "example on the wrong command");
                if matches!(op, "edit" | "write") {
                    assert!(args.contains(&"--dry-run"), "{args:?}");
                }
                if op == "mcp" {
                    assert!(args.contains(&"--print-config"), "{args:?}");
                }
            }
            let out = std::process::Command::new(r.join(program))
                .args(&args)
                .current_dir(r)
                .output()
                .unwrap();
            assert!(
                out.status.success() && out.stderr.is_empty(),
                "{args:?}: {out:?}"
            );
        }
    };
    check_examples(&help, None);
    for op in [
        "inspect", "sample", "read", "search", "query", "diff", "write", "edit", "next",
        "pipeline", "mcp",
    ] {
        let output = cmd(r, &["help", op]).output().unwrap();
        assert!(output.status.success() && output.stderr.is_empty(), "{op}");
        let sub = String::from_utf8(output.stdout).unwrap();
        check_examples(&sub, Some(op));
    }
    for name in canary {
        let path = format!("examples/canary/{name}");
        assert_eq!(
            fs::read(r.join(&path)).unwrap(),
            fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(path)).unwrap(),
            "help modified {name}"
        );
    }
    assert!(!r.join("review.xlsx").exists());
    assert!(!r.join("failed-copy.txt").exists());
    assert!(r.join("page2.spanpaw").is_file());
    assert_eq!(
        fs::read(r.join("failed.txt")).unwrap(),
        include_bytes!("../examples/failed.txt")
    );
}

#[test]
fn overlapping_context_pages_do_not_duplicate_or_skip_matching_neighbors() {
    let w = workspace();
    let root = w.path();
    let rows = ["hit 1", "hit 2", "hit 3", "其他", "hit 5", "last", "hit 7"];
    for code in 0..3 {
        let data = encode(&format!("\u{feff}{}", rows.join("\r\n")), code);
        fs::write(root.join("a"), &data).unwrap();
        for reverse in [false, true] {
            let mut args = vec![
                "search",
                "a",
                "--contains",
                "hit",
                "--context",
                "2",
                "--compact",
            ];
            if reverse {
                args.push("--reverse");
            }
            let all = run(root, &args);
            let mut ids = vec![0, 1, 2, 4, 6];
            if reverse {
                ids.reverse();
            }
            assert_eq!(all["items"].as_array().unwrap().len(), ids.len());
            let mut token = String::new();
            for (i, idx) in ids.into_iter().enumerate() {
                let mut page = cmd(root, &args);
                page.args(["--limit", "1"]);
                if !token.is_empty() {
                    page.args(["--cursor", &token]);
                }
                let out = decode(&page.output().unwrap(), 0);
                let it = &out["items"][0];
                assert_eq!(it, &all["items"][i], "{out}");
                assert_eq!(it["value"], rows[idx]);
                assert_eq!(
                    it["context"]["before"],
                    json!(rows[idx.saturating_sub(2)..idx])
                );
                assert_eq!(
                    it["context"]["after"],
                    json!(rows[idx + 1..(idx + 3).min(rows.len())])
                );
                assert_eq!(
                    &data[it["hit"]["start"].as_u64().unwrap() as usize
                        ..it["hit"]["end"].as_u64().unwrap() as usize],
                    encode("hit", code)
                );
                token = out["next"].as_str().unwrap_or("").to_owned();
                assert_eq!(token.is_empty(), i == 4);
            }
        }
    }
}

#[test]
fn adjacent_matches_can_each_fragment_and_scan_limits_do_not_invent_neighbors() {
    let w = workspace();
    let root = w.path();
    let s = format!("hit {}\nhit {}\nnext", "雪".repeat(101), "y".repeat(260));
    fs::write(root.join("f"), &s).unwrap();
    let args = [
        "search",
        "f",
        "--contains",
        "hit",
        "--context",
        "1",
        "--compact",
    ];
    let all = run(root, &args);
    let mut cursor = String::new();
    let mut result = String::new();
    let mut items = Vec::<Value>::new();
    for _ in 0..50 {
        let mut c = cmd(root, &args);
        c.args(["--max-bytes", "399"]);
        if !cursor.is_empty() {
            c.args(["--cursor", &cursor]);
        }
        let p = decode(&c.output().unwrap(), 0);
        let f = &p["fragment"];
        assert_eq!(f["offset"], result.len());
        result.push_str(f["text"].as_str().unwrap());
        if f["last"] == true {
            items.push(serde_json::from_str(&result).unwrap());
            result.clear();
        }
        if p["state"] == "done" {
            break;
        }
        cursor = p["next"].as_str().unwrap().to_owned();
    }
    assert_eq!(json!(items), all["items"]);
    let p = decode(
        &cmd(root, &args)
            .args(["--max-scan-bytes", &(s.len() - 2).to_string()])
            .output()
            .unwrap(),
        5,
    );
    assert_eq!(p["items"], json!([all["items"][0]]));
    assert_eq!(p["state"], "partial");
    assert_eq!(p["next"], Value::Null);
}
