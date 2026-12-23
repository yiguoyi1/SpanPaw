mod common;

use common::*;
use serde_json::{json, Value};
use std::{fs, path::Path};

fn query(path: &Path, clauses: &[&str]) -> Value {
    let mut args = vec!["query", "events.jsonl"];
    args.extend(clauses);
    run(path, &args)
}
fn selected_ids(path: &Path, condition: &str) -> Vec<String> {
    query(path, &["--where", condition, "--select", "id"])["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["value"]["id"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn pointers_preserve_literal_keys_and_support_arrays_and_overlapping_paths() {
    let w = workspace();
    let r = w.path();
    fs::write(r.join("events.jsonl"), concat!(
        "{\"id\":\"a\",\"http\":{\"status\":503},\"a/b\":[{\"~x\":null}],\"http.status\":200,\"/http/status\":201}\n",
        "{\"id\":\"b\",\"http.status\":500,\"http\":{\"status\":204},\"/http/status\":502}\n",
    )).unwrap();
    assert_eq!(selected_ids(r, "http.status >= 500"), ["b"]);
    assert_eq!(selected_ids(r, "/http/status >= 500"), ["b"]);
    let page = query(
        r,
        &[
            "--pointers",
            "--where",
            "/http/status >= 500",
            "--select",
            "id,http,/http/status,http.status,/a~1b/0/~0x",
            "--offsets",
        ],
    );
    assert_eq!(page["items"].as_array().unwrap().len(), 1);
    assert_eq!(page["items"][0]["at"]["row"], 1);
    assert_eq!(
        page["items"][0]["value"],
        json!({
            "id":"a","http":{"status":503},"/http/status":503,"http.status":200,"/a~1b/0/~0x":null
        })
    );
    let nested = query(
        r,
        &[
            "--pointers",
            "--where",
            "/a~1b/0/~0x === null",
            "--select",
            "id",
        ],
    );
    assert_eq!(nested["items"][0]["value"], json!({"id":"a"}));
    for args in [["--select", "/x~"], ["--where", "/~2 = 7"]] {
        let error = decode(
            &cmd(
                r,
                &["query", "events.jsonl", "--pointers", args[0], args[1]],
            )
            .output()
            .unwrap(),
            2,
        );
        assert_eq!(error["error"]["code"], "INVALID_ARGUMENT");
    }
}

#[test]
fn distinguish_unknown_fields_from_no_hits_without_penalizing_sparse_data() {
    let w = workspace();
    let r = w.path();
    fs::write(
        r.join("events.jsonl"),
        concat!(
            "{\"id\":\"a\",\"http\":{\"status\":503}}\n",
            "{\"id\":\"b\",\"status\":200,\"x\":null}\n",
            "{\"id\":\"c\",\"price\":\"not numeric\"}\n",
        ),
    )
    .unwrap();
    for (args, name) in [
        (vec!["--where", "http.status >= 500"], "http.status"),
        (vec!["--where", "statuz = 200"], "statuz"),
        (
            vec!["--where", "id = z", "--where", "mistyped > 5"],
            "mistyped",
        ),
        (
            vec!["--pointers", "--where", "/http/statu >= 500"],
            "/http/statu",
        ),
        (vec!["--select", "id,bad"], "bad"),
        (
            vec!["--where", "id = b", "--select", "nonexistent"],
            "nonexistent",
        ),
        (vec!["--rows", "1", "--where", "status >= 500"], "status"),
    ] {
        let mut argv = vec!["query", "events.jsonl"];
        argv.extend(args);
        let err = decode(&cmd(r, &argv).output().unwrap(), 2);
        assert_eq!(err["error"]["code"], "FIELD_NOT_FOUND", "{argv:?}");
        let message = err["error"]["message"].as_str().unwrap();
        assert!(message.contains(name), "{message}");
        if name == "http.status" {
            assert!(message.contains("--pointers"));
        }
    }
    for args in [
        vec!["--where", "status >= 500"],
        vec!["--where", "id = z", "--where", "status >= 500"],
        vec!["--where", "x >= 7"],
        vec!["--where", "price >= 7"],
        vec!["--where", "id = z", "--select", "bad"],
        vec!["--rows", "8-9", "--where", "bad = c"],
    ] {
        let page = query(r, &args);
        assert_eq!(page["state"], "done");
        assert_eq!(page["items"], json!([]));
    }
    assert_eq!(
        query(r, &["--select", "status"])["items"],
        json!([
            {"at":{"row":1},"value":{}},{"at":{"row":2},"value":{"status":200}},{"at":{"row":3},"value":{}}
        ])
    );
    let limited = decode(
        &cmd(
            r,
            &[
                "query",
                "events.jsonl",
                "--where",
                "oops = 1",
                "--max-scan-bytes",
                "43",
            ],
        )
        .output()
        .unwrap(),
        5,
    );
    assert_eq!(limited["state"], "partial");
    let empty = decode(
        &pipe(
            r,
            &["query", "-", "--as", "jsonl", "--where", "missing = 1"],
            b"",
        ),
        0,
    );
    assert_eq!(empty["items"], json!([]));
}

#[test]
fn json_scalar_equality_is_explicit_exact_and_shared_by_the_fast_and_full_readers() {
    let w = workspace();
    let r = w.path();
    fs::write(
        r.join("events.jsonl"),
        concat!(
            "{\"id\":\"b\",\"x\":false}\n",
            "{\"id\":\"s\",\"x\":\"false\"}\n",
            "{\"id\":\"n\",\"x\":null}\n",
            "{\"id\":\"sn\",\"x\":\"null\"}\n",
            "{\"id\":\"missing\"}\n",
            "{\"id\":\"esc\",\"\\u0078\":false}\n",
            "{\"id\":\"dup\",\"x\":false,\"x\":true}\n",
            "{\"id\":\"obj\",\"x\":{}}\n",
            "{\"id\":\"sci\",\"n\":1e3}\n",
            "{\"id\":\"int\",\"n\":1000.00}\n",
            "{\"id\":\"txt\",\"n\":\"1000\"}\n",
            "{\"id\":\"large\",\"n\":9007199254740993}\n",
            "{\"id\":\"near\",\"n\":9007199254740992}\n",
            "{\"id\":\"zero\",\"n\":-0.0}\n",
        ),
    )
    .unwrap();
    assert_eq!(selected_ids(r, "x = false"), ["b", "s", "esc"]);
    assert_eq!(selected_ids(r, "x == null"), ["n", "sn"]);
    assert_eq!(selected_ids(r, "x === false"), ["b", "esc"]);
    assert_eq!(selected_ids(r, "x === \"false\""), ["s"]);
    assert_eq!(selected_ids(r, "x === null"), ["n"]);
    assert_eq!(
        selected_ids(r, "x !== null"),
        ["b", "s", "sn", "esc", "dup"]
    );
    assert_eq!(selected_ids(r, "n===1e3"), ["sci", "int"]);
    assert_eq!(selected_ids(r, "n === 1000"), ["sci", "int"]);
    assert_eq!(selected_ids(r, "n === 9007199254740993"), ["large"]);
    assert_eq!(selected_ids(r, "n === 0"), ["zero"]);
    for condition in [
        "x === falsez",
        "x === []",
        "x === 01",
        "x !== ",
        "x === 1e2147483648",
    ] {
        let err = decode(
            &cmd(r, &["query", "events.jsonl", "--where", condition])
                .output()
                .unwrap(),
            2,
        );
        assert_eq!(err["error"]["code"], "INVALID_ARGUMENT", "{condition}");
    }
    for opt in [vec!["--where", "id === 1"], vec!["--pointers"]] {
        let mut args = vec!["query", "-", "--as", "csv"];
        args.extend(opt);
        let err = decode(&pipe(r, &args, b"id\n001\n"), 2);
        assert_eq!(err["error"]["code"], "INVALID_ARGUMENT");
    }
    let csv = decode(
        &pipe(
            r,
            &["query", "-", "--as", "csv", "--where", "id = 1"],
            b"id\n001\n1\n",
        ),
        0,
    );
    assert_eq!(csv["items"].as_array().unwrap().len(), 1);
    assert_eq!(csv["items"][0]["at"]["row"], 2);
}
