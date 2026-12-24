mod common;
use common::*;
use lopdf::{dictionary, Dictionary, Document, Object, Stream};
use serde_json::{json, Value};
use std::{fs, path::Path};

fn latin() -> Dictionary {
    dictionary! {"Type"=>"Font","Subtype"=>"Type1","BaseFont"=>"Helvetica","Encoding"=>"WinAnsiEncoding"}
}

fn write_pdf<F>(root: &Path, pages: &[&str], mut setup: F)
where
    F: FnMut(&mut Document, usize, &mut Dictionary, &mut Dictionary),
{
    let mut doc = Document::with_version("1.7");
    let tree = doc.new_object_id();
    let mut kids = Vec::<Object>::new();
    for (i, ops) in pages.iter().enumerate() {
        let mut resources = dictionary! {"Font"=>dictionary!{"F"=>latin()}};
        let stream = doc.add_object(Stream::new(Dictionary::new(), ops.as_bytes().to_vec()));
        let mut page = dictionary! {"Type"=>"Page","Parent"=>tree,"Contents"=>stream};
        setup(&mut doc, i, &mut resources, &mut page);
        page.set("Resources", resources);
        kids.push(doc.add_object(page).into());
    }
    doc.objects.insert(tree,dictionary!{"Type"=>"Pages","Count"=>kids.len() as i64,"Kids"=>kids,"MediaBox"=>vec![0.into(),0.into(),360.into(),240.into()]}.into());
    let catalog = doc.add_object(dictionary! {"Type"=>"Catalog","Pages"=>tree});
    doc.trailer.set("Root", catalog);
    doc.save(root.join("test.pdf")).unwrap();
}
fn rpc(root: &Path, requests: &[(&str, Value)]) -> Vec<Value> {
    let mut calls = String::new();
    for (i, (op, params)) in requests.iter().enumerate() {
        let v = json!({"jsonrpc":"2.0","id":i+1,"method":"tools/call","params":{
            "_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}},
            "name":format!("io_{op}"),"arguments":params}});
        calls.push_str(&format!("{v}\n"));
    }
    let out = pipe(root, &["mcp", "--root", "."], calls.as_bytes());
    assert!(out.status.success(), "{out:?}");
    let mut results = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .collect::<Vec<_>>();
    results.sort_by_key(|v| v["id"].as_u64().unwrap());
    results
        .into_iter()
        .map(|v| v["result"]["structuredContent"].clone())
        .collect()
}

fn check(root: &Path, expected: &[&str], counts: &[(&str, usize)]) {
    let got = run(root, &["read", "test.pdf", "--compact"]);
    assert_eq!(got["items"].as_array().unwrap().len(), expected.len());
    for (i, value) in expected.iter().enumerate() {
        assert_eq!(got["items"][i]["value"], *value, "page {}: {got}", i + 1);
    }
    let mut calls = vec![("read", json!({"resource":"test.pdf","compact":true}))];
    let mut replies = vec![got];
    for &(s, n) in counts {
        let v = run(
            root,
            &[
                "search",
                "test.pdf",
                "--contains",
                s,
                "--count",
                "--compact",
            ],
        );
        assert_eq!(v["count"], n, "{s} {v}");
        assert_eq!(v["exact"], true, "{s} {v}");
        calls.push((
            "search",
            json!({"resource":"test.pdf","contains":s,"compact":true,"count":true}),
        ));
        replies.push(v);
    }
    assert_eq!(rpc(root, &calls), replies);
}

#[test]
fn tounicode_wins_over_simple_difference_and_type3_encodings() {
    let w = workspace();
    let d = w.path();
    let body = "BT /F 20 Tf 20 40 Td <01020304> Tj ET";
    write_pdf(d, &[body; 4], |doc, i, r, _| {
        let cmap=doc.add_object(Stream::new(Dictionary::new(),b"/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CMapName /Codes def\n/CMapType 2 def\n1 begincodespacerange\n<00> <FF>\nendcodespacerange\n4 beginbfchar\n<01> <0031>\n<02> <0032>\n<03> <0034>\n<04> <0038>\nendbfchar\nendcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n".to_vec()));
        let mut font = dictionary! {"Type"=>"Font","Subtype"=>"TrueType","BaseFont"=>"Subset","ToUnicode"=>cmap};
        if i == 1 {
            font.set("Encoding", "WinAnsiEncoding");
        }
        if i >= 2 {
            font.set("Encoding",dictionary!{"Type"=>"Encoding","Differences"=>vec![1.into(),Object::Name(b"G01".to_vec()),Object::Name(b"G02".to_vec()),Object::Name(b"G03".to_vec()),Object::Name(b"G04".to_vec())]});
        }
        if i == 3 {
            font.set("Subtype", "Type3");
        }
        r.set("Font", dictionary! {"F"=>font});
    });
    check(d, &["1248"; 4], &[("1248", 4)]);
}

#[test]
fn actual_text_replaces_nested_painted_glyphs_once_and_is_not_an_edit_run() {
    let w = workspace();
    let d = w.path();
    write_pdf(d,&[
        "BT /F 12 Tf (A) Tj /Span << /ActualText <FEFF4E00> >> BDC (ignored) Tj /Span BMC (x) Tj EMC EMC /Span /P1 BDC [(abc) 20 (def)] TJ EMC (B) Tj ET",
        "BT /F 12 Tf /Span << /ActualText (logical) >> BDC /Span << /ActualText (nested) >> BDC (printed) Tj EMC EMC /Span << /ActualText () >> BDC (hidden) Tj EMC ET"
    ],|doc,_,resources,_|{
        let prop=doc.add_object(dictionary!{"ActualText"=>lopdf::text_string("文")});
        resources.set("Properties",dictionary!{"P1"=>prop});
    });
    check(
        d,
        &["A一文B", "logical"],
        &[("一文", 1), ("ignored", 0), ("nested", 0), ("hidden", 0)],
    );
    let src = fs::read(d.join("test.pdf")).unwrap();
    let a = cmd(
        d,
        &[
            "edit", "test.pdf", "--old", "logical", "--new", "new", "--output", "bad.pdf",
        ],
    )
    .output()
    .unwrap();
    assert!(!a.status.success() && !d.join("bad.pdf").exists());
    assert_eq!(fs::read(d.join("test.pdf")).unwrap(), src);
}

#[test]
fn text_positions_split_distinct_lines_and_join_contiguous_objects() {
    let w = workspace();
    let d = w.path();
    let cases=[
        ("BT /F 14 Tf 20 60 Td (Total 12) Tj 0 -20 Td (34 items) Tj ET","Total 12\n34 items"),
        ("BT /F 14 Tf 20 60 Td (RESULT 12) Tj ET BT /F 14 Tf 94.69 60 Td (48) Tj ET","RESULT 1248"),
        ("BT /F 10 Tf 1 0 0 1 30 90 Tm (12) Tj 1 0 0 1 130 90 Tm (34) Tj 0 -20 TD (next) Tj (last) ' ET","12 34\nnext\nlast"),
        ("BT /F 10 Tf 5 80 Td [(mem) 10 (ory) -300 (all)] TJ [(oca) 15 (tion)] TJ ET","memory allocation"),
        ("BT /F 10 Tf 5 80 Td (12) Tj 11.12 0 Td (48) Tj 0 -20 TD (line) Tj T* (two) Tj ET","1248\nline\ntwo"),
        ("q 0 1 -1 0 100 0 cm BT /F 10 Tf 10 10 Td (12) Tj ET BT /F 10 Tf 21.12 10 Td (48) Tj ET Q","1248"),
        ("q 1 0 0 1 0 50 cm BT /F 12 Tf 10 10 Td (12) Tj ET Q BT /F 12 Tf 10 10 Td (34) Tj ET","12\n34"),
        ("BT /F 10 Tf 1 Tc 50 Tz 5 80 Td (12) Tj 6.56 0 Td (48) Tj ET","1248"),
    ];
    write_pdf(d, &cases.map(|c| c.0), |_, _, _, _| {});
    check(
        d,
        &cases.map(|c| c.1),
        &[("1234", 0), ("1248", 4), ("memory allocation", 1)],
    );
}

#[test]
fn contiguous_super_and_subscripts_stay_with_their_baseline() {
    let w = workspace();
    let cases = [
        // A Word-style raised digit positioned in its own text object.
        ("BT /F 12 Tf 20 60 Td (3 m) Tj ET BT /F 8.04 Tf 40 64.58 Td (3) Tj ET BT /F 12 Tf 44.47 60 Td (/h) Tj ET", "3 m3/h"),
        ("BT /F 12 Tf 20 60 Td (H) Tj /F 8.04 Tf 8.66 -4.58 Td (2) Tj /F 12 Tf 4.47 4.58 Td (O) Tj ET", "H2O"),
        ("q 0 1 -1 0 160 0 cm BT /F 12 Tf 20 60 Td (m) Tj /F 8.04 Tf 10 4.58 Td (2) Tj ET Q", "m2"),
        // A smaller run on the next line, in another column or too far above
        // the baseline must not be merged just because the font size changed.
        ("BT /F 12 Tf 20 60 Td (12) Tj ET BT /F 8.04 Tf 20 55.42 Td (34) Tj ET", "12\n34"),
        ("BT /F 12 Tf 20 60 Td (12) Tj ET BT /F 8.04 Tf 80 55.42 Td (34) Tj ET", "12\n34"),
        ("BT /F 12 Tf 20 60 Td (12) Tj ET BT /F 8.04 Tf 33.34 70 Td (34) Tj ET", "12\n34"),
    ];
    write_pdf(w.path(), &cases.map(|c| c.0), |_, _, _, _| {});
    check(
        w.path(),
        &cases.map(|c| c.1),
        &[("m3/h", 1), ("H2O", 1), ("m2", 1), ("1234", 0)],
    );
}

#[test]
fn font_widths_and_form_matrices_survive_baseline_changes() {
    let w = workspace();
    let d = w.path();
    write_pdf(
        d,
        &["BT /G 10 Tf 5 90 Td (12) Tj ET BT /G 10 Tf 21 90 Td (48) Tj ET /Stamp Do"],
        |doc, _, resources, _| {
            let mut font = latin();
            font.set(
                "Widths",
                vec![
                    800.into(),
                    800.into(),
                    800.into(),
                    800.into(),
                    800.into(),
                    800.into(),
                    800.into(),
                    800.into(),
                ],
            );
            font.set("FirstChar", 49);
            font.set("LastChar", 56);
            resources.set("Font", dictionary! {"G"=>font});
            let stamp=doc.add_object(Stream::new(dictionary!{
            "Type"=>"XObject","Subtype"=>"Form","FormType"=>1,"BBox"=>vec![0.into(),0.into(),300.into(),160.into()],
            "Matrix"=>vec![1.into(),0.into(),0.into(),1.into(),0.into(),(-30).into()]},
            b"BT /G 10 Tf 37 90 Td (9) Tj ET".to_vec()));
            resources.set("XObject", dictionary! {"Stamp"=>stamp});
        },
    );
    check(d, &["1248\n9"], &[("12489", 0), ("1248", 1)]);
}

#[test]
fn visible_word_gap_can_be_encoded_inside_one_pdf_operand() {
    let w = workspace();
    write_pdf(
        w.path(),
        &[
            "BT /F 10 Tf 5 50 Td (memor) Tj 3.048 Tc (ya) Tj 0 Tc (llocation) Tj ET",
            "BT /F 10 Tf 5 50 Td -2.48 Tw (Librar y) Tj 0 Tw ( manual) Tj ET",
            "BT /F 10 Tf 5 50 Td 0.4 Tc (1234) Tj ET",
        ],
        |_, _, _, _| {},
    );
    check(
        w.path(),
        &["memory allocation", "Library manual", "1234"],
        &[("memoryallocation", 0), ("memory allocation", 1)],
    );
}

fn widget() -> Dictionary {
    dictionary! {"Type"=>"Annot","Subtype"=>"Widget","Rect"=>vec![80.into(),25.into(),180.into(),45.into()]}
}
fn appearance(doc: &mut Document, body: &str) -> lopdf::ObjectId {
    doc.add_object(Stream::new(dictionary!{
        "Type"=>"XObject","Subtype"=>"Form","FormType"=>1,"BBox"=>vec![0.into(),0.into(),200.into(),40.into()],
        "Resources"=>dictionary!{"Font"=>dictionary!{"F"=>latin()}}},
        body.as_bytes().to_vec()))
}

#[test]
fn visible_widgets_use_field_values_and_fall_back_to_appearance_once() {
    let w = workspace();
    let d = w.path();
    write_pdf(
        d,
        &["BT /F 12 Tf (RESULT) Tj ET", "", "", ""],
        |doc, i, _, page| {
            let mut field = widget();
            let normal = appearance(doc, "BT /F 10 Tf (cached) Tj ET");
            field.set("AP", dictionary! {"N"=>normal});
            match i {
                0 => {
                    field.set("FT", "Tx");
                    field.set("V", lopdf::text_string("1248"));
                }
                1 => {
                    let parent = doc
                        .add_object(dictionary! {"FT"=>"Tx","V"=>lopdf::text_string("中文 1234")});
                    field.set("Parent", parent);
                }
                2 => {
                    field.set("FT", "Tx");
                }
                _ => {
                    field.set("FT", "Ch");
                    field.set("V", lopdf::text_string("X"));
                    let pair: Object =
                        vec![lopdf::text_string("X"), lopdf::text_string("青色")].into();
                    field.set("Opt", vec![pair]);
                }
            }
            let field = doc.add_object(field);
            page.set("Annots", vec![field.into()]);
        },
    );
    check(
        d,
        &["RESULT\n1248", "中文 1234", "cached", "青色"],
        &[("1248", 1), ("中文", 1), ("cached", 1), ("青色", 1)],
    );
    let v = run(d, &["read", "test.pdf", "--pages", "1"]);
    assert_eq!(v["items"][0]["form_fields"], 1);
    let p = cmd(
        d,
        &[
            "edit", "test.pdf", "--old", "1248", "--new", "0421", "--output", "bad.pdf",
        ],
    )
    .output()
    .unwrap();
    assert!(!p.status.success() && !d.join("bad.pdf").exists());
}

#[test]
fn invisible_and_password_widgets_never_become_plaintext_or_exact_misses() {
    let w = workspace();
    let d = w.path();
    write_pdf(d, &["BT /F 10 Tf (Public) Tj ET", ""], |doc, i, _, page| {
        let mut a = widget();
        a.set("FT", "Tx");
        a.set("V", lopdf::text_string("hidden"));
        a.set("F", 2);
        let mut fields = vec![Object::Reference(doc.add_object(a))];
        if i == 0 {
            let parent = doc
                .add_object(dictionary! {"FT"=>"Tx","Ff"=>8192,"V"=>lopdf::text_string("secret")});
            let stale = appearance(doc, "BT /F 10 Tf (stale secret) Tj ET");
            let mut a = widget();
            a.set("Parent", parent);
            a.set("AP", dictionary! {"N"=>stale});
            fields.push(doc.add_object(a).into());
        } else {
            let mut check = widget();
            check.set("FT", "Btn");
            check.set("AS", "Yes");
            fields.push(doc.add_object(check).into());
        }
        page.set("Annots", fields);
    });
    let read = run(d, &["read", "test.pdf"]);
    assert_eq!(read["items"][0]["value"], "Public");
    assert!(!read.to_string().contains("secret"));
    assert_eq!(read["items"][1]["value"], "☑");
    let warn = json!({"total":1,"pages":[1]});
    assert_eq!(read["form_omissions"], warn);
    let count = decode(
        &pipe(
            d,
            &["search", "test.pdf", "--contains", "secret", "--count"],
            b"",
        ),
        5,
    );
    assert_eq!(count["count"], 0);
    assert_eq!(count["exact"], false);
    assert_eq!(count["form_omissions"], warn);
    let m = rpc(
        d,
        &[
            ("read", json!({"resource":"test.pdf"})),
            (
                "search",
                json!({"resource":"test.pdf","contains":"secret","count":true}),
            ),
        ],
    );
    assert_eq!(m, [read, count]);
}

#[test]
fn word_mixed_runs_use_visual_tracking_without_inventing_literal_spaces() {
    let w = workspace();
    let d = w.path();
    // Word 16 offsets the numeric run by a quarter em on either side.
    // Use measured line positions with a small, explicit CMap instead of
    // shipping any font binaries or requiring an Office installation.
    let cases = [
        ("BT /H 10 Tf 10 70 Td (XY) Tj ET BT /F 10 Tf 32.5 70 Td (1248) Tj ET BT /H 10 Tf 57.24 70 Td (Z) Tj ET", "共计1248件"),
        ("BT /H 10 Tf 10 70 Td (XY) Tj ET BT /F 10 Tf 32.5 70 Td ( 1248 ) Tj ET BT /H 10 Tf 62.8 70 Td (Z) Tj ET", "共计 1248 件"),
        ("BT /H 10 Tf 10 70 Td (XY) Tj ET BT /F 10 Tf 70 70 Td (1248) Tj ET BT /H 10 Tf 164 70 Td (Z) Tj ET", "共计 1248 件"),
        ("BT /F 10 Tf 10 70 Td /Span <</ActualText <FEFF51718BA1>>> BDC (XX) Tj EMC [-250 (1248) -250] TJ /Span <</ActualText <FEFF4EF6>>> BDC (Z) Tj EMC ET","共计1248件"),
        ("BT /F 10 Tf 10 70 Td [(abc) -250 (def) -250 (12) -250 (34)] TJ ET","abc def 12 34"),
        ("BT /F 10 Tf 10 70 Td (ID) Tj [-250] TJ /H 10 Tf (Z) Tj ET", "ID件"),
    ];
    write_pdf(d, &cases.map(|c| c.0), |doc, _, r, _| {
        let map = b"/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CMapName /Codes def\n/CMapType 2 def\n1 begincodespacerange\n<00> <FF>\nendcodespacerange\n3 beginbfchar\n<58> <5171>\n<59> <8BA1>\n<5A> <4EF6>\nendbfchar\nendcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n";
        let cmap = doc.add_object(Stream::new(Dictionary::new(), map.to_vec()));
        let han = dictionary! {
            "Type"=>"Font","Subtype"=>"TrueType","BaseFont"=>"Mixed","FirstChar"=>88,
            "LastChar"=>90,"Widths"=>vec![1000.into(),1000.into(),1000.into()],"ToUnicode"=>cmap
        };
        r.set("Font", dictionary! {"F"=>latin(),"H"=>han});
    });
    check(
        d,
        &cases.map(|c| c.1),
        &[
            ("共计1248件", 2),
            ("共计 1248 件", 2),
            ("1234", 0),
            ("ID件", 1),
        ],
    );
    run(
        d,
        &[
            "edit", "test.pdf", "--pages", "1", "--old", "1248", "--new", "1250", "--output",
            "out.pdf",
        ],
    );
    let out = run(d, &["read", "out.pdf", "--pages", "1-2"]);
    assert_eq!(out["items"][0]["value"], "共计1250件");
    assert_eq!(out["items"][1]["value"], "共计 1248 件");
}
