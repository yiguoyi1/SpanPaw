mod common;

use base64::{engine::general_purpose::STANDARD, Engine};
use common::*;
use lopdf::{dictionary, Document, Object, Stream};
use serde_json::{json, Value};
use std::{
    fs,
    io::{Cursor, Write},
    path::Path,
};
use zip::{write::SimpleFileOptions, ZipWriter};

fn word(xml: &str) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    zip.start_file("word/document.xml", SimpleFileOptions::default())
        .unwrap();
    zip.write_all(xml.as_bytes()).unwrap();
    zip.start_file("word/header1.xml", SimpleFileOptions::default())
        .unwrap();
    zip.write_all(b"header-secret").unwrap();
    zip.finish().unwrap().into_inner()
}

fn docx() -> Vec<u8> {
    word(
        r#"<d:document xmlns:d="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
    <d:body>
    <d:p><d:r><d:t xml:space="preserve"> a &amp; </d:t></d:r><d:r><d:t>雪&#x1f600;</d:t>
    <d:tab/><d:t>&lt;ok&gt;</d:t><d:br/><d:t>end</d:t></d:r></d:p>
    <d:p/>
    <d:tbl><d:tr><d:tc><d:p><d:r><d:t>service</d:t></d:r></d:p></d:tc>
    <d:tc><d:p><d:r><d:t>api 503</d:t></d:r></d:p></d:tc></d:tr></d:tbl>
    <d:p><d:del><d:r><d:t>old</d:t></d:r></d:del><d:r><d:instrText>field-code</d:instrText>
    <d:t>final 503</d:t></d:r></d:p>
    </d:body></d:document>"#,
    )
}

fn pdf() -> Vec<u8> {
    let mut doc = Document::with_version("1.5");
    let tree = doc.new_object_id();
    let font = doc.add_object(dictionary!{"Type"=>"Font","Subtype"=>"Type1","BaseFont"=>"Helvetica","Encoding"=>"WinAnsiEncoding"});
    let mut pages = vec![];
    for label in ["Alpha 503", "", "Omega 503"] {
        let data = format!("BT /F1 12 Tf 20 80 Td ({label}) Tj ET");
        let stream = doc.add_object(Stream::new(dictionary! {}, data.into_bytes()));
        let page = doc.add_object(dictionary! {
            "Type"=>"Page","Parent"=>tree,"Contents"=>stream,
            "Resources"=>dictionary!{"Font"=>dictionary!{"F1"=>font}},
            "MediaBox"=>vec![0.into(),0.into(),400.into(),200.into()]
        });
        pages.push(Object::Reference(page));
    }
    doc.objects.insert(
        tree,
        Object::Dictionary(dictionary! {"Type"=>"Pages","Kids"=>pages,"Count"=>3}),
    );
    let root = doc.add_object(dictionary! {"Type"=>"Catalog","Pages"=>tree});
    doc.trailer.set("Root", root);
    let mut data = Vec::new();
    doc.save_to(&mut data).unwrap();
    data
}

fn symbol_document() -> Vec<u8> {
    let mut doc = Document::with_version("1.5");
    let root = doc.new_object_id();
    let symbol = dictionary! { "Type"=>"Font","Subtype"=>"Type1","BaseFont"=>"Symbol" };
    let default = doc.add_object(symbol.clone());
    let mut mapped = symbol.clone();
    let cmap = b"/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n\
        /CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n\
        /CMapName /Override def\n/CMapType 2 def\n\
        1 begincodespacerange\n<00> <FF>\nendcodespacerange\n\
        1 beginbfchar\n<6D> <03BC>\nendbfchar\nendcmap\n\
        CMapName currentdict /CMap defineresource pop\nend\nend\n";
    mapped.set(
        "ToUnicode",
        doc.add_object(Stream::new(dictionary! {}, cmap.to_vec())),
    );
    let mut encoded = symbol.clone();
    encoded.set("Encoding", "WinAnsiEncoding");
    let fonts = dictionary! {
        "L"=>dictionary!{"Type"=>"Font","Subtype"=>"Type1","BaseFont"=>"Helvetica","Encoding"=>"WinAnsiEncoding"},
        "S"=>default, "I"=>symbol, "M"=>mapped, "E"=>encoded,
    };
    let mut pages = vec![];
    for content in [
        "BT /L 18 Tf (5 ) Tj /S 18 Tf (m) Tj /L 18 Tf (m) Tj ET BT /S 18 Tf [(a b ) <B420B320A3>] TJ ET",
        "BT /L 18 Tf (5 mm) Tj ET",
        "BT /I 18 Tf <6D> Tj /M 18 Tf <6D> Tj /E 18 Tf <6D> Tj ET",
    ] {
        let stream = doc.add_object(Stream::new(dictionary!{},content.as_bytes().to_vec()));
        let page = doc.add_object(dictionary!{"Type"=>"Page","Parent"=>root,"Contents"=>stream});
        pages.push(Object::Reference(page));
    }
    doc.objects.insert(
        root,
        dictionary! {
            "Type"=>"Pages","Kids"=>pages,"Count"=>3,
            "MediaBox"=>vec![0.into(),0.into(),460.into(),180.into()],
            "Resources"=>dictionary!{"Font"=>fonts}
        }
        .into(),
    );
    let catalog = doc.add_object(dictionary! {"Type"=>"Catalog","Pages"=>root});
    doc.trailer.set("Root", catalog);
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes).unwrap();
    bytes
}

#[test]
fn pdf_symbol_fallback_is_per_font_and_preserves_explicit_mappings() {
    let w = workspace();
    let r = w.path();
    let bytes = symbol_document();
    fs::write(r.join("units.pdf"), &bytes).unwrap();
    let got = run(r, &["read", "units.pdf", "--pages", "1-3"]);
    let rows = &got["items"];
    assert_eq!(
        rows[0]["value"].as_str().unwrap().trim_end(),
        "5 µm\nα β × ≥ ≤"
    );
    assert_eq!(rows[1]["value"], "5 mm");
    assert_eq!(rows[2]["value"], "\u{b5}\u{3bc}m");
    assert_eq!(
        call(r, "read", json!({"resource":"units.pdf","pages":"1-3"}))["structuredContent"],
        got
    );
    let raw = run(r, &["read", "units.pdf", "--full"]);
    assert_eq!(
        STANDARD.decode(raw["data_b64"].as_str().unwrap()).unwrap(),
        bytes
    );
}

#[test]
fn pdf_symbol_search_never_counts_micrometres_as_millimetres() {
    let w = workspace();
    let r = w.path();
    fs::write(r.join("units.pdf"), symbol_document()).unwrap();
    for (term, page) in [("5 mm", 2), ("5 µm", 1), ("×", 1), ("≥", 1)] {
        let hit = run(
            r,
            &[
                "search",
                "units.pdf",
                "--contains",
                term,
                "--locations",
                "--first",
            ],
        );
        assert_eq!(hit["items"], json!([{"at":{"page":page}}]), "{term}");
        let mcp = call(
            r,
            "search",
            json!({"resource":"units.pdf","contains":term,"locations":true,"first":true}),
        );
        assert_eq!(mcp["structuredContent"], hit);
        let count = run(r, &["search", "units.pdf", "--contains", term, "--count"]);
        assert_eq!(count["count"], 1, "{term}");
        assert_eq!(count["exact"], true);
    }
}

#[test]
fn pdf_walk_keeps_inherited_fonts_original_order_and_page_positions() {
    let w = workspace();
    let r = w.path();
    let mut doc = Document::load_mem(&pdf()).unwrap();
    let root = doc
        .catalog()
        .unwrap()
        .get(b"Pages")
        .unwrap()
        .as_reference()
        .unwrap();
    let mut kids = doc
        .get_dictionary(root)
        .unwrap()
        .get(b"Kids")
        .unwrap()
        .as_array()
        .unwrap()
        .clone();
    kids.reverse();
    let group = doc
        .add_object(dictionary! {"Type"=>"Pages","Parent"=>root,"Count"=>3,"Kids"=>kids.clone()});
    for kid in &kids {
        let page = doc.get_dictionary_mut(kid.as_reference().unwrap()).unwrap();
        page.set("Parent", group);
        let fonts = page.remove(b"Resources").unwrap();
        doc.get_dictionary_mut(root)
            .unwrap()
            .set("Resources", fonts);
    }
    doc.get_dictionary_mut(root)
        .unwrap()
        .set("Kids", vec![Object::Reference(group)]);
    doc.save(r.join("chapters.pdf")).unwrap();
    let found = run(
        r,
        &[
            "search",
            "chapters.pdf",
            "--contains",
            "503",
            "--limit",
            "1",
        ],
    );
    assert_eq!(found["page_count"], 3);
    assert_eq!(
        found["items"],
        json!([{"at":{"page":1},"value":"Omega 503"}])
    );
    let last = run(
        r,
        &[
            "search",
            "chapters.pdf",
            "--contains",
            "503",
            "--cursor",
            found["next"].as_str().unwrap(),
        ],
    );
    assert_eq!(last["state"], "done");
    assert_eq!(
        last["items"],
        json!([{"at":{"page":3},"value":"Alpha 503"}])
    );
    let all = run(r, &["read", "chapters.pdf"]);
    assert_eq!(all["items"][1]["no_text"], true);
    assert_eq!(all["items"][2]["value"], "Alpha 503");
}

fn call(r: &Path, op: &str, args: Value) -> Value {
    let rpc = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{
         "_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}},
         "name":format!("io_{op}"),"arguments":args}});
    let out = pipe(r, &["mcp", "--root", "."], format!("{rpc}\n").as_bytes());
    let value: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(value.get("result").is_some(), "{value}");
    value["result"].clone()
}

#[test]
fn word_math_runs_keep_literal_values_positions_and_only_visible_text() {
    let w = workspace();
    let r = w.path();
    let xml = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math">
        <w:body>
          <w:p><w:r><w:t>Result = </w:t></w:r><m:oMath>
            <m:r><m:rPr><m:sty m:val="p"/></m:rPr><w:rPr/><m:t>37.5&#xB1;</m:t></m:r><m:r><m:t>0.08</m:t></m:r>
          </m:oMath><w:r><w:t> mg/L</w:t></w:r></w:p>
          <w:p><w:r><w:t>Result = 37.5±0.08 mg/L</w:t></w:r></w:p>
          <w:p><m:oMathPara><m:oMath><m:r><m:t>p&lt;0.001</m:t></m:r>
            <w:del><m:r><m:t>deleted</m:t></m:r></w:del></m:oMath></m:oMathPara>
            <m:t>outside</m:t><x:oMath xmlns:x="urn:other"><x:r><x:t>foreign</x:t></x:r></x:oMath></w:p>
          <w:p><x:oMath xmlns:x="http://purl.oclc.org/ooxml/officeDocument/math">
            <x:r><x:t><![CDATA[1<2]]></x:t></x:r></x:oMath></w:p>
        </w:body></w:document>"#;
    let data = word(xml);
    fs::write(r.join("math.docx"), &data).unwrap();
    let read = run(r, &["read", "math.docx"]);
    let values = read["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["value"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        values,
        [
            "Result = 37.5±0.08 mg/L",
            "Result = 37.5±0.08 mg/L",
            "p<0.001",
            "1<2"
        ]
    );
    assert!(read.get("math_omissions").is_none());
    assert_eq!(
        call(r, "read", json!({"resource":"math.docx"}))["structuredContent"],
        read
    );
    let search = run(
        r,
        &["search", "math.docx", "--contains", "37.5", "--locations"],
    );
    assert_eq!(
        search["items"],
        json!([{"at":{"paragraph":1}},{"at":{"paragraph":2}}])
    );
    assert_eq!(
        call(
            r,
            "search",
            json!({"resource":"math.docx","contains":"37.5","locations":true})
        )["structuredContent"],
        search
    );
    let count = run(r, &["search", "math.docx", "--contains", "37.5", "--count"]);
    assert_eq!(count["count"], 2);
    assert_eq!(count["exact"], true);
    let bytes = run(r, &["read", "math.docx", "--full"]);
    assert_eq!(
        STANDARD
            .decode(bytes["data_b64"].as_str().unwrap())
            .unwrap(),
        data
    );
}

#[test]
fn word_math_keeps_groups_distinct_and_reports_untranscribed_paragraphs() {
    let w = workspace();
    let r = w.path();
    let xml = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math">
    <w:body>
      <w:p><m:oMath><m:f><m:fPr><m:ctrlPr><w:rPr/></m:ctrlPr></m:fPr>
        <m:num><m:r><m:t>12</m:t></m:r></m:num><m:den><m:r><m:t>34</m:t></m:r></m:den>
      </m:f></m:oMath></w:p>
      <w:p><m:oMath><m:sSup><m:e><m:r><m:t>x</m:t></m:r></m:e>
          <m:sup><m:r><m:t>2</m:t></m:r></m:sup></m:sSup></m:oMath></w:p>
      <w:p><w:r><w:t>12</w:t></w:r><m:oMath><m:m><m:mr>
        <m:e><m:r><m:t>11</m:t></m:r></m:e><m:e><m:r><m:t>22</m:t></m:r></m:e>
      </m:mr></m:m></m:oMath><w:r><w:t>34</w:t></w:r></w:p>
      <w:p><m:oMath><m:f><m:fPr><m:type m:val="noBar"/></m:fPr>
        <m:num><m:r><m:t>3</m:t></m:r></m:num><m:den><m:r><m:t>4</m:t></m:r></m:den>
      </m:f></m:oMath></w:p>
    </w:body></w:document>"#;
    fs::write(r.join("math.docx"), word(xml)).unwrap();
    let read = run(r, &["read", "math.docx"]);
    assert_eq!(read["items"][0]["value"], "(12)/(34)");
    assert_eq!(read["items"][1]["value"], "(x)^(2)");
    assert_eq!(read["items"][2]["value"], "12\u{fffc}34");
    assert_eq!(read["items"][2]["math_omitted"], true);
    assert_eq!(read["items"][3]["value"], "\u{fffc}");
    let warnings = json!({"total":2,"paragraphs":[3,4]});
    assert_eq!(read["math_omissions"], warnings);
    let found = run(
        r,
        &["search", "math.docx", "--contains", "1234", "--locations"],
    );
    assert_eq!(found["items"], json!([]));
    assert_eq!(found["math_omissions"], warnings);
    let count = decode(
        &cmd(r, &["search", "math.docx", "--contains", "12", "--count"])
            .output()
            .unwrap(),
        5,
    );
    assert_eq!(count["count"], 2);
    assert_eq!(count["exact"], false);
    assert_eq!(count["state"], "partial");
    assert_eq!(count["math_omissions"], warnings);
    let mcp = call(
        r,
        "search",
        json!({"resource":"math.docx","contains":"12","count":true}),
    );
    assert_eq!(mcp["structuredContent"], count);
    let safe = run(r, &["read", "math.docx", "--paragraphs", "1-2"]);
    assert_eq!(safe["items"].as_array().unwrap().len(), 2);
    assert!(safe.get("math_omissions").is_none());
}

#[test]
fn word_math_warnings_follow_the_cursor_and_stay_bounded() {
    let w = workspace();
    let r = w.path();
    let row = r#"<w:p><m:oMath><m:m/></m:oMath>
        <m:oMath><m:sSubSup><m:e><m:r><m:t>A</m:t></m:r></m:e>
        <m:sub><m:r><m:t>9</m:t></m:r></m:sub>
        <m:sup><m:r><m:t>2</m:t></m:r></m:sup></m:sSubSup></m:oMath>
        <m:oMath><m:m/></m:oMath></w:p>"#;
    let xml = format!(
        r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"
        xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math"><w:body>{}
        <w:p><w:r><w:t>safe</w:t></w:r></w:p></w:body></w:document>"#,
        row.repeat(10)
    );
    fs::write(r.join("math.docx"), word(&xml)).unwrap();
    let mut cursor: Option<String> = None;
    for i in 1..=11 {
        let mut opts = vec![
            "read",
            "math.docx",
            "--limit",
            "1",
            "--max-bytes",
            "410",
            "--compact",
        ];
        if let Some(s) = cursor.as_deref() {
            opts.extend(["--cursor", s]);
        }
        let result = cmd(r, &opts).output().unwrap();
        assert!(result.stdout.len() <= 410);
        let page = decode(&result, 0);
        assert_eq!(page["items"][0]["at"]["paragraph"], i);
        if i <= 10 {
            let expected: Vec<_> = (i..=10).take(8).collect();
            assert_eq!(
                page["math_omissions"],
                json!({"total":11-i,"paragraphs":expected})
            );
            assert_eq!(page["items"][0]["value"], "\u{fffc}(A)_(9)^(2)\u{fffc}");
            cursor = Some(page["next"].as_str().unwrap().to_owned());
        } else {
            assert!(page.get("math_omissions").is_none());
            assert_eq!(page["items"][0]["value"], "safe");
            assert_eq!(page["state"], "done");
        }
    }
}

#[test]
fn word_tab_stops_are_not_content_but_tabs_in_runs_survive() {
    let w = workspace();
    let r = w.path();
    let xml = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
      <w:body>
        <w:p><w:r><w:t>B017</w:t></w:r></w:p>
        <w:p><w:pPr><w:tabs><w:tab w:val="left" w:pos="1440"/>
          <w:tab w:val="clear" w:pos="2880"/></w:tabs></w:pPr><w:r><w:t>B017</w:t></w:r></w:p>
        <w:p><w:pPr><w:tabs><w:tab w:val="left" w:pos="1440"/></w:tabs></w:pPr>
          <w:r><w:t>B017</w:t><w:tab/><w:t>37</w:t></w:r></w:p>
        <w:p><w:pPr><w:tabs><w:tab w:pos="720"/></w:tabs></w:pPr></w:p>
        <w:p><w:hyperlink><w:r><w:tab/><w:t>real</w:t><w:ptab/></w:r></w:hyperlink>
          <w:del><w:r><w:tab/></w:r></w:del></w:p>
      </w:body>
    </w:document>"#;
    fs::write(r.join("tabs.docx"), word(xml)).unwrap();
    let read = run(r, &["read", "tabs.docx"]);
    let values = read["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["value"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(values, ["B017", "B017", "B017\t37", "", "\treal\t"]);
    let find = run(
        r,
        &["search", "tabs.docx", "--contains", "\t", "--locations"],
    );
    assert_eq!(
        find["items"],
        json!([{"at":{"paragraph":3}},{"at":{"paragraph":5}}])
    );
    let mcp = call(
        r,
        "search",
        json!({"resource":"tabs.docx","contains":"\t","locations":true}),
    );
    assert_eq!(mcp["structuredContent"], find);
}

#[test]
fn word_paragraphs_preserve_runs_spaces_breaks_and_table_order_without_instructions() {
    let w = workspace();
    let r = w.path();
    fs::write(r.join("note.docx"), docx()).unwrap();
    let info = run(r, &["inspect", "note.docx"]);
    assert_eq!(info["format"], "docx");
    assert!(info["views"]
        .as_array()
        .unwrap()
        .contains(&json!("paragraphs")));
    let a = run(r, &["read", "note.docx", "--limit", "2"]);
    assert_eq!(a["view"], "paragraphs");
    assert_eq!(a["items"][0]["value"], " a & 雪😀\t<ok>\nend");
    assert_eq!(a["items"][1]["value"], "");
    assert_eq!(a["state"], "more");
    let b = run(
        r,
        &["read", "note.docx", "--cursor", a["next"].as_str().unwrap()],
    );
    assert_eq!(b["items"][0]["at"]["paragraph"], 3);
    assert_eq!(b["items"][1]["value"], "api 503");
    assert_eq!(b["items"][2]["value"], "final 503");
    assert_eq!(b["state"], "done");
    let selected = run(r, &["read", "note.docx", "--paragraphs", "3-4"]);
    assert_eq!(selected["items"].as_array().unwrap().len(), 2);
    assert_eq!(selected["items"][0]["value"], "service");
    assert_eq!(
        selected,
        call(
            r,
            "read",
            json!({"resource":"note.docx","view":"paragraphs","range":{"first":3,"last":4}})
        )["structuredContent"]
    );
    let found = run(r, &["search", "note.docx", "--contains", "503", "--count"]);
    assert_eq!(found["count"], 2);
    assert_eq!(found["exact"], true);
    let raw = run(r, &["read", "note.docx", "--full"]);
    assert_eq!(
        STANDARD.decode(raw["data_b64"].as_str().unwrap()).unwrap(),
        docx()
    );
}

#[test]
fn pdf_items_use_real_page_numbers_blank_pages_have_a_warning_and_no_false_ocr_claim() {
    let w = workspace();
    let r = w.path();
    fs::write(r.join("note.pdf"), pdf()).unwrap();
    assert_eq!(run(r, &["inspect", "note.pdf"])["format"], "pdf");
    let page = run(r, &["read", "note.pdf", "--pages", "2-3"]);
    assert_eq!(page["view"], "pages");
    assert_eq!(page["page_count"], 3);
    assert_eq!(page["items"][0]["at"]["page"], 2);
    assert_eq!(page["items"][0]["no_text"], true);
    assert_eq!(page["items"][1]["value"], "Omega 503");
    assert_eq!(page["state"], "done");
    assert_eq!(
        page,
        call(
            r,
            "read",
            json!({"resource":"note.pdf","view":"pages","range":{"first":2,"last":3}})
        )["structuredContent"]
    );
    let hit = run(
        r,
        &["search", "note.pdf", "--contains", "503", "--locations"],
    );
    assert_eq!(hit["items"], json!([{"at":{"page":1}},{"at":{"page":3}}]));
    let count = run(r, &["search", "note.pdf", "--contains", "503", "--count"]);
    assert_eq!(count["count"], 2);
    assert_eq!(count["text_only"], true);
    assert_eq!(
        run(r, &["read", "note.pdf", "--bytes", "0:5"])["items"][0]["data_b64"],
        "JVBERi0="
    );
    let a = run(r, &["read", "note.pdf", "--limit", "1"]);
    fs::write(r.join("note.pdf"), b"%PDF-changed").unwrap();
    let out = cmd(
        r,
        &["read", "note.pdf", "--cursor", a["next"].as_str().unwrap()],
    )
    .output()
    .unwrap();
    assert_eq!(decode(&out, 4)["error"]["code"], "STALE_CURSOR");
}

#[test]
fn document_reading_rejects_ambiguous_options_bad_packages_and_short_scans() {
    let w = workspace();
    let r = w.path();
    for (name, data) in [("note.pdf", pdf()), ("note.docx", docx())] {
        fs::write(r.join(name), &data).unwrap();
        let out = cmd(r, &["read", name, "--max-scan-bytes", "8"])
            .output()
            .unwrap();
        assert_eq!(decode(&out, 5)["state"], "partial");
        let opts = ["read", name, "--offsets"];
        assert_eq!(
            decode(&cmd(r, &opts).output().unwrap(), 2)["error"]["code"],
            "INVALID_ARGUMENT"
        );
        let out = cmd(
            r,
            &["read", name, "--max-scan-bytes", &data.len().to_string()],
        )
        .output()
        .unwrap();
        assert_eq!(decode(&out, 0)["state"], "done");
    }
    for raw in [
        b"PK\x03\x04broken".to_vec(),
        word("<broken>"),
        word("<!DOCTYPE xml><root/>"),
        word("<root/>"),
    ] {
        fs::write(r.join("x.docx"), raw).unwrap();
        let err = cmd(r, &["read", "x.docx", "--view", "paragraphs"])
            .output()
            .unwrap();
        assert_eq!(decode(&err, 3)["error"]["code"], "INVALID_DATA");
    }
    fs::write(r.join("broken.pdf"), b"%PDF-broken").unwrap();
    assert_eq!(
        decode(
            &cmd(r, &["read", "broken.pdf", "--pages", "1"])
                .output()
                .unwrap(),
            3
        )["state"],
        "error"
    );
    for args in [
        &["read", "note.docx", "--paragraphs", "1", "--full"][..],
        &["read", "note.pdf", "--pages", "0"],
        &["read", "note.pdf", "--pages", "1", "--lines", "2"],
        &["read", "note.pdf", "--pages", "1", "--as", "text"],
        &["read", "note.pdf", "--pages", "1", "--encoding", "utf-8"],
    ] {
        assert_eq!(decode(&cmd(r, args).output().unwrap(), 2)["state"], "error");
    }
}

#[test]
fn image_inspection_uses_the_header_and_mcp_returns_one_image_block_without_textual_base64() {
    let w = workspace();
    let r = w.path();
    let png=STANDARD.decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=").unwrap();
    fs::write(r.join("picture.dat"), &png).unwrap();
    let meta = run(r, &["inspect", "picture.dat"]);
    assert_eq!(meta["format"], "png");
    assert_eq!(meta["width"], 1);
    assert_eq!(meta["height"], 1);
    assert!(meta.get("data_b64").is_none());
    let cli = run(r, &["read", "picture.dat", "--view", "image"]);
    assert_eq!(cli["mime_type"], "image/png");
    assert_eq!(
        STANDARD.decode(cli["data_b64"].as_str().unwrap()).unwrap(),
        png
    );
    let answer = call(r, "read", json!({"resource":"picture.dat","view":"image"}));
    assert_eq!(answer["isError"], false);
    let content = answer["content"].as_array().unwrap();
    let images: Vec<_> = content.iter().filter(|b| b["type"] == "image").collect();
    assert_eq!(images.len(), 1);
    assert_eq!(images[0]["mimeType"], "image/png");
    assert_eq!(images[0]["data"], cli["data_b64"]);
    assert!(answer["structuredContent"].get("data_b64").is_none());
    assert_eq!(answer["structuredContent"]["width"], 1);
    assert_eq!(
        answer
            .to_string()
            .matches(cli["data_b64"].as_str().unwrap())
            .count(),
        1
    );
    let small = call(
        r,
        "read",
        json!({"resource":"picture.dat","view":"image","max_bytes":190}),
    );
    assert_eq!(small["isError"], true);
    assert_eq!(
        small["structuredContent"]["error"]["code"],
        "BUDGET_TOO_SMALL"
    );
    assert!(!small.to_string().contains("iVBOR"));
    fs::write(r.join("fake.jpg"), b"this is just a text string").unwrap();
    assert_eq!(
        decode(
            &cmd(r, &["read", "fake.jpg", "--view", "image"])
                .output()
                .unwrap(),
            3
        )["state"],
        "error"
    );
}

#[test]
fn pdf_search_distinguishes_unreadable_or_blank_pages_from_a_complete_visual_search() {
    let w = workspace();
    let r = w.path();
    fs::write(r.join("note.pdf"), pdf()).unwrap();
    let count = run(
        r,
        &[
            "search",
            "note.pdf",
            "--contains",
            "unseen",
            "--count",
            "--compact",
        ],
    );
    assert_eq!(count["count"], 0);
    assert_eq!(count["pages_without_text"], 1);
    assert_eq!(count["text_only"], true);
    let hits = run(
        r,
        &["search", "note.pdf", "--contains", "absent", "--locations"],
    );
    assert_eq!(hits["pages_without_text"], 1);
    assert_eq!(hits["items"], json!([]));
    let short = call(
        r,
        "search",
        json!({"resource":"note.pdf","contains":"missing","count":true,"max_scan_bytes":0}),
    );
    assert_eq!(short["isError"], true);
    assert_eq!(short["structuredContent"]["state"], "partial");
    assert_eq!(short["structuredContent"]["exact"], false);
}

#[test]
fn word_uses_local_namespace_bindings_skips_unrelated_elements_and_resumes_at_real_paragraphs() {
    let w = workspace();
    let r = w.path();
    let body = r#"<document xmlns="http://purl.oclc.org/ooxml/wordprocessingml/main" xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
    <body><p><t>first</t></p>
    <w:p><w:t>here</w:t><w:t xmlns:w="urn:example">other</w:t><w:t>!</w:t></w:p>
    <w:p xmlns:w="urn:example"><w:t>skipped</w:t></w:p>
    <p><t>not selected</t></p><p><t>here 2</t></p>
    <p><t>here 3</t></p></body></document>"#;
    fs::write(r.join("样本.docx"), word(body)).unwrap();
    let args = ["search", "样本.docx", "--contains", "here", "--limit", "1"];
    let first = run(r, &args);
    assert_eq!(first["paragraph_count"], 5);
    assert_eq!(first["items"][0]["value"], "here!");
    let next = cmd(r, &args)
        .args(["--cursor", first["next"].as_str().unwrap()])
        .output()
        .unwrap();
    let b = decode(&next, 0);
    assert_eq!(b["items"][0]["at"]["paragraph"], 4);
    assert_eq!(b["state"], "more");
    let third = cmd(r, &args)
        .args(["--cursor", b["next"].as_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(decode(&third, 0)["items"][0]["at"]["paragraph"], 5);
    let counts = run(r, &["search", "样本.docx", "--contains", "here", "--count"]);
    assert_eq!(counts["count"], 3);
}

#[test]
fn docx_and_pdf_text_use_bounded_fragments_and_preserve_original_bytes_on_demand() {
    let w = workspace();
    let r = w.path();
    let text = "中文引号 &amp; 文本 ".repeat(95);
    let xml = format!(
        r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{text}</w:t></w:r></w:p></w:body></w:document>"#
    );
    let raw = word(&xml);
    fs::write(r.join("memo.docx"), &raw).unwrap();
    let mut cursor = String::new();
    let mut joined = String::new();
    for _ in 0..100 {
        let mut c = cmd(r, &["read", "memo.docx", "--compact", "--max-bytes", "460"]);
        if !cursor.is_empty() {
            c.args(["--cursor", &cursor]);
        }
        let out = c.output().unwrap();
        assert!(out.stdout.len() <= 460);
        let p = decode(&out, 0);
        assert_eq!(p["fragment"]["offset"], joined.len());
        joined.push_str(p["fragment"]["text"].as_str().unwrap());
        if p["state"] == "done" {
            assert_eq!(p["fragment"]["last"], true);
            break;
        }
        cursor = p["next"].as_str().unwrap().into();
    }
    let item: Value = serde_json::from_str(&joined).unwrap();
    assert_eq!(item["value"], text.replace("&amp;", "&"));
    for (name, raw) in [("memo.docx", raw), ("report.pdf", pdf())] {
        fs::write(r.join(name), &raw).unwrap();
        assert_eq!(pipe(r, &["write", "-", "--from", name], b"").stdout, raw);
        let found = run(r, &["read", name, "--full"]);
        assert_eq!(
            STANDARD
                .decode(found["data_b64"].as_str().unwrap())
                .unwrap(),
            raw
        );
    }
}

#[test]
fn jpeg_header_after_large_application_segments_is_still_detected_without_image_output() {
    let w = workspace();
    let r = w.path();
    let mut bytes = vec![0xff, 0xd8];
    for _ in 0..2 {
        bytes.extend([0xff, 0xe2, 0x9c, 0x42]);
        bytes.extend(vec![0x20; 40000]);
    }
    bytes.extend([
        0xff, 0xc0, 0x00, 0x0b, 8, 0, 11, 0, 17, 1, 1, 0x11, 0, 0xff, 0xd9,
    ]);
    fs::write(r.join("header.jpg"), &bytes).unwrap();
    let info = run(r, &["inspect", "header.jpg"]);
    assert_eq!(info["format"], "jpeg");
    assert_eq!(info["width"], 17);
    assert_eq!(info["height"], 11);
    assert!(info.get("data_b64").is_none());
}

#[test]
fn word_inserted_symbols_and_ruby_are_main_text_not_phonetics() {
    let dir = workspace();
    let d = dir.path();
    let bytes = word(
        r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"
      xmlns:y="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>
      <w:p><w:r><w:t>Pore size 5 </w:t></w:r><w:r><w:sym y:font="Symbol" y:char="F06D"/></w:r><w:r><w:t>m</w:t></w:r></w:p>
      <w:p><w:r><w:sym w:font="Wingdings 2" w:char="F052"/><w:t>同意 </w:t>
         <w:sym w:font="Wingdings 2" w:char="F0A3"/><w:t>不同意</w:t></w:r></w:p>
      <w:p><w:r><w:t>请到</w:t><w:ruby><w:rt><w:r><w:t>cháng</w:t></w:r></w:rt><w:rubyBase><w:r><w:t>长</w:t></w:r></w:rubyBase></w:ruby>
         <w:ruby><w:rt><w:r><w:t>shā</w:t></w:r></w:rt><w:rubyBase><w:r><w:t>沙</w:t></w:r></w:rubyBase></w:ruby><w:t>报到</w:t></w:r></w:p>
      <w:p><w:r><w:t>请到长沙报到</w:t></w:r></w:p>
      <w:p><w:r><w:sym w:font="Symbol" w:char="0061"/><w:sym w:font="Symbol" w:char="f0b1"/></w:r></w:p>
      </w:body></w:document>"#,
    );
    fs::write(d.join("sym.docx"), bytes).unwrap();
    let v = run(d, &["read", "sym.docx"]);
    for (i, s) in [
        "Pore size 5 μm",
        "☑同意 ☐不同意",
        "请到长沙报到",
        "请到长沙报到",
        "α±",
    ]
    .iter()
    .enumerate()
    {
        assert_eq!(v["items"][i]["value"], *s);
    }
    for (needle, n) in [
        ("5 m", 0),
        ("5 μm", 1),
        ("长沙", 2),
        ("cháng", 0),
        ("☑同意", 1),
    ] {
        let count = run(d, &["search", "sym.docx", "--contains", needle, "--count"]);
        assert_eq!(count["count"], n);
        assert_eq!(count["exact"], true);
        let m = call(
            d,
            "search",
            json!({"resource":"sym.docx","contains":needle,"count":true}),
        );
        assert_eq!(m["structuredContent"], count);
    }
}

#[test]
fn word_unmapped_symbols_do_not_fabricate_a_match_or_prove_absence() {
    let dir = workspace();
    let d = dir.path();
    let bytes = word(
        r#"<w:document xmlns:w="http://purl.oclc.org/ooxml/wordprocessingml/main"><w:body>
      <w:p><w:r><w:t>safe</w:t></w:r></w:p>
      <w:p><w:r><w:t>12</w:t><w:sym w:font="Mystery" w:char="F06D"/><w:t>34</w:t></w:r></w:p>
      <w:p><w:r><w:sym w:font="Symbol" w:char="F000"/></w:r></w:p>
      <w:p><w:del><w:r><w:sym w:font="Unknown" w:char="FF00"/></w:r></w:del></w:p>
      </w:body></w:document>"#,
    );
    fs::write(d.join("unknown.docx"), bytes).unwrap();
    let v = run(d, &["read", "unknown.docx"]);
    assert_eq!(v["items"][1]["value"], "12\u{fffc}34");
    assert_eq!(v["items"][1]["symbol_omitted"], true);
    assert_eq!(v["symbol_omissions"], json!({"total":2,"paragraphs":[2,3]}));
    let count = decode(
        &pipe(
            d,
            &["search", "unknown.docx", "--contains", "1234", "--count"],
            b"",
        ),
        5,
    );
    assert_eq!(count["count"], 0);
    assert_eq!(count["exact"], false);
    assert!(run(d, &["read", "unknown.docx", "--paragraphs", "1"])
        .get("symbol_omissions")
        .is_none());
}
