mod common;
use base64::{engine::general_purpose::STANDARD, Engine};
use common::*;
use flate2::{write::GzEncoder, Compression};
use serde_json::{json, Value};
use std::{
    fs,
    io::{Cursor, Write},
    path::Path,
};
use zip::{write::SimpleFileOptions, ZipWriter};

const CSV: &str = "name,status\napple,200\n梨,503\npeach,400\n";
const MEMBER: &str = "reports/服务.csv";
fn gzip(data: &[u8]) -> Vec<u8> {
    let mut out = GzEncoder::new(Vec::new(), Compression::fast());
    out.write_all(data).unwrap();
    out.finish().unwrap()
}
fn zipped(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    for (i, (name, data)) in files.iter().enumerate() {
        let method = if i % 2 == 0 {
            zip::CompressionMethod::Deflated
        } else {
            zip::CompressionMethod::Stored
        };
        writer
            .start_file(
                *name,
                SimpleFileOptions::default().compression_method(method),
            )
            .unwrap();
        writer.write_all(data).unwrap();
    }
    writer.finish().unwrap().into_inner()
}
fn fixture(dir: &Path) {
    fs::write(
        dir.join("data.zip"),
        zipped(&[
            (MEMBER, CSV.as_bytes()),
            ("notes.txt", b"first\nlast\n"),
            ("none.bin", b""),
        ]),
    )
    .unwrap();
    let mut csv = gzip(b"name,status\napple,200\n");
    csv.extend(gzip("梨,503\npeach,400\n".as_bytes()));
    fs::write(dir.join("events.csv.gz"), csv).unwrap();
}
fn reject(dir: &Path, args: &[&str], code: &str) {
    let out = cmd(dir, args).output().unwrap();
    assert!(!out.status.success(), "{args:?}");
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["error"]["code"], code, "{args:?} {v}");
}
#[test]
fn list_select_query_and_reopen_zip_entries_without_writing_them() {
    let w = workspace();
    let d = w.path();
    fixture(d);
    let info = run(d, &["inspect", "data.zip"]);
    assert_eq!(info["format"], "zip");
    assert_eq!(info["views"], json!(["bytes", "entries"]));
    let page = run(d, &["read", "data.zip", "--limit", "1"]);
    assert_eq!(page["items"][0]["name"], MEMBER);
    assert_eq!(page["items"][0]["size_bytes"], CSV.len());
    assert_eq!(page["items"][0]["readable"], true);
    assert_eq!(page["state"], "more");
    let next = run(
        d,
        &[
            "read",
            "data.zip",
            "--cursor",
            page["next"].as_str().unwrap(),
        ],
    );
    assert_eq!(next["items"][0]["name"], "notes.txt");
    let hit = run(d, &["search", "data.zip", "--contains", "服务", "--count"]);
    assert_eq!(hit["count"], 1);
    let pos = run(
        d,
        &["search", "data.zip", "--contains", "notes", "--locations"],
    );
    assert_eq!(
        pos["items"][0],
        json!({"name":"notes.txt","at":{"entry":2}})
    );
    let schema = run(d, &["inspect", "data.zip", "--member", MEMBER, "--fields"]);
    assert_eq!(schema["member"], MEMBER);
    assert_eq!(schema["fields"]["status"], json!(["string"]));
    let row = run(
        d,
        &[
            "query",
            "data.zip",
            "--member",
            MEMBER,
            "--where",
            "status >= 500",
            "--select",
            "name",
            "--offsets",
        ],
    );
    assert_eq!(row["member"], MEMBER);
    assert_eq!(row["items"][0]["value"], json!({"name":"梨"}));
    assert_eq!(row["items"][0]["at"]["row"], 2);
    assert_eq!(row["items"][0]["at"]["start"], 22);
    let full = run(
        d,
        &[
            "read",
            "data.zip",
            "--member",
            MEMBER,
            "--full",
            "--compact",
        ],
    );
    assert_eq!(full["member"], MEMBER);
    assert_eq!(full["text"], CSV);
    assert_eq!(full["version"], schema["version"]);
    let raw = run(d, &["read", "data.zip", "--full"]);
    assert_eq!(
        STANDARD.decode(raw["data_b64"].as_str().unwrap()).unwrap(),
        fs::read(d.join("data.zip")).unwrap()
    );
    assert!(raw.get("member").is_none());
    let empty = run(d, &["read", "data.zip", "--member", "none.bin", "--full"]);
    assert_eq!(empty["size_bytes"], 0);
    assert_eq!(fs::read_dir(d).unwrap().count(), 2);
}
#[test]
fn gzip_uses_the_outer_stem_concatenates_streams_and_preserves_original_bytes() {
    let w = workspace();
    let d = w.path();
    fixture(d);
    let info = run(d, &["inspect", "events.csv.gz"]);
    assert_eq!(info["format"], "gzip");
    assert_eq!(info["member"], "events.csv");
    let meta = run(d, &["inspect", "events.csv.gz", "--fields"]);
    assert_eq!(meta["format"], "csv");
    let n = run(d, &["query", "events.csv.gz", "--count"]);
    assert_eq!(n["count"], 3);
    assert_eq!(n["member"], "events.csv");
    let rev = run(
        d,
        &[
            "search",
            "events.csv.gz",
            "--reverse",
            "--contains",
            "pea",
            "--first",
        ],
    );
    assert_eq!(rev["items"][0]["value"], "peach,400");
    assert_eq!(rev["items"][0]["at"]["from_end"], 1);
    let raw = run(d, &["read", "events.csv.gz", "--full"]);
    let bytes = fs::read(d.join("events.csv.gz")).unwrap();
    assert_eq!(
        STANDARD.decode(raw["data_b64"].as_str().unwrap()).unwrap(),
        bytes
    );
    let view = run(
        d,
        &["read", "events.csv.gz", "--member", "events.csv", "--full"],
    );
    assert_eq!(view["text"], CSV);
    let cap = bytes.len() + CSV.len();
    let count = run(
        d,
        &[
            "query",
            "events.csv.gz",
            "--count",
            "--max-scan-bytes",
            &cap.to_string(),
        ],
    );
    assert_eq!(count["exact"], true);
    let bounded = decode(
        &cmd(
            d,
            &[
                "query",
                "events.csv.gz",
                "--count",
                "--max-scan-bytes",
                &(cap - 1).to_string(),
            ],
        )
        .output()
        .unwrap(),
        5,
    );
    assert_eq!(bounded["state"], "partial");
    assert_eq!(bounded["exact"], false);
    assert_eq!(bounded.get("version"), Some(&Value::Null));
    assert!(count["version"].is_string());
    reject(
        d,
        &["read", "events.csv.gz", "--member", "oops.txt"],
        "NOT_FOUND",
    );
    fs::write(d.join("broken.gz"), &bytes[..bytes.len() - 2]).unwrap();
    reject(d, &["read", "broken.gz"], "INVALID_DATA");
    assert!(run(d, &["read", "broken.gz", "--full"])["data_b64"].is_string());
}
#[test]
fn members_are_local_data_never_paths_and_cursors_are_scoped() {
    let w = workspace();
    let d = w.path();
    fixture(d);
    let first = run(d, &["read", "data.zip", "--member", MEMBER, "--limit", "1"]);
    let cursor = first["next"].as_str().unwrap();
    let next = run(
        d,
        &[
            "read", "data.zip", "--member", MEMBER, "--limit", "2", "--cursor", cursor,
        ],
    );
    assert_eq!(next["items"][0]["value"]["name"], "梨");
    reject(
        d,
        &[
            "read",
            "data.zip",
            "--member",
            "notes.txt",
            "--cursor",
            cursor,
        ],
        "STALE_CURSOR",
    );
    reject(d, &["read", "data.zip", "--member", "no.file"], "NOT_FOUND");
    for name in [
        "../secret",
        "/etc/data",
        r"..\file",
        "a//b",
        "x:y",
        "a/./b",
        "./notes.txt",
        "",
    ] {
        reject(
            d,
            &["read", "data.zip", "--member", name],
            "INVALID_ARGUMENT",
        );
    }
    fs::write(
        d.join("bad.zip"),
        zipped(&[("../secret", b"not a disk file")]),
    )
    .unwrap();
    let listing = run(d, &["read", "bad.zip"]);
    assert_eq!(listing["items"][0]["readable"], false);
    reject(
        d,
        &["write", "out.txt", "--from", "data.zip", "--member", MEMBER],
        "INVALID_ARGUMENT",
    );
    assert!(!d.join("out.txt").exists());
    let mut duplicates = zipped(&[("fileA.txt", b"first"), ("fileB.txt", b"second")]);
    for i in 0..duplicates.len() - 9 {
        if &duplicates[i..i + 9] == b"fileB.txt" {
            duplicates[i + 4] = b'A';
        }
    }
    fs::write(d.join("duplicate.zip"), duplicates).unwrap();
    reject(
        d,
        &["read", "duplicate.zip", "--member", "fileA.txt"],
        "INVALID_DATA",
    );
}
#[test]
fn mcp_and_batches_can_read_compressed_reports_and_embedded_office() {
    let w = workspace();
    let d = w.path();
    fixture(d);
    fs::write(
        d.join("report.zip"),
        zipped(&[
            ("work.xlsx", include_bytes!("../examples/traffic.xlsx")),
            ("talk.pptx", include_bytes!("../examples/incident.pptx")),
        ]),
    )
    .unwrap();
    let mut requests = String::new();
    for (id,(tool,args)) in [
        ("io_inspect",json!({"resource":"data.zip","member":MEMBER,"fields":true})),
        ("io_query",json!({"resource":"events.csv.gz","where":["status = 503"],"count":true})),
        ("io_read",json!({"resource":"report.zip","member":"work.xlsx","cells":"B22:C22"})),
        ("io_read",json!({"resource":"report.zip","member":"talk.pptx","view":"slides","range":{"first":3,"last":3}})),
        ("io_search",json!({"resource":"data.zip","contains":"notes","view":"entries"})),
        ("io_read",json!({"resource":["data.zip","events.csv.gz"]})),
    ].into_iter().enumerate(){
        let msg=json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{
            "_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}},
            "name":tool,"arguments":args}});
        requests.push_str(&format!("{msg}\n"));
    }
    let out = pipe(d, &["mcp", "--root", "."], requests.as_bytes());
    let replies = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|s| {
            let v: Value = serde_json::from_str(s).unwrap();
            assert_eq!(v["result"]["isError"], false, "{v}");
            v["result"]["structuredContent"].clone()
        })
        .collect::<Vec<_>>();
    assert_eq!(replies[0]["format"], "csv");
    assert_eq!(replies[1]["count"], 1);
    assert_eq!(replies[2]["items"][0]["value"], json!({"B":"web","C":503}));
    assert!(replies[3]["items"][0]["value"]
        .as_str()
        .unwrap()
        .contains("20\t503\t21\t22"));
    assert_eq!(replies[4]["items"][0]["name"], "notes.txt");
    assert_eq!(replies[5]["items"][0]["view"], "entries");
    assert_eq!(replies[5]["items"][1]["member"], "events.csv");
}

#[test]
fn changing_the_container_invalidates_cursors_even_when_one_member_survives() {
    let w = workspace();
    let d = w.path();
    fixture(d);
    let before = run(d, &["read", "data.zip", "--member", MEMBER, "--limit", "1"]);
    let page = before["next"].as_str().unwrap();
    let after = zipped(&[(MEMBER, CSV.as_bytes()), ("new.csv", CSV.as_bytes())]);
    fs::write(d.join("data.zip"), after).unwrap();
    reject(
        d,
        &["read", "data.zip", "--member", MEMBER, "--cursor", page],
        "STALE_CURSOR",
    );
    let first = run(d, &["inspect", "data.zip", "--member", MEMBER]);
    let other = run(d, &["inspect", "data.zip", "--member", "new.csv"]);
    assert_ne!(first["version"], before["version"]);
    assert_ne!(first["version"], other["version"]);
    let locations = run(
        d,
        &[
            "search",
            "data.zip",
            "--member",
            MEMBER,
            "--contains",
            "503",
            "--locations",
        ],
    );
    assert_eq!(locations["member"], MEMBER);
    assert_eq!(locations["items"][0]["at"]["line"], 3);
    assert!(locations["items"][0].get("value").is_none());
}

#[test]
fn office_packages_reject_ambiguous_duplicate_document_parts() {
    let temp = workspace();
    let d = temp.path();
    let xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>text</w:t></w:r></w:p></w:body></w:document>"#;
    let mut archive = zipped(&[("word/document.xml", xml), ("word/documenX.xml", xml)]);
    let marker = b"word/documenX.xml";
    for i in 0..=archive.len() - marker.len() {
        if archive[i..].starts_with(marker) {
            archive[i + 12] = b't';
        }
    }
    fs::write(d.join("ambiguous.docx"), archive).unwrap();
    reject(d, &["read", "ambiguous.docx"], "INVALID_DATA");
}

#[test]
fn damaged_members_and_nonregular_entries_do_not_silently_return_data() {
    let w = workspace();
    let d = w.path();
    let mut data = zipped(&[("a", b"unused"), ("b", b"unique-payload")]);
    let pos = data
        .windows(14)
        .position(|s| s == b"unique-payload")
        .unwrap();
    data[pos] ^= 0x20;
    fs::write(d.join("damaged.zip"), data).unwrap();
    reject(d, &["read", "damaged.zip", "--member", "b"], "INVALID_DATA");
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    writer
        .add_symlink("file.csv", "../other.csv", SimpleFileOptions::default())
        .unwrap();
    let data = writer.finish().unwrap().into_inner();
    fs::write(d.join("link.zip"), data).unwrap();
    let info = run(d, &["read", "link.zip"]);
    assert_eq!(info["items"][0]["readable"], false);
    assert_eq!(info["items"][0]["kind"], "symlink");
    reject(
        d,
        &["read", "link.zip", "--member", "file.csv"],
        "UNSUPPORTED",
    );
}

#[test]
fn oversized_expansion_is_bounded_and_raw_input_remains_accessible() {
    let w = workspace();
    let d = w.path();
    let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
    for _ in 0..512 {
        encoder.write_all(&[0u8; 65536]).unwrap();
    }
    encoder.write_all(&[0]).unwrap();
    let compressed = encoder.finish().unwrap();
    fs::write(d.join("large.txt.gz"), &compressed).unwrap();
    reject(d, &["read", "large.txt.gz", "--limit", "1"], "INPUT_LIMIT");
    let raw = run(d, &["read", "large.txt.gz", "--bytes", "0:2"]);
    assert_eq!(raw["items"][0]["data_b64"], "H4s=");
}

fn zip_legacy(bytes: &mut [u8], placeholder: &str, replacement: &[u8]) {
    assert_eq!(placeholder.len(), replacement.len());
    let mut count = 0;
    for i in 0..=bytes.len() - placeholder.len() {
        if &bytes[i..i + placeholder.len()] == placeholder.as_bytes() {
            bytes[i..i + placeholder.len()].copy_from_slice(replacement);
            count += 1;
        }
    }
    assert_eq!(count, 2);
}

#[test]
fn inferred_zip_names_follow_only_the_selected_document() {
    let w = workspace();
    let root = w.path();
    let book =
        fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/traffic.xlsx")).unwrap();
    // Without the UTF-8 flag these same bytes also spell a different GBK name.
    let mut zip = zipped(&[("XX.xlsx", &book)]);
    zip_legacy(&mut zip, "XX.xlsx", b"\xc3\xa9.xlsx");
    fs::write(root.join("odd.zip"), zip).unwrap();
    let list = run(root, &["read", "odd.zip"]);
    assert_eq!(list["name_encoding_inferred"], true);
    let forced = run(
        root,
        &["read", "odd.zip", "--view", "entries", "--encoding", "gbk"],
    );
    assert_ne!(list["items"][0]["name"], forced["items"][0]["name"]);
    let cell = run(root, &["read", "odd.zip", "--cells", "Requests!C22"]);
    let fields = run(
        root,
        &["inspect", "odd.zip", "--fields", "--sheet", "Requests"],
    );
    let count = run(
        root,
        &[
            "query",
            "odd.zip",
            "--sheet",
            "Requests",
            "--count",
            "--compact",
        ],
    );
    for v in [&cell, &fields, &count] {
        assert_eq!(v["member"], list["items"][0]["name"]);
        assert_eq!(v["name_encoding_inferred"], true, "{v}");
        assert_eq!(v["version"], cell["version"]);
    }
    assert_eq!(cell["items"][0]["value"]["C"], 503);
    assert_eq!(count["count"], 24);
    assert_eq!(count["exact"], true);

    // Naming the same member explicitly must still accept the cursor.
    let page = run(
        root,
        &["read", "odd.zip", "--cells", "C21:C22", "--limit", "1"],
    );
    let next = run(
        root,
        &[
            "read",
            "odd.zip",
            "--cells",
            "C21:C22",
            "--member",
            page["member"].as_str().unwrap(),
            "--cursor",
            page["next"].as_str().unwrap(),
        ],
    );
    assert_eq!(next["items"][0]["value"]["C"], 503);
    assert!(next.get("name_encoding_inferred").is_none());

    let mut mixed = zipped(&[("XX.txt", b"data"), ("book.xlsx", &book)]);
    zip_legacy(&mut mixed, "XX.txt", b"\xc3\xa9.txt");
    fs::write(root.join("mixed.zip"), mixed).unwrap();
    let normal = run(
        root,
        &[
            "read",
            "mixed.zip",
            "--sheet",
            "Requests",
            "--rows",
            "22",
            "--packed",
        ],
    );
    assert_eq!(normal["member"], "book.xlsx");
    assert!(normal.get("name_encoding_inferred").is_none());
    assert_eq!(normal["items"][0][0], 22);
}

#[test]
fn zip_legacy_names_are_consistent_for_listing_search_content_and_updates() {
    let w = workspace();
    let d = w.path();
    let mut bytes = zipped(&[
        ("XXXXXXXX.txt", "合格率 99.5%\n".as_bytes()),
        ("a/YYYY.txt", b"keep"),
        ("a/原有.txt", b"utf8"),
    ]);
    zip_legacy(&mut bytes, "XXXXXXXX", b"\xca\xb5\xd1\xe9\xb1\xa8\xb8\xe6");
    zip_legacy(&mut bytes, "YYYY", b"\xb1\xa8\xb8\xe6");
    fs::write(d.join("cn.zip"), &bytes).unwrap();
    let name = "实验报告.txt";
    let got = run(d, &["read", "cn.zip", "--compact"]);
    assert_eq!(got["items"][0]["name"], name);
    assert_eq!(got["items"][0]["name_encoding"], "gbk");
    assert_eq!(got["items"][1]["name"], "a/报告.txt");
    assert_eq!(got["items"][2]["name"], "a/原有.txt");
    let search = ["search", "cn.zip", "--contains", "报告", "--count"];
    let count = decode(&pipe(d, &search, b""), 5);
    assert_eq!(count["name_encoding_inferred"], true);
    assert_eq!(count["count"], 2);
    assert_eq!(count["exact"], false, "{count}");
    let forced = run(
        d,
        &[&search[..], &["--view", "entries", "--encoding", "gbk"]].concat(),
    );
    assert_eq!(forced["count"], 2);
    assert_eq!(forced["exact"], true);
    let got = run(d, &["read", "cn.zip", "--member", name]);
    assert_eq!(got["items"][0]["value"], "合格率 99.5%");
    run(
        d,
        &[
            "edit", "cn.zip", "--member", name, "--old", "99.5", "--new", "99.8", "--output",
            "copy.zip",
        ],
    );
    assert_eq!(fs::read(d.join("cn.zip")).unwrap(), bytes);
    for (file, text) in [
        (name, "合格率 99.8%"),
        ("a/报告.txt", "keep"),
        ("a/原有.txt", "utf8"),
    ] {
        assert_eq!(
            run(d, &["read", "copy.zip", "--member", file])["items"][0]["value"],
            text
        );
    }
    let mut z = zip::ZipArchive::new(Cursor::new(fs::read(d.join("copy.zip")).unwrap())).unwrap();
    assert_eq!(z.by_name("a/报告.txt").unwrap().name(), "a/报告.txt");
}

#[test]
fn unflagged_utf8_cp437_and_colliding_decoded_names() {
    let w = workspace();
    let d = w.path();
    let mut data = zipped(&[("XXXXXX.txt", b"utf8"), ("cafZ.txt", b"western")]);
    zip_legacy(&mut data, "XXXXXX", "中文".as_bytes());
    zip_legacy(&mut data, "cafZ", b"caf\x82");
    fs::write(d.join("odd.zip"), data).unwrap();
    for (name, content) in [("中文.txt", "utf8"), ("café.txt", "western")] {
        assert_eq!(
            run(d, &["read", "odd.zip", "--member", name])["items"][0]["value"],
            content
        );
    }
    let mut collision = zipped(&[("XXXX.txt", b"gbk"), ("报告.txt", b"other")]);
    zip_legacy(&mut collision, "XXXX", b"\xb1\xa8\xb8\xe6");
    fs::write(d.join("collision.zip"), collision).unwrap();
    for params in [
        &["read", "collision.zip"][..],
        &["read", "collision.zip", "--member", "报告.txt"],
        &[
            "edit",
            "collision.zip",
            "--member",
            "报告.txt",
            "--old",
            "other",
            "--new",
            "new",
            "--output",
            "bad.zip",
        ],
    ] {
        assert!(!cmd(d, params).output().unwrap().status.success());
        assert!(!d.join("bad.zip").exists());
    }
}

#[test]
fn explicit_document_position_reads_the_unique_zip_member_with_the_same_provenance() {
    let w = workspace();
    let d = w.path();
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
    fs::copy(examples.join("incident.zip"), d.join("incident.zip")).unwrap();
    for (member, selector, position) in [
        ("reports/traffic.xlsx", "--cells", "C22"),
        ("reports/traffic.xlsx", "--view", "sheets"),
        ("reports/incident.pdf", "--pages", "2"),
        ("reports/incident.docx", "--paragraphs", "14"),
        ("reports/incident.pptx", "--slides", "3"),
    ] {
        let want = run(
            d,
            &[
                "read",
                "incident.zip",
                "--member",
                member,
                selector,
                position,
                "--compact",
            ],
        );
        let got = run(
            d,
            &["read", "incident.zip", selector, position, "--compact"],
        );
        assert_eq!(got["member"], member);
        assert_eq!(got, want);
    }
    let first = run(
        d,
        &["read", "incident.zip", "--pages", "1-2", "--limit", "1"],
    );
    assert_eq!(first["state"], "more");
    let cursor = first["next"].as_str().unwrap();
    let continued = run(
        d,
        &["read", "incident.zip", "--pages", "1-2", "--cursor", cursor],
    );
    assert_eq!(continued["items"][0]["at"]["page"], 2);
    assert_eq!(continued["version"], first["version"]);
    assert_eq!(
        continued,
        run(
            d,
            &[
                "read",
                "incident.zip",
                "--member",
                "reports/incident.pdf",
                "--pages",
                "1-2",
                "--cursor",
                cursor
            ]
        )
    );
    assert_eq!(run(d, &["read", "incident.zip"])["view"], "entries");
    let caps = run(d, &["inspect", "incident.zip", "--capabilities"]);
    assert!(caps["operations"]["read"]
        .as_array()
        .unwrap()
        .contains(&json!("cells")));
    assert!(caps["limits"]
        .as_array()
        .unwrap()
        .contains(&json!("unique_document_or_member")));
    let bytes = fs::metadata(d.join("incident.zip")).unwrap().len();
    reject(
        d,
        &[
            "read",
            "incident.zip",
            "--cells",
            "C22",
            "--max-scan-bytes",
            &bytes.to_string(),
        ],
        "SCAN_LIMIT",
    );
    assert_eq!(fs::read_dir(d).unwrap().count(), 1);
}

#[test]
fn zip_counts_keep_their_scope_when_the_scan_stops_before_the_first_match() {
    let w = workspace();
    let d = w.path();
    let len = fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/incident.zip"),
        d.join("case.zip"),
    )
    .unwrap()
    .to_string();
    for (op, selectors, view, member) in [
        (
            "query",
            &["--sheet", "Requests", "--count"][..],
            "records",
            "reports/traffic.xlsx",
        ),
        (
            "query",
            &["--sheet", "Requests", "--count-by", "service"],
            "records",
            "reports/traffic.xlsx",
        ),
        (
            "search",
            &["-e", "503", "--cells", "Requests!C22", "--count"],
            "cells",
            "reports/traffic.xlsx",
        ),
        (
            "search",
            &["-e", "web", "--view", "pages", "--count"],
            "pages",
            "reports/incident.pdf",
        ),
    ] {
        for cap in ["1", len.as_str()] {
            let mut args = vec![op, "case.zip", "--max-scan-bytes", cap];
            args.extend_from_slice(selectors);
            let implicit = decode(&cmd(d, &args).output().unwrap(), 5);
            assert_eq!(implicit["state"], "partial", "{args:?}");
            assert_eq!(implicit["exact"], false, "{implicit}");
            assert_eq!(implicit.get("version"), Some(&Value::Null), "{implicit}");
            assert_eq!(implicit["count"], 0);
            assert_eq!(implicit["view"], view);
            assert!(implicit.get("member").is_none() && implicit.get("names_only").is_none());
            args.extend(["--member", member]);
            let mut explicit = decode(&cmd(d, &args).output().unwrap(), 5);
            assert_eq!(
                explicit.as_object_mut().unwrap().remove("member"),
                Some(json!(member))
            );
            assert_eq!(implicit, explicit, "{args:?}");
        }
    }
    let names = cmd(
        d,
        &[
            "search",
            "case.zip",
            "-e",
            "web",
            "--count",
            "--compact",
            "--max-scan-bytes",
            "1",
        ],
    )
    .output()
    .unwrap();
    let names = decode(&names, 5);
    assert_eq!(names["names_only"], true);
    assert_eq!(names["exact"], false);
    assert_eq!(
        names["version"],
        run(d, &["inspect", "case.zip"])["version"]
    );
}

#[test]
fn invalid_document_options_are_rejected_before_scanning_the_archive() {
    let w = workspace();
    let d = w.path();
    fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/incident.zip"),
        d.join("case.zip"),
    )
    .unwrap();
    for (op, selectors) in [
        (
            "query",
            &["--sheet", "Requests", "--no-header", "--count"][..],
        ),
        ("query", &["--sheet", "Requests", "--pointers", "--count"]),
        ("read", &["--rows", "2-3"]),
        ("sample", &["--view", "records"]),
        ("search", &["-e", "web", "--rows", "2", "--count"]),
        ("read", &["--cells", "D3:A1"]),
        ("read", &["--sheet", "Requests", "--packed"]),
        (
            "inspect",
            &["--fields", "--sheet", "Requests", "--sample-rows", "1"],
        ),
        ("search", &["-e", "web", "--count", "--cells", "A0"]),
        (
            "search",
            &[
                "-e", "web", "--count", "--sheet", "Requests", "--cell", "XFE1",
            ],
        ),
        (
            "inspect",
            &["--fields", "--sheet", "Requests", "--no-header"],
        ),
        (
            "read",
            &["--sheet", "Requests", "--rows", "3", "--no-header"],
        ),
        (
            "search",
            &["-e", "web", "--count", "--reverse", "--sheet", "Requests"],
        ),
        (
            "search",
            &[
                "-e",
                "web",
                "--count",
                "--view",
                "pages",
                "--encoding",
                "utf-8",
            ],
        ),
    ] {
        let mut args = vec![op, "case.zip"];
        args.extend_from_slice(selectors);
        reject(d, &args, "INVALID_ARGUMENT");
        args.extend(["--max-scan-bytes", "1"]);
        reject(d, &args, "INVALID_ARGUMENT");
    }
    for member in [
        "reports/incident.pdf",
        "reports/incident.docx",
        "reports/incident.pptx",
    ] {
        let mut args = vec!["query", "case.zip", "--member", member, "--count"];
        reject(d, &args, "UNSUPPORTED");
        args.extend(["--max-scan-bytes", "1"]);
        reject(d, &args, "UNSUPPORTED");
    }
}

#[test]
fn query_reports_missing_members_before_recommending_a_different_tool() {
    let d = Path::new("examples");
    let bytes = fs::metadata(d.join("incident.zip"))
        .unwrap()
        .len()
        .to_string();
    for name in [
        "reports/nofile.pdf",
        "missing.docx",
        "old.pptx",
        "missing.jpg",
    ] {
        let mut args = vec!["query", "incident.zip", "--member", name, "--count"];
        reject(d, &args, "NOT_FOUND");
        // Allow the outer archive but no expanded data.
        args.extend(["--max-scan-bytes", &bytes]);
        reject(d, &args, "NOT_FOUND");
    }
    reject(
        d,
        &[
            "query",
            "incident.zip",
            "--member",
            "reports/incident.pdf",
            "--count",
            "--max-scan-bytes",
            &bytes,
        ],
        "UNSUPPORTED",
    );
    let out = cmd(
        d,
        &[
            "query",
            "incident.zip",
            "--member",
            "missing.pdf",
            "--count",
            "--max-scan-bytes",
            "1",
        ],
    )
    .output()
    .unwrap();
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["error"]["code"], "UNSUPPORTED");
    assert!(
        v["error"]["message"]
            .as_str()
            .unwrap()
            .contains("not checked"),
        "{v}"
    );
}

#[test]
fn a_loose_xml_file_cannot_mask_a_unique_office_member() {
    let w = workspace();
    let d = w.path();
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
    for (part, file, flag, position) in [
        ("xl/workbook.xml", "traffic.xlsx", "--cells", "Requests!C22"),
        ("word/document.xml", "incident.docx", "--paragraphs", "14"),
        ("ppt/presentation.xml", "incident.pptx", "--slides", "3"),
    ] {
        let doc = fs::read(examples.join(file)).unwrap();
        let package = zipped(&[(part, b"<metadata/>"), (file, &doc)]);
        fs::write(d.join("case.zip"), package).unwrap();
        let full = run(d, &["read", "case.zip", "--member", file, flag, position]);
        assert_eq!(run(d, &["read", "case.zip", flag, position]), full);
    }
}

#[test]
fn zip_document_selection_uses_file_extensions_and_skips_directory_entries() {
    let w = workspace();
    let d = w.path();
    let book = fs::read("examples/traffic.xlsx").unwrap();
    let args = ["read", "case.zip", "--cells", "Requests!C22"];
    let mut files: Vec<(&str, &[u8])> =
        vec![(".xlsx", &book), ("docs/.xlsx", &book), ("dir.xlsx/", b"")];
    fs::write(d.join("case.zip"), zipped(&files)).unwrap();
    reject(d, &args, "NOT_FOUND");

    let member = "docs/.report.XLSX";
    files.push((member, &book));
    fs::write(d.join("case.zip"), zipped(&files)).unwrap();
    let explicit = run(d, &[&args[..], &["--member", member]].concat());
    assert_eq!(run(d, &args), explicit);
}

#[test]
fn ambiguous_zip_selectors_offer_bounded_choices_without_reading_or_editing_a_guess() {
    let w = workspace();
    let d = w.path();
    let sheet =
        fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/traffic.xlsx")).unwrap();
    let original = zipped(&[
        ("a/工作簿.xlsx", &sheet),
        ("b/second.XLSX", b"not a workbook"),
    ]);
    fs::write(d.join("bundle.zip"), &original).unwrap();
    let raw = cmd(d, &["read", "bundle.zip", "--cells", "C22"])
        .output()
        .unwrap();
    let err = decode(&raw, 2);
    assert_eq!(err["error"]["code"], "INVALID_ARGUMENT");
    assert_eq!(
        err["error"]["choices"],
        json!({"field":"member","values":["a/工作簿.xlsx","b/second.XLSX"],"total":2})
    );
    assert!(err["error"]["message"]
        .as_str()
        .unwrap()
        .contains("--member"));
    let selected = run(
        d,
        &[
            "read",
            "bundle.zip",
            "--member",
            "a/工作簿.xlsx",
            "--cells",
            "C22",
        ],
    );
    assert_eq!(selected["items"][0]["value"]["C"], 503);
    let limited = cmd(
        d,
        &["read", "bundle.zip", "--cells", "C22", "--max-bytes", "200"],
    )
    .output()
    .unwrap();
    assert!(limited.stdout.len() <= 200);
    let body = decode(&limited, 2);
    assert!(body["error"].get("choices").is_none());
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("--member"),
        "{body}"
    );
    fs::write(d.join("only.zip"), zipped(&[("nested/test.xlsx", &sheet)])).unwrap();
    let before = fs::read(d.join("only.zip")).unwrap();
    let danger = cmd(
        d,
        &[
            "edit",
            "only.zip",
            "--cells",
            "C22",
            "--json",
            "42",
            "--dry-run",
        ],
    )
    .output()
    .unwrap();
    assert!(!danger.status.success());
    assert_eq!(fs::read(d.join("only.zip")).unwrap(), before);
    assert_eq!(fs::read(d.join("bundle.zip")).unwrap(), original);
    fs::write(d.join("unsafe.zip"), zipped(&[("../private.xlsx", &sheet)])).unwrap();
    let blocked = cmd(d, &["read", "unsafe.zip", "--cells", "C22"])
        .output()
        .unwrap();
    assert!(!blocked.status.success());
    assert!(!String::from_utf8_lossy(&blocked.stdout).contains("private"));
}

#[test]
fn wrong_sheet_name_returns_actual_choices_only_as_read_only_data() {
    let w = workspace();
    let d = w.path();
    fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/traffic.xlsx"),
        d.join("table.xlsx"),
    )
    .unwrap();
    let raw = cmd(
        d,
        &["read", "table.xlsx", "--sheet", "private", "--cells", "C22"],
    )
    .output()
    .unwrap();
    let err = decode(&raw, 3);
    assert_eq!(err["error"]["code"], "NOT_FOUND");
    assert_eq!(
        err["error"]["choices"],
        json!({"field":"sheet","values":["Requests","Services"],"total":2})
    );
    assert!(!err.to_string().contains("private"));
    let choice = err["error"]["choices"]["values"][0].as_str().unwrap();
    assert_eq!(
        run(
            d,
            &["read", "table.xlsx", "--sheet", choice, "--cells", "C22"]
        )["items"][0]["value"]["C"],
        503
    );
}

#[test]
fn optional_member_choices_cannot_displace_another_batch_result() {
    let w = workspace();
    let d = w.path();
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
    fs::copy(examples.join("incident.zip"), d.join("one.zip")).unwrap();
    let names: Vec<_> = (0..6)
        .map(|i| format!("{i}/{}.xlsx", "a".repeat(210)))
        .collect();
    let files: Vec<_> = names.iter().map(|n| (n.as_str(), &b"data"[..])).collect();
    fs::write(d.join("many.zip"), zipped(&files)).unwrap();
    let full = cmd(d, &["read", "many.zip", "--cells", "C22"])
        .output()
        .unwrap();
    let error = decode(&full, 2);
    assert_eq!(error["error"]["choices"]["total"], 6);
    assert_eq!(
        error["error"]["choices"]["values"]
            .as_array()
            .unwrap()
            .len(),
        4
    );
    for paths in [["many.zip", "one.zip"], ["one.zip", "many.zip"]] {
        let output = cmd(
            d,
            &[
                "read",
                paths[0],
                paths[1],
                "--cells",
                "C22",
                "--max-bytes",
                "1024",
            ],
        )
        .output()
        .unwrap();
        assert!(output.stdout.len() <= 1024);
        let body = decode(&output, 5);
        for (i, path) in paths.iter().enumerate() {
            let item = &body["items"][i];
            assert_eq!(item["resource"], *path);
            if *path == "one.zip" {
                assert_eq!(item["items"][0]["value"]["C"], 503, "{item}");
            } else {
                assert_eq!(item["error"]["code"], "INVALID_ARGUMENT");
                assert!(item["error"].get("choices").is_none());
            }
        }
    }
}

#[test]
fn a_zip_suffix_does_not_hide_the_document_itself_or_double_charge_the_scan() {
    let w = workspace();
    let d = w.path();
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
    for (file, selector, pos) in [
        ("incident.pdf", "--pages", "2"),
        ("incident.docx", "--paragraphs", "14"),
        ("incident.pptx", "--slides", "3"),
        ("traffic.xlsx", "--view", "sheets"),
        ("traffic.xlsx", "--cells", "C22"),
    ] {
        let n = fs::copy(examples.join(file), d.join(file)).unwrap();
        let want = run(d, &["read", file, selector, pos]);
        fs::rename(d.join(file), d.join("package.zip")).unwrap();
        let name = "package.zip";
        let exact = run(
            d,
            &[
                "read",
                name,
                selector,
                pos,
                "--max-scan-bytes",
                &n.to_string(),
            ],
        );
        assert_eq!(exact["items"], want["items"], "{file}");
        assert_eq!(exact["view"], want["view"], "{file}");
        assert_eq!(exact["version"], want["version"], "{file}");
        assert!(exact.get("member").is_none());
        reject(
            d,
            &[
                "read",
                name,
                selector,
                pos,
                "--max-scan-bytes",
                &(n - 1).to_string(),
            ],
            "SCAN_LIMIT",
        );
        fs::remove_file(d.join(name)).unwrap();
    }
}

#[test]
fn prefixed_pdf_with_zip_suffix_keeps_the_original_bytes_and_scan_cost() {
    let tmp = workspace();
    let root = tmp.path();
    let pdf = fs::read("examples/incident.pdf").unwrap();
    for prefix in [
        b"\xef\xbb\xbf".as_slice(),
        b"\xef\xbb\xbf \r\n",
        b"prefix\n",
    ] {
        let bytes = [prefix, &pdf].concat();
        fs::write(root.join("raw.pdf"), &bytes).unwrap();
        let expected = run(root, &["read", "raw.pdf", "--pages", "2"]);
        fs::rename(root.join("raw.pdf"), root.join("raw.zip")).unwrap();
        let cap = bytes.len().to_string();
        let page = run(
            root,
            &["read", "raw.zip", "--pages", "2", "--max-scan-bytes", &cap],
        );
        assert_eq!(page["items"], expected["items"]);
        assert_eq!(page["version"], expected["version"]);
        assert!(page.get("member").is_none());
        let found = run(
            root,
            &[
                "search",
                "raw.zip",
                "--view",
                "pages",
                "-e",
                "web",
                "--count",
                "--max-scan-bytes",
                &cap,
            ],
        );
        assert_eq!(found["count"], 2);
        assert_eq!(found["exact"], true);
        reject(
            root,
            &[
                "read",
                "raw.zip",
                "--pages",
                "2",
                "--max-scan-bytes",
                &(bytes.len() - 1).to_string(),
            ],
            "SCAN_LIMIT",
        );
        assert_eq!(fs::read(root.join("raw.zip")).unwrap(), bytes);
    }
}

#[test]
fn an_outer_pdf_and_a_stored_pdf_have_distinct_positions() {
    let tmp = workspace();
    let root = tmp.path();
    let pdf = fs::read("examples/incident.pdf").unwrap();
    let zip = zipped(&[("note.txt", b"ok"), ("attachment.pdf", &pdf)]);
    let file = root.join("report.zip");
    let args = ["read", "report.zip", "--pages", "2"];
    fs::write(&file, [&pdf[..], &zip].concat()).unwrap();
    let outer = run(root, &args);
    assert!(outer.get("member").is_none());

    fs::write(&file, &zip).unwrap();
    let inner = run(root, &args);
    assert_eq!(inner["member"], "attachment.pdf");
    assert_eq!(inner["items"], outer["items"]);
    fs::write(&file, &zip[..zip.len() - 22]).unwrap();
    reject(root, &args, "INVALID_DATA");
}

#[test]
fn member_listings_and_invalid_array_pointers_fail_even_before_a_count() {
    let examples = Path::new("examples");
    for args in [
        vec![
            "search",
            "incident.zip",
            "--member",
            "logs/traffic.jsonl",
            "--view",
            "entries",
            "-e",
            "web",
        ],
        vec![
            "search",
            "traffic.jsonl.gz",
            "--view",
            "entries",
            "-e",
            "web",
        ],
        vec!["query", "settings.json", "--array", "targets"],
        vec!["query", "settings.json", "--array", "/bad~2escape"],
    ] {
        let mut query = args;
        query.push("--count");
        reject(examples, &query, "INVALID_ARGUMENT");
        query.extend(["--max-scan-bytes", "1"]);
        reject(examples, &query, "INVALID_ARGUMENT");
    }
}

#[test]
fn a_tiny_scan_allowance_cannot_hide_a_malformed_predicate() {
    let root = Path::new("examples");
    for args in [
        vec!["query", "incident.zip", "--sheet", "Requests"],
        vec!["query", "incident.zip", "--member", "reports/traffic.xlsx"],
        vec!["query", "traffic.xlsx"],
        vec!["query", "traffic.jsonl"],
        vec!["query", "jobs.csv"],
    ] {
        for bad in ["bad", "col > not_a_number"] {
            let args = [
                args.as_slice(),
                &["--where", bad, "--count", "--max-scan-bytes", "1"],
            ]
            .concat();
            let response = decode(&cmd(root, &args).output().unwrap(), 2);
            assert_eq!(response["error"]["code"], "INVALID_ARGUMENT");
        }
    }
    let valid = decode(
        &cmd(
            root,
            &[
                "query",
                "incident.zip",
                "--sheet",
                "Requests",
                "--where",
                "status > 499",
                "--count",
                "--max-scan-bytes",
                "1",
            ],
        )
        .output()
        .unwrap(),
        5,
    );
    assert_eq!(valid["exact"], false);
    assert_eq!(valid["state"], "partial");
}

#[test]
fn zip_position_can_drive_sheet_discovery_search_and_query_without_picking_another_member() {
    let w = workspace();
    let d = w.path();
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
    fs::copy(examples.join("incident.zip"), d.join("case.ZIP")).unwrap();
    let book = "reports/traffic.xlsx";
    let calls = [
        (
            "inspect",
            book,
            vec!["--fields", "--sheet", "Requests", "--capabilities"],
        ),
        (
            "read",
            book,
            vec!["--sheet", "Requests", "--rows", "20-22", "--packed"],
        ),
        (
            "query",
            book,
            vec![
                "--sheet",
                "Requests",
                "--where",
                "status>=500",
                "--select",
                "request,status",
                "--limit",
                "2",
            ],
        ),
        ("search", book, vec!["--cells", "Requests!C22", "-e", "503"]),
        (
            "search",
            book,
            vec!["--sheet", "Services", "-e", "error_rate", "--locations"],
        ),
        (
            "search",
            "reports/incident.pdf",
            vec!["--view", "pages", "-e", "503", "--count"],
        ),
        (
            "search",
            "reports/incident.docx",
            vec!["--view", "paragraphs", "-e", "web", "--count"],
        ),
        (
            "search",
            "reports/incident.pptx",
            vec!["--view", "slides", "-e", "web", "--count"],
        ),
    ];
    for (op, member, fields) in calls {
        let mut opts = vec![op, "case.ZIP"];
        opts.extend_from_slice(&fields);
        let mut named = opts.clone();
        named.extend(["--member", member]);
        let expected = run(d, &named);
        let got = run(d, &opts);
        assert_eq!(got, expected, "{opts:?}");
        assert_eq!(got["member"], member);
        if op == "query" {
            assert_eq!(got["state"], "more");
            let token = got["next"].as_str().unwrap();
            opts.extend(["--cursor", token]);
            named.extend(["--cursor", token]);
            assert_eq!(run(d, &opts), run(d, &named));
        }
    }
    let info = run(d, &["inspect", "case.ZIP", "--capabilities"]);
    for key in ["inspect", "read", "query", "search"] {
        assert!(
            info["operations"][key]
                .as_array()
                .unwrap()
                .contains(&json!("sheet")),
            "{key} {info}"
        );
    }
    assert_eq!(
        run(d, &["search", "case.ZIP", "-e", "traffic.xlsx"])["view"],
        "entries"
    );
    reject(d, &["query", "case.ZIP", "--count"], "INVALID_ARGUMENT");

    // No sheet name, header or data value can break a tie between workbooks.
    let bytes = fs::read(examples.join("traffic.xlsx")).unwrap();
    fs::write(
        d.join("tie.zip"),
        zipped(&[("first.xlsx", &bytes), ("second.xlsx", b"invalid")]),
    )
    .unwrap();
    for mut args in [
        vec!["inspect", "tie.zip", "--fields"],
        vec!["query", "tie.zip", "--count"],
        vec!["search", "tie.zip", "-e", "503"],
    ] {
        args.extend(["--sheet", "Requests"]);
        let result = decode(&cmd(d, &args).output().unwrap(), 2);
        assert_eq!(result["error"]["choices"]["field"], "member");
        assert_eq!(result["error"]["choices"]["total"], 2);
        assert!(result.get("items").is_none());
    }
}

#[test]
fn direct_sheet_selection_preserves_the_identity_of_a_native_package_named_zip() {
    let w = workspace();
    let d = w.path();
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
    fs::copy(examples.join("traffic.xlsx"), d.join("direct.zip")).unwrap();
    let info = run(
        d,
        &[
            "inspect",
            "direct.zip",
            "--fields",
            "--sheet",
            "Requests",
            "--capabilities",
        ],
    );
    assert_eq!(info["coverage"], "sheet");
    assert!(info.get("member").is_none());
    // A direct sheet lookup does not make ZIP-suffixed edits or plan
    // steps understand a native workbook. Keep raw byte operations.
    let ops = &info["operations"];
    assert!(ops.get("edit").is_none(), "{ops}");
    assert_eq!(ops["inspect"], json!(["fields", "sheet"]));
    assert!(ops["query"].as_array().unwrap().contains(&json!("sheet")));
    assert!(ops["pipeline"].get("query").is_none());
    assert!(ops["pipeline"].get("search").is_none());
    assert_eq!(ops["pipeline"]["read"], json!(["bytes"]));
    assert!(info["limits"]
        .as_array()
        .unwrap()
        .contains(&json!("fields_and_records_require_sheet")));
    let rows = run(
        d,
        &[
            "query",
            "direct.zip",
            "--sheet",
            "Requests",
            "--where",
            "status>=500",
            "--count",
        ],
    );
    assert_eq!(rows["count"], 6);
    assert_eq!(rows["version"], info["version"]);
    assert!(rows.get("member").is_none());
    let row = run(
        d,
        &[
            "read",
            "direct.zip",
            "--sheet",
            "Requests",
            "--rows",
            "22",
            "--packed",
        ],
    );
    assert_eq!(row["view"], "records");
    assert_eq!(row["version"], info["version"]);
}

#[test]
fn zip_scope_distinguishes_name_misses_from_content_matches_even_in_compact_batches() {
    let w = workspace();
    let d = w.path();
    fs::copy("examples/incident.zip", d.join("case.zip")).unwrap();
    fs::write(d.join("plain.txt"), "web\n").unwrap();
    let search = |rest: &[&str]| {
        let mut a = vec!["search", "case.zip", "-e", "web", "--count", "--compact"];
        a.extend(rest);
        run(d, &a)
    };
    for v in [search(&[]), run(d, &["search", "case.zip", "-e", "web"])] {
        assert_eq!(v["names_only"], true, "{v}");
        assert_eq!(v["items"], json!([]));
    }
    let batch = run(
        d,
        &[
            "search",
            "case.zip",
            "plain.txt",
            "-e",
            "web",
            "--count",
            "--compact",
        ],
    );
    assert_eq!(batch["items"][0]["names_only"], true);
    assert_eq!(batch["items"][0]["count"], 0);
    assert!(batch["items"][1].get("names_only").is_none());
    for result in [
        search(&["--view", "pages"]),
        search(&["--member", "reports/incident.pdf"]),
    ] {
        assert_eq!(result["count"], 2, "{result}");
        assert_eq!(result["member"], "reports/incident.pdf");
        assert!(result.get("names_only").is_none());
    }
    assert!(run(d, &["read", "case.zip"]).get("names_only").is_none());
}

#[test]
fn tight_zip_search_retains_scope_and_version_before_listing_details() {
    let d = Path::new(".");
    for term in ["web", "report"] {
        let args = ["search", "examples/incident.zip", "-e", term, "--count"];
        let full = run(d, &args);
        assert_eq!(full["format"], "zip");
        assert_eq!(full["entries"], 5);
        // A version's token length varies across filesystems. Derive the
        // previous wire budget by removing only the new scope flag.
        let prior_tokens = |mut v: Value| {
            v.as_object_mut().unwrap().remove("names_only");
            tiktoken_rs::o200k_base_singleton()
                .encode_ordinary(&format!("{v}\n"))
                .len()
                .to_string()
        };
        let tokens = prior_tokens(full.clone());
        let compact_tokens = prior_tokens(run(
            d,
            &[
                "search",
                "examples/incident.zip",
                "-e",
                term,
                "--count",
                "--compact",
            ],
        ));
        for cap in [
            vec!["--max-bytes", "200"],
            vec!["--max-bytes", "197"],
            vec!["--compact", "--max-bytes", "131"],
            vec!["--max-tokens", tokens.as_str()],
            vec!["--compact", "--max-tokens", compact_tokens.as_str()],
        ] {
            let mut a = args.to_vec();
            a.extend(&cap);
            let v = run(d, &a);
            for k in [
                "names_only",
                "count",
                "exact",
                "version",
                "state",
                "items",
                "next",
            ] {
                assert_eq!(v.get(k), full.get(k), "{a:?} {v}");
            }
            if cap.last() == Some(&"200") {
                assert_eq!(v["entries"], 5);
            }
        }
    }
}

#[test]
fn zip_search_uses_space_for_matching_entries_before_optional_details() {
    let d = Path::new(".");
    for term in ["pdf", "report"] {
        let search = [
            "search",
            "examples/incident.zip",
            "-e",
            term,
            "--locations",
            "--limit",
            "1",
        ];
        let full = run(d, &search);
        let mut prior = full.clone();
        prior.as_object_mut().unwrap().remove("names_only");
        let cap = (prior.to_string().len() + 1).to_string();
        let mut args = search.to_vec();
        args.extend(["--max-bytes", &cap]);
        let hit = run(d, &args);
        assert_eq!(hit["names_only"], true);
        for k in ["items", "state", "next", "version"] {
            assert_eq!(hit.get(k), full.get(k), "{k}: {hit}");
        }
        if term == "report" {
            args.extend(["--cursor", hit["next"].as_str().unwrap()]);
            let next = run(d, &args);
            assert_eq!(next["names_only"], true);
            assert_ne!(next["items"][0]["name"], hit["items"][0]["name"]);
            assert_eq!(next["version"], hit["version"]);
        }
    }
}

#[test]
fn zip_fragment_budget_goes_to_match_data_before_listing_details() {
    let root = Path::new("examples");
    let base = ["search", "incident.zip", "-e", "reports", "--compact"];
    let full = run(root, &base);
    assert_eq!(full["items"].as_array().unwrap().len(), 4);
    for cap in [215, 218, 220] {
        let limit = cap.to_string();
        let mut page = Value::Null;
        let mut fragment = String::new();
        let mut items = Vec::<Value>::new();
        let mut calls = 0;
        loop {
            calls += 1;
            // Four small entries used to need 245 calls at 218 bytes.
            assert!(
                calls <= 32,
                "{cap} bytes, only {} complete entries",
                items.len()
            );
            let mut args = base.to_vec();
            args.extend(["--max-bytes", &limit]);
            if let Some(cursor) = page["next"].as_str() {
                args.extend(["--cursor", cursor]);
            }
            page = run(root, &args);
            assert!(page.to_string().len() < cap);
            assert_eq!(page["names_only"], true);
            assert_eq!(page["version"], full["version"]);
            if let Some(f) = page.get("fragment") {
                assert_eq!(f["offset"], fragment.len());
                fragment.push_str(f["text"].as_str().unwrap());
                if f["last"] == true {
                    items.push(serde_json::from_str(&fragment).unwrap());
                    fragment.clear();
                }
            } else {
                assert!(fragment.is_empty());
                items.extend(page["items"].as_array().unwrap().iter().cloned());
            }
            if page["state"] == "done" {
                break;
            }
            assert!(page["next"].is_string());
        }
        assert!(fragment.is_empty());
        assert_eq!(json!(items), full["items"]);
    }
}

#[test]
fn zip_search_keeps_long_names_resumable_at_tight_budgets() {
    let w = workspace();
    let d = w.path();
    let name = format!("{}.txt", "报告-🐾".repeat(16));
    fs::write(d.join("u.zip"), zipped(&[(&name, b"")])).unwrap();
    let args = ["search", "u.zip", "-e", "txt", "--locations"];
    let full = run(d, &args);
    for (compact, cap) in [(false, "304"), (true, "211")] {
        let mut a = args.to_vec();
        a.extend(["--max-bytes", cap]);
        if compact {
            a.push("--compact");
        }
        let mut page = run(d, &a);
        let mut data = Vec::new();
        loop {
            assert_eq!(page["names_only"], true);
            assert_eq!(page["version"], full["version"]);
            let f = &page["fragment"];
            assert_eq!(f["offset"], data.len());
            let part = if compact {
                f["text"].as_str().unwrap().as_bytes().to_vec()
            } else {
                STANDARD.decode(f["data_b64"].as_str().unwrap()).unwrap()
            };
            assert!(!part.is_empty());
            data.extend(part);
            assert!(data.len() <= full["items"][0].to_string().len());
            if page["state"] == "done" {
                break;
            }
            let mut next = a.clone();
            next.extend(["--cursor", page["next"].as_str().unwrap()]);
            page = run(d, &next);
        }
        assert_eq!(data, full["items"][0].to_string().as_bytes());
    }
}

#[test]
fn zip_rejects_incompatible_views_before_scanning_members() {
    let d = Path::new("examples");
    for (op, view) in [
        ("query", "sheets"),
        ("search", "sheets"),
        ("query", "cells"),
        ("query", "pages"),
    ] {
        let mut args = vec![op, "incident.zip", "--view", view, "--count"];
        if op == "search" {
            args.extend(["-e", "web"]);
        }
        for _ in 0..2 {
            let v = decode(&cmd(d, &args).output().unwrap(), 2);
            assert_eq!(v["error"]["code"], "INVALID_ARGUMENT", "{args:?} {v}");
            assert!(v.get("count").is_none());
            if view == "sheets" {
                assert!(
                    v["error"]["message"]
                        .as_str()
                        .unwrap()
                        .contains("read --view sheets"),
                    "{v}"
                );
            }
            args.extend(["--max-scan-bytes", "1"]);
        }
    }
    let sheets = run(d, &["read", "incident.zip", "--view", "sheets"]);
    assert_eq!(sheets["member"], "reports/traffic.xlsx");
    assert_eq!(sheets["items"][0]["value"], "Requests");
}

#[test]
fn zip_entry_encoding_is_checked_before_scanning_or_writing() {
    let w = workspace();
    let d = w.path();
    fs::write(d.join("one.zip"), zipped(&[("hello.txt", b"h\0i\0")])).unwrap();
    for enc in ["utf-16le", "utf-16be"] {
        for op in ["read", "search"] {
            let mut args = vec![op, "one.zip", "--encoding", enc, "--max-scan-bytes", "1"];
            if op == "search" {
                args.extend(["-e", "hello", "--count"]);
            }
            let err = decode(&pipe(d, &args, b""), 2);
            assert_eq!(err["error"]["code"], "INVALID_ARGUMENT");
            assert!(err.get("count").is_none());
        }
    }
    let member = run(
        d,
        &[
            "read",
            "one.zip",
            "--member",
            "hello.txt",
            "--encoding",
            "utf-16le",
            "--lines",
            "1",
        ],
    );
    assert_eq!(member["items"][0]["value"], "hi");

    fs::write(d.join("log.txt"), b"hello\n").unwrap();
    let plan = json!({"steps":[
        {"id":"r","op":"read","resource":"log.txt","lines":"1","return":"ref"},
        {"id":"w","op":"write","resource":"audit","from_ref":"r"},
        {"id":"bad","op":"search","resource":"one.zip","encoding":"utf-16le","contains":"hello","count":true}
    ]});
    let err = decode(
        &pipe(d, &["pipeline", "--stdin"], plan.to_string().as_bytes()),
        2,
    );
    assert_eq!(err["failed"], "bad");
    assert_eq!(err["completed"], 0);
    assert!(!d.join("audit").exists());
}

#[test]
fn zip_line_errors_distinguish_real_containers_from_text_and_members() {
    let w = workspace();
    let d = w.path();
    fs::write(d.join("case.zip"), zipped(&[("log.txt", b"h\0i\0")])).unwrap();
    fs::write(d.join("text.zip"), b"hello\n").unwrap();
    fs::write(d.join("wide.zip"), b"h\0i\0").unwrap();
    let args = ["read", "case.zip", "--lines", "1"];
    let err = decode(&pipe(d, &args, b""), 3);
    let msg = err["error"]["message"].as_str().unwrap();
    assert!(
        msg.contains("ZIP") && msg.contains("--member") && !msg.contains("utf-16"),
        "{msg}"
    );
    assert_eq!(
        run(d, &["read", "text.zip", "--lines", "1"])["items"][0]["value"],
        "hello"
    );
    for args in [
        vec!["read", "wide.zip", "--lines", "1"],
        vec!["read", "case.zip", "--member", "log.txt", "--lines", "1"],
    ] {
        let v = decode(&pipe(d, &args, b""), 3);
        assert!(
            v["error"]["message"].as_str().unwrap().contains("utf-16le"),
            "{v}"
        );
    }
}

#[test]
fn zip_line_hint_survives_a_buffer_refill() {
    let w = workspace();
    let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
    // ZIP64 avoids the 0x0a version byte of a regular stored entry.
    let options = SimpleFileOptions::default()
        .large_file(true)
        .compression_method(zip::CompressionMethod::Stored);
    archive.start_file("entry.txt", options).unwrap();
    archive.write_all(&vec![b'a'; 65536]).unwrap();
    let bytes = archive.finish().unwrap().into_inner();
    assert!(!bytes[..65536].contains(&b'\n'));
    fs::write(w.path().join("long.zip"), bytes).unwrap();
    let err = decode(
        &pipe(w.path(), &["read", "long.zip", "--lines", "1"], b""),
        3,
    );
    assert_eq!(err["error"]["code"], "INVALID_DATA");
    assert!(
        err["error"]["message"]
            .as_str()
            .unwrap()
            .contains("--member"),
        "{err}"
    );
}

#[test]
fn zip_json_pointer_hints_require_an_unselected_archive_and_its_signature() {
    let w = workspace();
    let d = w.path();
    fs::write(
        d.join("case.zip"),
        zipped(&[
            ("data.json", br#"{"logs":[{"id":1}]}"#),
            ("bad.json", b"bad"),
        ]),
    )
    .unwrap();
    fs::write(d.join("text.zip"), br#"{"logs":[{"id":1}]}"#).unwrap();
    fs::write(d.join("bad.zip"), b"{").unwrap();
    let message = |args: &[&str]| {
        let v = decode(&cmd(d, args).output().unwrap(), 3);
        assert_eq!(v["error"]["code"], "INVALID_DATA", "{v}");
        v["error"]["message"].as_str().unwrap().to_owned()
    };
    for args in [
        vec!["query", "case.zip", "--array", "/logs", "--count"],
        vec!["read", "case.zip", "--path", "/logs"],
        vec!["read", "case.zip", "--path", "/logs", "--offsets"],
    ] {
        let m = message(&args);
        assert!(
            m.contains("ZIP") && m.contains("--member") && !m.contains("--lines"),
            "{m}"
        );
    }
    for args in [
        vec!["read", "bad.zip", "--path", "/logs"],
        vec![
            "read", "case.zip", "--member", "bad.json", "--path", "/logs",
        ],
    ] {
        let m = message(&args);
        assert!(!m.contains("--member") && m.contains("strict JSON"), "{m}");
    }
    for args in [
        vec!["query", "text.zip", "--array", "/logs", "--count"],
        vec![
            "query",
            "case.zip",
            "--member",
            "data.json",
            "--array",
            "/logs",
            "--count",
        ],
    ] {
        assert_eq!(run(d, &args)["count"], 1);
    }
}

#[test]
fn zip_scope_query_teaches_the_two_supported_direct_selectors() {
    let w = workspace();
    let d = w.path();
    fs::copy("examples/incident.zip", d.join("case.zip")).unwrap();
    let v = decode(
        &cmd(d, &["query", "case.zip", "--count"]).output().unwrap(),
        2,
    );
    let msg = v["error"]["message"].as_str().unwrap();
    assert!(msg.contains("--sheet") && msg.contains("--member"), "{msg}");
}
