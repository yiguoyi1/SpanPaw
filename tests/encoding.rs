mod common;

use base64::{engine::general_purpose::STANDARD, Engine};
use common::*;
use serde_json::json;
use std::fs;

/// Fixtures use Rust's own encoder, independent of the reader under test.
fn wide(text: &str, be: bool) -> Vec<u8> {
    "\u{feff}"
        .encode_utf16()
        .chain(text.encode_utf16())
        .flat_map(|c| if be { c.to_be_bytes() } else { c.to_le_bytes() })
        .collect()
}

#[test]
fn grouped_raw_lines_keep_original_bytes_and_stop_on_whole_lines_at_the_cap() {
    let tmp = workspace();
    let root = tmp.path();
    for format in 0..3 {
        let encode = |s: &str| match format {
            0 => s.as_bytes().to_vec(),
            1 => s.encode_utf16().flat_map(u16::to_le_bytes).collect(),
            _ => s.encode_utf16().flat_map(u16::to_be_bytes).collect(),
        };
        let header = encode("\u{feff}first\r\n");
        let line = encode("中\u{010a}\u{0a10}🎯\r\n");
        let mut body = line.repeat(35000);
        let broken = if format == 0 {
            vec![0xff]
        } else {
            encode("\u{d7ff}")
                .into_iter()
                .map(|b| if b == 0xd7 { 0xd8 } else { b })
                .collect()
        };
        body[10000 * line.len()..10000 * line.len() + broken.len()].copy_from_slice(&broken);
        let data = [&header[..], &body[..], &encode("last")[..]].concat();
        fs::write(root.join("in.log"), &data).unwrap();
        let raw = ["write", "-", "--from", "in.log", "--lines", "2-35001"];
        let whole = cmd(root, &raw).output().unwrap();
        assert!(whole.status.success());
        assert_eq!(whole.stdout, body);
        let wanted = 17432 * line.len();
        let cap = (wanted + 1).to_string();
        let mut limited = raw.to_vec();
        limited.extend(["--max-input-bytes", &cap]);
        let out = cmd(root, &limited).output().unwrap();
        assert_eq!(out.status.code(), Some(5));
        assert_eq!(out.stdout, &body[..wanted]);
        let receipt: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(receipt["bytes_written"], wanted);
        assert_eq!(receipt["error"]["code"], "INPUT_LIMIT");
        let stream = [
            "write",
            "-",
            "--from",
            "-",
            "--lines",
            "2-35001",
            "--max-input-bytes",
            &(wanted + header.len() + 1).to_string(),
        ];
        let out = pipe(root, &stream, &data);
        assert_eq!(out.status.code(), Some(5));
        assert_eq!(out.stdout, &body[..wanted]);
        limited[1] = "not-created";
        assert!(!cmd(root, &limited).output().unwrap().status.success());
        assert!(!root.join("not-created").exists());
    }
}

#[test]
fn offsets_are_original_bytes_including_bom_terminators_and_multiline_cells() {
    let tmp = workspace();
    let root = tmp.path();
    for codec in 0..3 {
        let encode = |s: &str| match codec {
            0 => s.as_bytes().to_vec(),
            1 => s.encode_utf16().flat_map(u16::to_le_bytes).collect(),
            _ => s.encode_utf16().flat_map(u16::to_be_bytes).collect(),
        };
        let head = encode("\u{feff}id,msg\r\n");
        let first = encode("1,clear\r\n");
        let second = encode("2,\"定位🔍,\r\n\"\"second\"\"\"\r\n");
        let last = encode("3,done");
        let all = [head.as_slice(), &first, &second, &last].concat();
        fs::write(root.join("events.csv"), &all).unwrap();
        let start = head.len() + first.len();
        let end = start + second.len();
        let args = [
            "query",
            "events.csv",
            "--where",
            "id >= 2",
            "--select",
            "id",
            "--offsets",
            "--limit",
            "1",
        ];
        let out = run(root, &args);
        assert_eq!(
            out["items"][0],
            json!({"at":{"row":2,"start":start,"end":end},"value":{"id":"2"}})
        );
        let cursor = out["next"].as_str().unwrap();
        let mut more = args.to_vec();
        more.extend(["--cursor", cursor]);
        assert_eq!(
            run(root, &more)["items"][0]["at"],
            json!({"row":3,"start":end,"end":all.len()})
        );
        more.retain(|x| *x != "--offsets");
        let stale = cmd(root, &more).output().unwrap();
        assert!(!stale.status.success());
        let file = format!("raw-{codec}");
        let receipt = run(
            root,
            &[
                "write",
                &file,
                "--from",
                "events.csv",
                "--bytes",
                &format!("{start}:{end}"),
                "--if-source-version",
                out["version"].as_str().unwrap(),
            ],
        );
        assert_eq!(receipt["bytes_written"], second.len());
        assert_eq!(fs::read(root.join(file)).unwrap(), second);
        let one = run(root, &["read", "events.csv", "--lines", "1", "--offsets"]);
        assert_eq!(
            one["items"][0]["at"],
            json!({"line":1,"start":0,"end":head.len()})
        );
        let found = run(
            root,
            &["search", "events.csv", "--contains", "done", "--offsets"],
        );
        assert_eq!(
            found["items"][0]["at"],
            json!({"line":5,"start":end,"end":all.len()})
        );
    }
}

#[test]
fn sparse_large_scan_agrees_with_a_capped_sequential_read() {
    use std::io::{Seek, SeekFrom, Write};
    let tmp = workspace();
    let root = tmp.path();
    let path = root.join("large.log");
    let mut file = fs::File::create(&path).unwrap();
    let record = format!("{}\n", "a".repeat(63));
    let block = record.repeat(16384);
    for _ in 0..36 {
        file.write_all(block.as_bytes()).unwrap();
    }
    file.write_all(b"last FIND").unwrap();
    let hit = 220000;
    file.seek(SeekFrom::Start(hit * 64)).unwrap();
    file.write_all(b"FIND").unwrap();
    drop(file);
    for args in [
        vec!["search", "large.log", "--contains", "FIND"],
        vec!["read", "large.log", "--lines", "589824-589826"],
        vec![
            "search",
            "large.log",
            "--contains",
            "FIND",
            "--lines",
            "220002-600000",
        ],
        vec!["search", "large.log", "--contains", "none"],
    ] {
        let actual = run(root, &args);
        let mut capped = args;
        capped.extend(["--max-scan-bytes", "50000000"]);
        assert_eq!(actual, run(root, &capped));
    }
    let result = run(root, &["search", "large.log", "--contains", "FIND"]);
    assert_eq!(result["items"][0]["at"]["line"], hit + 1);
    assert_eq!(
        result["items"][1],
        json!({"at":{"line":589825},"value":"last FIND"})
    );
    let mut file = fs::OpenOptions::new().write(true).open(&path).unwrap();
    file.seek(SeekFrom::Start(215678 * 64 + 31)).unwrap();
    file.write_all(&[0xff]).unwrap();
    drop(file);
    let args = ["search", "large.log", "--contains", "FIND"];
    let actual = decode(&cmd(root, &args).output().unwrap(), 3);
    let mut capped = args.to_vec();
    capped.extend(["--max-scan-bytes", "50000000"]);
    assert_eq!(actual, decode(&cmd(root, &capped).output().unwrap(), 3));
    assert_eq!(actual["error"]["code"], "INVALID_DATA");
}

#[test]
fn equal_blocks_do_not_hide_late_differences_errors_or_eof() {
    let t = workspace();
    let r = t.path();
    let prefix = "任务🔧上\u{0a00}\r\n".repeat(34000);
    let middle = "same line\n".repeat(27000);
    for enc in [0, 1, 2] {
        let bytes = |s: &str| {
            if enc == 0 {
                s.as_bytes().to_vec()
            } else {
                wide(s, enc == 2)
            }
        };
        let left = bytes(&format!("{prefix}old\r\n{middle}tail"));
        let right = bytes(&format!("{prefix}a different value\n{middle}tail\nextra"));
        fs::write(r.join("l.log"), &left).unwrap();
        fs::write(r.join("r.log"), &right).unwrap();
        let args = ["diff", "l.log", "r.log", "--view", "lines", "--limit", "1"];
        let first = run(r, &args);
        assert_eq!(first["state"], "more");
        assert_eq!(
            first["items"],
            json!([{"at":{"line":34001},"left":"old","right":"a different value"}])
        );
        let mut next = args.to_vec();
        next.extend(["--cursor", first["next"].as_str().unwrap()]);
        let last = run(r, &next);
        assert_eq!(last["state"], "done");
        assert_eq!(
            last["items"],
            json!([{"at":{"line":61003},"left":null,"right":"extra"}])
        );
        let mut capped = args.to_vec();
        capped.extend(["--max-scan-bytes", "131072"]);
        let partial = decode(&cmd(r, &capped).output().unwrap(), 5);
        assert_eq!(partial["state"], "partial");
        assert_eq!(partial["items"], json!([]));
        let copy = cmd(
            r,
            &["write", "-", "--from", "l.log", "--lines", "61001-61002"],
        )
        .output()
        .unwrap();
        assert!(copy.status.success());
        let end = bytes("same line\ntail");
        assert_eq!(copy.stdout, &end[if enc == 0 { 0 } else { 2 }..]);
    }
    let mut broken = b"hello\n".repeat(90_000);
    broken.extend_from_slice(b"a\xffb\nok\n");
    fs::write(r.join("bad.log"), &broken).unwrap();
    let err = decode(
        &cmd(r, &["diff", "bad.log", "bad.log", "--view", "lines"])
            .output()
            .unwrap(),
        3,
    );
    assert_eq!(err["error"]["code"], "INVALID_DATA");
    assert!(err["error"]["message"].as_str().unwrap().contains("90001"));
    let raw = cmd(
        r,
        &["write", "-", "--from", "bad.log", "--lines", "90001-90002"],
    )
    .output()
    .unwrap();
    assert!(raw.status.success());
    assert_eq!(raw.stdout, b"a\xffb\nok\n");
}

#[test]
fn wide_search_handles_split_surrogates_ranges_and_invalid_misses() {
    let w = workspace();
    let root = w.path();
    for be in [false, true] {
        // A high surrogate ends the first 64 KiB block. Both byte orders
        // contain unrelated 0x0A bytes in the lines that precede it.
        let mut text = "上\u{0a00}\n".repeat(10_922);
        assert_eq!(wide(&text, be).len(), 65_534);
        text.push_str("🚀失败\r\n");
        text.push_str(&"跳过🔧\r\n".repeat(16_000));
        text.push_str("🚀结束");
        let mut data = wide(&text, be);
        fs::write(root.join("wide.log"), &data).unwrap();
        let find = ["search", "wide.log", "--contains", "🚀", "--limit", "1"];
        let head = run(root, &find);
        assert_eq!(head["state"], "more");
        assert_eq!(
            head["items"],
            json!([{"at":{"line":10923},"value":"🚀失败"}])
        );
        let mut cursor = find.to_vec();
        cursor.extend(["--cursor", head["next"].as_str().unwrap()]);
        let tail = run(root, &cursor);
        assert_eq!(tail["state"], "done");
        assert_eq!(
            tail["items"],
            json!([{"at":{"line":26924},"value":"🚀结束"}])
        );
        let mut cap = find.to_vec();
        cap.extend(["--max-scan-bytes", "65537"]);
        let partial = decode(&cmd(root, &cap).output().unwrap(), 5);
        assert_eq!(partial["state"], "partial");
        assert_eq!(partial["items"], json!([]));

        for invalid in [0xd800_u16, 0xdc00_u16] {
            let bad = if be {
                invalid.to_be_bytes()
            } else {
                invalid.to_le_bytes()
            };
            data[602..604].copy_from_slice(&bad);
            fs::write(root.join("wide.log"), &data).unwrap();
            let err = decode(&cmd(root, &find).output().unwrap(), 3);
            assert_eq!(err["error"]["code"], "INVALID_DATA");
            assert!(err["error"]["message"].as_str().unwrap().contains("602"));
            let mut range = find.to_vec();
            range.extend(["--lines", "1-100"]);
            assert_eq!(run(root, &range)["state"], "done");
            range[7] = "102-103";
            let err = decode(&cmd(root, &range).output().unwrap(), 3);
            assert_eq!(err["error"]["code"], "INVALID_DATA");
        }
    }
}

#[test]
fn query_powershell_jsonl_without_conversion_or_lost_row_positions() {
    let w = workspace();
    let root = w.path();
    let input=wide("{\"case\":\"first\",\"mib\":20}\r\n{\"case\":\"末行🚀\",\"mib\":2048}\r\n{\"case\":\"other\",\"mib\":2048}\r\n",false);
    fs::write(root.join("bench.jsonl"), &input).unwrap();
    let first = run(
        root,
        &[
            "query",
            "bench.jsonl",
            "--where",
            "mib = 2048",
            "--select",
            "case",
            "--limit",
            "1",
        ],
    );
    assert_eq!(
        first["items"],
        json!([{"at":{"row":2},"value":{"case":"末行🚀"}}])
    );
    let second = run(
        root,
        &[
            "query",
            "bench.jsonl",
            "--where",
            "mib = 2048",
            "--select",
            "case",
            "--cursor",
            first["next"].as_str().unwrap(),
        ],
    );
    assert_eq!(
        second["items"],
        json!([{"at":{"row":3},"value":{"case":"other"}}])
    );
    assert_eq!(second["state"], "done");
    let info = run(root, &["inspect", "bench.jsonl"]);
    assert_eq!(info["format"], "jsonl");
    assert_eq!(info["encoding"], "utf-16le");
    assert_eq!(info["size_bytes"], input.len());
    let raw = run(root, &["read", "bench.jsonl", "--bytes", "0:6"]);
    assert_eq!(
        raw["items"][0]["data_b64"],
        STANDARD.encode([255, 254, 123, 0, 34, 0])
    );
    assert_eq!(fs::read(root.join("bench.jsonl")).unwrap(), input);
}

#[test]
fn line_search_and_transfer_respect_code_units_and_original_endings() {
    let w = workspace();
    let root = w.path();
    // U+4E0A includes the byte 0A. U+0A00 contains a newline byte in the other position.
    let text = "上\u{0a00}\r\n错误🦆\nlast";
    for be in [false, true] {
        let path = if be { "be.log" } else { "le.log" };
        let name = if be { "out-be" } else { "out-le" };
        let bytes = wide(text, be);
        fs::write(root.join(path), &bytes).unwrap();
        let hits = run(root, &["search", path, "--contains", "错误"]);
        assert_eq!(hits["items"], json!([{"at":{"line":2},"value":"错误🦆"}]));
        let args = [
            "write",
            name,
            "--from",
            path,
            "--lines",
            "2-3",
            "--if-source-version",
            hits["version"].as_str().unwrap(),
        ];
        let v = run(root, &args);
        assert_eq!(v["bytes_written"], 18);
        assert_eq!(fs::read(root.join(name)).unwrap(), &bytes[10..]);
        let raw = cmd(root, &["write", "-", "--from", path, "--lines", "1"])
            .output()
            .unwrap();
        assert!(raw.status.success());
        assert_eq!(raw.stdout, &bytes[..10]);
        let candidate = run(root, &["read", path, "--lines", "1"]);
        assert_eq!(candidate["items"][0]["value"], "上\u{0a00}");
    }
    assert_eq!(
        run(root, &["diff", "le.log", "be.log", "--view", "lines"])["items"],
        json!([])
    );
    assert_eq!(run(root, &["inspect", "be.log"])["encoding"], "utf-16be");
}

#[test]
fn wide_structured_views_share_strict_decoding_for_files_and_streams() {
    let w = workspace();
    let root = w.path();
    let csv = wide("name,ms\r\n\"甲\r\n乙\",9\r\n丙,12\r\n", true);
    let data = decode(
        &pipe(
            root,
            &["query", "-", "--as", "csv", "--where", "ms < 10"],
            &csv,
        ),
        0,
    );
    assert_eq!(data["items"][0]["value"]["name"], "甲\r\n乙");
    let doc = wide("{\"x\":[\"🎉\"]}", false);
    fs::write(root.join("config.json"), &doc).unwrap();
    assert_eq!(
        run(root, &["read", "config.json", "--path", "/x/0"])["items"][0]["value"],
        "🎉"
    );
    let stream = decode(&pipe(root, &["read", "-", "--path", "/x/0"], &doc), 0);
    assert_eq!(stream["items"][0]["value"], "🎉");
    let blob = wide("{\"x\":99}\n", false);
    let data = decode(&pipe(root, &["query", "-", "--as", "jsonl"], &blob), 0);
    assert_eq!(data["items"][0]["value"]["x"], 99);
}

#[test]
fn scan_cap_inside_a_utf16_unit_is_partial_and_malformed_input_never_gets_replaced() {
    let w = workspace();
    let root = w.path();
    fs::write(root.join("x.log"), wide("A\r\nB\n", false)).unwrap();
    let v = decode(
        &cmd(
            root,
            &["read", "x.log", "--lines", "1-2", "--max-scan-bytes", "9"],
        )
        .output()
        .unwrap(),
        5,
    );
    assert_eq!(v["items"], json!([{"at":{"line":1},"value":"A"}]));
    assert_eq!(v["state"], "partial");
    for bad in [vec![255, 254, 0, 216], vec![254, 255, 0, 65, 0]] {
        fs::write(root.join("bad.txt"), &bad).unwrap();
        let failure = decode(
            &cmd(root, &["read", "bad.txt", "--lines", "1"])
                .output()
                .unwrap(),
            3,
        );
        assert_eq!(failure["error"]["code"], "INVALID_DATA");
        assert_eq!(
            run(root, &["read", "bad.txt", "--view", "bytes"])["items"][0]["data_b64"],
            STANDARD.encode(bad)
        );
    }
    fs::write(root.join("no-bom.log"), [65, 0, 66, 0]).unwrap();
    assert_eq!(run(root, &["inspect", "no-bom.log"])["format"], "binary");
}

#[test]
fn utf16_surrogate_pair_across_a_block_boundary_stays_intact() {
    let w = workspace();
    let root = w.path();
    let text = format!("{}🚀\r\nnext", "x".repeat(32766));
    fs::write(root.join("large.log"), wide(&text, false)).unwrap();
    let first = run(
        root,
        &["read", "large.log", "--lines", "1", "--max-bytes", "40000"],
    );
    assert_eq!(
        first["items"][0]["value"],
        text.split_once("\r\n").unwrap().0
    );
    assert_eq!(
        run(root, &["read", "large.log", "--lines", "2"])["items"][0]["value"],
        "next"
    );
}

#[test]
fn original_slice_reopens_using_the_source_encoding_in_its_receipt() {
    let w = workspace();
    let root = w.path();
    let input = wide("{\"s\":\"x\"}\r\n{\"s\":\"证据\"}\r\n", false);
    fs::write(root.join("run.jsonl"), &input).unwrap();
    let receipt = run(
        root,
        &["write", "part.jsonl", "--from", "run.jsonl", "--lines", "2"],
    );
    assert_eq!(fs::read(root.join("part.jsonl")).unwrap(), &input[24..]);
    assert_eq!(receipt["source"]["encoding"], "utf-16le");
    assert_eq!(receipt["source"]["lines"], "2");
    let part = run(
        root,
        &[
            "query",
            "part.jsonl",
            "--encoding",
            receipt["source"]["encoding"].as_str().unwrap(),
            "--select",
            "s",
        ],
    );
    assert_eq!(part["items"][0]["value"]["s"], "证据");
}

#[test]
fn explicit_encoding_makes_unmarked_data_readable_without_changing_the_payload() {
    let w = workspace();
    let root = w.path();
    let data = wide("首行\n目标🚀\n", true);
    let text = &data[2..];
    fs::write(root.join("part.txt"), text).unwrap();
    let hit = run(
        root,
        &[
            "search",
            "part.txt",
            "--encoding",
            "utf-16be",
            "--contains",
            "目标",
        ],
    );
    assert_eq!(hit["items"][0]["at"]["line"], 2);
    let copy = run(
        root,
        &[
            "write",
            "second",
            "--from",
            "part.txt",
            "--encoding",
            "utf-16be",
            "--lines",
            "2",
        ],
    );
    assert_eq!(copy["source"]["encoding"], "utf-16be");
    assert_eq!(fs::read(root.join("second")).unwrap(), &text[6..]);
    let pipe_data = wide("{\"a\":2}", true);
    let result = decode(
        &pipe(
            root,
            &["read", "-", "--path", "/a", "--encoding", "utf-16be"],
            &pipe_data[2..],
        ),
        0,
    );
    assert_eq!(result["items"][0]["value"], 2);
    let conflict = decode(
        &pipe(
            root,
            &["read", "-", "--as", "text", "--encoding", "utf-16le"],
            &data,
        ),
        3,
    );
    assert_eq!(conflict["error"]["code"], "INVALID_DATA");
    decode(
        &cmd(
            root,
            &["read", "part.txt", "--bytes", "0:1", "--encoding", "utf-8"],
        )
        .output()
        .unwrap(),
        2,
    );
}

#[test]
fn utf8_bom_is_hidden_from_text_and_preserved_in_raw_output() {
    let w = workspace();
    let root = w.path();
    let data = b"\xef\xbb\xbfhey\r\nthere";
    fs::write(root.join("bom.txt"), data).unwrap();
    assert_eq!(
        run(root, &["read", "bom.txt", "--lines", "1"])["items"][0]["value"],
        "hey"
    );
    let raw = cmd(
        root,
        &[
            "write",
            "-",
            "--from",
            "bom.txt",
            "--lines",
            "1",
            "--receipt",
        ],
    )
    .output()
    .unwrap();
    assert_eq!(raw.stdout, &data[..8]);
    let receipt: serde_json::Value = serde_json::from_slice(&raw.stderr).unwrap();
    assert_eq!(receipt["source"]["encoding"], "utf-8");
}

#[test]
fn a_bom_is_not_a_line_but_a_bom_followed_by_a_newline_is() {
    let tmp = workspace();
    let r = tmp.path();
    for bom in [b"\xef\xbb\xbf".to_vec(), wide("", false), wide("", true)] {
        let mut blank = bom.clone();
        match bom.as_slice() {
            [0xff, 0xfe] => blank.extend(b"\n\0"),
            [0xfe, 0xff] => blank.extend(b"\0\n"),
            _ => blank.push(b'\n'),
        }
        let args = ["write", "-", "--from", "-", "--lines", "1", "--receipt"];
        let p = pipe(r, &args, &bom);
        assert_eq!(p.status.code(), Some(2));
        assert!(p.stdout.is_empty());
        assert_eq!(
            decode(&pipe(r, &["read", "-", "--lines", "1"], &bom), 0)["items"],
            json!([])
        );
        let p = pipe(r, &args, &blank);
        assert!(p.status.success());
        assert_eq!(p.stdout, blank);
        let p = pipe(r, &["write", "-", "--from", "-"], &bom);
        assert!(p.status.success());
        assert_eq!(p.stdout, bom);
    }
}
