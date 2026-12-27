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
fn versioned_word_append_publishes_the_reported_paragraphs() {
    let d = workspace();
    let p = d.path();
    let initial = run(
        p,
        &["write", "memo.docx", "--text", "备忘\n备忘\n备忘\n备忘"],
    );
    let result = run(
        p,
        &[
            "write",
            "memo.docx",
            "--mode",
            "append",
            "--text",
            "备忘",
            "--if-version",
            initial["version"].as_str().unwrap(),
        ],
    );
    let xml = part(&fs::read(p.join("memo.docx")).unwrap(), "word/document.xml");
    assert_eq!(
        String::from_utf8(xml).unwrap().matches("备忘").count(),
        5,
        "{result}"
    );
    assert_eq!(result["paragraph_count"], 5);
    assert_eq!(result["committed"], true);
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
fn sheet_table_headers_cannot_diverge_from_the_table_definition() {
    let d = workspace();
    let p = d.path();
    let data = sample(p, "traffic.xlsx");
    let zip = sample(p, "incident.zip");
    for extra in [
        &["--cells", "B1", "--text", "renamed"][..],
        &["--cells", "B1", "--old", "service", "--new", "renamed"],
        &["--cells", "B1", "--delete"],
        &["--cells", "B1:C1", "--json", r#"[["new","name"]]"#],
    ] {
        let args = [
            &[
                "edit",
                "traffic.xlsx",
                "--sheet",
                "Requests",
                "--dry-run",
                "--output",
                "wrong.xlsx",
            ][..],
            extra,
        ]
        .concat();
        let v = decode(&cmd(p, &args).output().unwrap(), 3);
        assert_eq!(v["error"]["code"], "UNSUPPORTED", "{v}");
        assert!(v["error"]["message"]
            .as_str()
            .unwrap()
            .contains("table header"));
        assert_eq!(v["committed"], false);
        assert!(v.get("plan").is_none());
    }
    let batch=json!([{"sheet":"Requests","cells":"C22","json":"200"},{"sheet":"Services","cells":"A1","text":"name"}]).to_string();
    fail(
        p,
        &[
            "edit",
            "incident.zip",
            "--member",
            "reports/traffic.xlsx",
            "--edits",
            &batch,
            "--output",
            "wrong.zip",
        ],
        "UNSUPPORTED",
    );
    assert!(!p.join("wrong.xlsx").exists() && !p.join("wrong.zip").exists());
    assert_eq!(fs::read(p.join("traffic.xlsx")).unwrap(), data);
    assert_eq!(fs::read(p.join("incident.zip")).unwrap(), zip);
    // Outside the table, and an unchanged table heading, remain valid targets.
    run(
        p,
        &[
            "edit",
            "traffic.xlsx",
            "--cells",
            "F1",
            "--text",
            "Outside",
            "--output",
            "ok.xlsx",
        ],
    );
    let r = run(p, &["read", "ok.xlsx", "--cells", "F1"]);
    assert_eq!(r["items"][0]["value"]["F"], "Outside");
    let preview = run(
        p,
        &[
            "edit",
            "traffic.xlsx",
            "--cells",
            "B1",
            "--text",
            "service",
            "--dry-run",
        ],
    );
    assert_eq!(preview["committed"], false);
}

#[test]
fn sheet_table_totals_cannot_diverge_from_labels_or_formulas() {
    let d = workspace();
    let p = d.path();
    let original = sample(p, "traffic.xlsx");
    let part = "xl/tables/table1.xml";
    let totals = modified_part(&original, part, |s| {
        s.replace("totalsRowCount=\"0\"", "totalsRowCount=\"1\"")
            .replace("totalsRowShown=\"0\"", "totalsRowShown=\"1\"")
            .replace(
                "name=\"service\"",
                "name=\"service\" totalsRowLabel=\"web\"",
            )
            .replace("autoFilter ref=\"A1:D25\"", "autoFilter ref=\"A1:D24\"")
    });
    let target = p.join("totals.xlsx");
    fs::write(&target, &totals).unwrap();
    for args in [
        &["--cells", "B25", "--text", "new"][..],
        &["--cells", "B25", "--old", "web", "--new", "new"],
        &["--cells", "B25", "--delete"],
    ] {
        let cmd = [
            &["edit", "totals.xlsx", "--dry-run", "--output", "wrong.xlsx"][..],
            args,
        ]
        .concat();
        let v = decode(&pipe(p, &cmd, b""), 3);
        assert_eq!(v["error"]["code"], "UNSUPPORTED", "{v}");
        assert!(v["error"]["message"].as_str().unwrap().contains("totals"));
        assert_eq!(v["committed"], false);
        assert!(v.get("plan").is_none());
    }
    let steps = json!([{"cells":"C22","json":"200"},{"cells":"B25","text":"new"}]).to_string();
    fail(
        p,
        &[
            "edit",
            "totals.xlsx",
            "--edits",
            &steps,
            "--output",
            "wrong.xlsx",
        ],
        "UNSUPPORTED",
    );
    assert!(!p.join("wrong.xlsx").exists());
    assert_eq!(fs::read(&target).unwrap(), totals);
    for (file, cell, value) in [
        ("totals.xlsx", "B25", "web"),
        ("totals.xlsx", "E25", "new"),
        ("totals.xlsx", "B24", "new"),
        ("traffic.xlsx", "B25", "new"),
    ] {
        run(
            p,
            &["edit", file, "--cells", cell, "--text", value, "--dry-run"],
        );
    }
    let corrupt = modified_part(&totals, part, |s| {
        s.replace(
            "totalsRowCount=\"1\"",
            "totalsRowCount=\"18446744073709551615\"",
        )
    });
    fs::write(p.join("bad.xlsx"), corrupt).unwrap();
    fail(
        p,
        &[
            "edit",
            "bad.xlsx",
            "--cells",
            "C22",
            "--json",
            "200",
            "--dry-run",
        ],
        "INVALID_DATA",
    );
}

#[test]
fn sheet_table_protection_uses_actual_sheet_relationships_and_range() {
    let d = workspace();
    let p = d.path();
    let src = sample(p, "traffic.xlsx");
    let data = modified_part(&src, "xl/worksheets/_rels/sheet1.xml.rels", |s| {
        s.replace("/xl/tables/table1.xml", "../tables/table1.xml")
    });
    let data = modified_part(&data, "xl/worksheets/sheet1.xml", |s| {
        s.replace("r:id=", "rel:id=")
            .replace("xmlns:r=", "xmlns:rel=")
    });
    let tbl = "xl/tables/table1.xml";
    let shifted = modified_part(&data, tbl, |s| {
        s.replace("A1:D25", "A3:D25")
            .replace(" headerRowCount=\"1\"", "")
    });
    fs::write(p.join("shifted.xlsx"), &shifted).unwrap();
    fail(
        p,
        &[
            "edit",
            "shifted.xlsx",
            "--cells",
            "A3",
            "--text",
            "New",
            "--dry-run",
        ],
        "UNSUPPORTED",
    );
    let hidden = modified_part(&shifted, tbl, |s| {
        s.replacen("<x:table ", "<x:table headerRowCount=\"0\" ", 1)
    });
    fs::write(p.join("hidden.xlsx"), &hidden).unwrap();
    run(
        p,
        &[
            "edit",
            "hidden.xlsx",
            "--cells",
            "A3",
            "--text",
            "New",
            "--output",
            "result.xlsx",
        ],
    );
    let r = run(p, &["read", "result.xlsx", "--cells", "A3"]);
    assert_eq!(r["items"][0]["value"]["A"], "New");
    let missing = modified_part(&data, "xl/worksheets/_rels/sheet1.xml.rels", |s| {
        s.replace("../tables/table1.xml", "../tables/missing.xml")
    });
    fs::write(p.join("broken.xlsx"), &missing).unwrap();
    fail(
        p,
        &[
            "edit",
            "broken.xlsx",
            "--cells",
            "B1",
            "--text",
            "New",
            "--dry-run",
        ],
        "INVALID_DATA",
    );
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
fn new_pdf_page_errors_describe_the_input_instead_of_an_existing_text_run() {
    let dir = workspace();
    let p = dir.path();
    let before = sample(p, "incident.pdf");
    for (text, hint) in [
        ("Page 1\x0cTitle\n应付 ¥2,300 元", "font"),
        ("private\u{1}", "control"),
    ] {
        for (name, mode) in [("new.pdf", "create"), ("incident.pdf", "append")] {
            let out = cmd(
                p,
                &["write", name, "--mode", mode, "--text", text, "--dry-run"],
            )
            .output()
            .unwrap();
            let answer = decode(&out, 3);
            assert_eq!(answer["committed"], false);
            assert_eq!(answer["error"]["code"], "UNSUPPORTED");
            let msg = answer["error"]["message"].as_str().unwrap();
            assert!(
                msg.contains("PDF") && msg.contains(hint) && !msg.contains("existing"),
                "{msg}"
            );
            if hint == "font" && mode == "create" {
                assert!(msg.contains("page 2, line 2"), "{msg}");
            }
            assert!(!msg.contains("private") && !msg.contains("2,300"));
        }
    }
    assert!(!p.join("new.pdf").exists());
    assert_eq!(fs::read(p.join("incident.pdf")).unwrap(), before);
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
fn verified_copy(p: &Path, file: &str, dest: &str, args: &[&str]) -> Value {
    let a = [&["edit", file, "--output", dest][..], args].concat();
    let preview = run(p, &[&a[..], &["--dry-run"]].concat());
    let token = preview["plan"].as_str().unwrap();
    let done = run(p, &[&a[..], &["--if-plan", token, "--verify"]].concat());
    assert_eq!(done["verified"], true);
    run(p, &["read", dest])
}

fn word_xml(p: &Path, body: &str) -> Vec<u8> {
    run(p, &["write", "template.docx", "--text", "placeholder"]);
    let file = modified_part(
        &fs::read(p.join("template.docx")).unwrap(),
        "word/document.xml",
        |_| {
            format!(
                r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"
          xmlns:m="http://schemas.openxmlformats.org/markup-compatibility/2006"
          xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml">
          <w:body>{body}<w:p><w:r><w:t>tail</w:t></w:r></w:p></w:body></w:document>"#
            )
        },
    );
    fs::write(p.join("value.docx"), &file).unwrap();
    file
}

#[test]
fn word_rejects_a_misplaced_branch_without_suggesting_a_different_format() {
    let d = workspace();
    let p = d.path();
    let original = word_xml(
        p,
        "<w:p><m:Fallback><w:r><w:t>bad</w:t></w:r></m:Fallback></w:p>",
    );
    for args in [
        &["read", "value.docx"][..],
        &[
            "edit",
            "value.docx",
            "--old",
            "bad",
            "--new",
            "text",
            "--dry-run",
        ],
    ] {
        let reply = decode(&cmd(p, args).output().unwrap(), 3);
        assert_eq!(reply["error"]["code"], "INVALID_DATA", "{reply}");
        let msg = reply["error"]["message"].as_str().unwrap();
        assert!(!msg.contains("XLSX") && !msg.contains("PPTX"), "{msg}");
    }
    assert_eq!(fs::read(p.join("value.docx")).unwrap(), original);
}

#[test]
fn word_compatibility_branches_never_form_a_new_amount() {
    let d = workspace();
    let p = d.path();
    let input = word_xml(
        p,
        r#"<w:p><w:r><w:t>USD</w:t></w:r>
        <m:AlternateContent><m:Choice Requires="w14">
          <m:AlternateContent><m:Choice Requires="w14"><w:r><w:t>42</w:t></w:r></m:Choice>
          <m:Fallback><w:r><w:t>42</w:t></w:r></m:Fallback></m:AlternateContent>
        </m:Choice><m:Choice Requires="w14"><w:r><w:t>42</w:t></w:r></m:Choice>
        <m:Fallback><w:r><w:t>42</w:t></w:r></m:Fallback></m:AlternateContent></w:p>"#,
    );
    let v = run(p, &["read", "value.docx"]);
    assert_eq!(v["items"][0]["value"], "USD42");
    assert_eq!(v["items"][1]["value"], "tail");
    let plan = json!({"steps":[{"op":"search","resource":"value.docx","contains":"4242","count":true,"id":"price","expect_count":0}]});
    assert_eq!(
        decode(
            &pipe(p, &["pipeline", "--stdin"], plan.to_string().as_bytes()),
            0
        )["completed"],
        1
    );
    fail(
        p,
        &[
            "edit",
            "value.docx",
            "--paragraphs",
            "1",
            "--old",
            "4242",
            "--new",
            "9",
            "--output",
            "never.docx",
        ],
        "MATCH_COUNT",
    );
    assert!(!p.join("never.docx").exists());
    assert_eq!(fs::read(p.join("value.docx")).unwrap(), input);
}

#[test]
fn word_compatibility_paragraph_positions_match_during_an_edit() {
    let d = workspace();
    let p = d.path();
    word_xml(
        p,
        r#"<m:AlternateContent><m:Choice Requires="w14"><w:p><w:r><w:t>One</w:t></w:r></w:p></m:Choice>
      <m:Fallback><w:p><w:r><w:t>Alternate</w:t></w:r></w:p></m:Fallback></m:AlternateContent>"#,
    );
    let v = verified_copy(
        p,
        "value.docx",
        "new.docx",
        &["--paragraphs", "2", "--text", "changed"],
    );
    assert_eq!(v["items"].as_array().unwrap().len(), 2);
    assert_eq!(v["items"][1]["value"], "changed");
    let xml = part(&fs::read(p.join("new.docx")).unwrap(), "word/document.xml");
    assert!(std::str::from_utf8(&xml).unwrap().contains(">Alternate<"));
}

#[test]
fn revision_deleted_table_content_is_absent_in_search_and_paragraph_edits() {
    let d = workspace();
    let p = d.path();
    let original = word_xml(
        p,
        r#"<w:tbl>
      <w:tr><w:trPr><w:del w:id="1"/></w:trPr>
        <w:tc><w:p><w:r><w:t>removed row</w:t></w:r></w:p></w:tc></w:tr>
      <w:tr><w:trPr><w:trPrChange><w:trPr><w:del/></w:trPr></w:trPrChange></w:trPr>
        <w:tc><w:tcPr><w:cellDel w:id="2"/></w:tcPr>
          <w:p><w:r><w:t>removed cell</w:t></w:r></w:p></w:tc>
        <w:tc><w:tcPr><q:cellDel xmlns:q="urn:other"/></w:tcPr>
          <w:p><w:r><w:t xml:space="preserve">kept</w:t></w:r></w:p></w:tc></w:tr>
      </w:tbl>"#,
    );
    let rows = run(p, &["read", "value.docx"]);
    assert_eq!(rows["items"].as_array().unwrap().len(), 2);
    assert_eq!(rows["items"][0]["value"], "kept");
    let hits = run(
        p,
        &["search", "value.docx", "--contains", "removed", "--count"],
    );
    assert_eq!(hits["count"], 0, "{hits}");
    fail(
        p,
        &[
            "edit",
            "value.docx",
            "--old",
            "removed cell",
            "--new",
            "bad",
            "--dry-run",
        ],
        "MATCH_COUNT",
    );
    let changed = verified_copy(
        p,
        "value.docx",
        "new.docx",
        &["--paragraphs", "1", "--old", "kept", "--new", "saved"],
    );
    assert_eq!(changed["items"][0]["value"], "saved");
    let main = "word/document.xml";
    let before = String::from_utf8(part(&original, main)).unwrap();
    assert_eq!(
        part(&fs::read(p.join("new.docx")).unwrap(), main),
        before.replace("kept", "saved").as_bytes()
    );
    assert_eq!(fs::read(p.join("value.docx")).unwrap(), original);
}

#[test]
fn revision_inserted_rows_and_cells_are_visible_but_protected() {
    let d = workspace();
    let p = d.path();
    let original = word_xml(
        p,
        r#"<w:tbl>
      <w:tr><w:trPr><w:ins/></w:trPr><w:tc>
        <w:tbl><w:tr><w:tc><w:p><w:r><w:t>nested</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
        <w:p/></w:tc></w:tr>
      <w:tr><w:tc><w:tcPr><w:cellIns/></w:tcPr><w:p><w:r><w:t>added</w:t></w:r></w:p></w:tc>
        <w:tc><w:tcPr><w:cellMerge/></w:tcPr><w:p><w:r><w:t>merged</w:t></w:r></w:p></w:tc>
        <w:tc><w:p><w:r><w:t>normal</w:t></w:r></w:p></w:tc></w:tr>
      </w:tbl>"#,
    );
    let rows = run(p, &["read", "value.docx"]);
    assert_eq!(rows["items"][0]["value"], "nested");
    assert_eq!(rows["items"][2]["value"], "added");
    for args in [
        &["--old", "nested", "--new", "bad"][..],
        &["--paragraphs", "2", "--text", "bad"],
        &["--paragraphs", "3", "--insert", "after", "--text", "bad"],
        &["--old", "merged", "--new", "bad"],
    ] {
        fail(
            p,
            &[
                &[
                    "edit",
                    "value.docx",
                    "--output",
                    "blocked.docx",
                    "--dry-run",
                ][..],
                args,
            ]
            .concat(),
            "UNSUPPORTED",
        );
    }
    assert!(!p.join("blocked.docx").exists());
    let changed = verified_copy(
        p,
        "value.docx",
        "new.docx",
        &["--paragraphs", "5", "--text", "ok"],
    );
    assert_eq!(changed["items"][4]["value"], "ok");
    assert_eq!(fs::read(p.join("value.docx")).unwrap(), original);
}

#[test]
fn revision_markers_follow_the_selected_compatibility_branch() {
    let d = workspace();
    let p = d.path();
    word_xml(
        p,
        r#"<w:tbl>
      <w:tr><m:AlternateContent><m:Choice Requires="w14"><w:trPr><w:del/></w:trPr></m:Choice>
        <m:Fallback><w:trPr/></m:Fallback></m:AlternateContent>
        <w:tc><w:p><w:r><w:t>removed</w:t></w:r></w:p></w:tc></w:tr>
      <w:tr><w:tc><w:tcPr><m:AlternateContent><m:Choice Requires="w14"><w:cellIns/></m:Choice>
        <m:Fallback><w:cellDel/></m:Fallback></m:AlternateContent></w:tcPr>
        <w:p><w:r><w:t>added</w:t></w:r></w:p></w:tc>
        <w:tc><w:tcPr><m:AlternateContent><m:Choice Requires="w14"/>
        <m:Fallback><w:cellDel/></m:Fallback></m:AlternateContent></w:tcPr>
        <w:p><w:r><w:t>kept</w:t></w:r></w:p></w:tc></w:tr>
      </w:tbl>"#,
    );
    let rows = run(p, &["read", "value.docx"]);
    assert_eq!(rows["items"][0]["value"], "added");
    fail(
        p,
        &[
            "edit",
            "value.docx",
            "--old",
            "added",
            "--new",
            "bad",
            "--output",
            "blocked.docx",
            "--dry-run",
        ],
        "UNSUPPORTED",
    );
    let changed = verified_copy(
        p,
        "value.docx",
        "new.docx",
        &["--paragraphs", "2", "--old", "kept", "--new", "ok"],
    );
    assert_eq!(changed["items"][1]["value"], "ok");
}

#[test]
fn revision_hidden_runs_cannot_be_bridged_by_a_replacement() {
    let d = workspace();
    let p = d.path();
    let original = word_xml(
        p,
        r#"<w:p><w:r><w:t>A</w:t></w:r><w:del><w:r><w:delText>x</w:delText></w:r></w:del><w:r><w:t>B</w:t></w:r></w:p>
      <w:p><w:pPr><w:rPr><w:del/></w:rPr></w:pPr><w:r><w:t>C</w:t></w:r></w:p>
      <w:p><w:r><w:t>D</w:t></w:r><w:moveFrom><w:r><w:t>x</w:t></w:r></w:moveFrom><w:r><w:t>E</w:t></w:r></w:p>"#,
    );
    let rows = run(p, &["read", "value.docx"]);
    for (index, old) in ["AB", "C", "DE"].iter().enumerate() {
        assert_eq!(rows["items"][index]["value"], *old);
        fail(
            p,
            &[
                "edit",
                "value.docx",
                "--old",
                old,
                "--new",
                "bad",
                "--output",
                "blocked.docx",
                "--dry-run",
            ],
            "UNSUPPORTED",
        );
    }
    assert_eq!(fs::read(p.join("value.docx")).unwrap(), original);
    assert!(!p.join("blocked.docx").exists());
}

#[test]
fn word_allows_explicitly_disabled_tracking_but_keeps_active_guards() {
    let d = workspace();
    let p = d.path();
    let original = sample(p, "incident.docx");
    let settings = "word/settings.xml";
    let args = ["--paragraphs", "14", "--old", "web", "--new", "前台"];
    let configure = |setting: &str| {
        let bytes = modified_part(&original, settings, |s| {
            s.replace("</w:settings>", &format!("{setting}</w:settings>"))
        });
        assert_ne!(part(&bytes, settings), part(&original, settings));
        fs::write(p.join("track.docx"), &bytes).unwrap();
        bytes
    };
    for guard in [
        r#"<w:trackRevisions/>"#,
        r#"<w:trackRevisions w:val="true"/>"#,
        r#"<w:trackRevisions w:val="unknown"/>"#,
        r#"<w:trackRevisions xmlns:q="urn:extension" q:val="0"/>"#,
        r#"<w:trackRevisions val="0"/>"#,
        r#"<w:trackRevisions w:val="false"/><w:writeProtection/>"#,
        r#"<w:trackRevisions w:val="0"/><w:documentProtection w:enforcement="1"/>"#,
    ] {
        let old = configure(guard);
        fail(
            p,
            &[
                &[
                    "edit",
                    "track.docx",
                    "--output",
                    "blocked.docx",
                    "--dry-run",
                ][..],
                &args,
            ]
            .concat(),
            "UNSUPPORTED",
        );
        assert_eq!(fs::read(p.join("track.docx")).unwrap(), old);
        assert!(!p.join("blocked.docx").exists());
    }
    for (index, guard) in [
        r#"<w:trackRevisions w:val="0"/>"#,
        r#"<w:trackRevisions w:val="false"/>"#,
        r#"<w:trackRevisions xmlns:q="http://schemas.openxmlformats.org/wordprocessingml/2006/main" q:val="off"/>"#,
    ].iter().enumerate() {
        let old = configure(guard);
        let copy = format!("edited-{index}.docx");
        let result = verified_copy(p, "track.docx", &copy, &args);
        assert_eq!(result["items"][13]["value"], "前台");
        assert_eq!(part(&fs::read(p.join(copy)).unwrap(), settings), part(&old, settings));
        assert_eq!(fs::read(p.join("track.docx")).unwrap(), old);
    }
}

#[test]
fn word_page_and_column_breaks_stay_protected_across_prefixes() {
    let ns = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    for marker in [
        format!(r#"<w:br xmlns:b="{ns}" b:type="page"/>"#),
        format!(r#"<br xmlns="{ns}" xmlns:b="{ns}" b:type="column"/>"#),
        format!(r#"<br xmlns="{ns}" type="page"/>"#),
        r#"<w:br type="column"/>"#.to_owned(),
    ] {
        let dir = workspace();
        let p = dir.path();
        let input = word_xml(
            p,
            &format!("<w:p><w:r><w:t>Left</w:t>{marker}<w:t>Right</w:t></w:r></w:p>"),
        );
        for args in [
            ["--paragraphs", "1", "--text", "Merged"],
            ["--old", "Left\nRight", "--new", "Merged"],
        ] {
            let cmdline = [&["edit", "value.docx", "--dry-run"][..], &args].concat();
            let v = decode(&cmd(p, &cmdline).output().unwrap(), 3);
            assert_eq!(v["error"]["code"], "UNSUPPORTED", "{v}");
        }
        let v = verified_copy(
            p,
            "value.docx",
            "copy.docx",
            &["--old", "Left", "--new", "Start"],
        );
        assert_eq!(v["items"][0]["value"], "Start\nRight");
        let xml = part(&fs::read(p.join("copy.docx")).unwrap(), "word/document.xml");
        assert!(String::from_utf8(xml).unwrap().contains(&marker));
        assert_eq!(fs::read(p.join("value.docx")).unwrap(), input);
    }
}

#[test]
fn word_symbol_offsets_use_the_same_namespace_rules_as_read() {
    let d = workspace();
    let p = d.path();
    word_xml(
        p,
        r#"<w:p><w:r><w:t>5 </w:t><w:sym xmlns:y="http://schemas.openxmlformats.org/wordprocessingml/2006/main" y:font="Symbol" y:char="F06D"/><w:t>m Suffix</w:t></w:r></w:p>"#,
    );
    let text = run(p, &["read", "value.docx"]);
    let before = text["items"][0]["value"].as_str().unwrap();
    assert_eq!(before, "5 μm Suffix");
    let v = run(
        p,
        &[
            "edit",
            "value.docx",
            "--old",
            "Suffix",
            "--new",
            "OK",
            "--dry-run",
            "--show-changes",
        ],
    );
    assert_eq!(v["changes"][0]["text_byte"], before.find("Suffix").unwrap());
    let edited = verified_copy(
        p,
        "value.docx",
        "copy.docx",
        &["--old", "Suffix", "--new", "OK"],
    );
    assert_eq!(edited["items"][0]["value"], "5 μm OK");
}

#[test]
fn word_field_markers_with_aliased_attributes_do_not_block_later_paragraphs() {
    let d = workspace();
    let p = d.path();
    word_xml(
        p,
        r#"<w:p xmlns:f="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
      <w:r><w:fldChar f:fldCharType="begin"/></w:r><w:r><w:instrText> PAGE </w:instrText></w:r>
      <w:r><w:fldChar f:fldCharType="separate"/></w:r><w:r><w:t>1</w:t></w:r>
      <w:r><w:fldChar f:fldCharType="end"/></w:r></w:p>"#,
    );
    let v = decode(
        &cmd(
            p,
            &[
                "edit",
                "value.docx",
                "--old",
                "1",
                "--new",
                "9",
                "--dry-run",
            ],
        )
        .output()
        .unwrap(),
        3,
    );
    assert_eq!(v["error"]["code"], "UNSUPPORTED");
    let edited = verified_copy(
        p,
        "value.docx",
        "copy.docx",
        &["--old", "tail", "--new", "Done"],
    );
    assert_eq!(edited["items"][0]["value"], "1");
    assert_eq!(edited["items"][1]["value"], "Done");
}

#[test]
fn word_local_namespace_controls_roundtrip_under_the_enclosing_run() {
    for text in [
        r#"<t xmlns="http://schemas.openxmlformats.org/wordprocessingml/2006/main">Old</t>"#,
        r#"<z:t xmlns:z="http://schemas.openxmlformats.org/wordprocessingml/2006/main">Old</z:t>"#,
        r#"<tab xmlns="http://schemas.openxmlformats.org/wordprocessingml/2006/main"/>"#,
    ] {
        let d = workspace();
        let p = d.path();
        word_xml(p, &format!("<w:p><w:r>{text}</w:r></w:p>"));
        let new = "Beta\tGamma\nDelta";
        let read = verified_copy(
            p,
            "value.docx",
            "next.docx",
            &["--paragraphs", "1", "--text", new],
        );
        assert_eq!(read["items"][0]["value"], new, "{text}");
    }
}

#[test]
fn word_local_namespace_sibling_paragraph_is_visible() {
    for xml in [
        r#"<p xmlns="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><r><t>One</t></r></p>"#,
        r#"<z:p xmlns:z="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><z:r><z:t>One</z:t></z:r></z:p>"#,
    ] {
        let d = workspace();
        let p = d.path();
        word_xml(p, xml);
        let v = verified_copy(
            p,
            "value.docx",
            "out.docx",
            &[
                "--paragraphs",
                "1",
                "--insert",
                "after",
                "--text",
                "New\ttext",
            ],
        );
        let values = v["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v["value"].clone())
            .collect::<Vec<_>>();
        assert_eq!(json!(values), json!(["One", "New\ttext", "tail"]));
    }
}

#[test]
fn slides_compatibility_edits_skip_other_choices() {
    let d = workspace();
    let p = d.path();
    run(p, &["write", "base.pptx", "--text", "Place"]);
    let target = "ppt/slides/slide1.xml";
    let data = modified_part(&fs::read(p.join("base.pptx")).unwrap(), target, |s| {
        let first = s.find("<a:p>").unwrap();
        let end = first + s[first..].find("</a:p>").unwrap() + "</a:p>".len();
        let branch = r#"<mc:AlternateContent xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"
          xmlns:p14="http://schemas.microsoft.com/office/powerpoint/2010/main"
          xmlns:p15="http://schemas.microsoft.com/office/powerpoint/2012/main">
          <mc:Choice Requires="p15"><a:p><a:r><a:t>First</a:t></a:r></a:p></mc:Choice>
          <mc:Choice Requires="p14"><a:p><a:r><a:t>Second</a:t></a:r></a:p></mc:Choice>
          <mc:Fallback><a:p><a:r><a:t>Other</a:t></a:r></a:p></mc:Fallback></mc:AlternateContent>"#;
        format!("{}{branch}{}", &s[..first], &s[end..])
    });
    fs::write(p.join("alt.pptx"), data).unwrap();
    assert_eq!(run(p, &["read", "alt.pptx"])["items"][0]["value"], "First");
    for needle in ["Second", "Other"] {
        fail(
            p,
            &[
                "edit",
                "alt.pptx",
                "--slides",
                "1",
                "--old",
                needle,
                "--new",
                "x",
                "--output",
                "never.pptx",
            ],
            "MATCH_COUNT",
        );
        assert!(!p.join("never.pptx").exists());
    }
    let v = verified_copy(
        p,
        "alt.pptx",
        "result.pptx",
        &["--slides", "1", "--old", "First", "--new", "Visible"],
    );
    assert_eq!(v["items"][0]["value"], "Visible");
    let xml = String::from_utf8(part(&fs::read(p.join("result.pptx")).unwrap(), target)).unwrap();
    assert!(xml.contains(">Second<") && xml.contains(">Other<"));
}

#[test]
fn word_xml_line_endings_match_search_and_edit_coordinates() {
    let d = workspace();
    let p = d.path();
    word_xml(
        p,
        "<w:p><w:r><w:t>甲\r\nx\ry</w:t></w:r></w:p>\
                 <w:p><w:r><w:t><![CDATA[甲\r\nx\ry]]></w:t></w:r></w:p>",
    );
    let found = run(
        p,
        &["search", "value.docx", "--contains", "甲\nx\ny", "--count"],
    );
    assert_eq!(found["count"], 2, "{found}");
    let edit = [
        "edit",
        "value.docx",
        "--paragraphs",
        "1",
        "--old",
        "x\ny",
        "--new",
        "Z",
        "--output",
        "out.docx",
    ];
    let preview = run(p, &[&edit[..], &["--dry-run", "--show-changes"]].concat());
    assert_eq!(preview["changes"][0]["text_byte"], "甲\n".len());
    run(
        p,
        &[&edit[..], &["--if-plan", preview["plan"].as_str().unwrap()]].concat(),
    );
    let doc = run(p, &["read", "out.docx"]);
    assert_eq!(doc["items"][0]["value"], "甲\nZ");
    assert_eq!(doc["items"][1]["value"], "甲\nx\ny");
}

#[test]
fn word_keeps_explicit_carriage_returns_outside_a_replacement() {
    let d = workspace();
    let p = d.path();
    word_xml(p, "<w:p><w:r><w:t>x&#13;y&#xD;&#10;z</w:t></w:r></w:p>");
    let edit = [
        "edit",
        "value.docx",
        "--paragraphs",
        "1",
        "--old",
        "y",
        "--new",
        "A\r\nB",
        "--output",
        "out.docx",
    ];
    let preview = run(p, &[&edit[..], &["--dry-run"]].concat());
    let done = run(
        p,
        &[
            &edit[..],
            &["--if-plan", preview["plan"].as_str().unwrap(), "--verify"],
        ]
        .concat(),
    );
    assert_eq!(done["verified"], true);
    let doc = run(p, &["read", "out.docx"]);
    assert_eq!(doc["items"][0]["value"], "x\rA\nB\r\nz");
    assert_eq!(doc["items"][1]["value"], "tail");
}

#[test]
fn word_replacement_keeps_crlf_together_across_formatted_runs() {
    let d = workspace();
    let p = d.path();
    let xml = "word/document.xml";
    run(p, &["write", "in.docx", "--text", "ABCDEF\ntail"]);
    let src = p.join("in.docx");
    let split = modified_part(&fs::read(&src).unwrap(), xml, |s| {
        s.replace(
            "ABCDEF",
            "AB</w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>CDEF",
        )
    });
    fs::write(src, split).unwrap();
    run(
        p,
        &[
            "edit",
            "in.docx",
            "--paragraphs",
            "1",
            "--old",
            "ABCDEF",
            "--new",
            "A\r\nB",
            "--output",
            "out.docx",
        ],
    );
    let result = String::from_utf8(part(&fs::read(p.join("out.docx")).unwrap(), xml)).unwrap();
    assert_eq!(result.matches("<w:br").count(), 1);
    assert!(result.contains("<w:b/>"));
    let items = &run(p, &["read", "out.docx"])["items"];
    assert_eq!(items[0]["value"], "A\nB");
    assert_eq!(items[1]["value"], "tail");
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
fn slides_keep_leading_empty_paragraphs_on_read_search_and_edit() {
    let d = workspace();
    let p = d.path();
    let body = "\n\nQ4\n\n累计\n";
    run(p, &["write", "blank.pptx", "--text", body]);
    let read = run(p, &["read", "blank.pptx", "--slides", "1"]);
    assert_eq!(read["items"][0]["value"], body);
    let found = run(p, &["search", "blank.pptx", "-e", "Q4"]);
    assert_eq!(found["items"][0], read["items"][0]);
    let edited = verified_copy(
        p,
        "blank.pptx",
        "next.pptx",
        &["--slides", "1", "--old", "Q4", "--new", "Q1"],
    );
    assert_eq!(edited["items"][0]["value"], body.replace("Q4", "Q1"));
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
fn sheet_writer_keeps_literal_guard_chains_distinguishable() {
    let d = workspace();
    let p = d.path();
    let s = "ID_x0041_x005F_x0041_#OLD";
    let t = "ID_x0041_x005F_x005F_x0041_#OLD";
    run(
        p,
        &["write", "ids.xlsx", "--json", &json!([[s, t]]).to_string()],
    );
    let data = run(p, &["read", "ids.xlsx", "--cells", "A1:B1"]);
    assert_eq!(data["items"][0]["value"], json!({"A":s,"B":t}));
    let xml = part(
        &fs::read(p.join("ids.xlsx")).unwrap(),
        "xl/worksheets/sheet1.xml",
    );
    run(
        p,
        &[
            "edit",
            "ids.xlsx",
            "--cells",
            "A1",
            "--old",
            "#OLD",
            "--new",
            "#NEW",
            "--output",
            "changed.xlsx",
        ],
    );
    let after = run(p, &["read", "changed.xlsx", "--cells", "A1:B1"]);
    assert_eq!(
        after["items"][0]["value"],
        json!({"A":s.replace("#OLD","#NEW"),"B":t})
    );
    // A single run with these bytes can mean either identifier in existing files.
    assert!(!String::from_utf8(xml)
        .unwrap()
        .contains("ID_x005F_x0041_x005F_x005F_x005F_x0041_"));
}

#[test]
fn sheet_control_escape_cannot_complete_a_literal_hex_prefix() {
    let d = workspace();
    let p = d.path();
    let row = json!([["_x0041\r", "_x0000\u{1}", "_x005F_x0001_x0002_", "_x000D\n"]]);
    run(p, &["write", "raw.xlsx", "--json", &row.to_string()]);
    let data = run(p, &["read", "raw.xlsx", "--cells", "A1:D1"]);
    assert_eq!(
        data["items"][0]["value"],
        json!({
            "A":"_x0041\r", "B":"_x0000\u{1}", "C":"_x005F_x0001_x0002_", "D":"_x000D\n"
        })
    );
}

#[test]
fn sheet_suffix_edit_preserves_overlapping_literal_escape_markers() {
    let d = workspace();
    let p = d.path();
    let input = "码_x0030_x0031_#OLD";
    run(p, &["write", "ids.xlsx", "--text", input]);
    run(
        p,
        &[
            "edit", "ids.xlsx", "--cells", "A1", "--old", "#OLD", "--new", "#NEW", "--output",
            "out.xlsx",
        ],
    );
    let sheet = part(
        &fs::read(p.join("out.xlsx")).unwrap(),
        "xl/worksheets/sheet1.xml",
    );
    assert!(String::from_utf8(sheet)
        .unwrap()
        .contains("码_x005F_x0030_x005F_x0031_#NEW"));
    for (name, expected) in [("ids.xlsx", input), ("out.xlsx", "码_x0030_x0031_#NEW")] {
        assert_eq!(
            run(p, &["read", name, "--cells", "A1"])["items"][0]["value"]["A"],
            expected
        );
    }
}

#[test]
fn sheet_input_same_value_converts_date_and_error_cells_to_text() {
    let d = workspace();
    let p = d.path();
    let worksheet = "xl/worksheets/sheet1.xml";
    run(p, &["write", "base.xlsx", "--json", "[[1,2]]"]);
    let before = modified_part(&fs::read(p.join("base.xlsx")).unwrap(), worksheet, |s| {
        let (head, rest) = s.split_once("<sheetData>").unwrap();
        let (_, tail) = rest.split_once("</sheetData>").unwrap();
        format!(
            r#"{head}<sheetData><row r="1"><c r="A1" t="e"><v>#N/A</v></c><c r="B1" t="d"><v>2025-05-01</v></c></row></sheetData>{tail}"#
        )
    });
    fs::write(p.join("input.xlsx"), &before).unwrap();
    let edits =
        json!([{"cells":"A1","text":"#N/A"},{"cells":"B1","json":"\"2025-05-01\""}]).to_string();
    let args = ["edit", "input.xlsx", "--edits", &edits];
    let preview = run(p, &[&args[..], &["--dry-run", "--show-changes"]].concat());
    assert_eq!(fs::read(p.join("input.xlsx")).unwrap(), before);
    let done = run(
        p,
        &[
            &args[..],
            &["--if-plan", preview["plan"].as_str().unwrap(), "--verify"],
        ]
        .concat(),
    );
    assert_eq!(done["committed"], true, "{done}");
    let xml = String::from_utf8(part(&fs::read(p.join("input.xlsx")).unwrap(), worksheet)).unwrap();
    assert_eq!(xml.matches(r#"t="inlineStr""#).count(), 2, "{xml}");
    assert!(xml.contains(">#N/A<") && xml.contains(">2025-05-01<"));
    for (change, kind) in preview["changes"]
        .as_array()
        .unwrap()
        .iter()
        .zip(["error", "date"])
    {
        assert_eq!(change["before_type"], kind);
        assert_eq!(change["after_type"], "text");
    }
    let unchanged = run(p, &[&args[..], &["--dry-run"]].concat());
    assert_eq!(unchanged["changed"], false);
}

#[test]
fn sheet_append_preserves_blank_batches_and_hidden_rows() {
    let d = workspace();
    let p = d.path();
    run(p, &["write", "data.xlsx", "--json", r#"[["head"]]"#]);
    for (i, input) in ["[[null]]", "[[null]]", r#"[["last"]]"#].iter().enumerate() {
        let v = version(p, "data.xlsx");
        let result = run(
            p,
            &[
                "write",
                "data.xlsx",
                "--mode",
                "append",
                "--json",
                input,
                "--if-version",
                &v,
            ],
        );
        assert_eq!(result["first_row"], i + 2);
        assert_eq!(result["rows_written"], 1);
        assert_eq!(result["committed"], true);
    }
    let xml = "xl/worksheets/sheet1.xml";
    let bytes = fs::read(p.join("data.xlsx")).unwrap();
    let sheet = String::from_utf8(part(&bytes, xml)).unwrap();
    assert!(sheet.contains("r=\"A4\""));
    let hidden = modified_part(&bytes, xml, |s| {
        s.replace("</sheetData>", r#"<row r="6" hidden="1"/></sheetData>"#)
    });
    fs::write(p.join("hidden.xlsx"), hidden).unwrap();
    let v = version(p, "hidden.xlsx");
    let result = run(
        p,
        &[
            "write",
            "hidden.xlsx",
            "--mode",
            "append",
            "--text",
            "visible",
            "--if-version",
            &v,
        ],
    );
    assert_eq!(result["first_row"], 7);
    let sheet = String::from_utf8(part(&fs::read(p.join("hidden.xlsx")).unwrap(), xml)).unwrap();
    assert!(sheet.contains(r#"<row r="6" hidden="1"/>"#) && sheet.contains("r=\"A7\""));
    let last = modified_part(&bytes, xml, |s| {
        s.replace("</sheetData>", r#"<row r="1048576"/></sheetData>"#)
    });
    fs::write(p.join("full.xlsx"), &last).unwrap();
    fail(
        p,
        &[
            "write",
            "full.xlsx",
            "--mode",
            "append",
            "--text",
            "x",
            "--dry-run",
        ],
        "INVALID_ARGUMENT",
    );
    assert_eq!(fs::read(p.join("full.xlsx")).unwrap(), last);
}

#[test]
fn sheet_literal_preview_discloses_type_changes() {
    let d = workspace();
    let p = d.path();
    run(p, &["write", "base.xlsx", "--json", "[[0]]"]);
    let xml = "xl/worksheets/sheet1.xml";
    let input = modified_part(&fs::read(p.join("base.xlsx")).unwrap(), xml, |s| {
        let (top, r) = s.split_once("<sheetData>").unwrap();
        let (_, bottom) = r.split_once("</sheetData>").unwrap();
        format!(
            r#"{top}<sheetData><row r="1"><c r="A1" t="d"><v>2023-11-12</v></c><c r="B1" t="e"><v>#N/A</v></c></row></sheetData>{bottom}"#
        )
    });
    fs::write(p.join("typed.xlsx"), &input).unwrap();
    let pairs =
        json!([{"cells":"A1","old":"2023","new":"2027"},{"cells":"B1","old":"#N/A","new":"#REF!"}])
            .to_string();
    let args = [
        "edit",
        "typed.xlsx",
        "--edits",
        &pairs,
        "--output",
        "copy.xlsx",
    ];
    let preview = run(p, &[&args[..], &["--dry-run", "--show-changes"]].concat());
    for (i, kind) in ["date", "error"].iter().enumerate() {
        assert_eq!(preview["changes"][i]["before_type"], *kind);
        assert_eq!(preview["changes"][i]["after_type"], "text");
    }
    run(
        p,
        &[
            &args[..],
            &["--if-plan", preview["plan"].as_str().unwrap(), "--verify"],
        ]
        .concat(),
    );
    let data = fs::read(p.join("copy.xlsx")).unwrap();
    let updated = String::from_utf8(part(&data, xml)).unwrap();
    assert_eq!(updated.matches("t=\"inlineStr\"").count(), 2);
    assert!(updated.contains("2027-11-12") && updated.contains("#REF!"));
    assert_eq!(fs::read(p.join("typed.xlsx")).unwrap(), input);
}

#[test]
fn sheet_input_underflow_is_a_numeric_argument_error() {
    let d = workspace();
    let p = d.path();
    for value in ["1e-400", "-1e-500", "1e-320"] {
        fail(
            p,
            &["write", "qty.xlsx", "--json", &format!("[[{value}]]")],
            "INVALID_ARGUMENT",
        );
        assert!(!p.join("qty.xlsx").exists());
    }
    run(
        p,
        &[
            "write",
            "qty.xlsx",
            "--json",
            r#"[[0e-400,"1e-400",1e-307]]"#,
        ],
    );
    fail(
        p,
        &[
            "edit",
            "qty.xlsx",
            "--cells",
            "A1",
            "--json",
            "1e-400",
            "--dry-run",
        ],
        "INVALID_ARGUMENT",
    );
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

#[test]
fn raw_output_new_pdf_rows_keep_wide_text_inside_the_page() {
    use lopdf::{content::Content, Document};
    let d = workspace();
    let root = d.path();
    let input = format!("{}128.25\n{}", "O".repeat(60), "m".repeat(66));
    run(root, &["write", "rows.pdf", "--text", &input]);
    let draft = run(
        root,
        &[
            "write",
            "rows.pdf",
            "--mode",
            "append",
            "--text",
            &input,
            "--dry-run",
        ],
    );
    run(
        root,
        &[
            "write",
            "rows.pdf",
            "--mode",
            "append",
            "--text",
            &input,
            "--if-plan",
            draft["plan"].as_str().unwrap(),
        ],
    );
    let doc = Document::load(root.join("rows.pdf")).unwrap();
    assert_eq!(doc.get_pages().len(), 2);
    for page in doc.get_pages().into_values() {
        let stream = Content::decode(&doc.get_page_content(page).unwrap()).unwrap();
        let mut text = Vec::new();
        let (mut x, mut size) = (0, 0);
        let edge = doc
            .get_dictionary(page)
            .unwrap()
            .get(b"MediaBox")
            .unwrap()
            .as_array()
            .unwrap()[2]
            .as_i64()
            .unwrap();
        for op in stream.operations {
            match op.operator.as_str() {
                "Tf" => size = op.operands[1].as_i64().unwrap(),
                "Tm" => x = op.operands[4].as_i64().unwrap(),
                "Tj" => {
                    let row = op.operands[0].as_str().unwrap();
                    // Independent Helvetica advances in thousandths of an em.
                    let width: i64 = row
                        .iter()
                        .map(|b| match b {
                            b'O' => 778,
                            b'm' => 833,
                            b'.' => 278,
                            b'0'..=b'9' => 556,
                            _ => panic!(),
                        })
                        .sum();
                    assert!(
                        size > 0 && x > 0 && x * 1000 + size * width <= edge * 1000,
                        "clipped {row:?}"
                    );
                    text.extend_from_slice(row);
                }
                _ => {}
            }
        }
        assert_eq!(text, input.replace('\n', "").as_bytes());
    }
}

#[test]
fn appended_pdf_pages_override_inherited_cropping_without_changing_old_pages() {
    use lopdf::{Document, Object};
    let d = workspace();
    let p = d.path();
    let path = p.join("cropped.pdf");
    run(p, &["write", "cropped.pdf", "--text", "Original page"]);
    let mut doc = Document::load(&path).unwrap();
    let root = doc
        .catalog()
        .unwrap()
        .get(b"Pages")
        .unwrap()
        .as_reference()
        .unwrap();
    let crop = Object::Array(vec![0.into(), 0.into(), 300.into(), 200.into()]);
    doc.get_dictionary_mut(root)
        .unwrap()
        .set("CropBox", crop.clone());
    doc.save(&path).unwrap();

    let args = [
        "write",
        "cropped.pdf",
        "--mode",
        "append",
        "--text",
        "Received amount 150.00",
    ];
    let draft = run(p, &[&args[..], &["--dry-run"]].concat());
    run(
        p,
        &[&args[..], &["--if-plan", draft["plan"].as_str().unwrap()]].concat(),
    );
    let pdf = Document::load(&path).unwrap();
    let pages = pdf.get_pages();
    assert_eq!(pages.len(), 2);
    let original = pdf.get_dictionary(pages[&1]).unwrap();
    let added = pdf.get_dictionary(pages[&2]).unwrap();
    assert!(!original.has(b"CropBox"));
    let parent = original.get(b"Parent").unwrap().as_reference().unwrap();
    assert_eq!(
        pdf.get_dictionary(parent).unwrap().get(b"CropBox").unwrap(),
        &crop
    );
    assert_eq!(
        added.get(b"CropBox").unwrap(),
        added.get(b"MediaBox").unwrap()
    );
}
