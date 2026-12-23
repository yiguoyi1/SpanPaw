mod common;
use base64::{engine::general_purpose::STANDARD, Engine};
use common::*;
use lopdf::{dictionary, Document, Object, Stream};
use serde_json::{json, Value};
use std::{fs, path::Path};

fn form(bytes: &[u8]) -> Stream {
    Stream::new(
        dictionary! {
            "Type"=>"XObject", "Subtype"=>"Form", "FormType"=>1,
            "BBox"=>vec![0.into(),0.into(),300.into(),160.into()]
        },
        bytes.to_vec(),
    )
}

// The page and its nested form deliberately bind /F to different fonts.
fn fixture(second: &[u8], block: &[u8]) -> Vec<u8> {
    let mut doc = Document::with_version("1.5");
    let root = doc.new_object_id();
    let fonts = doc.add_object(dictionary! {
        "F"=>dictionary!{"Type"=>"Font","Subtype"=>"Type1","BaseFont"=>"Helvetica","Encoding"=>"WinAnsiEncoding"}
    });
    let mut nested = form(b"BT /F 12 Tf (m) Tj ET");
    nested.dict.set(
        "Resources",
        dictionary! {"Font"=>dictionary!{
            "F"=>dictionary!{"Type"=>"Font","Subtype"=>"Type1","BaseFont"=>"Symbol"}
        }},
    );
    let nested = doc.add_object(nested);
    let unused = doc.add_object(form(b"BT /F 12 Tf (UNUSED) Tj ET"));
    let image = doc.add_object(Stream::new(
        dictionary! {
            "Type"=>"XObject","Subtype"=>"Image","Width"=>1,"Height"=>1,
            "ColorSpace"=>"DeviceGray","BitsPerComponent"=>8
        },
        vec![255],
    ));
    let block_id = doc.new_object_id();
    let objects = doc.add_object(dictionary! {
        "Block"=>block_id,"Nested"=>nested,"Unused"=>unused,"Image"=>image
    });
    let resources = doc.add_object(dictionary! {"Font"=>fonts,"XObject"=>objects});
    let mut block = form(block);
    block.dict.set("Resources", resources);
    block.compress().unwrap();
    doc.objects.insert(block_id, block.into());
    let mut kids = vec![];
    for ops in [
        b"BT /F 12 Tf (REPORT) Tj ET BT (RESULT 1248) Tj ET".as_slice(),
        second,
    ] {
        let stream = doc.add_object(Stream::new(dictionary! {}, ops.to_vec()));
        let page = doc.add_object(dictionary! {"Type"=>"Page","Parent"=>root,"Contents"=>stream});
        kids.push(Object::Reference(page));
    }
    doc.objects.insert(
        root,
        dictionary! {
            "Type"=>"Pages","Kids"=>kids,"Count"=>2,"Resources"=>resources,
            "MediaBox"=>vec![0.into(),0.into(),300.into(),160.into()]
        }
        .into(),
    );
    let catalog = doc.add_object(dictionary! {"Type"=>"Catalog","Pages"=>root});
    doc.trailer.set("Root", catalog);
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes).unwrap();
    bytes
}

fn mcp(r: &Path, name: &str, args: Value) -> Value {
    let rpc = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{
        "_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}},
        "name":name,"arguments":args}});
    let out = pipe(r, &["mcp", "--root", "."], format!("{rpc}\n").as_bytes());
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    v["result"]["structuredContent"].clone()
}

#[test]
fn reads_and_counts_invoked_form_text_at_its_page_in_cli_and_mcp() {
    let w = workspace();
    let r = w.path();
    let original = fixture(
        b"BT /F 12 Tf (REPORT) Tj ET /Block Do /Image Do",
        b"BT /F 12 Tf (RESULT 1248) Tj ET",
    );
    fs::write(r.join("form.pdf"), &original).unwrap();
    let read = run(r, &["read", "form.pdf"]);
    for page in 0..2 {
        assert_eq!(read["items"][page]["value"], "REPORT\nRESULT 1248");
    }
    assert_eq!(mcp(r, "io_read", json!({"resource":"form.pdf"})), read);
    let hits = run(
        r,
        &["search", "form.pdf", "--contains", "1248", "--locations"],
    );
    assert_eq!(hits["items"], json!([{"at":{"page":1}},{"at":{"page":2}}]));
    assert_eq!(
        mcp(
            r,
            "io_search",
            json!({"resource":"form.pdf","contains":"1248","locations":true})
        ),
        hits
    );
    let count = run(r, &["search", "form.pdf", "--contains", "1248", "--count"]);
    assert_eq!(count["count"], 2);
    assert_eq!(count["exact"], true);
    assert_eq!(count["pages_without_text"], 0);
    assert_eq!(
        mcp(
            r,
            "io_search",
            json!({"resource":"form.pdf","contains":"1248","count":true})
        ),
        count
    );
    let raw = run(r, &["read", "form.pdf", "--full"]);
    assert_eq!(
        STANDARD.decode(raw["data_b64"].as_str().unwrap()).unwrap(),
        original
    );
}

#[test]
fn nested_forms_follow_paint_order_restore_fonts_and_count_pages_once() {
    let w = workspace();
    let r = w.path();
    let bytes = fixture(
        b"BT /F 12 Tf (BEFORE) Tj ET /Block Do /Image Do /Block Do BT (AFTER) Tj ET",
        b"BT (one) Tj ET /Nested Do BT (more) Tj ET",
    );
    fs::write(r.join("form.pdf"), bytes).unwrap();
    let read = run(r, &["read", "form.pdf", "--pages", "2"]);
    assert_eq!(
        read["items"][0]["value"],
        "BEFORE\none\nµ\nmore\none\nµ\nmore\nAFTER"
    );
    for (term, expected) in [("one", 1), ("µ", 1), ("UNUSED", 0)] {
        let count = run(r, &["search", "form.pdf", "--contains", term, "--count"]);
        assert_eq!(count["count"], expected);
    }
}

#[test]
fn inherited_form_resources_font_state_and_quote_operators_survive_reuse() {
    let w = workspace();
    let r = w.path();
    let bytes = fixture(
        b"BT /F 10 Tf (BEGIN) Tj ET /Block Do q BT /S 10 Tf ET /Block Do Q /Block Do BT (END) Tj ET",
        b"BT (m) Tj (m) ' 0 0 (m) \" ET",
    );
    let mut doc = Document::load_mem(&bytes).unwrap();
    let root = doc
        .catalog()
        .unwrap()
        .get(b"Pages")
        .unwrap()
        .as_reference()
        .unwrap();
    let resources = doc
        .get_dictionary(root)
        .unwrap()
        .get(b"Resources")
        .unwrap()
        .as_reference()
        .unwrap();
    let resources = doc.get_dictionary(resources).unwrap();
    let fonts = resources.get(b"Font").unwrap().as_reference().unwrap();
    let block = doc
        .get_dict_in_dict(resources, b"XObject")
        .unwrap()
        .get(b"Block")
        .unwrap()
        .as_reference()
        .unwrap();
    doc.get_dictionary_mut(fonts).unwrap().set(
        "S",
        dictionary! {"Type"=>"Font","Subtype"=>"Type1","BaseFont"=>"Symbol"},
    );
    doc.get_object_mut(block)
        .unwrap()
        .as_stream_mut()
        .unwrap()
        .dict
        .remove(b"Resources");
    doc.save(r.join("form.pdf")).unwrap();
    let read = run(r, &["read", "form.pdf", "--pages", "2"]);
    assert_eq!(
        read["items"][0]["value"],
        "BEGIN\nm\nm\nm\nµ\nµ\nµ\nm\nm\nm\nEND"
    );
}

#[test]
fn repeated_draws_pay_the_expansion_limit_even_for_a_cached_form() {
    let w = workspace();
    let r = w.path();
    let mut ops = vec![b' '; 64 * 1024];
    ops.extend_from_slice(b"BT /F 10 Tf (number) Tj ET");
    let bytes = fixture(&b"/Block Do ".repeat(513), &ops);
    fs::write(r.join("form.pdf"), bytes).unwrap();
    let out = cmd(
        r,
        &["search", "form.pdf", "--contains", "number", "--count"],
    )
    .output()
    .unwrap();
    let err = decode(&out, 3);
    assert_eq!(err["error"]["code"], "INPUT_LIMIT");
    assert!(err.get("exact").is_none());
}

#[test]
fn broken_forms_never_produce_a_successful_partial_count() {
    let w = workspace();
    let r = w.path();
    for block in [
        b"/Block Do".as_slice(),
        b"/Missing Do",
        b"BT /F 10 Tf (truncated",
    ] {
        let data = fixture(b"BT /F 10 Tf (REPORT) Tj ET /Block Do", block);
        fs::write(r.join("form.pdf"), data).unwrap();
        let out = cmd(r, &["search", "form.pdf", "--contains", "1248", "--count"])
            .output()
            .unwrap();
        let error = decode(&out, 3);
        assert_eq!(error["error"]["code"], "INVALID_DATA");
        assert!(error["error"]["message"]
            .as_str()
            .unwrap()
            .contains("page 2"));
        assert!(error.get("exact").is_none());
        let first = run(r, &["read", "form.pdf", "--pages", "1"]);
        assert_eq!(first["items"][0]["value"], "REPORT\nRESULT 1248");
    }
}
