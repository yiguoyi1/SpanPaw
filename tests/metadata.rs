mod common;
use common::*;
use serde_json::{json, Value};
use std::{fs, path::Path};

fn count(root: &Path, args: &[&str], n: u64) {
    let answer = run(root, args);
    assert_eq!(answer["count"], n, "{args:?}");
    assert_eq!(answer["exact"], true);
    assert_eq!(answer["items"], json!([]));
    assert_eq!(answer["state"], "done");
    assert!(answer["next"].is_null());
    assert!(!answer.to_string().contains("private"));
}

#[test]
fn counts_are_exact_for_whole_scans_and_lower_bounds_under_scan_limits() {
    let w = workspace();
    let r = w.path();
    fs::write(r.join("events.log"), "private HIT HIT\nnone\n".repeat(140)).unwrap();
    count(
        r,
        &[
            "search",
            "events.log",
            "--contains",
            "HIT",
            "--count",
            "--max-tokens",
            "90",
        ],
        140,
    );
    count(
        r,
        &[
            "search",
            "events.log",
            "--contains",
            "HIT",
            "--count",
            "--lines",
            "2-5",
            "--compact",
        ],
        2,
    );
    count(
        r,
        &["search", "events.log", "--contains", "absent", "--count"],
        0,
    );
    let limited = decode(
        &cmd(
            r,
            &[
                "search",
                "events.log",
                "--contains",
                "HIT",
                "--count",
                "--max-scan-bytes",
                "42",
            ],
        )
        .output()
        .unwrap(),
        5,
    );
    assert_eq!(limited["count"], 2);
    assert_eq!(limited["exact"], false);
    assert_eq!(limited["state"], "partial");
    assert!(limited["next"].is_null());
    let input = b"{\"id\":1}\n{\"id\":2}\n{\"id\":3}\n";
    let q = decode(
        &pipe(
            r,
            &[
                "query", "-", "--as", "jsonl", "--where", "id >= 2", "--count",
            ],
            input,
        ),
        0,
    );
    assert_eq!(q["count"], 2);
    let partial = decode(
        &pipe(
            r,
            &[
                "query",
                "-",
                "--as",
                "jsonl",
                "--where",
                "id >= 2",
                "--count",
                "--max-scan-bytes",
                "20",
            ],
            input,
        ),
        5,
    );
    assert_eq!(partial["count"], 1);
    assert_eq!(partial["exact"], false);
}

#[test]
fn locations_reveal_no_field_values_and_return_exact_byte_intervals() {
    let w = workspace();
    let r = w.path();
    let csv = b"id,state,notes\r\n1,ok,failed\r\n2,failed,\"private\r\nsecret\"\r\n3,failed,test";
    fs::write(r.join("log.csv"), csv).unwrap();
    count(
        r,
        &["query", "log.csv", "--count", "--where", "state = failed"],
        2,
    );
    count(
        r,
        &[
            "search",
            "log.csv",
            "--view",
            "records",
            "--contains",
            "failed",
            "--count",
        ],
        3,
    );
    let args = [
        "query",
        "log.csv",
        "--where",
        "state = failed",
        "--locations",
        "--limit",
        "1",
    ];
    let a = run(r, &args);
    assert_eq!(a["state"], "more");
    assert_eq!(a["items"], json!([{"at":{"row":2,"start":29,"end":57}}]));
    assert!(!a.to_string().contains("private"));
    let mut more = args.to_vec();
    more.extend(["--cursor", a["next"].as_str().unwrap()]);
    let b = run(r, &more);
    assert_eq!(b["state"], "done");
    assert_eq!(
        b["items"],
        json!([{"at":{"row":3,"start":57,"end":csv.len()}}])
    );
    let line = run(
        r,
        &[
            "search",
            "log.csv",
            "--contains",
            "secret",
            "--locations",
            "--first",
        ],
    );
    assert_eq!(
        line["items"],
        json!([{"at":{"line":4,"start":48,"end":57}}])
    );
    assert_eq!(line["first"], true);
    let payload = "{\"id\":1,\"x\":{\"ok\":false},\"note\":\"private😀\"}\r\n";
    let bytes: Vec<_> = std::iter::once(0xfeffu16)
        .chain(payload.encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect();
    fs::write(r.join("nested.jsonl"), &bytes).unwrap();
    let opts = [
        "query",
        "nested.jsonl",
        "--where",
        "/x/ok === false",
        "--pointers",
    ];
    let mut loc = opts.to_vec();
    loc.push("--locations");
    assert_eq!(
        run(r, &loc)["items"],
        json!([{"at":{"row":1,"start":0,"end":bytes.len()}}])
    );
    let mut n = opts.to_vec();
    n.push("--count");
    count(r, &n, 1);
}

#[test]
fn metadata_only_queries_still_validate_data_and_reject_ambiguous_options() {
    let w = workspace();
    let r = w.path();
    let path = r.join("events.jsonl");
    fs::write(&path, "{\"x\":1}\n{\"x\":1,\"a\":[}\n").unwrap();
    for opt in ["--count", "--locations"] {
        let bad = decode(
            &cmd(r, &["query", "events.jsonl", "--where", "x = 1", opt])
                .output()
                .unwrap(),
            3,
        );
        assert_eq!(bad["error"]["code"], "INVALID_DATA");
    }
    fs::write(&path, "{\"x\":1}\n{\"x\":\"1\"}\n{\"x\":1,\"x\":2}\n").unwrap();
    count(
        r,
        &["query", "events.jsonl", "--count", "--where", "x === 1"],
        1,
    );
    let e = decode(
        &cmd(
            r,
            &["query", "events.jsonl", "--count", "--where", "absent = 1"],
        )
        .output()
        .unwrap(),
        2,
    );
    assert_eq!(e["error"]["code"], "FIELD_NOT_FOUND");
    for flags in [
        vec!["--count", "--locations"],
        vec!["--count", "--first"],
        vec!["--count", "--offsets"],
        vec!["--count", "--limit", "1"],
        vec!["--count", "--save-next", "invalid"],
        vec!["--count", "--cursor", "invalid"],
        vec!["--count", "--select", "x"],
        vec!["--locations", "--select", "x"],
    ] {
        let mut args = vec!["query", "events.jsonl"];
        args.extend(flags);
        let err = decode(&cmd(r, &args).output().unwrap(), 2);
        assert_eq!(err["error"]["code"], "INVALID_ARGUMENT", "{args:?}");
    }
    assert!(!r.join("invalid").exists());
    let bad = decode(
        &pipe(r, &["query", "-", "--as", "jsonl", "--count"], b"1\n"),
        3,
    );
    assert_eq!(bad["error"]["code"], "INVALID_DATA");
    assert_eq!(bad["count"], Value::Null);
}

#[test]
fn counts_can_stop_before_a_header_or_the_first_decoded_character() {
    let w = workspace();
    let r = w.path();
    fs::write(r.join("rows.csv"), b"id,text\r\n1,foo\r\n").unwrap();
    for cap in ["0", "1", "4"] {
        let result = decode(
            &cmd(
                r,
                &["query", "rows.csv", "--count", "--max-scan-bytes", cap],
            )
            .output()
            .unwrap(),
            5,
        );
        assert_eq!(result["exact"], false);
        assert_eq!(result["count"], 0);
        assert_eq!(result["state"], "partial");
        assert!(result["version"].is_string());
    }
}
