mod common;
use base64::{engine::general_purpose::STANDARD, Engine};
use common::*;
use serde_json::{json, Value};
use std::fs;

type Change = (usize, Option<u8>, Option<u8>);
fn unpack(item: &Value, out: &mut Vec<Change>) {
    let at = &item["at"];
    let offsets: Vec<usize> = if let Some(list) = at["offsets"].as_array() {
        assert!(at.get("start").is_none() && at.get("end").is_none());
        list.iter().map(|v| v.as_u64().unwrap() as usize).collect()
    } else {
        (at["start"].as_u64().unwrap() as usize..at["end"].as_u64().unwrap() as usize).collect()
    };
    let a = STANDARD.decode(item["left_b64"].as_str().unwrap()).unwrap();
    let b = STANDARD
        .decode(item["right_b64"].as_str().unwrap())
        .unwrap();
    assert_eq!(offsets.len(), a.len().max(b.len()));
    assert!((1..=256).contains(&offsets.len()));
    for (i, n) in offsets.into_iter().enumerate() {
        out.push((n, a.get(i).copied(), b.get(i).copied()));
    }
}

#[test]
fn packed_differences_reconstruct_only_mismatches_including_a_shorter_file() {
    let w = workspace();
    let r = w.path();
    let left = vec![17u8; 132_017];
    let mut right = left[..131_801].to_vec();
    for (i, x) in right.iter_mut().enumerate() {
        if i % 137 == 0 || (401..933).contains(&i) || (65_533..65_552).contains(&i) || i % 1953 == 2
        {
            *x = 31;
        }
    }
    fs::write(r.join("a"), &left).unwrap();
    fs::write(r.join("b"), &right).unwrap();
    for (a, b, start, end) in [("a", "b", 0, left.len()), ("b", "a", 327, 132_000)] {
        let mut actual = Vec::new();
        let mut page = String::new();
        let span = format!("{start}:{end}");
        for _ in 0..32 {
            let mut args = vec![
                "diff",
                a,
                b,
                "--bytes",
                &span,
                "--packed",
                "--compact",
                "--limit",
                "1",
            ];
            if !page.is_empty() {
                args.extend(["--cursor", &page]);
            }
            let v = run(r, &args);
            assert!(v.get("fragment").is_none());
            for item in v["items"].as_array().unwrap() {
                unpack(item, &mut actual);
            }
            if v["state"] == "done" {
                break;
            }
            page = v["next"].as_str().unwrap().to_owned();
        }
        let (lhs, rhs) = if a == "a" {
            (&left, &right)
        } else {
            (&right, &left)
        };
        let wanted = (start..end)
            .filter(|&i| lhs.get(i) != rhs.get(i))
            .map(|i| (i, lhs.get(i).copied(), rhs.get(i).copied()))
            .collect::<Vec<_>>();
        assert_eq!(actual, wanted);
    }
    assert_eq!(run(r, &["diff", "a", "a", "--packed"])["items"], json!([]));
}

#[test]
fn scattered_offsets_round_trip_through_small_budgets_and_mcp() {
    let w = workspace();
    let r = w.path();
    let left = vec![0u8; 65_700];
    let mut right = left.clone();
    let wanted = (131..65_500)
        .step_by(262)
        .map(|n| {
            right[n] = 1;
            (n, Some(0), Some(1))
        })
        .collect::<Vec<_>>();
    fs::write(r.join("a"), &left).unwrap();
    fs::write(r.join("b"), &right).unwrap();
    let direct = run(r, &["diff", "a", "b", "--packed", "--compact"]);
    assert_eq!(direct["state"], "done");
    assert_eq!(direct["items"].as_array().unwrap().len(), 1);
    assert_eq!(direct["items"][0]["at"]["offsets"][0], 131);
    for compact in [true, false] {
        let mut result = Vec::new();
        let mut cursor = String::new();
        let mut partial = Vec::new();
        for round in 0..65 {
            let mut args = vec!["diff", "a", "b", "--packed", "--max-bytes", "513"];
            if compact {
                args.push("--compact");
            }
            if !cursor.is_empty() {
                args.extend(["--cursor", &cursor]);
            }
            let out = cmd(r, &args).output().unwrap();
            assert!(out.stdout.len() <= 513);
            let v = decode(&out, 0);
            if let Some(frag) = v.get("fragment") {
                assert_eq!(frag["at"]["byte"], 131);
                assert_eq!(frag["offset"], partial.len());
                if compact {
                    partial.extend_from_slice(frag["text"].as_str().unwrap().as_bytes());
                } else {
                    partial.extend(STANDARD.decode(frag["data_b64"].as_str().unwrap()).unwrap());
                }
                if frag["last"] == true {
                    unpack(&serde_json::from_slice(&partial).unwrap(), &mut result);
                    partial.clear();
                }
            } else {
                for item in v["items"].as_array().unwrap() {
                    unpack(item, &mut result);
                }
            }
            if v["state"] == "done" {
                break;
            }
            let following = v["next"].as_str().unwrap().to_owned();
            if round == 0 {
                let short = cmd(r, &args)
                    .args(["--cursor", &following, "--max-scan-bytes", "256"])
                    .output()
                    .unwrap();
                assert_eq!(decode(&short, 5)["state"], "partial");
            }
            cursor = following;
        }
        assert!(partial.is_empty());
        assert_eq!(result, wanted);
    }
    let rpc = json!({"id":1,"jsonrpc":"2.0","method":"tools/call","params":{
        "_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}},
        "name":"io_diff","arguments":{"resource":"a","other":"b","packed":true,"compact":true}}});
    let reply = pipe(r, &["mcp", "--root", "."], format!("{rpc}\n").as_bytes());
    let value: Value = serde_json::from_slice(&reply.stdout).unwrap();
    assert_eq!(value["result"]["structuredContent"], direct);
}

#[test]
fn packed_is_opt_in_and_only_applies_to_byte_comparisons() {
    let w = workspace();
    let r = w.path();
    fs::write(r.join("a"), b"abcde").unwrap();
    fs::write(r.join("b"), b"1b3d5").unwrap();
    let plain = run(r, &["diff", "a", "b", "--compact"]);
    assert_eq!(plain["items"].as_array().unwrap().len(), 3);
    let compressed = run(r, &["diff", "a", "b", "--packed", "--compact"]);
    assert_eq!(
        compressed["items"],
        json!([{"at":{"offsets":[0,2,4]},"left_b64":"YWNl","right_b64":"MTM1"}])
    );
    let partial = cmd(r, &["diff", "a", "b", "--packed", "--max-scan-bytes", "6"])
        .output()
        .unwrap();
    let report = decode(&partial, 5);
    assert_eq!(report["state"], "partial");
    assert_eq!(report["items"][0]["at"]["offsets"], json!([0, 2]));
    for flag in [["--lines", "1"], ["--view", "lines"]] {
        let out = cmd(r, &["diff", "a", "b", "--packed", flag[0], flag[1]])
            .output()
            .unwrap();
        assert_eq!(decode(&out, 2)["error"]["code"], "INVALID_ARGUMENT");
    }
}
