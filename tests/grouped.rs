mod common;
use common::*;
use serde_json::{json, Value};
use std::fs;

#[test]
fn top_groups_count_every_row_and_report_the_tail_separately() {
    let w = workspace();
    let r = w.path();
    let src="service,status,log\r\napi,500,\"two\r\nlines\"\r\nweb,500,ok\r\nweb,200,ok\r\napi,503,ok\r\njobs,500,ok\r\nweb,504,ok\r\napi,500,ok\r\n";
    fs::write(r.join("calls.csv"), src).unwrap();
    let args = [
        "query",
        "calls.csv",
        "--where",
        "status >= 500",
        "--count-by",
        "service",
        "--limit",
        "2",
        "--compact",
        "--max-tokens",
        "124",
    ];
    let result = run(r, &args);
    assert_eq!(result["count"], 6);
    assert_eq!(
        result["items"],
        json!([{"value":"api","count":3},{"value":"web","count":2}])
    );
    assert_eq!(result["other"], 1);
    assert_eq!(result["missing"], 0);
    assert_eq!(result["distinct"], 3);
    assert_eq!(result["exact"], true);
    assert_eq!(result["state"], "done");
    assert_eq!(result["next"], Value::Null);
    let partial = decode(
        &cmd(r, &args)
            .args(["--max-scan-bytes", "62"])
            .output()
            .unwrap(),
        5,
    );
    assert_eq!(partial["state"], "partial");
    assert_eq!(partial["exact"], false);
    assert_eq!(partial["count"], 2);
    assert_eq!(
        partial["items"],
        json!([{"value":"api","count":1},{"value":"web","count":1}])
    );
    let header = decode(
        &cmd(r, &args)
            .args(["--max-scan-bytes", "4"])
            .output()
            .unwrap(),
        5,
    );
    assert_eq!(header["count"], 0);
    assert_eq!(header["exact"], false);
    assert_eq!(header["other"], 0);
    assert_eq!(header["items"], json!([]));
    let unknown = decode(
        &cmd(r, &["query", "calls.csv", "--count-by", "server"])
            .output()
            .unwrap(),
        2,
    );
    assert_eq!(unknown["state"], "error");
}

#[test]
fn groups_distinguish_scalar_types_missing_fields_and_nested_paths() {
    let w = workspace();
    let r = w.path();
    let list = json!([{"h":{"s":"false"}},{"h":{"s":false}},{"h":{"s":false}},{"h":{"s":null}},{"h":{"s":3}},{},{"h":{"s":"3"}},{"h.s":false}]);
    let lines = list
        .as_array()
        .unwrap()
        .iter()
        .map(|v| format!("{v}\n"))
        .collect::<String>();
    fs::write(r.join("data.jsonl"), &lines).unwrap();
    fs::write(r.join("data.json"), json!({"entries":list}).to_string()).unwrap();
    let opts = ["--pointers", "--count-by", "/h/s"];
    for mut args in [
        vec!["query", "data.jsonl"],
        vec!["query", "data.json", "--array", "/entries"],
    ] {
        args.extend(opts);
        let result = run(r, &args);
        assert_eq!(result["exact"], true);
        assert_eq!(result["count"], 8);
        assert_eq!(result["distinct"], 5);
        assert_eq!(result["other"], 0);
        assert_eq!(result["missing"], 2);
        assert_eq!(result["items"][0], json!({"value":false,"count":2}));
        for key in [json!("false"), json!(null), json!(3), json!("3")] {
            assert!(result["items"]
                .as_array()
                .unwrap()
                .contains(&json!({"value":key,"count":1})));
        }
    }
    let literal = run(r, &["query", "data.jsonl", "--count-by", "h.s"]);
    assert_eq!(literal["missing"], 7);
    let unknown = decode(
        &cmd(r, &["query", "data.jsonl", "--count-by", "bogus"])
            .output()
            .unwrap(),
        2,
    );
    assert_eq!(unknown["error"]["code"], "FIELD_NOT_FOUND");
    let empty = run(
        r,
        &[
            "query",
            "data.jsonl",
            "--where",
            "h.s = absent",
            "--count-by",
            "h.s",
        ],
    );
    assert_eq!(empty["items"], json!([]));
    assert_eq!(empty["count"], 0);
    let obj = decode(
        &cmd(r, &["query", "data.jsonl", "--count-by", "h"])
            .output()
            .unwrap(),
        3,
    );
    assert_eq!(obj["error"]["code"], "INVALID_DATA");
    for key in ["--first", "--count", "--locations", "--offsets"] {
        let res = cmd(r, &["query", "data.jsonl", "--count-by", "h.s", key])
            .output()
            .unwrap();
        assert_eq!(decode(&res, 2)["error"]["code"], "INVALID_ARGUMENT");
    }
    let res = cmd(
        r,
        &[
            "query",
            "data.jsonl",
            "--count-by",
            "h.s",
            "--select",
            "h.s",
        ],
    )
    .output()
    .unwrap();
    assert_eq!(decode(&res, 2)["error"]["code"], "INVALID_ARGUMENT");
}

#[test]
fn small_group_budgets_never_make_a_short_list_look_complete() {
    let w = workspace();
    let r = w.path();
    let data = (0..100)
        .map(|n| format!("{{\"key\":\"service-{n:03}\"}}\n"))
        .collect::<String>();
    let args = [
        "query",
        "-",
        "--as",
        "jsonl",
        "--count-by",
        "key",
        "--max-bytes",
        "290",
    ];
    let raw = pipe(r, &args, data.as_bytes());
    let p = decode(&raw, 0);
    assert!(raw.stdout.len() <= 290);
    assert_eq!(p["distinct"], 100);
    let n = p["items"].as_array().unwrap().len();
    assert!((1..=4).contains(&n));
    assert_eq!(p["other"], 100 - n);
    assert_eq!(p["items"][0]["value"], "service-000");
    let huge = (0..4097)
        .map(|n| format!("{{\"key\":{n}}}\n"))
        .collect::<String>();
    let err = decode(&pipe(r, &args, huge.as_bytes()), 3);
    assert_eq!(err["error"]["code"], "INPUT_LIMIT");
}

#[test]
fn numeric_groups_follow_typed_equality_and_avoid_float_rounding() {
    let w = workspace();
    let r = w.path();
    let raw=br#"[{"n":1000},{"n":1e3},{"n":1000.0},{"n":9007199254740993},{"n":9007199254740992},{"n":"1000"},{"n":0},{"n":-0.00}]"#;
    let v = decode(
        &pipe(
            r,
            &[
                "query",
                "-",
                "--as",
                "json",
                "--count-by",
                "n",
                "--limit",
                "2",
            ],
            raw,
        ),
        0,
    );
    assert_eq!(v["count"], 8);
    assert_eq!(v["distinct"], 5);
    assert_eq!(
        v["items"],
        json!([{"value":1000,"count":3},{"value":0,"count":2}])
    );
    assert_eq!(v["other"], 3);
}

#[test]
fn count_by_supports_bom_marked_tsv_and_rejects_oversize_groups() {
    let w = workspace();
    let r = w.path();
    let text = "\u{feff}key\tpayload\r\n猫\t\"a\r\nb\"\r\n犬\t\"line\"\r\n猫\tok\r\n猫\tok\r\n";
    let data = text
        .encode_utf16()
        .flat_map(u16::to_be_bytes)
        .collect::<Vec<_>>();
    fs::write(r.join("events.tsv"), &data).unwrap();
    let page = run(
        r,
        &[
            "query",
            "events.tsv",
            "--rows",
            "2-4",
            "--count-by",
            "key",
            "--limit",
            "1",
        ],
    );
    assert_eq!(page["items"], json!([{"value":"猫","count":2}]));
    assert_eq!(page["other"], 1);
    let huge = json!({"tag":"x".repeat(1024)}).to_string();
    let err = decode(
        &pipe(
            r,
            &["query", "-", "--as", "jsonl", "--count-by", "tag"],
            huge.as_bytes(),
        ),
        3,
    );
    assert_eq!(err["error"]["code"], "INPUT_LIMIT");
}
