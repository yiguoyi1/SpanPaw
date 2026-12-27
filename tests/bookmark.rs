mod common;
use common::*;
use serde_json::{json, Value};
use std::{fs, path::Path};

fn error(root: &Path, args: &[&str], code: i32) -> String {
    decode(&cmd(root, args).output().unwrap(), code)["error"]["code"]
        .as_str()
        .unwrap()
        .into()
}

#[test]
fn explicit_bookmarks_replay_exact_selections_with_no_source_values() {
    let w = workspace();
    let root = w.path();
    let events = (1..=7)
        .map(|i| {
            format!(
                "{}\n",
                json!({"id":i,"payload":"omitted-private-data","request":{"bad":i%2==1}})
            )
        })
        .collect::<String>();
    fs::write(root.join("e.jsonl"), &events).unwrap();
    let query = [
        "query",
        "e.jsonl",
        "--pointers",
        "--where",
        "/request/bad === true",
        "--select",
        "id",
        "--compact",
        "--offsets",
        "--limit",
        "1",
        "--max-tokens",
        "120",
    ];
    let first = run(root, &query);
    assert_eq!(fs::read_dir(root).unwrap().count(), 1);
    let mut start = query.to_vec();
    start.extend(["--save-next", "second.spanpaw"]);
    let saved = run(root, &start);
    assert_eq!(saved, first);
    assert_eq!(saved["items"][0]["value"]["id"], 1);
    let bytes = fs::read_to_string(root.join("second.spanpaw")).unwrap();
    assert!(!bytes.contains("omitted-private-data"));
    assert!(!bytes.contains("second.spanpaw"));
    assert!(!bytes.contains(root.file_name().unwrap().to_str().unwrap()));
    let bookmark: Value = serde_json::from_str(&bytes).unwrap();
    assert_eq!(bookmark["args"]["cursor"], saved["next"]);
    let second = run(
        root,
        &[
            "next",
            "second.spanpaw",
            "--limit",
            "2",
            "--max-tokens",
            "200",
            "--save-next",
            "third.spanpaw",
        ],
    );
    assert_eq!(second["items"][0]["value"]["id"], 3);
    assert_eq!(second["items"][1]["value"]["id"], 5);
    assert_eq!(second["version"], saved["version"]);
    assert_eq!(second["state"], "more");
    let last = run(
        root,
        &["next", "third.spanpaw", "--save-next", "not-needed"],
    );
    assert_eq!(last["items"][0]["value"]["id"], 7);
    assert_eq!(last["items"].as_array().unwrap().len(), 1);
    assert_eq!(last["state"], "done");
    assert!(!root.join("not-needed").exists());
    assert_eq!(error(root, &start, 4), "EXISTS");
    assert_eq!(
        fs::read_to_string(root.join("second.spanpaw")).unwrap(),
        bytes
    );
    fs::write(root.join("e.jsonl"), events + "{}\n").unwrap();
    assert_eq!(
        error(root, &["next", "second.spanpaw", "--save-next", "stale"], 4),
        "STALE_CURSOR"
    );
    assert!(!root.join("stale").exists());
}

#[test]
fn bookmark_round_trips_without_destination_format_conversion() {
    let d = workspace();
    let root = d.path();
    fs::write(root.join("story.log"), "morning\n午后\n").unwrap();
    for suffix in [
        "spanpaw", "json.gz", "xlsx", "docx", "pptx", "pdf", "zip", "jpg",
    ] {
        let name = format!("page.{suffix}");
        let args = ["read", "story.log", "--limit", "1", "--save-next", &name];
        assert_eq!(run(root, &args)["state"], "more");
        let next = run(root, &["next", &name]);
        assert_eq!(next["items"][0]["value"], "午后", "{name}: {next}");
        assert_eq!(error(root, &args, 4), "EXISTS");
    }
}

#[test]
fn untrusted_page_files_cannot_enable_writes_streams_or_root_changes() {
    let w = workspace();
    let r = w.path();
    fs::create_dir(r.join("data")).unwrap();
    fs::write(r.join("data/input"), "test\nok\n").unwrap();
    let args = [
        "--root",
        "data",
        "read",
        "input",
        "--lines",
        "1-2",
        "--limit",
        "1",
        "--save-next",
        "next.spanpaw",
    ];
    run(r, &args);
    assert_eq!(
        run(r, &["next", "next.spanpaw", "--root", "data"])["items"][0]["value"],
        "ok"
    );
    let saved: Value =
        serde_json::from_slice(&fs::read(r.join("data/next.spanpaw")).unwrap()).unwrap();
    for (key, val) in [
        ("op", json!("write")),
        ("op", json!("inspect")),
        ("args", json!({"resource":"input"})),
        ("root", json!("..")),
        ("args", json!({"resource":"-","cursor":"ignored"})),
        (
            "args",
            json!({"resource":"input","cursor":saved["args"]["cursor"],"save_next":"copied"}),
        ),
    ] {
        let mut altered = saved.clone();
        altered[key] = val;
        fs::write(r.join("data/altered"), altered.to_string()).unwrap();
        let out = pipe(r, &["next", "altered", "--root", "data"], b"no\n");
        assert!(!out.status.success(), "{altered}");
        assert!(!r.join("data/copied").exists());
    }
    let mut invalid = args;
    *invalid.last_mut().unwrap() = "../denied";
    assert_eq!(error(r, &invalid, 3), "ACCESS_DENIED");
    assert!(!r.join("denied").exists());
    assert_eq!(
        error(r, &["next", "../secret", "--root", "data"], 3),
        "ACCESS_DENIED"
    );
    assert_eq!(error(r, &["next", "-"], 2), "INVALID_ARGUMENT");
    fs::write(r.join("bad"), "not JSON").unwrap();
    assert_eq!(error(r, &["next", "bad"], 2), "INVALID_ARGUMENT");
    fs::write(r.join("large"), "x".repeat(70_000)).unwrap();
    assert_eq!(error(r, &["next", "large"], 3), "INPUT_LIMIT");
    assert_eq!(
        error(
            r,
            &["read", "data", "--limit", "1", "--save-next", "data/inside"],
            2
        ),
        "INVALID_ARGUMENT"
    );
    assert!(!r.join("data/inside").exists());
    assert_eq!(
        error(
            r,
            &["read", "data/input", "--limit", "1", "--save-next", "-"],
            2
        ),
        "INVALID_ARGUMENT"
    );
    let no_stream = decode(
        &pipe(r, &["read", "-", "--save-next", "sidecar"], b"a\nb\n"),
        2,
    );
    assert_eq!(no_stream["error"]["code"], "INVALID_ARGUMENT");
    assert!(!r.join("sidecar").exists());
}

#[test]
fn next_preserves_fragments_and_partial_scans_never_publish_a_bookmark() {
    let w = workspace();
    let r = w.path();
    let line = "sensitive 😀".repeat(100);
    fs::write(r.join("job.log"), format!("{line}\nnext line\n")).unwrap();
    let page = run(
        r,
        &[
            "read",
            "job.log",
            "--limit",
            "1",
            "--max-bytes",
            "350",
            "--compact",
            "--save-next",
            "frag",
        ],
    );
    let chunk = page["fragment"]["text"].as_str().unwrap();
    let more = run(r, &["next", "frag", "--max-bytes", "4096"]);
    assert_eq!(more["fragment"]["offset"], chunk.len());
    let text = chunk.to_owned() + more["fragment"]["text"].as_str().unwrap();
    assert_eq!(serde_json::from_str::<Value>(&text).unwrap()["value"], line);
    let partial = decode(
        &cmd(
            r,
            &[
                "search",
                "job.log",
                "--contains",
                "missing",
                "--max-scan-bytes",
                "12",
                "--save-next",
                "partial",
            ],
        )
        .output()
        .unwrap(),
        5,
    );
    assert_eq!(partial["state"], "partial");
    assert!(!r.join("partial").exists());
}

#[test]
fn spanpaw_writes_a_new_bookmark_and_accepts_legacy_page_v1() {
    let w = workspace();
    let root = w.path();
    fs::write(root.join("lines.txt"), b"one\ntwo\nthree\n").unwrap();
    run(
        root,
        &[
            "read",
            "lines.txt",
            "--limit",
            "1",
            "--save-next",
            "next.spanpaw",
        ],
    );
    let mut page: Value =
        serde_json::from_slice(&fs::read(root.join("next.spanpaw")).unwrap()).unwrap();
    assert_eq!(page["spanpaw_page"], 1);
    assert!(page.get("agentio_page").is_none());
    let expected = run(root, &["next", "next.spanpaw"]);
    page["agentio_page"] = json!(1);
    fs::write(root.join("mixed"), page.to_string()).unwrap();
    assert_eq!(error(root, &["next", "mixed"], 2), "INVALID_ARGUMENT");
    page.as_object_mut().unwrap().remove("spanpaw_page");
    fs::write(root.join("old.aio"), page.to_string()).unwrap();
    assert_eq!(run(root, &["next", "old.aio"]), expected);
    page["agentio_page"] = json!(2);
    fs::write(root.join("unknown"), page.to_string()).unwrap();
    assert_eq!(error(root, &["next", "unknown"], 2), "INVALID_ARGUMENT");
}

#[test]
fn tree_bookmarks_cannot_change_the_search_they_resume() {
    let w = workspace();
    let d = w.path();
    fs::create_dir_all(d.join("src/lib")).unwrap();
    fs::write(d.join("src/lib/input.rs"), "hit 1\nhit 2\n").unwrap();
    for (glob, mark) in [
        ("*.rs", "src/lib/page.rs"),
        ("lib/*", "src/lib/page.spanpaw"),
        ("*.rs", "src/lib/.ignore"),
        ("*.rs", ".gitignore"),
        #[cfg(windows)]
        ("lib/*.rs", "SRC/LIB/page.rs"),
    ] {
        let args = [
            "search",
            "src",
            "-g",
            glob,
            "-e",
            "hit",
            "--limit",
            "1",
            "--save-next",
            mark,
        ];
        assert_eq!(error(d, &args, 2), "INVALID_ARGUMENT", "{mark}");
        assert!(!d.join(mark).exists());
    }
}

#[test]
fn tree_bookmarks_can_use_unselected_paths_and_next_checks_its_destination() {
    let w = workspace();
    let d = w.path();
    fs::create_dir_all(d.join("src/lib")).unwrap();
    fs::write(d.join("src/lib/data.rs"), "hit 1\nhit 2\nhit 3\n").unwrap();
    fs::write(d.join("src/lib/.ignore"), "ignored.rs\n").unwrap();
    for mark in [
        "src/p.spanpaw",
        "src/lib/p.spanpaw",
        "src/lib/ignored.rs",
        "src/lib/.p.rs",
        "outside.rs",
    ] {
        let r = run(
            d,
            &[
                "search",
                "src",
                "-g",
                "*.rs",
                "-e",
                "hit",
                "--limit",
                "1",
                "--save-next",
                mark,
            ],
        );
        assert_eq!(r["state"], "more");
        let next = run(d, &["next", mark]);
        assert_eq!(next["items"][0]["at"]["line"], 2, "{mark}");
        assert_eq!(next["version"], r["version"]);
    }
    assert_eq!(
        error(
            d,
            &["next", "outside.rs", "--save-next", "src/lib/bad.rs"],
            2
        ),
        "INVALID_ARGUMENT"
    );
    assert!(!d.join("src/lib/bad.rs").exists());
}
