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
