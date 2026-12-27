mod common;
use common::*;
use serde_json::{json, Value};
use std::{
    fs,
    io::{Cursor, Read},
    path::Path,
};

fn reject(p: &Path, args: &[&str]) {
    let out = cmd(p, args).output().unwrap();
    assert!(!out.status.success(), "accepted {args:?}");
    let data: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(data["committed"], false, "{args:?} {data}");
}
fn member(p: &Path, name: &str, entry: &str) -> Vec<u8> {
    let mut z = zip::ZipArchive::new(Cursor::new(fs::read(p.join(name)).unwrap())).unwrap();
    let mut out = vec![];
    z.by_name(entry).unwrap().read_to_end(&mut out).unwrap();
    out
}

#[test]
fn image_create_crop_rotate_paint_and_convert() {
    let dir = workspace();
    let p = dir.path();
    let init = r##"{"size":[10,6],"background":"#204060","rects":[[1,1,2,2,"#ff0000"]]}"##;
    let info = run(p, &["write", "tile.png", "--json", init]);
    assert_eq!(info["width"], 10);
    assert_eq!(info["height"], 6);
    let src = fs::read(p.join("tile.png")).unwrap();
    let edit = r##"{"crop":[1,1,6,4],"rotate":90,"rects":[[0,4,2,2,"#00ff00"]]}"##;
    let args = ["edit", "tile.png", "--json", edit, "--output", "piece.webp"];
    let dry = run(p, &[&args[..], &["--dry-run"]].concat());
    assert_eq!(dry["width"], 4);
    assert_eq!(dry["height"], 6);
    assert!(!p.join("piece.webp").exists());
    run(
        p,
        &[&args[..], &["--if-plan", dry["plan"].as_str().unwrap()]].concat(),
    );
    let result = image::open(p.join("piece.webp")).unwrap().into_rgb8();
    assert_eq!(result.dimensions(), (4, 6));
    assert_eq!(result.get_pixel(3, 0).0, [255, 0, 0]);
    assert_eq!(result.get_pixel(0, 5).0, [0, 255, 0]);
    assert_eq!(result.get_pixel(1, 1).0, [32, 64, 96]);
    assert_eq!(fs::read(p.join("tile.png")).unwrap(), src);
    let out = run(
        p,
        &[
            "edit",
            "tile.png",
            "--json",
            r#"{"resize":[7,8],"quality":92}"#,
            "--output",
            "small.jpg",
        ],
    );
    assert_eq!(out["lossy"], true);
    assert_eq!(
        image::image_dimensions(p.join("small.jpg")).unwrap(),
        (7, 8)
    );
    let done = run(
        p,
        &[
            "edit",
            "tile.png",
            "--json",
            r#"{"max_edge":5}"#,
            "--backup",
            "tile.orig",
            "--if-version",
            info["version"].as_str().unwrap(),
        ],
    );
    assert_eq!(done["height"], 3);
    assert_eq!(fs::read(p.join("tile.orig")).unwrap(), src);
}

#[test]
fn image_wrong_bounds_animation_and_alpha_are_refused() {
    let dir = workspace();
    let p = dir.path();
    let init = r##"{"size":[3,3],"background":"#11223300"}"##;
    run(p, &["write", "t.png", "--json", init]);
    for spec in [
        r#"{"crop":[1,1,3,3]}"#,
        r#"{"resize":[50000,50000]}"#,
        r#"{"sharpen":15}"#,
        r#"{"rotate":90,"rotate":180}"#,
        r#"{"rotate":90}"#,
    ] {
        reject(p, &["edit", "t.png", "--json", spec, "--output", "bad.jpg"]);
    }
    let mut gif = vec![];
    {
        let mut enc = image::codecs::gif::GifEncoder::new(&mut gif);
        for _ in 0..2 {
            enc.encode_frame(image::Frame::new(image::RgbaImage::new(2, 2)))
                .unwrap();
        }
    }
    fs::write(p.join("animated.gif"), gif).unwrap();
    reject(
        p,
        &[
            "edit",
            "animated.gif",
            "--json",
            r#"{"rotate":180}"#,
            "--output",
            "flattened.png",
        ],
    );
    reject(p, &["write", "bad.jpg", "--text", "not a real JPEG"]);
    assert!(!p.join("bad.jpg").exists());
    assert!(!p.join("flattened.png").exists());
}

#[test]
fn zip_add_replace_and_edit_one_member() {
    let dir = workspace();
    let p = dir.path();
    let first = run(
        p,
        &[
            "write",
            "packet.zip",
            "--member",
            "data/config.json",
            "--text",
            r#"{ "id": 7, "ready": false }"#,
        ],
    );
    let next = run(
        p,
        &[
            "write",
            "packet.zip",
            "--mode",
            "append",
            "--member",
            "封面.docx",
            "--text",
            "草稿\n第二段",
            "--if-version",
            first["version"].as_str().unwrap(),
        ],
    );
    assert_eq!(
        run(p, &["read", "packet.zip", "--member", "封面.docx"])["items"][0]["value"],
        "草稿"
    );
    let doc = member(p, "packet.zip", "封面.docx");
    let args = [
        "edit",
        "packet.zip",
        "--member",
        "data/config.json",
        "--path",
        "/ready",
        "--json",
        "true",
        "--backup",
        "packet.bak",
    ];
    let preview = run(p, &[&args[..], &["--dry-run", "--show-changes"]].concat());
    assert_eq!(preview["member"], "data/config.json");
    assert_eq!(preview["offset_basis"], "member");
    assert!(!p.join("packet.bak").exists());
    let initial = fs::read(p.join("packet.zip")).unwrap();
    let done = run(
        p,
        &[&args[..], &["--if-plan", preview["plan"].as_str().unwrap()]].concat(),
    );
    assert_eq!(
        member(p, "packet.zip", "data/config.json"),
        br#"{ "id": 7, "ready": true }"#
    );
    assert_eq!(member(p, "packet.zip", "封面.docx"), doc);
    assert_eq!(fs::read(p.join("packet.bak")).unwrap(), initial);
    reject(
        p,
        &[
            "write",
            "packet.zip",
            "--mode",
            "append",
            "--member",
            "封面.docx",
            "--text",
            "x",
            "--if-version",
            done["version"].as_str().unwrap(),
        ],
    );
    reject(
        p,
        &[
            "write",
            "packet.zip",
            "--mode",
            "replace",
            "--member",
            "missing.txt",
            "--text",
            "x",
            "--if-version",
            done["version"].as_str().unwrap(),
        ],
    );
    reject(
        p,
        &[
            "edit",
            "packet.zip",
            "--member",
            "封面.docx",
            "--old",
            "草稿",
            "--new",
            "定稿",
            "--if-version",
            next["version"].as_str().unwrap(),
        ],
    );
    run(
        p,
        &[
            "edit",
            "packet.zip",
            "--member",
            "封面.docx",
            "--paragraphs",
            "1",
            "--old",
            "草稿",
            "--new",
            "定稿",
            "--output",
            "ready.zip",
        ],
    );
    assert_eq!(
        run(p, &["read", "ready.zip", "--member", "封面.docx"])["items"][0]["value"],
        "定稿"
    );
    run(
        p,
        &[
            "write",
            "packet.zip",
            "--mode",
            "replace",
            "--member",
            "data/config.json",
            "--text",
            "{}",
            "--if-version",
            done["version"].as_str().unwrap(),
        ],
    );
    assert_eq!(member(p, "packet.zip", "data/config.json"), b"{}");
    assert_eq!(member(p, "packet.zip", "封面.docx"), doc);
    for name in ["../x", "C:/x", "a\\b", "a//b"] {
        reject(
            p,
            &["write", "bad.zip", "--member", name, "--text", "payload"],
        );
    }
    assert!(!p.join("bad.zip").exists());
}

#[test]
fn direct_append_cannot_bypass_gzip_handling() {
    let dir = workspace();
    let p = dir.path();
    let name = "app.log.GZ";
    let created = run(p, &["write", name, "--text", "ready"]);
    let original = fs::read(p.join(name)).unwrap();
    for (option, payload) in [("--text", "done"), ("--base64", "ZG9uZQ==")] {
        let args = [
            "write",
            name,
            "--mode",
            "append",
            "--if-version",
            created["version"].as_str().unwrap(),
            "--strategy",
            "direct",
            option,
            payload,
        ];
        let reply = decode(&cmd(p, &args).output().unwrap(), 2);
        assert_eq!(reply["error"]["code"], "INVALID_ARGUMENT");
        assert_eq!(reply["committed"], false);
        assert_eq!(fs::read(p.join(name)).unwrap(), original);
    }
}

#[test]
fn direct_base64_respects_non_native_document_names() {
    let dir = workspace();
    let p = dir.path();
    for name in ["book.xlsm", "old.doc", "notes.odt"] {
        fs::write(p.join(name), b"original").unwrap();
        let info = run(p, &["read", name, "--bytes", "0:1"]);
        reject(
            p,
            &[
                "write",
                name,
                "--mode",
                "append",
                "--strategy",
                "direct",
                "--if-version",
                info["version"].as_str().unwrap(),
                "--base64",
                "IQ==",
            ],
        );
        assert_eq!(fs::read(p.join(name)).unwrap(), b"original");
    }
}

#[test]
fn explicit_staging_preserves_document_and_archive_append_rules() {
    let dir = workspace();
    let p = dir.path();
    for name in ["a.log.gz", "a.docx", "a.xlsx", "a.pptx", "a.pdf", "a.zip"] {
        let (first, second) = if name == "a.zip" {
            (&["--member", "a.txt"][..], &["--member", "b.txt"][..])
        } else {
            (&[][..], &[][..])
        };
        let init = run(
            p,
            &[&["write", name, "--text", "ready"][..], first].concat(),
        );
        let version = init["version"].as_str().unwrap();
        let args = [
            &[
                "write",
                name,
                "--mode",
                "append",
                "--strategy",
                "staged",
                "--if-version",
                version,
                "--text",
                "done",
            ][..],
            second,
        ]
        .concat();
        let preview = run(p, &[&args[..], &["--dry-run"]].concat());
        let receipt = run(
            p,
            &[&args[..], &["--if-plan", preview["plan"].as_str().unwrap()]].concat(),
        );
        assert_eq!(receipt["committed"], true, "{receipt}");
        if name == "a.zip" {
            assert_eq!(member(p, name, "a.txt"), b"ready");
            assert_eq!(member(p, name, "b.txt"), b"done");
        } else {
            let result = run(p, &["search", name, "--contains", "done", "--count"]);
            assert_eq!(result["count"], 1, "{result}");
        }
    }
}

#[test]
fn gzip_copy_names_both_the_reviewed_input_and_the_reopen_target() {
    let dir = workspace();
    let p = dir.path();
    run(p, &["write", "source.txt.gz", "--text", "ready"]);
    let args = [
        "edit",
        "source.txt.gz",
        "--member",
        "source.txt",
        "--old",
        "ready",
        "--new",
        "done",
        "--output",
        "result.txt.gz",
        "--compact",
    ];
    let preview = run(p, &[&args[..], &["--dry-run"]].concat());
    let receipt = run(
        p,
        &[
            &args[..],
            &["--if-plan", preview["plan"].as_str().unwrap(), "--verify"],
        ]
        .concat(),
    );
    for record in [&preview, &receipt] {
        assert_eq!(record["member"], "source.txt");
        assert_eq!(record["output_member"], "result.txt");
    }
    let read = run(
        p,
        &[
            "read",
            receipt["resource"].as_str().unwrap(),
            "--member",
            receipt["output_member"].as_str().unwrap(),
            "--lines",
            "1",
        ],
    );
    assert_eq!(read["items"][0]["value"], "done");
    assert_eq!(
        run(p, &["read", "source.txt.gz"])["items"][0]["value"],
        "ready"
    );
}

#[test]
fn gzip_append_does_not_confuse_equal_compressed_size_with_equal_contents() {
    let d = workspace();
    let p = d.path();
    let original = run(p, &["write", "a.txt.gz", "--text", "AAAAA"]);
    let result = run(
        p,
        &[
            "write",
            "a.txt.gz",
            "--mode",
            "append",
            "--text",
            "A",
            "--if-version",
            original["version"].as_str().unwrap(),
        ],
    );
    let mut body = String::new();
    let file = fs::File::open(p.join("a.txt.gz")).unwrap();
    flate2::read::MultiGzDecoder::new(file)
        .read_to_string(&mut body)
        .unwrap();
    assert_eq!(body, "AAAAAA", "{result}");
    assert_eq!(result["committed"], true);
    assert_eq!(result["changed"], true);
    assert_eq!(result["member_bytes"], 6);
}

#[test]
fn gzip_text_record_and_stream_write_round_trip() {
    let dir = workspace();
    let p = dir.path();
    let raw = b"{\"id\":1,\"v\":\"old\"}\r\n{\"id\":2,\"v\":\"old\"}\r\n";
    let out = pipe(
        p,
        &[
            "write",
            "rows.jsonl.gz",
            "--member",
            "rows.jsonl",
            "--from",
            "-",
        ],
        raw,
    );
    assert!(out.status.success(), "{out:?}");
    let args = [
        "edit",
        "rows.jsonl.gz",
        "--where",
        "id === 2",
        "--path",
        "/v",
        "--text",
        "new",
        "--output",
        "changed.jsonl.gz",
    ];
    let preview = run(p, &[&args[..], &["--dry-run"]].concat());
    assert_eq!(preview["member"], "rows.jsonl");
    let saved = run(
        p,
        &[&args[..], &["--if-plan", preview["plan"].as_str().unwrap()]].concat(),
    );
    let mut compressed =
        flate2::read::GzDecoder::new(fs::File::open(p.join("changed.jsonl.gz")).unwrap());
    let mut result = String::new();
    compressed.read_to_string(&mut result).unwrap();
    assert_eq!(
        result,
        "{\"id\":1,\"v\":\"old\"}\r\n{\"id\":2,\"v\":\"new\"}\r\n"
    );
    run(
        p,
        &[
            "write",
            "changed.jsonl.gz",
            "--mode",
            "append",
            "--text",
            "{\"id\":3}\n",
            "--if-version",
            saved["version"].as_str().unwrap(),
        ],
    );
    assert_eq!(
        run(p, &["read", "changed.jsonl.gz", "--rows", "3"])["items"][0]["value"],
        json!({"id":3})
    );
    let src = fs::read(p.join("rows.jsonl.gz")).unwrap();
    reject(
        p,
        &[
            "edit",
            "rows.jsonl.gz",
            "--old",
            "old",
            "--new",
            "x",
            "--output",
            "bad.gz",
        ],
    );
    reject(
        p,
        &[
            "edit",
            "rows.jsonl.gz",
            "--old",
            "old",
            "--new",
            "x",
            "--expect-matches",
            "2",
            "--max-scan-bytes",
            &(src.len() + raw.len() - 1).to_string(),
            "--output",
            "bad.gz",
        ],
    );
    assert!(!p.join("bad.gz").exists());
}

#[test]
fn native_safety_does_not_create_fake_legacy_files_or_silently_transcode() {
    let dir = workspace();
    let p = dir.path();
    for name in [
        "report.doc",
        "sheet.xls",
        "deck.ppt",
        "macros.docm",
        "protected.xlsm",
        "show.pptm",
        "data.ods",
        "draft.odt",
    ] {
        reject(p, &["write", name, "--text", "plain bytes"]);
        assert!(!p.join(name).exists());
    }
    let doc = run(p, &["write", "x.docx", "--text", "name\t42\nmore"]);
    let data = fs::read(p.join("x.docx")).unwrap();
    reject(
        p,
        &[
            "edit",
            "x.docx",
            "--paragraphs",
            "1",
            "--text",
            "other",
            "--output",
            "new.xlsx",
        ],
    );
    reject(
        p,
        &[
            "edit",
            "x.docx",
            "--paragraphs",
            "1",
            "--text",
            "other",
            "--output",
            "changed.docx",
            "--max-scan-bytes",
            "10",
        ],
    );
    reject(
        p,
        &[
            "edit",
            "x.docx",
            "--paragraphs",
            "1",
            "--text",
            "other",
            "--output",
            "changed.docx",
            "--max-input-bytes",
            "3",
        ],
    );
    reject(
        p,
        &[
            "edit",
            "x.docx",
            "--paragraphs",
            "1",
            "--text",
            "other",
            "--output",
            "changed.docx",
            "--show-changes",
        ],
    );
    assert!(!p.join("new.xlsx").exists() && !p.join("changed.docx").exists());
    assert_eq!(fs::read(p.join("x.docx")).unwrap(), data);
    run(
        p,
        &[
            "edit",
            "x.docx",
            "--paragraphs",
            "1",
            "--text",
            "结论\t变更\n换行",
            "--if-version",
            doc["version"].as_str().unwrap(),
        ],
    );
    assert_eq!(
        run(p, &["read", "x.docx"])["items"][0]["value"],
        "结论\t变更\n换行"
    );
}

#[test]
fn native_no_ops_keep_the_original_bytes() {
    let dir = workspace();
    let p = dir.path();
    for name in [
        "unchanged.docx",
        "unchanged.pdf",
        "unchanged.pptx",
        "unchanged.txt.gz",
    ] {
        let info = run(p, &["write", name, "--text", "sample 23"]);
        let data = fs::read(p.join(name)).unwrap();
        let edit = run(
            p,
            &[
                "edit",
                name,
                "--old",
                "sample",
                "--new",
                "sample",
                "--if-version",
                info["version"].as_str().unwrap(),
            ],
        );
        assert_eq!(edit["changed"], false, "{name} {edit}");
        assert_eq!(fs::read(p.join(name)).unwrap(), data);
    }
    let info = run(p, &["write", "sheet.xlsx", "--json", "[[123]]"]);
    let edit = run(
        p,
        &[
            "edit",
            "sheet.xlsx",
            "--cells",
            "A1",
            "--json",
            "123",
            "--if-version",
            info["version"].as_str().unwrap(),
        ],
    );
    assert_eq!(edit["changed"], false);
}

#[test]
fn member_versions_from_read_can_guard_exactly_the_same_archive_member() {
    let dir = workspace();
    let p = dir.path();
    let init = run(
        p,
        &[
            "write",
            "doc.zip",
            "--member",
            "story.docx",
            "--text",
            "草稿",
        ],
    );
    run(
        p,
        &[
            "write",
            "doc.zip",
            "--member",
            "other.docx",
            "--text",
            "草稿",
            "--mode",
            "append",
            "--if-version",
            init["version"].as_str().unwrap(),
        ],
    );
    let member = run(p, &["read", "doc.zip", "--member", "story.docx"]);
    let v = member["version"].as_str().unwrap();
    let edit = ["--old", "草稿", "--new", "正式", "--if-version", v];
    reject(
        p,
        &[&["edit", "doc.zip", "--member", "other.docx"][..], &edit].concat(),
    );
    run(
        p,
        &[&["edit", "doc.zip", "--member", "story.docx"][..], &edit].concat(),
    );
    reject(
        p,
        &[&["edit", "doc.zip", "--member", "story.docx"][..], &edit].concat(),
    );
    assert_eq!(
        run(p, &["read", "doc.zip", "--member", "story.docx"])["items"][0]["value"],
        "正式"
    );
    assert_eq!(
        run(p, &["read", "doc.zip", "--member", "other.docx"])["items"][0]["value"],
        "草稿"
    );
    run(p, &["write", "data.txt.gz", "--text", "version A"]);
    let gv = run(p, &["read", "data.txt.gz"]);
    run(
        p,
        &[
            "edit",
            "data.txt.gz",
            "--old",
            "A",
            "--new",
            "B",
            "--if-version",
            gv["version"].as_str().unwrap(),
        ],
    );
    assert_eq!(
        run(p, &["read", "data.txt.gz"])["items"][0]["value"],
        "version B"
    );
}

#[test]
fn edit_hints_supply_a_file_specific_preview_without_content() {
    let dir = workspace();
    let p = dir.path();
    run(p, &["write", "story.docx", "--text", "原稿内容"]);
    let info = run(p, &["inspect", "story.docx", "--edit-hints"]);
    assert!(!info.to_string().contains("原稿内容"));
    assert_eq!(info["edit_hint"]["preview"]["paragraphs"], "1");
    assert_eq!(info["edit_hint"]["preview"]["dry_run"], true);
    assert_eq!(info["edit_hint"]["preview"]["if_version"], info["version"]);
    assert!(run(p, &["inspect", "story.docx"])
        .get("edit_hint")
        .is_none());
    run(
        p,
        &[
            "write",
            "bundle.zip",
            "--member",
            "data.xlsx",
            "--json",
            "[[1]]",
        ],
    );
    let inner = run(
        p,
        &[
            "inspect",
            "bundle.zip",
            "--member",
            "data.xlsx",
            "--edit-hints",
        ],
    );
    let args = &inner["edit_hint"]["preview"];
    assert_eq!(args["member"], "data.xlsx");
    assert_eq!(args["resource"], "bundle.zip");
    assert_eq!(args["cells"], "A1");
    assert_eq!(args["if_version"], inner["version"]);
    assert_ne!(inner["archive_version"], inner["version"]);
}

#[test]
fn json_stdin_handles_native_recipes_bom_and_shell_newlines() {
    let d = workspace();
    let p = d.path();
    let out = pipe(
        p,
        &["write", "list.xlsx", "--json", "-"],
        "\u{feff}[[\"001\",\"靠窗\",true,5.25]]\r\n".as_bytes(),
    );
    assert!(out.status.success(), "{out:?}");
    let read = run(p, &["read", "list.xlsx", "--cells", "A1:D1"]);
    assert_eq!(
        read["items"][0]["value"],
        json!({"A":"001","B":"靠窗","C":true,"D":5.25})
    );
    let out = pipe(
        p,
        &[
            "edit",
            "list.xlsx",
            "--cells",
            "B1:C1",
            "--json",
            "-",
            "--output",
            "after.xlsx",
        ],
        "[[\"确认\",false]]\n".as_bytes(),
    );
    assert!(out.status.success(), "{out:?}");
    let tile = pipe(
        p,
        &["write", "pipe.png", "--json", "-"],
        br##"{"size":[12,6],"background":"#123456"}"##,
    );
    assert!(tile.status.success(), "{tile:?}");
    let image = pipe(
        p,
        &["edit", "pipe.png", "--json", "-", "--output", "out.png"],
        b"{\"rotate\":90}\n",
    );
    assert!(image.status.success(), "{image:?}");
    assert_eq!(image::image_dimensions(p.join("out.png")).unwrap(), (6, 12));
    for input in [vec![0xff], b"[[".to_vec(), vec![b'a'; (8 << 20) + 1]] {
        let out = pipe(p, &["write", "bad.xlsx", "--json", "-"], &input);
        assert!(!out.status.success());
        assert!(!p.join("bad.xlsx").exists());
    }
}

#[test]
fn zip_rewrite_preserves_existing_entry_origins_and_directory_types() {
    use std::io::Write;
    use zip::{write::FullFileOptions, ZipArchive, ZipWriter};
    let dir = workspace();
    let root = dir.path();
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    let opts = || FullFileOptions::default().with_file_comment("目录 PK\u{1}\u{2}");
    writer.add_directory("scripts/", opts()).unwrap();
    writer.start_file("scripts/a.sh", opts()).unwrap();
    writer.write_all(b"unchanged").unwrap();
    writer.start_file("readme", opts()).unwrap();
    writer.write_all(b"old").unwrap();
    let mut data = writer.finish().unwrap().into_inner();
    let offsets = |raw: &[u8]| {
        let mut zip = ZipArchive::new(Cursor::new(raw)).unwrap();
        (0..zip.len())
            .map(|i| zip.by_index_raw(i).unwrap().central_header_start() as usize)
            .collect::<Vec<_>>()
    };
    // Use a Unix directory and script, plus a DOS text file, on any host.
    let attributes = [(3u8, 0o40750u16, 16u8), (3, 0o100751, 0), (0, 0o100640, 32)];
    for (start, (system, mode, flag)) in offsets(&data).into_iter().zip(attributes) {
        data[start + 5] = system;
        data[start + 38] = flag;
        data[start + 40..start + 42].copy_from_slice(&mode.to_le_bytes());
    }
    fs::write(root.join("source.zip"), &data).unwrap();
    run(
        root,
        &[
            "edit",
            "source.zip",
            "--member",
            "readme",
            "--old",
            "old",
            "--new",
            "new body",
            "--output",
            "edited.zip",
        ],
    );
    let v = run(root, &["inspect", "source.zip"])["version"]
        .as_str()
        .unwrap()
        .to_owned();
    run(
        root,
        &[
            "write",
            "source.zip",
            "--member",
            "extra.txt",
            "--mode",
            "append",
            "--text",
            "new",
            "--if-version",
            &v,
        ],
    );
    for (name, count) in [("edited.zip", 3), ("source.zip", 4)] {
        let bytes = fs::read(root.join(name)).unwrap();
        let at = offsets(&bytes);
        assert_eq!(at.len(), count);
        for (start, (system, mode, flag)) in at.into_iter().zip(attributes) {
            assert_eq!(bytes[start + 5], system);
            assert_eq!(&bytes[start + 40..start + 42], &mode.to_le_bytes());
            assert_eq!(bytes[start + 38], flag);
        }
        let mut zip = ZipArchive::new(Cursor::new(&bytes)).unwrap();
        let mut script = String::new();
        zip.by_name("scripts/a.sh")
            .unwrap()
            .read_to_string(&mut script)
            .unwrap();
        assert_eq!(script, "unchanged");
        assert!(zip.by_name("scripts/").unwrap().is_dir());
    }
}

#[test]
fn zip_and_office_edits_keep_comments_methods_modes_and_times() {
    use std::io::Write;
    use zip::{write::FullFileOptions, CompressionMethod, DateTime, ZipArchive, ZipWriter};

    let dir = workspace();
    let root = dir.path();
    run(root, &["write", "base.docx", "--text", "review 503"]);
    let raw = fs::read(root.join("base.docx")).unwrap();
    let mut word = ZipArchive::new(Cursor::new(&raw)).unwrap();
    let timestamp = DateTime::from_date_and_time(2026, 3, 3, 4, 5, 6).unwrap();
    let build = |entries: Vec<(String, Vec<u8>)>| {
        let mut writer = ZipWriter::new(Cursor::new(vec![]));
        writer.set_comment("collection");
        for (name, data) in entries {
            let opts = FullFileOptions::default()
                .compression_method(CompressionMethod::Stored)
                .last_modified_time(timestamp)
                .unix_permissions(0o640)
                .with_file_comment(format!("来源 {name}"));
            writer.start_file(name, opts).unwrap();
            writer.write_all(&data).unwrap();
        }
        writer.finish().unwrap().into_inner()
    };
    let doc = build(
        (0..word.len())
            .map(|i| {
                let mut f = word.by_index(i).unwrap();
                let mut bytes = vec![];
                f.read_to_end(&mut bytes).unwrap();
                (f.name().to_owned(), bytes)
            })
            .collect(),
    );
    let input = build(vec![
        ("报告.docx".into(), doc),
        ("keep.txt".into(), b"unchanged".to_vec()),
    ]);
    fs::write(root.join("packet.zip"), &input).unwrap();
    let patch = [
        "edit",
        "packet.zip",
        "--member",
        "报告.docx",
        "--paragraphs",
        "1",
        "--old",
        "503",
        "--new",
        "200",
        "--output",
        "copy.zip",
    ];
    let plan = run(root, &[&patch[..], &["--dry-run"]].concat());
    run(
        root,
        &[&patch[..], &["--if-plan", plan["plan"].as_str().unwrap()]].concat(),
    );
    assert_eq!(fs::read(root.join("packet.zip")).unwrap(), input);
    assert_eq!(member(root, "copy.zip", "keep.txt"), b"unchanged");
    assert_eq!(
        run(root, &["read", "copy.zip", "--member", "报告.docx"])["items"][0]["value"],
        "review 200"
    );
    for data in [
        fs::read(root.join("copy.zip")).unwrap(),
        member(root, "copy.zip", "报告.docx"),
    ] {
        let mut z = ZipArchive::new(Cursor::new(data)).unwrap();
        assert_eq!(z.comment(), b"collection");
        for i in 0..z.len() {
            let f = z.by_index(i).unwrap();
            assert_eq!(f.comment(), format!("来源 {}", f.name()));
            assert_eq!(f.compression(), CompressionMethod::Stored, "{}", f.name());
            assert_eq!(f.unix_mode().unwrap() & 0o777, 0o640, "{}", f.name());
            assert_eq!(f.last_modified().unwrap().datepart(), timestamp.datepart());
            assert_eq!(f.last_modified().unwrap().timepart(), timestamp.timepart());
        }
    }
}
