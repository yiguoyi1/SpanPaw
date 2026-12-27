mod common;
use common::*;
use serde_json::{json, Value};
use std::{fs, path::Path};

fn sample(root: &Path) {
    for d in ["src/sub", "src/scratch", "src/.shadow", "src/sub/other"] {
        fs::create_dir_all(root.join(d)).unwrap();
    }
    for f in [
        "src/a.rs",
        "src/b.txt",
        "src/scratch/c.rs",
        "src/.shadow/d.rs",
        "src/.hide.rs",
        "src/sub/gen.rs",
        "src/sub/real.rs",
        "src/sub/skip.rs",
        "src/sub/other/a.rs",
    ] {
        fs::write(
            root.join(f),
            "\u{feff}head\r\nneedle 1\r\nneedle 2 🦀\ntail",
        )
        .unwrap();
    }
    fs::write(
        root.join("src/.gitignore"),
        "scratch/\n**/gen.rs\nsub/*.rs\n",
    )
    .unwrap();
    fs::write(root.join("src/sub/.gitignore"), "!real.rs\n").unwrap();
    fs::write(root.join("src/sub/.ignore"), "other/\n").unwrap();
}

fn search<'a>(extra: &[&'a str]) -> Vec<&'a str> {
    let mut args = vec!["search", "src", "--contains", "needle", "--glob", "*.rs"];
    args.extend_from_slice(extra);
    args
}

#[test]
fn tree_lists_only_selected_sources_with_citable_versions_and_ranges() {
    let d = workspace();
    let r = d.path();
    sample(r);
    let caps = run(r, &["inspect", "src", "--capabilities"]);
    assert_eq!(caps["operations"]["search"]["glob"], true);
    let v = run(r, &search(&["--offsets"]));
    assert_eq!(v["state"], "done");
    assert_eq!(v["files"], 2);
    assert_eq!(v["items"].as_array().unwrap().len(), 4, "{v}");
    for (i, name) in ["src/a.rs", "src/sub/real.rs"].iter().enumerate() {
        let data = fs::read(r.join(name)).unwrap();
        let stamp = run(r, &["inspect", name]);
        for j in 0..2 {
            let it = &v["items"][2 * i + j];
            assert_eq!(it["at"]["path"], *name);
            assert_eq!(it["at"]["line"], 2 + j);
            assert_eq!(it["version"], stamp["version"]);
            let raw = &data[it["at"]["start"].as_u64().unwrap() as usize
                ..it["at"]["end"].as_u64().unwrap() as usize];
            assert_eq!(raw, ["needle 1\r\n", "needle 2 🦀\n"][j].as_bytes());
        }
    }
    let counts = run(r, &search(&["--count", "--compact"]));
    assert_eq!(counts["count"], 4);
    assert_eq!(counts["exact"], true);
    assert_eq!(counts["version"], v["version"]);
    let packed = run(r, &search(&["--locations", "--packed", "--compact"]));
    assert_eq!(packed["columns"], json!(["path", "line", "start", "end"]));
    assert_eq!(
        packed["items"],
        json!([
            ["src/a.rs", 2, 9, 19],
            ["src/a.rs", 3, 19, 33],
            ["src/sub/real.rs", 2, 9, 19],
            ["src/sub/real.rs", 3, 19, 33]
        ])
    );
    let row = run(r, &search(&["--packed", "--offsets", "--first"]));
    assert_eq!(
        row["columns"],
        json!(["path", "line", "start", "end", "value"])
    );
    assert_eq!(row["items"], json!([["src/a.rs", 2, 9, 19, "needle 1"]]));
    let one = run(
        r,
        &[
            "search",
            "src",
            "--contains",
            "needle",
            "-g",
            "sub/**/*.rs",
            "-C",
            "1",
            "--first",
        ],
    );
    assert_eq!(one["items"][0]["at"]["path"], "src/sub/real.rs");
    assert_eq!(one["items"][0]["context"]["after"], json!(["needle 2 🦀"]));
    assert_eq!(one["items"].as_array().unwrap().len(), 1);
}

#[test]
fn tree_context_pages_are_stable_across_files_and_reject_stale_cursors() {
    let d = workspace();
    let r = d.path();
    sample(r);
    let all = run(
        r,
        &search(&["--context", "1", "--snippet", "1", "--compact"]),
    );
    let args = search(&[
        "--context",
        "1",
        "--snippet",
        "1",
        "--compact",
        "--limit",
        "1",
    ]);
    let mut first = None;
    let mut prev = String::new();
    for i in 0..4 {
        let mut c = cmd(r, &args);
        if i != 0 {
            c.args(["--cursor", &prev]);
        }
        let v = decode(&c.output().unwrap(), 0);
        assert_eq!(v["items"], json!([all["items"][i]]));
        assert_eq!(v["items"][0]["value"], "needle ");
        assert_eq!(
            v["items"][0]["context"]["before"],
            if i % 2 == 0 {
                json!(["head"])
            } else {
                json!(["needle 1"])
            }
        );
        prev = v["next"].as_str().unwrap_or("").to_owned();
        if i == 0 {
            first = Some(prev.clone());
        }
        assert_eq!(prev.is_empty(), i == 3);
    }
    let token = first.unwrap();
    let again = || cmd(r, &args).args(["--cursor", &token]).output().unwrap();
    fs::write(r.join("src/scratch/c.rs"), "ignored change").unwrap();
    assert_eq!(decode(&again(), 0)["items"][0], all["items"][1]);
    fs::write(r.join("src/sub/real.rs"), "updated").unwrap();
    assert_eq!(decode(&again(), 4)["error"]["code"], "STALE_CURSOR");
    fs::write(r.join("src/sub/newfile.txt"), "needle").unwrap();
    let no = run(
        r,
        &[
            "search",
            "src",
            "--contains",
            "needle",
            "--glob",
            "*.py",
            "--count",
        ],
    );
    assert_eq!(no["count"], 0);
    assert_eq!(no["files"], 0);
    assert_eq!(no["exact"], true);
}

#[test]
fn tree_scan_caps_are_global_and_incompatible_modes_fail_loudly() {
    let d = workspace();
    let r = d.path();
    fs::create_dir(r.join("src")).unwrap();
    fs::write(r.join("src/a.rs"), "needle\n").unwrap();
    fs::write(r.join("src/b.rs"), "needle 2\n").unwrap();
    let v = decode(
        &cmd(r, &search(&["--max-scan-bytes", "7", "--count"]))
            .output()
            .unwrap(),
        5,
    );
    assert_eq!(v["state"], "partial");
    assert_eq!(v["count"], 1);
    assert_eq!(v["exact"], false);
    let full = run(r, &search(&["--max-scan-bytes", "16", "--count"]));
    assert_eq!(full["count"], 2);
    assert_eq!(full["exact"], true);
    for extra in [
        &["--reverse"][..],
        &["--lines", "2"],
        &["--view", "records"],
        &["--member", "f"],
        &["--as", "jsonl"],
        &["--ocr"],
    ] {
        let v = decode(&cmd(r, &search(extra)).output().unwrap(), 2);
        assert_eq!(v["error"]["code"], "INVALID_ARGUMENT");
    }
    for pat in [
        "",
        "../*.rs",
        "!*.rs",
        "/a.rs",
        "*.rs/",
        "bad\npattern",
        "#hidden",
        "[abc",
    ] {
        let out = cmd(r, &["search", "src", "--contains", "needle", "--glob", pat])
            .output()
            .unwrap();
        assert_eq!(
            decode(&out, 2)["error"]["code"],
            "INVALID_ARGUMENT",
            "{pat}"
        );
    }
    assert_eq!(
        decode(
            &cmd(
                r,
                &[
                    "search",
                    "src/a.rs",
                    "--contains",
                    "needle",
                    "--glob",
                    "*.rs"
                ]
            )
            .output()
            .unwrap(),
            2
        )["error"]["code"],
        "INVALID_ARGUMENT"
    );
    fs::write(r.join("src/b.rs"), b"needle\0").unwrap();
    let bad = cmd(r, &search(&["--count"])).output().unwrap();
    assert!(
        !bad.status.success(),
        "a binary match must not be silently skipped"
    );
}

#[test]
fn mcp_tree_uses_the_granted_root_and_never_projects_a_path_from_outside() {
    let d = workspace();
    let r = d.path();
    sample(r);
    fs::write(r.join("outside.rs"), "needle").unwrap();
    let calls = [
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"tests","version":"1"}}}),
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
        json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"io_search","arguments":{"resource":".","glob":"*.rs","contains":"needle","context":1}}}),
        json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"io_search","arguments":{"resource":"..","glob":"*.rs","contains":"needle"}}}),
    ];
    let frames = calls.iter().map(|v| format!("{v}\n")).collect::<String>();
    let out = pipe(
        r,
        &[
            "mcp",
            "--root",
            "src",
            "--tools",
            "search",
            "--structured-only",
        ],
        frames.as_bytes(),
    );
    let rsp = std::str::from_utf8(&out.stdout)
        .unwrap()
        .lines()
        .map(|s| serde_json::from_str::<Value>(s).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        rsp[1]["result"]["tools"][0]["inputSchema"]["properties"]["glob"]["type"],
        "string"
    );
    let page = &rsp[2]["result"]["structuredContent"];
    assert_eq!(page["files"], 2, "{}", rsp[2]);
    assert_eq!(page["items"][0]["at"]["path"], "a.rs");
    assert_eq!(page["items"][3]["at"]["path"], "sub/real.rs");
    assert_eq!(rsp[3]["result"]["isError"], true);
    assert!(!String::from_utf8(out.stdout)
        .unwrap()
        .contains("outside.rs"));
}

#[test]
fn many_sources_share_exact_results_and_stale_late_files_invalidate_the_first_page() {
    let d = workspace();
    let r = d.path();
    fs::create_dir(r.join("src")).unwrap();
    for i in 0..145 {
        fs::write(
            r.join(format!("src/{i:03}.rs")),
            if i % 10 == 0 {
                "x\nneedle\nneedle\n"
            } else {
                "none\n"
            },
        )
        .unwrap();
    }
    let all = run(r, &search(&["--packed"]));
    assert_eq!(all["items"].as_array().unwrap().len(), 30);
    assert_eq!(all["items"][28], json!(["src/140.rs", 2, "needle"]));
    for opts in [
        vec!["--count"],
        vec!["--count", "--max-scan-bytes", "100000"],
    ] {
        let counts = run(r, &search(&opts));
        assert_eq!(counts["count"], 30);
        assert_eq!(counts["exact"], true);
        assert_eq!(counts["version"], all["version"]);
    }
    let p = run(r, &search(&["--locations", "--limit", "1"]));
    let cursor = p["next"].as_str().unwrap();
    fs::write(r.join("src/144.rs"), "needle").unwrap();
    assert_eq!(
        decode(
            &cmd(
                r,
                &search(&["--locations", "--limit", "1", "--cursor", cursor])
            )
            .output()
            .unwrap(),
            4
        )["error"]["code"],
        "STALE_CURSOR"
    );
}

#[test]
fn ignore_files_cannot_be_partially_applied_under_a_scan_limit() {
    let d = workspace();
    let r = d.path();
    sample(r);
    for cap in ["1", "17", "45"] {
        let out = cmd(r, &search(&["--count", "--max-scan-bytes", cap]))
            .output()
            .unwrap();
        let v = decode(&out, 5);
        assert_ne!(v["exact"], true);
        assert!(!v.to_string().contains("scratch"));
    }
    fs::write(r.join("src/.ignore"), b"\xffhidden.rs").unwrap();
    assert_eq!(
        decode(&cmd(r, &search(&["--count"])).output().unwrap(), 3)["error"]["code"],
        "INVALID_DATA"
    );
}

#[cfg(windows)]
#[test]
fn inherited_ignore_rules_use_the_directory_entry_spelling() {
    let d = workspace();
    let r = d.path();
    fs::create_dir_all(r.join("app/child")).unwrap();
    fs::write(r.join("app/child/local.conf"), "needle\n").unwrap();
    fs::write(r.join("app/child/live.conf"), "needle\n").unwrap();
    fs::write(r.join("app/.ignore"), "child/local.conf\n").unwrap();
    for dir in ["app", "app/child", "app/CHILD", "APP/ChiLd"] {
        if !r.join(dir).exists() {
            continue; // Windows also supports case-sensitive directories.
        }
        let hit = run(r, &["search", dir, "-g", "*.conf", "-e", "needle"]);
        assert_eq!(hit["items"].as_array().unwrap().len(), 1, "{dir}: {hit}");
        assert_eq!(hit["items"][0]["at"]["path"], "app/child/live.conf");
    }
}

#[test]
fn inherited_ignore_filenames_follow_the_same_lookup_as_tree_walks() {
    for name in [".GITIGNORE", ".Ignore"] {
        let d = workspace();
        let r = d.path();
        fs::create_dir_all(r.join("app/child")).unwrap();
        fs::write(r.join("app/child/file.rs"), "needle\n").unwrap();
        fs::write(r.join("app").join(name), "*.rs\n").unwrap();
        let active = r.join("app").join(name.to_ascii_lowercase()).is_file();
        for dir in ["app", "app/child"] {
            let hit = run(r, &["search", dir, "-g", "*.rs", "-e", "needle", "--count"]);
            assert_eq!(hit["count"], u64::from(!active), "{name} {dir}: {hit}");
        }
    }
}

#[test]
fn parent_ignores_stop_at_the_authorized_root_and_nested_negations_work() {
    let d = workspace();
    let r = d.path();
    sample(r);
    fs::write(r.join(".gitignore"), "\u{feff}src/a.rs\nsrc/sub/*.rs\n").unwrap();
    let scoped = run(r, &search(&["--count"]));
    assert_eq!(scoped["count"], 2, "{scoped}");
    let granted = run(
        r,
        &[
            "--root",
            "src",
            "search",
            ".",
            "--contains",
            "needle",
            "--glob",
            "*.rs",
            "--count",
        ],
    );
    assert_eq!(granted["count"], 4, "{granted}");
    fs::write(r.join(".ignore"), "**/a.rs\n").unwrap();
    fs::write(r.join("src/.ignore"), "!a.rs\n").unwrap();
    assert_eq!(run(r, &search(&["--count"]))["count"], 4);
    let caps = run(r, &["inspect", "src", "--capabilities"]);
    assert_eq!(caps["packed_views"]["search"], json!(["lines"]));
}

#[test]
fn mixed_encodings_tree_fragments_reconstruct_the_path_location_and_single_file_version() {
    let d = workspace();
    let r = d.path();
    fs::create_dir(r.join("src")).unwrap();
    let s = format!("\u{feff}other\r\n{}needle🙂\r\n", "汉".repeat(210));
    let bytes = s
        .encode_utf16()
        .flat_map(u16::to_be_bytes)
        .collect::<Vec<_>>();
    fs::write(r.join("src/a.rs"), "a\n").unwrap();
    fs::write(r.join("src/数据.rs"), &bytes).unwrap();
    let complete = run(r, &search(&["--compact", "--offsets"]));
    let first = &complete["items"][0];
    assert_eq!(first["at"]["path"], "src/数据.rs");
    assert_eq!(first["at"]["start"], 16);
    let mut cursor = String::new();
    let mut recovered = String::new();
    for _ in 0..60 {
        let mut c = cmd(
            r,
            &search(&["--compact", "--offsets", "--max-bytes", "352"]),
        );
        if !cursor.is_empty() {
            c.args(["--cursor", &cursor]);
        }
        let o = c.output().unwrap();
        assert!(o.stdout.len() <= 352);
        let v = decode(&o, 0);
        let f = &v["fragment"];
        assert_eq!(f["at"], first["at"]);
        assert_eq!(f["offset"], recovered.len());
        recovered.push_str(f["text"].as_str().unwrap());
        if v["state"] == "done" {
            break;
        }
        cursor = v["next"].as_str().unwrap().to_owned();
    }
    assert_eq!(&serde_json::from_str::<Value>(&recovered).unwrap(), first);
    let q = run(r, &search(&["--snippet", "1"]));
    let hit = &q["items"][0]["hit"];
    let expected = "needle"
        .encode_utf16()
        .flat_map(u16::to_be_bytes)
        .collect::<Vec<_>>();
    assert_eq!(
        &bytes[hit["start"].as_u64().unwrap() as usize..hit["end"].as_u64().unwrap() as usize],
        expected
    );
}

#[test]
fn short_tree_lookup_is_literal_and_returns_the_same_hits_as_long_options() {
    let d = workspace();
    let root = d.path();
    fs::create_dir(root.join("src")).unwrap();
    fs::write(root.join("src/body.rs"), "a.b\na+b\naxb\n").unwrap();
    let r = run(
        root,
        &["search", "src", "-g", "*.rs", "-e", "a.b", "-C", "1"],
    );
    let normal = run(
        root,
        &[
            "search",
            "src",
            "--glob",
            "*.rs",
            "--contains",
            "a.b",
            "--context",
            "1",
        ],
    );
    assert_eq!(r, normal);
    assert_eq!(r["items"].as_array().unwrap().len(), 1);
    assert_eq!(r["items"][0]["at"]["line"], 1);
    assert_eq!(r["items"][0]["context"]["after"], json!(["a+b"]));
}

#[test]
fn deferred_versions_and_eager_probes_produce_identical_pages_and_stale_earlier_files() {
    let d = workspace();
    let root = d.path();
    fs::create_dir(root.join("src")).unwrap();
    for i in 0..211 {
        let line = if i == 11 || i >= 200 { "needle" } else { "no" };
        fs::write(
            root.join(format!("src/{i:03}.rs")),
            format!("前文\r\n{line} {i}\r\n后文"),
        )
        .unwrap();
    }
    for opts in [
        vec!["--compact", "--offsets", "--max-tokens", "210"],
        vec!["--locations", "--packed", "--max-bytes", "420"],
        vec!["--context", "1", "--max-bytes", "600"],
    ] {
        let mut args = search(&opts);
        args.extend(["--limit", "1"]);
        let page = run(root, &args);
        assert_eq!(page["state"], "more", "{page}");
        let mut capped = args.clone();
        capped.extend(["--max-scan-bytes", "100000"]);
        assert_eq!(page, run(root, &capped));
        let cursor = page["next"].as_str().unwrap();
        args.extend(["--cursor", cursor]);
        let next = run(root, &args);
        assert_eq!(next["version"], page["version"]);
        let item = &next["items"][0];
        let path = if item.is_array() {
            &item[0]
        } else {
            &item["at"]["path"]
        };
        assert_eq!(path, "src/200.rs");
        // An earlier nonmatching input is still part of the cursor binding.
        fs::write(root.join("src/000.rs"), format!("changed {}", opts[0])).unwrap();
        let bad = decode(&cmd(root, &args).output().unwrap(), 4);
        assert_eq!(bad["error"]["code"], "STALE_CURSOR");
    }
}

#[test]
fn page_resume_after_several_handle_batches_keeps_file_and_context_together() {
    let d = workspace();
    let root = d.path();
    fs::create_dir(root.join("src")).unwrap();
    let expected = [95, 96, 127, 128, 193, 255, 256];
    for i in 0..257 {
        let text = if expected.contains(&i) {
            format!("before{i}\nneedle{i}\nafter{i}\n")
        } else {
            "another\n".into()
        };
        fs::write(root.join(format!("src/{i:03}.rs")), text).unwrap();
    }
    let mut cursor = None::<String>;
    let mut hits = Vec::new();
    let mut ver = None;
    for _ in expected {
        let mut args = search(&["--limit", "1", "--context", "1", "--compact"]);
        if let Some(c) = &cursor {
            args.extend(["--cursor", c])
        }
        let page = run(root, &args);
        assert_eq!(page["files"], 257);
        assert_eq!(*ver.get_or_insert(page["version"].clone()), page["version"]);
        assert_eq!(page["items"].as_array().unwrap().len(), 1);
        hits.push(page["items"][0].clone());
        cursor = page["next"].as_str().map(str::to_string);
        if cursor.is_none() {
            break;
        }
    }
    assert!(cursor.is_none());
    assert_eq!(hits.len(), expected.len());
    for (i, hit) in expected.into_iter().zip(hits) {
        assert_eq!(hit["at"]["path"], format!("src/{i:03}.rs"));
        assert_eq!(hit["at"]["line"], 2);
        assert_eq!(hit["context"]["before"][0], format!("before{i}"));
        assert_eq!(hit["context"]["after"][0], format!("after{i}"));
    }
}

#[test]
fn recovery_hint_names_the_invalid_tree_file_without_reinterpreting_others() {
    let d = workspace();
    let p = d.path();
    fs::create_dir(p.join("cfg")).unwrap();
    fs::write(p.join("cfg/a.ini"), "title=sample\nname=café\n").unwrap();
    fs::write(
        p.join("cfg/b.ini"),
        b"title=sample\nname=\xbc\xf2\xcc\xe5\n",
    )
    .unwrap();
    let args = ["search", "cfg", "-g", "*.ini", "-e", "café"];
    let error = |flags: &[&str]| {
        let out = cmd(p, &[&args[..], flags].concat()).output().unwrap();
        let err = decode(&out, 3)["error"].clone();
        assert_eq!(err["code"], "INVALID_DATA");
        err
    };
    for options in [
        &[][..],
        &["--count"],
        &["--count", "--max-scan-bytes", "4096"],
        &["--context", "1"],
    ] {
        let err = error(options);
        assert_eq!(err["path"], "cfg/b.ini", "{err}");
        assert!(err["message"].as_str().unwrap().contains("separately"));
    }
    let tiny = error(&["--max-bytes", "190"]);
    assert!(tiny.get("path").is_none());
    assert_eq!(
        run(p, &["search", "cfg/a.ini", "-e", "café", "--count"])["count"],
        1
    );
}
