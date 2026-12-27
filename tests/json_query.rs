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
fn first_match_keeps_a_sparse_projection_without_reading_a_second_row() {
    let tmp = workspace();
    let root = tmp.path();
    let source = r#"{"id":1}
{"id":2,"k":true}"#;
    fs::write(root.join("events.jsonl"), source).unwrap();
    fs::write(
        root.join("events.json"),
        format!("[{}]", source.replace('\n', ",")),
    )
    .unwrap();
    for name in ["events.jsonl", "events.json"] {
        for opts in [
            vec!["--select", "id,k"],
            vec!["--select", "id,k", "--packed", "--compact"],
            vec!["--select", "id,k", "--where", "id >= 1"],
            vec!["--select", "/id,/k", "--pointers"],
        ] {
            let mut args = vec!["query", name];
            args.extend(opts);
            let page = run(root, &[args.as_slice(), &["--limit", "1"]].concat());
            args.push("--first");
            let first = run(root, &args);
            assert_eq!(first["first"], true);
            assert_eq!(first["state"], "done");
            assert_eq!(first["items"], page["items"]);
        }
        // A match on the final explicitly selected row exhausts that range.
        let output = cmd(
            root,
            &["query", name, "--rows", "1", "--select", "id,k", "--first"],
        )
        .output()
        .unwrap();
        assert_eq!(decode(&output, 2)["error"]["code"], "FIELD_NOT_FOUND");
    }
    fs::write(root.join("events.jsonl"), "{\"id\":1}\nnot-json\n").unwrap();
    let first = query(root, &["--select", "id,k", "--first"]);
    assert_eq!(first["items"][0]["value"], json!({"id":1}));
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

#[test]
fn unsupported_number_exponents_never_select_records_for_copy_or_edit() {
    let w = workspace();
    let d = w.path();
    let row = r#"{"n":0e2147483648,"meta":{"n":-1e-2147483649},"note":"keep"}"#;
    for (file, data) in [
        ("input.jsonl", format!("{row}\n")),
        ("input.json", format!("[{row}]")),
    ] {
        fs::write(d.join(file), &data).unwrap();
        let array: &[&str] = if file == "input.json" {
            &["--array", ""]
        } else {
            &[]
        };
        let reject = |args: &[&str]| {
            let reply = decode(&cmd(d, args).args(array).output().unwrap(), 3);
            assert_eq!(reply["error"]["code"], "INVALID_DATA", "{args:?}: {reply}");
            assert!(
                reply["error"]["message"]
                    .as_str()
                    .unwrap()
                    .contains("exponent"),
                "{reply}"
            );
        };
        for expr in ["n===0", "n!==0", "n>=0", "n<0"] {
            reject(&["query", file, "--where", expr, "--count"]);
        }
        reject(&[
            "query",
            file,
            "--pointers",
            "--where",
            "/meta/n<0",
            "--count",
        ]);
        reject(&[
            "query",
            file,
            "--pointers",
            "--where",
            "/meta/n<0",
            "--where",
            "n!==0",
            "--count",
        ]);
        reject(&["query", file, "--where", "n!==0", "--count-by", "note"]);
        reject(&[
            "write",
            "out",
            "--from",
            file,
            "--where",
            "n!==0",
            "--dry-run",
        ]);
        reject(&["write", "out", "--from", file, "--where", "n!==0"]);
        reject(&[
            "edit",
            file,
            "--where",
            "n!==0",
            "--path",
            "/note",
            "--text",
            "changed",
            "--dry-run",
        ]);
        assert!(!d.join("out").exists());
        assert_eq!(fs::read_to_string(d.join(file)).unwrap(), data);
        // No numeric comparison is needed when filtering another field.
        let ok = decode(
            &cmd(d, &["query", file, "--where", "note=keep", "--count"])
                .args(array)
                .output()
                .unwrap(),
            0,
        );
        assert_eq!(ok["count"], 1);
    }
}
