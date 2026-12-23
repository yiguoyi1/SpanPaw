mod common;
use common::*;
use serde_json::{json, Value};
use std::{fs, io::Read, path::Path};

fn sample(p: &Path, name: &str) -> Vec<u8> {
    let body = fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("examples")
            .join(name),
    )
    .unwrap();
    fs::write(p.join(name), &body).unwrap();
    body
}
fn part(file: &[u8], key: &str) -> Vec<u8> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(file)).unwrap();
    let mut body = vec![];
    zip.by_name(key).unwrap().read_to_end(&mut body).unwrap();
    body
}
fn version(p: &Path, name: &str) -> String {
    run(p, &["inspect", name])["version"]
        .as_str()
        .unwrap()
        .to_owned()
}
fn fail(p: &Path, args: &[&str], code: &str) {
    let out = cmd(p, args).output().unwrap();
    assert!(!out.status.success(), "{args:?} unexpectedly succeeded");
    let v: Value = serde_json::from_slice(&out.stdout).unwrap_or_else(|_| panic!("{out:?}"));
    assert_eq!(v["error"]["code"], code, "{args:?} {v}");
    assert_eq!(v["committed"], false, "{v}");
}

#[test]
fn word_unicode_create_preview_append_and_undo() {
    let dir = workspace();
    let p = dir.path();
    let text = "阶段 A & B\r\n一项\t计划\n最后一段";
    let create = ["write", "brief.docx", "--as", "docx", "--text", text];
    let dry = run(p, &[&create[..], &["--dry-run"]].concat());
    assert_eq!(dry["committed"], false);
    assert!(!p.join("brief.docx").exists());
    let done = run(
        p,
        &[&create[..], &["--if-plan", dry["plan"].as_str().unwrap()]].concat(),
    );
    assert_eq!(done["format"], "docx");
    let original = fs::read(p.join("brief.docx")).unwrap();
    let r = run(p, &["read", "brief.docx"]);
    assert_eq!(r["paragraph_count"], 3);
    assert_eq!(r["items"][1]["value"], "一项\t计划");
    let edit = [
        "edit",
        "brief.docx",
        "--paragraphs",
        "2",
        "--old",
        "计划",
        "--new",
        "任务 🐾",
        "--backup",
        "before.docx",
    ];
    let preview = run(p, &[&edit[..], &["--dry-run", "--show-changes"]].concat());
    assert_eq!(preview["changes"][0]["paragraph"], 2);
    assert_eq!(preview["changes"][0]["before"], "计划");
    assert!(!p.join("before.docx").exists());
    let receipt = run(
        p,
        &[&edit[..], &["--if-plan", preview["plan"].as_str().unwrap()]].concat(),
    );
    assert_eq!(fs::read(p.join("before.docx")).unwrap(), original);
    assert_eq!(
        run(p, &["read", "brief.docx"])["items"][1]["value"],
        "一项\t任务 🐾"
    );
    let more = run(
        p,
        &[
            "write",
            "brief.docx",
            "--mode",
            "append",
            "--text",
            "结论\n结束",
            "--if-version",
            receipt["version"].as_str().unwrap(),
        ],
    );
    assert_eq!(run(p, &["read", "brief.docx"])["items"][4]["value"], "结束");
    run(
        p,
        &[
            "write",
            "brief.docx",
            "--mode",
            "replace",
            "--from",
            "before.docx",
            "--if-source-version",
            receipt["backup_version"].as_str().unwrap(),
            "--if-version",
            more["version"].as_str().unwrap(),
        ],
    );
    assert_eq!(fs::read(p.join("brief.docx")).unwrap(), original);
}

#[test]
fn word_modify_bundled_table_and_retain_other_parts() {
    let dir = workspace();
    let p = dir.path();
    let old = sample(p, "incident.docx");
    let args = [
        "edit",
        "incident.docx",
        "--paragraphs",
        "14",
        "--text",
        "  前台 & API <1>  ",
        "--output",
        "edited.docx",
    ];
    let dry = run(p, &[&args[..], &["--dry-run"]].concat());
    assert!(!dry.to_string().contains("前台"));
    let saved = run(
        p,
        &[&args[..], &["--if-plan", dry["plan"].as_str().unwrap()]].concat(),
    );
    assert_eq!(saved["change_count"], 1);
    let data = fs::read(p.join("edited.docx")).unwrap();
    assert_eq!(
        part(&old, "word/styles.xml"),
        part(&data, "word/styles.xml")
    );
    assert_eq!(fs::read(p.join("incident.docx")).unwrap(), old);
    let r = run(p, &["read", "edited.docx", "--paragraphs", "13-15"]);
    assert_eq!(r["items"][0]["value"], "12, 16");
    assert_eq!(r["items"][1]["value"], "  前台 & API <1>  ");
    assert_eq!(r["items"][2]["value"], "1");
}

#[test]
fn sheet_typed_range_shared_strings_and_styles() {
    let dir = workspace();
    let p = dir.path();
    let input = sample(p, "traffic.xlsx");
    let patch = json!([{"sheet":"Requests","cells":"B22","text":"web & docs"},{"sheet":"Requests","cells":"C22","json":"200"}]);
    let s = patch.to_string();
    let args = [
        "edit",
        "traffic.xlsx",
        "--edits",
        &s,
        "--output",
        "reviewed.xlsx",
    ];
    let view = run(p, &[&args[..], &["--dry-run", "--show-changes"]].concat());
    assert_eq!(view["changes"][1]["cell"], "C22");
    assert_eq!(view["changes"][1]["before"], 503);
    let saved = run(
        p,
        &[&args[..], &["--if-plan", view["plan"].as_str().unwrap()]].concat(),
    );
    assert_eq!(saved["change_count"], 2);
    let output = fs::read(p.join("reviewed.xlsx")).unwrap();
    assert_eq!(saved["recalculation_required"], true);
    let formulas = |bytes: &[u8]| {
        let sheet = String::from_utf8(part(bytes, "xl/worksheets/sheet2.xml")).unwrap();
        sheet
            .split("<x:f>")
            .skip(1)
            .map(|s| s.split("</x:f>").next().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(formulas(&input).len(), 9);
    assert_eq!(formulas(&input), formulas(&output));
    assert!(
        !String::from_utf8(part(&output, "xl/worksheets/sheet2.xml"))
            .unwrap()
            .contains("</x:f><x:v>")
    );
    for key in ["xl/styles.xml", "xl/sharedStrings.xml", "xl/comments1.xml"] {
        assert_eq!(part(&input, key), part(&output, key), "{key}");
    }
    assert_eq!(
        run(
            p,
            &[
                "read",
                "reviewed.xlsx",
                "--sheet",
                "Requests",
                "--cells",
                "A22:D22"
            ]
        )["items"][0]["value"],
        json!({"A":20,"B":"web & docs","C":200,"D":21})
    );
    assert_eq!(fs::read(p.join("traffic.xlsx")).unwrap(), input);
}

#[test]
fn create_sheet_and_fill_sparse_typed_cells_without_formula_injection() {
    let dir = workspace();
    let p = dir.path();
    let done = run(
        p,
        &[
            "write",
            "表.xlsx",
            "--as",
            "xlsx",
            "--sheet",
            "任务表",
            "--text",
            "id\tstate\n001\t待处理",
        ],
    );
    let rect = r#"[[42,true],["=1+1","_x0041_"]]"#;
    let saved = run(
        p,
        &[
            "edit",
            "表.xlsx",
            "--sheet",
            "任务表",
            "--cells",
            "C2:D3",
            "--json",
            rect,
            "--if-version",
            done["version"].as_str().unwrap(),
        ],
    );
    assert_eq!(saved["change_count"], 4);
    let r = run(p, &["read", "表.xlsx", "--cells", "A2:D3"]);
    assert_eq!(r["sheet"], "任务表");
    assert_eq!(
        r["items"][0]["value"],
        json!({"A":"001","B":"待处理","C":42,"D":true})
    );
    assert_eq!(r["items"][1]["value"], json!({"C":"=1+1","D":"_x0041_"}));
    let a = run(
        p,
        &[
            "write",
            "表.xlsx",
            "--mode",
            "append",
            "--text",
            "002\t完成",
            "--if-version",
            saved["version"].as_str().unwrap(),
        ],
    );
    assert_eq!(a["committed"], true);
    assert_eq!(
        run(p, &["read", "表.xlsx", "--cells", "B4"])["items"][0]["value"]["B"],
        "完成"
    );
}

#[test]
fn slides_edit_the_requested_slide_and_keep_notes() {
    let dir = workspace();
    let p = dir.path();
    let original = sample(p, "incident.pptx");
    let saved = run(
        p,
        &[
            "edit",
            "incident.pptx",
            "--slides",
            "2",
            "--old",
            "web",
            "--new",
            "前台",
            "--output",
            "new.pptx",
        ],
    );
    assert_eq!(saved["change_count"], 1);
    let out = fs::read(p.join("new.pptx")).unwrap();
    for key in [
        "ppt/slides/slide1.xml",
        "ppt/slides/slide3.xml",
        "ppt/presentation.xml",
    ] {
        assert_eq!(part(&original, key), part(&out, key));
    }
    let r = run(p, &["read", "new.pptx", "--slides", "2"]);
    assert!(r["items"][0]["value"].as_str().unwrap().contains("前台\t4"));
}

#[test]
fn pdf_change_actual_text_without_touching_page_two() {
    let dir = workspace();
    let p = dir.path();
    let original = sample(p, "incident.pdf");
    let page_two = run(p, &["read", "incident.pdf", "--pages", "2"])["items"].clone();
    let args = [
        "edit",
        "incident.pdf",
        "--pages",
        "1",
        "--old",
        "OVERVIEW",
        "--new",
        "REVIEWED",
        "--output",
        "result.pdf",
    ];
    let dry = run(p, &[&args[..], &["--dry-run", "--show-changes"]].concat());
    assert_eq!(dry["changes"][0]["page"], 1);
    run(
        p,
        &[&args[..], &["--if-plan", dry["plan"].as_str().unwrap()]].concat(),
    );
    let value = run(p, &["read", "result.pdf", "--pages", "1"])["items"][0]["value"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(value.contains("REVIEWED") && !value.contains("OVERVIEW"));
    assert_eq!(
        run(p, &["read", "result.pdf", "--pages", "2"])["items"],
        page_two
    );
    assert_eq!(fs::read(p.join("incident.pdf")).unwrap(), original);
}

#[test]
fn pdf_creation_has_a_real_text_layer_and_can_append_pages() {
    let dir = workspace();
    let p = dir.path();
    let draft = run(
        p,
        &[
            "write",
            "report.pdf",
            "--as",
            "pdf",
            "--text",
            "交付报告\nStatus 503",
            "--dry-run",
        ],
    );
    let done = run(
        p,
        &[
            "write",
            "report.pdf",
            "--as",
            "pdf",
            "--text",
            "交付报告\nStatus 503",
            "--if-plan",
            draft["plan"].as_str().unwrap(),
        ],
    );
    let saved = run(
        p,
        &[
            "edit",
            "report.pdf",
            "--pages",
            "1",
            "--old",
            "503",
            "--new",
            "200",
            "--if-version",
            done["version"].as_str().unwrap(),
        ],
    );
    run(
        p,
        &[
            "write",
            "report.pdf",
            "--mode",
            "append",
            "--text",
            "Second page",
            "--if-version",
            saved["version"].as_str().unwrap(),
        ],
    );
    let r = run(p, &["read", "report.pdf"]);
    assert_eq!(r["page_count"], 2);
    assert!(r["items"][0]["value"]
        .as_str()
        .unwrap()
        .contains("交付报告"));
    assert!(r["items"][0]["value"]
        .as_str()
        .unwrap()
        .contains("Status 200"));
    assert!(r["items"][1]["value"]
        .as_str()
        .unwrap()
        .contains("Second page"));
}

#[test]
fn rejected_operations_leave_no_document_output() {
    let d = workspace();
    let p = d.path();
    let old = sample(p, "incident.docx");
    let before = version(p, "incident.docx");
    for (extra, code) in [
        (
            vec!["--paragraphs", "14", "--text", "x"],
            "INVALID_ARGUMENT",
        ),
        (
            vec!["--old", "missing", "--new", "test", "--output", "no.docx"],
            "MATCH_COUNT",
        ),
        (
            vec!["--paragraphs", "14", "--text", "x", "--if-version", "stale"],
            "VERSION_CONFLICT",
        ),
        (
            vec![
                "--paragraphs",
                "14",
                "--text",
                "x",
                "--backup",
                "bak",
                "--max-bytes",
                "156",
                "--if-version",
                &before,
            ],
            "BUDGET_TOO_SMALL",
        ),
    ] {
        fail(p, &[&["edit", "incident.docx"][..], &extra].concat(), code);
    }
    assert_eq!(fs::read(p.join("incident.docx")).unwrap(), old);
    assert_eq!(fs::read_dir(p).unwrap().count(), 1);
}

fn modified_part(file: &[u8], target: &str, edit: impl FnOnce(String) -> String) -> Vec<u8> {
    use std::io::{Cursor, Write};
    use zip::{write::SimpleFileOptions, ZipArchive, ZipWriter};
    let changed = edit(String::from_utf8(part(file, target)).unwrap());
    let mut src = ZipArchive::new(Cursor::new(file)).unwrap();
    let mut out = ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..src.len() {
        let original = src.by_index_raw(i).unwrap();
        if original.name() == target {
            out.start_file(target, SimpleFileOptions::default())
                .unwrap();
            out.write_all(changed.as_bytes()).unwrap();
        } else {
            out.raw_copy_file(original).unwrap();
        }
    }
    out.finish().unwrap().into_inner()
}
#[test]
fn word_cross_run_patch_and_insert_preserve_styles() {
    let d = workspace();
    let p = d.path();
    run(p, &["write", "runs.docx", "--text", "总数 503 件\n结尾"]);
    let xml = "word/document.xml";
    let path = p.join("runs.docx");
    let bytes = modified_part(&fs::read(&path).unwrap(), xml, |s| {
        s.replace(
            "总数 503 件",
            "总数 5</w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>03 件",
        )
    });
    fs::write(&path, &bytes).unwrap();
    let batch = r#"[{"paragraphs":"1","old":"503","new":"2100"},{"paragraphs":"2","insert":"before","text":"补充说明"}]"#;
    run(
        p,
        &[
            "edit",
            "runs.docx",
            "--edits",
            batch,
            "--output",
            "out.docx",
        ],
    );
    let r = run(p, &["read", "out.docx"]);
    assert_eq!(r["items"][0]["value"], "总数 2100 件");
    assert_eq!(r["items"][1]["value"], "补充说明");
    assert_eq!(r["items"][2]["value"], "结尾");
    let output = String::from_utf8(part(&fs::read(p.join("out.docx")).unwrap(), xml)).unwrap();
    assert!(output.contains("<w:b/>") && output.contains("100 件"));
    fail(
        p,
        &[
            "edit",
            "runs.docx",
            "--edits",
            r#"[{"old":"503","new":"4"},{"old":"03","new":"x"}]"#,
            "--output",
            "bad.docx",
        ],
        "OVERLAP",
    );
    assert!(!p.join("bad.docx").exists());
}
#[test]
fn slides_create_append_and_roundtrip() {
    let d = workspace();
    let p = d.path();
    let a = run(
        p,
        &[
            "write",
            "draft.pptx",
            "--text",
            "交付计划\n研发 & 设计\u{c}2. 签收",
        ],
    );
    assert_eq!(a["slide_count"], 2);
    let before = part(
        &fs::read(p.join("draft.pptx")).unwrap(),
        "ppt/slides/slide2.xml",
    );
    run(
        p,
        &[
            "write",
            "draft.pptx",
            "--mode",
            "append",
            "--text",
            "追加\n范围 <3>",
            "--if-version",
            a["version"].as_str().unwrap(),
        ],
    );
    let r = run(p, &["read", "draft.pptx"]);
    assert_eq!(r["slide_count"], 3);
    assert!(r["items"][0]["value"]
        .as_str()
        .unwrap()
        .contains("研发 & 设计"));
    assert!(r["items"][2]["value"]
        .as_str()
        .unwrap()
        .contains("范围 <3>"));
    assert_eq!(
        part(
            &fs::read(p.join("draft.pptx")).unwrap(),
            "ppt/slides/slide2.xml"
        ),
        before
    );
    let original = sample(p, "incident.pptx");
    let v = version(p, "incident.pptx");
    run(
        p,
        &[
            "write",
            "incident.pptx",
            "--mode",
            "append",
            "--text",
            "复盘",
            "--if-version",
            &v,
        ],
    );
    let after = fs::read(p.join("incident.pptx")).unwrap();
    assert_eq!(
        part(&original, "ppt/slides/slide1.xml"),
        part(&after, "ppt/slides/slide1.xml")
    );
    let slides = run(p, &["read", "incident.pptx"]);
    assert!(slides["items"].as_array().unwrap().last().unwrap()["value"]
        .as_str()
        .unwrap()
        .contains("复盘"));
}

#[test]
fn sheet_refuse_bad_shape_formulas_protected_and_merged_cells() {
    let d = workspace();
    let p = d.path();
    let before = sample(p, "traffic.xlsx");
    for (sheet, rect, body, code) in [
        ("Services", "B2", "42", "UNSUPPORTED"),
        ("Requests", "C22:D22", "[42,12]", "INVALID_ARGUMENT"),
        ("Requests", "B1:C99", "true", "INVALID_ARGUMENT"),
        ("Requests", "A1:XFD1048576", "1", "INPUT_LIMIT"),
        ("Requests", "A1", "12345678901234567", "INVALID_ARGUMENT"),
    ] {
        fail(
            p,
            &[
                "edit",
                "traffic.xlsx",
                "--sheet",
                sheet,
                "--cells",
                rect,
                "--json",
                body,
                "--output",
                "bad.xlsx",
            ],
            code,
        );
    }
    for kind in [
        r#"<x:mergeCells count="1"><x:mergeCell ref="B22:D22"/></x:mergeCells>"#,
        r#"<x:sheetProtection sheet="1"/>"#,
    ] {
        let modified = modified_part(&before, "xl/worksheets/sheet1.xml", |s| {
            s.replace("</x:sheetData>", &format!("</x:sheetData>{kind}"))
        });
        fs::write(p.join("complex.xlsx"), modified).unwrap();
        fail(
            p,
            &[
                "edit",
                "complex.xlsx",
                "--cells",
                "C22",
                "--text",
                "x",
                "--output",
                "bad.xlsx",
            ],
            "UNSUPPORTED",
        );
    }
    assert_eq!(fs::read(p.join("traffic.xlsx")).unwrap(), before);
    assert!(!p.join("bad.xlsx").exists());
}
#[test]
fn sheet_sparse_delete_text_and_number_semantics() {
    let d = workspace();
    let p = d.path();
    run(
        p,
        &[
            "write",
            "matrix.xlsx",
            "--json",
            r#"[["ID","Text","Flag"],["001"," =a & b",false],[123,null,true]]"#,
        ],
    );
    let batch = r#"[{"cells":"A2:B3","old":"&","new":"+"},{"cells":"C2","delete":true},{"cells":"D1","text":"=2+3"},{"cells":"XFD1048576","json":"42"}]"#;
    run(
        p,
        &[
            "edit",
            "matrix.xlsx",
            "--edits",
            batch,
            "--output",
            "sparse.xlsx",
        ],
    );
    let r = run(p, &["read", "sparse.xlsx", "--cells", "A1:D3"]);
    assert_eq!(r["items"][0]["value"]["D"], "=2+3");
    assert_eq!(r["items"][1]["value"]["B"], " =a + b");
    assert_eq!(r["items"][1]["value"]["C"], Value::Null);
    assert_eq!(r["items"][2]["value"]["A"], 123);
    assert_eq!(
        run(p, &["read", "sparse.xlsx", "--cells", "XFD1048576"])["items"][0]["value"]["XFD"],
        42
    );
}

#[test]
fn sheet_distinguish_empty_protection_from_active_lock() {
    let d = workspace();
    let p = d.path();
    run(p, &["write", "third.xlsx", "--text", "x"]);
    let original = fs::read(p.join("third.xlsx")).unwrap();
    for (tag, blocked) in [
        ("<workbookProtection/>", false),
        (r#"<workbookProtection lockStructure="1"/>"#, true),
    ] {
        let file = modified_part(&original, "xl/workbook.xml", |s| {
            s.replace("<sheets>", &format!("{tag}<sheets>"))
        });
        fs::write(p.join("third.xlsx"), file).unwrap();
        let args = [
            "edit",
            "third.xlsx",
            "--cells",
            "A1",
            "--text",
            "y",
            "--dry-run",
        ];
        if blocked {
            fail(p, &args, "UNSUPPORTED");
        } else {
            assert_eq!(run(p, &args)["change_count"], 1);
        }
    }
}

#[test]
fn document_utf8_pipe_and_pdf_safety() {
    let d = workspace();
    let p = d.path();
    let bytes = "标题\n段落一\u{c}附录\n第二页 123".as_bytes();
    let out = pipe(
        p,
        &["write", "piped.pdf", "--as", "pdf", "--from", "-"],
        bytes,
    );
    assert!(out.status.success(), "{out:?}");
    let r = run(p, &["read", "piped.pdf"]);
    assert_eq!(r["page_count"], 2);
    let orig = fs::read(p.join("piped.pdf")).unwrap();
    run(
        p,
        &[
            "edit",
            "piped.pdf",
            "--pages",
            "1",
            "--old",
            "标题",
            "--new",
            "报表",
            "--output",
            "patched.pdf",
        ],
    );
    let r = run(p, &["read", "patched.pdf"]);
    assert!(r["items"][0]["value"].as_str().unwrap().contains("报表"));
    assert!(r["items"][1]["value"].as_str().unwrap().contains("第二页"));
    let mut doc = lopdf::Document::load_mem(&orig).unwrap();
    let mut mark = lopdf::Dictionary::new();
    mark.set("Type", lopdf::Object::Name(b"Sig".to_vec()));
    let sig = doc.add_object(mark);
    doc.catalog_mut().unwrap().set("Perms", sig);
    doc.save(p.join("signed.pdf")).unwrap();
    for (name, old, new, code) in [
        ("signed.pdf", "123", "456", "UNSUPPORTED"),
        ("piped.pdf", "标题", "🐾", "UNSUPPORTED"),
        ("piped.pdf", "missing", "entry", "MATCH_COUNT"),
    ] {
        fail(
            p,
            &[
                "edit", name, "--old", old, "--new", new, "--output", "bad.pdf",
            ],
            code,
        );
    }
    assert!(!p.join("bad.pdf").exists());
    assert_eq!(fs::read(p.join("piped.pdf")).unwrap(), orig);
}

#[test]
fn pdf_tj_spans_and_shared_streams_are_scoped_to_the_selected_page() {
    use lopdf::{dictionary, Document, Stream};
    let d = workspace();
    let p = d.path();
    let mut pdf = Document::with_version("1.4");
    let tree = pdf.new_object_id();
    let font=pdf.add_object(dictionary!{"Type"=>"Font","Subtype"=>"Type1","BaseFont"=>"Helvetica","Encoding"=>"WinAnsiEncoding"});
    let res = pdf.add_object(dictionary! {"Font"=>dictionary!{"A"=>font}});
    let same = pdf.add_object(Stream::new(
        dictionary! {},
        b"BT /A 12 Tf 70 700 Td [(sta) -10 (tus 5) 20 (03)] TJ ET".to_vec(),
    ));
    let mut kids = vec![];
    for _ in 0..2 {
        let id = pdf.add_object(dictionary! {"Type"=>"Page","Parent"=>tree,"Contents"=>same});
        kids.push(id.into());
    }
    pdf.objects.insert(
        tree,
        dictionary! {"Type"=>"Pages","Kids"=>kids,"Count"=>2,"Resources"=>res,
        "MediaBox"=>vec![0.into(),0.into(),595.into(),842.into()]}
        .into(),
    );
    let cat = pdf.add_object(dictionary! {"Type"=>"Catalog","Pages"=>tree});
    pdf.trailer.set("Root", cat);
    pdf.save(p.join("same.pdf")).unwrap();
    run(
        p,
        &[
            "edit",
            "same.pdf",
            "--pages",
            "1",
            "--old",
            "status 503",
            "--new",
            "code 200",
            "--output",
            "fixed.pdf",
        ],
    );
    let result = run(p, &["read", "fixed.pdf"]);
    assert_eq!(
        result["items"][0]["value"].as_str().unwrap().trim(),
        "code 200"
    );
    assert_eq!(
        result["items"][1]["value"].as_str().unwrap().trim(),
        "status 503"
    );
    let file = Document::load(p.join("fixed.pdf")).unwrap();
    let ids = file.page_iter().collect::<Vec<_>>();
    assert_ne!(
        file.get_page_contents(ids[0]),
        file.get_page_contents(ids[1])
    );
    fail(
        p,
        &[
            "edit", "same.pdf", "--old", "503", "--new", "200", "--output", "bad.pdf",
        ],
        "MATCH_COUNT",
    );
    fail(
        p,
        &[
            "edit", "same.pdf", "--pages", "1", "--old", "503", "--new", "中文", "--output",
            "bad.pdf",
        ],
        "UNSUPPORTED",
    );
    assert!(!p.join("bad.pdf").exists());
}

#[test]
fn slide_order_is_relationship_order_and_scan_text_is_not_editable() {
    let d = workspace();
    let p = d.path();
    run(p, &["write", "show.pptx", "--text", "first\u{c}second"]);
    let raw = fs::read(p.join("show.pptx")).unwrap();
    let swapped = modified_part(&raw, "ppt/presentation.xml", |s| {
        s.replace("rIdSpanPaw1", "tempSwap")
            .replace("rIdSpanPaw2", "rIdSpanPaw1")
            .replace("tempSwap", "rIdSpanPaw2")
    });
    fs::write(p.join("show.pptx"), &swapped).unwrap();
    run(
        p,
        &[
            "edit",
            "show.pptx",
            "--slides",
            "1",
            "--old",
            "second",
            "--new",
            "updated",
            "--output",
            "result.pptx",
        ],
    );
    let result = fs::read(p.join("result.pptx")).unwrap();
    assert_eq!(
        part(&result, "ppt/slides/slide1.xml"),
        part(&swapped, "ppt/slides/slide1.xml")
    );
    assert_eq!(
        run(p, &["read", "result.pptx"])["items"][0]["value"],
        "updated"
    );
    sample(p, "scanned-tickets.pdf");
    fail(
        p,
        &[
            "edit",
            "scanned-tickets.pdf",
            "--old",
            "TEXT",
            "--new",
            "sample",
            "--output",
            "bad.pdf",
        ],
        "UNSUPPORTED",
    );
    assert!(!p.join("bad.pdf").exists());
}
#[test]
fn sheet_shared_strings_are_private_to_the_edited_cell_and_spills_cannot_go_stale() {
    let d = workspace();
    let p = d.path();
    let original = sample(p, "traffic.xlsx");
    let initial = modified_part(&original, "xl/sharedStrings.xml", |s| {
        s.replace(" />", "><x:si><x:t>shared</x:t></x:si></x:sst>")
    });
    let key = "xl/worksheets/sheet1.xml";
    let strings = String::from_utf8(part(&initial, "xl/sharedStrings.xml")).unwrap();
    assert!(strings.contains("<x:si>"), "{strings}");
    let shared = modified_part(&initial, key, |s| {
        s.replace(r#"t="str"><x:v>web</x:v>"#, r#"t="s"><x:v>0</x:v>"#)
    });
    fs::write(p.join("shared.xlsx"), &shared).unwrap();
    let baseline = run(p, &["read", "shared.xlsx", "--cells", "B2:B25"]);
    let n = baseline["items"][20]["value"]["B"].clone();
    assert!(n.is_string() && n != "web");
    run(
        p,
        &[
            "edit",
            "shared.xlsx",
            "--cells",
            "B22",
            "--text",
            "only",
            "--output",
            "picked.xlsx",
        ],
    );
    let after = run(p, &["read", "picked.xlsx", "--cells", "B2:B25"]);
    for (i, row) in after["items"].as_array().unwrap().iter().enumerate() {
        if i == 20 {
            assert_eq!(row["value"]["B"], "only");
        } else {
            assert_eq!(row["value"], baseline["items"][i]["value"]);
        }
    }
    assert_eq!(
        part(
            &fs::read(p.join("picked.xlsx")).unwrap(),
            "xl/sharedStrings.xml"
        ),
        part(&initial, "xl/sharedStrings.xml")
    );
    let complex = modified_part(&initial, key, |s| {
        s.replace(
            "<x:v>21</x:v>",
            r#"<x:f t="array" ref="D22:D24">C22:C24</x:f><x:v>21</x:v>"#,
        )
    });
    fs::write(p.join("spill.xlsx"), &complex).unwrap();
    fail(
        p,
        &[
            "edit",
            "spill.xlsx",
            "--cells",
            "C22",
            "--json",
            "200",
            "--output",
            "bad.xlsx",
        ],
        "UNSUPPORTED",
    );
    assert!(!p.join("bad.xlsx").exists());
}
