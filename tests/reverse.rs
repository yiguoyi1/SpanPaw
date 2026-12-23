mod common;
use common::*;
use serde_json::{json, Value};
use std::fs;

fn encode(s: &str, enc: &str) -> Vec<u8> {
    match enc {
        "utf-8" => s.as_bytes().to_owned(),
        "utf-16le" => s.encode_utf16().flat_map(u16::to_le_bytes).collect(),
        _ => s.encode_utf16().flat_map(u16::to_be_bytes).collect(),
    }
}

#[test]
fn reverse_line_pages_preserve_crlf_blank_and_unterminated_lines_and_boms() {
    let w = workspace();
    let r = w.path();
    for enc in ["utf-8", "utf-16be", "utf-16le"] {
        for end in ["", "\n", "\r\n"] {
            let pieces = ["中🎵 first\r\n", "\n", "0Ċ10\n", &format!("last 😀{end}")];
            let mut raw = encode("\u{feff}", enc);
            let mut ranges = Vec::new();
            for (i, s) in pieces.iter().enumerate() {
                let start = if i == 0 { 0 } else { raw.len() };
                raw.extend(encode(s, enc));
                ranges.push((start, raw.len()));
            }
            fs::write(r.join("recent.log"), &raw).unwrap();
            let base = [
                "read",
                "recent.log",
                "--reverse",
                "--limit",
                "2",
                "--compact",
            ];
            let a = run(r, &base);
            assert_eq!(a["state"], "more");
            let mut b = base.to_vec();
            b.extend(["--cursor", a["next"].as_str().unwrap()]);
            let b = run(r, &b);
            assert_eq!(b["state"], "done");
            let items: Vec<&Value> = a["items"]
                .as_array()
                .unwrap()
                .iter()
                .chain(b["items"].as_array().unwrap())
                .collect();
            assert_eq!(items.len(), 4);
            for (i, item) in items.iter().enumerate() {
                let (start, end) = ranges[3 - i];
                assert_eq!(item["at"], json!({"from_end":i+1,"start":start,"end":end}));
                assert_eq!(item["value"], pieces[3 - i].trim_end_matches(['\r', '\n']));
            }
            let bad = decode(
                &cmd(
                    r,
                    &[
                        "read",
                        "recent.log",
                        "--compact",
                        "--cursor",
                        a["next"].as_str().unwrap(),
                    ],
                )
                .output()
                .unwrap(),
                4,
            );
            assert_eq!(bad["error"]["code"], "STALE_CURSOR");
        }
    }
}

#[test]
fn latest_error_is_found_with_a_small_suffix_budget_and_the_exact_raw_hit() {
    let w = workspace();
    let r = w.path();
    for enc in ["utf-8", "utf-16be", "utf-16le"] {
        let before = format!("ERR old\n{}", "ok ✅\n".repeat(80_000));
        let line = "中文🚀 ERR 504\r\n";
        let tail = "continuing\n";
        let raw = encode(&(before.clone() + line + tail), enc);
        fs::write(r.join("run.log"), raw).unwrap();
        let args = [
            "search",
            "run.log",
            "--contains",
            "ERR",
            "--reverse",
            "--first",
            "--max-scan-bytes",
            "128",
            "--encoding",
            enc,
            "--snippet",
            "4",
        ];
        let a = run(r, &args);
        assert_eq!(a["state"], "done");
        let item = &a["items"][0];
        assert_eq!(item["at"]["from_end"], 2);
        assert_eq!(item["at"]["start"], encode(&before, enc).len());
        assert_eq!(
            item["at"]["end"],
            encode(&(before.clone() + line), enc).len()
        );
        let start = encode(&(before.clone() + "中文🚀 "), enc).len();
        assert_eq!(
            item["hit"],
            json!({"start":start,"end":start+encode("ERR",enc).len()})
        );
        assert_eq!(item["value"], "中文🚀 ERR 504");
        let short = decode(
            &cmd(
                r,
                &[
                    "search",
                    "run.log",
                    "--contains",
                    "ERR",
                    "--reverse",
                    "--max-scan-bytes",
                    "128",
                    "--encoding",
                    enc,
                    "--count",
                ],
            )
            .output()
            .unwrap(),
            5,
        );
        assert_eq!(short["state"], "partial");
        assert_eq!(short["count"], 1);
        assert_eq!(short["exact"], false);
        let low = decode(
            &cmd(
                r,
                &[
                    "search",
                    "run.log",
                    "--contains",
                    "ERR",
                    "--reverse",
                    "--max-scan-bytes",
                    "7",
                    "--encoding",
                    enc,
                    "--first",
                ],
            )
            .output()
            .unwrap(),
            5,
        );
        assert_eq!(low["items"], json!([]));
    }
}

#[test]
fn reverse_handles_block_crossings_split_codepoints_and_exact_scan_budget() {
    let w = workspace();
    let r = w.path();
    for enc in ["utf-8", "utf-16be", "utf-16le"] {
        let huge = "x😀Ċ字".repeat(20_000);
        let raw = encode(&format!("\u{feff}hit-1\n{huge} hit-2\n\n"), enc);
        fs::write(r.join("long.log"), &raw).unwrap();
        let cap = raw.len().to_string();
        let v = run(
            r,
            &[
                "search",
                "long.log",
                "--contains",
                "hit",
                "--reverse",
                "--max-scan-bytes",
                &cap,
                "--snippet",
                "3",
            ],
        );
        assert_eq!(v["state"], "done");
        assert_eq!(v["items"][0]["value"], "Ċ字 hit-2");
        assert_eq!(v["items"][0]["at"]["from_end"], 2);
        assert_eq!(v["items"][1]["value"], "hit-1");
        let mut res = run(
            r,
            &[
                "search",
                "long.log",
                "--contains",
                "hit",
                "--reverse",
                "--compact",
                "--first",
                "--max-bytes",
                "500",
            ],
        );
        assert!(res["fragment"]["text"].is_string());
        let prefix = res["fragment"]["text"].as_str().unwrap().to_owned();
        res = run(
            r,
            &[
                "search",
                "long.log",
                "--contains",
                "hit",
                "--reverse",
                "--compact",
                "--first",
                "--cursor",
                res["next"].as_str().unwrap(),
                "--max-bytes",
                "600000",
            ],
        );
        let item: Value =
            serde_json::from_str(&(prefix + res["fragment"]["text"].as_str().unwrap())).unwrap();
        assert_eq!(item["value"], format!("{huge} hit-2"));
        assert_eq!(res["state"], "done");
    }
}

#[test]
fn reverse_rejects_streams_conflicting_views_and_invalid_text_in_the_examined_suffix() {
    let w = workspace();
    let r = w.path();
    for data in [&b""[..], b"\xef\xbb\xbf", b"\xfe\xff"] {
        fs::write(r.join("empty"), data).unwrap();
        assert_eq!(run(r, &["read", "empty", "--reverse"])["items"], json!([]));
    }
    fs::write(r.join("bad"), b"\xff invalid\nok now\n").unwrap();
    let newest = run(
        r,
        &["search", "bad", "--reverse", "--contains", "ok", "--first"],
    );
    assert_eq!(newest["items"][0]["value"], "ok now");
    for args in [
        vec!["read", "bad", "--reverse"],
        vec!["search", "bad", "--reverse", "--contains", "none"],
    ] {
        assert_eq!(
            decode(&cmd(r, &args).output().unwrap(), 3)["error"]["code"],
            "INVALID_DATA"
        );
    }
    fs::write(r.join("odd"), b"\xff\xfeA").unwrap();
    assert_eq!(
        decode(&cmd(r, &["read", "odd", "--reverse"]).output().unwrap(), 3)["error"]["code"],
        "INVALID_DATA"
    );
    for args in [
        vec!["read", "bad", "--reverse", "--rows", "1"],
        vec!["read", "bad", "--reverse", "--lines", "2"],
        vec!["read", "bad", "--reverse", "--bytes", "0:1"],
        vec![
            "search",
            "bad",
            "--reverse",
            "--view",
            "records",
            "--contains",
            "ok",
        ],
        vec!["read", "-", "--reverse"],
        vec!["read", ".", "--reverse"],
    ] {
        assert_eq!(
            decode(&pipe(r, &args, b"test"), 2)["error"]["code"],
            "INVALID_ARGUMENT",
            "{args:?}"
        );
    }
}
