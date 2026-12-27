mod common;
use common::*;
use serde_json::{json, Value};
use std::{fs::File, io::Write, path::Path};
use zip::{write::SimpleFileOptions, ZipWriter};

const S: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const P: &str = "http://schemas.openxmlformats.org/presentationml/2006/main";
const A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const PKG: &str = "http://schemas.openxmlformats.org/package/2006/relationships";

fn parts(path: &Path, items: &[(&str, &str)]) {
    let mut z = ZipWriter::new(File::create(path).unwrap());
    for (part, body) in items {
        z.start_file(
            *part,
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored),
        )
        .unwrap();
        z.write_all(body.as_bytes()).unwrap();
    }
    z.finish().unwrap();
}
fn workbook(r: &Path, body: &str) {
    workbook_with_shared(
        r,
        body,
        r#"<si><t>service</t></si><si><r><t>a</t></r><r><t>pi</t></r><rPh sb="0" eb="3"><t>phonetic</t></rPh></si>"#,
    );
}
fn workbook_with_shared(r: &Path, body: &str, strings: &str) {
    let book = format!(
        r#"<workbook xmlns="{S}" xmlns:rel="{R}"><sheets>
    <sheet name="Hidden" sheetId="3" state="veryHidden" rel:id="h"/>
    <sheet name="流量 &amp; API" sheetId="8" rel:id="v"/>
    </sheets></workbook>"#
    );
    let rels = format!(
        r#"<Relationships xmlns="{PKG}">
    <Relationship Id="v" Type="{R}/worksheet" Target="/xl/worksheets/details.xml"/>
    <Relationship Id="h" Type="{R}/worksheet" Target="worksheets/secret.xml"/>
    <Relationship Id="strings" Type="{R}/sharedStrings" Target="sharedStrings.xml"/>
    <Relationship Id="other" Type="{R}/hyperlink" Target="https://example.invalid/" TargetMode="External"/>
    </Relationships>"#
    );
    let shared = format!(r#"<sst xmlns="{S}">{strings}</sst>"#);
    let data = format!(r#"<worksheet xmlns="{S}"><sheetData>{body}</sheetData></worksheet>"#);
    let other = format!(
        r#"<worksheet xmlns="{S}"><sheetData><row><c t="inlineStr"><is><t>private</t></is></c></row></sheetData></worksheet>"#
    );
    parts(
        &r.join("data.XLSX"),
        &[
            ("xl/workbook.xml", &book),
            ("xl/_rels/workbook.xml.rels", &rels),
            ("xl/worksheets/details.xml", &data),
            ("xl/worksheets/secret.xml", &other),
            ("xl/sharedStrings.xml", &shared),
        ],
    );
}
const DATA: &str = r#"
    <row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="inlineStr"><is><t>status</t></is></c><c r="C1" t="str"><v>ok</v></c><c r="D1" t="str"><v>cost</v></c></row>
    <row r="2"><c r="A2" t="s"><v>1</v></c><c r="B2"><v>503</v></c><c r="C2" t="b"><v>0</v></c><c r="D2"><f>B2+1</f><v>504</v></c></row>
    <row r="9"><c r="A9" t="inlineStr"><is><r><t>网页</t></r><r><t>&amp;&#x58;</t></r></is></c><c r="B9"><v>200</v></c><c r="D9"><f>1+1</f></c></row>
    <row r="10"><c r="A10" t="s"><v>1</v></c><c r="B10"><v>501</v></c><c r="D10"><v>9007199254740993</v></c></row>"#;
fn rejected(r: &Path, args: &[&str], code: &str) {
    let out = cmd(r, args).output().unwrap();
    assert!(!out.status.success(), "{args:?} {out:?}");
    let got: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(got["error"]["code"], code, "{got}");
}

#[test]
fn escaped_workbook_ids_are_restored_once_before_search_and_query() {
    let w = workspace();
    let r = w.path();
    let sheet = r#"
    <row><c t="inlineStr"><is><t>id</t></is></c><c t="str"><v>count</v></c></row>
    <row><c t="s"><v>0</v></c><c><v>37</v></c></row>
    <row><c t="inlineStr"><is><t>B017</t></is></c><c><v>0</v></c></row>
    <row><c t="inlineStr"><is><r><t>A_x005f_x0001_</t></r><r><t>B</t></r></is></c><c><v>5</v></c></row>
    <row><c t="str"><f>"A_x0001_B"</f><v>A_x005F_x0001_B</v></c><c><v>7</v></c></row>"#;
    workbook_with_shared(r, sheet, "<si><t>A_x005F_x0001_B</t></si>");
    let cells = run(r, &["read", "data.XLSX", "--cells", "A2:B5"]);
    assert_eq!(cells["items"][0]["value"], json!({"A":"A_x0001_B","B":37}));
    assert_eq!(cells["items"][1]["value"]["A"], "B017");
    assert_eq!(cells["items"][2]["value"]["A"], "A_x0001_B");
    assert_eq!(cells["items"][3]["value"]["A"], "A_x0001_B");
    assert_eq!(cells["items"][3]["formulas"]["A"], r#""A_x0001_B""#);
    let hits = run(
        r,
        &[
            "search",
            "data.XLSX",
            "--contains",
            "A_x0001_B",
            "--locations",
        ],
    );
    assert_eq!(
        hits["items"],
        json!([{"at":{"row":2}},{"at":{"row":4}},{"at":{"row":5}}])
    );
    let row = run(
        r,
        &[
            "query",
            "data.XLSX",
            "--where",
            "id = A_x0001_B",
            "--select",
            "id,count",
            "--first",
        ],
    );
    assert_eq!(
        row["items"],
        json!([{"at":{"row":2},"value":{"id":"A_x0001_B","count":37}}])
    );
    let count = run(
        r,
        &["query", "data.XLSX", "--where", "id = A_x0001_B", "--count"],
    );
    assert_eq!(count["count"], 3);
    let rpc = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{
       "_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}},
       "name":"io_query","arguments":{"resource":"data.XLSX","where":["id = A_x0001_B"],"select":["id","count"],"first":true}}});
    let out = pipe(r, &["mcp", "--root", "."], format!("{rpc}\n").as_bytes());
    let mcp: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(mcp["result"]["structuredContent"], row);
}

#[test]
fn worksheet_xml_line_endings_are_normalized_before_unescaping_carriage_returns() {
    let w = workspace();
    let r = w.path();
    workbook_with_shared(
        r,
        "<row><c t=\"s\"><v>0</v></c>\
              <c t=\"inlineStr\"><is><t>left_x000D_\r\nright</t></is></c>\
              <c t=\"inlineStr\"><is><t>left&#xD;right</t></is></c>\
              <c t=\"inlineStr\"><is><t><![CDATA[left\r\nright]]></t></is></c></row>",
        "<si><t>left_x000D_\r\nright</t></si>",
    );
    let result = run(r, &["read", "data.XLSX", "--cells", "A1:D1"]);
    assert_eq!(
        result["items"][0]["value"],
        json!({
          "A":"left\r\nright", "B":"left\r\nright", "C":"left\rright", "D":"left\nright"
        })
    );
}

#[test]
fn shared_literal_guard_in_the_middle_of_adjacent_ids_stays_literal() {
    let w = workspace();
    let root = w.path();
    // A writer guarding non-overlapping matches emits these shared strings.
    workbook_with_shared(
        root,
        r#"<row><c t="s"><v>0</v></c><c t="s"><v>1</v></c></row>"#,
        concat!(
            "<si><t>ID_x005F_x0041_x005F_x005F_x0001_x0041_</t></si>",
            "<si><t>ID_x005F_x0041_x005F_x005F_x005F_x0041_</t></si>"
        ),
    );
    let data = run(root, &["read", "data.XLSX", "--cells", "A1:B1"]);
    assert_eq!(
        data["items"][0]["value"],
        json!({
            "A":"ID_x0041_x005F_x0001_x0041_", "B":"ID_x0041_x005F_x005F_x0041_"
        })
    );
}

#[test]
fn shared_literal_ids_survive_both_overlapping_and_disjoint_underscore_guards() {
    let w = workspace();
    let p = w.path();
    workbook_with_shared(
        p,
        r#"<row><c t="s"><v>0</v></c><c t="s"><v>1</v></c><c t="s"><v>2</v></c><c t="s"><v>3</v></c></row>"#,
        concat!(
            "<si><t>_x005F_x0030_x0031_</t></si>",
            "<si><t>_x005F_x0030_x005F_x0031_</t></si>",
            "<si><t>_x005F_x000D_x000A_</t></si>",
            "<si><t>_x005F_x005F_x0001_</t></si>",
        ),
    );
    let r = run(p, &["read", "data.XLSX", "--cells", "A1:D1"]);
    assert_eq!(
        r["items"][0]["value"],
        json!({
            "A":"_x0030_x0031_", "B":"_x0030_x0031_", "C":"_x000D_x000A_", "D":"_x005F_x0001_"
        })
    );
}

#[test]
fn xstring_escapes_respect_xml_and_rich_text_boundaries() {
    let w = workspace();
    let r = w.path();
    workbook_with_shared(
        r,
        r#"<row>
      <c t="inlineStr"><is><t>中_x005F_x0041_&amp;_x005f_x005F_</t></is></c>
      <c t="inlineStr"><is><t>ab_x000D__x0001_c</t></is></c>
      <c t="inlineStr"><is><t>_xD83D__xDE00_</t></is></c>
      <c t="inlineStr"><is><t>_xD800_/_xBAD_/_x+011_/_x123G_</t></is></c>
      <c t="inlineStr"><is><r><t>_x00</t></r><r><t>41_</t></r></is></c>
      <c t="inlineStr"><is><t>_x00&#x35;F_x0000_</t></is></c>
      <c t="s"><v>0</v></c>
    </row>"#,
        "<si><r><t>_x00</t></r><r><t>41_</t></r></si>",
    );
    let result = run(r, &["read", "data.XLSX", "--cells", "A1:G1"]);
    assert_eq!(
        result["items"][0]["value"],
        json!({
          "A":"中_x0041_&_x005F_", "B":"ab\r\u{1}c","C":"😀",
          "D":"_xD800_/_xBAD_/_x+011_/_x123G_","E":"_x0041_","F":"_x0000_","G":"_x0041_"
        })
    );
}

#[test]
fn workbook_lists_sheets_reads_sparse_cells_and_preserves_cached_formulas() {
    let w = workspace();
    let r = w.path();
    workbook(r, DATA);
    let meta = run(r, &["inspect", "data.XLSX"]);
    assert_eq!(meta["format"], "xlsx");
    let sheets = run(r, &["read", "data.XLSX", "--view", "sheets"]);
    assert_eq!(sheets["sheet_count"], 2);
    assert_eq!(sheets["items"][0]["visibility"], "veryHidden");
    assert_eq!(sheets["items"][1]["value"], "流量 & API");
    let cells = run(r, &["read", "data.XLSX", "--cells", "a2:D9"]);
    assert_eq!(cells["sheet"], "流量 & API");
    assert_eq!(cells["view"], "cells");
    assert_eq!(
        cells["items"][0]["value"],
        json!({"A":"api","B":503,"C":false,"D":504})
    );
    assert_eq!(cells["items"][0]["formulas"], json!({"D":"B2+1"}));
    assert_eq!(cells["items"][1]["at"]["row"], 9);
    assert_eq!(
        cells["items"][1]["value"],
        json!({"A":"网页&X","B":200,"D":null})
    );
    let hidden = run(r, &["read", "data.XLSX", "--sheet", "Hidden"]);
    assert_eq!(hidden["items"][0]["value"]["A"], "private");
    let page = run(r, &["read", "data.XLSX", "--limit", "2"]);
    assert_eq!(page["state"], "more");
    let token = page["next"].as_str().unwrap();
    let next = run(r, &["read", "data.XLSX", "--limit", "2", "--cursor", token]);
    assert_eq!(next["items"][0]["at"]["row"], 9);
    assert_eq!(next["items"][1]["value"]["D"], 9007199254740993u64);
    rejected(
        r,
        &["read", "data.XLSX", "--cursor", token, "--sheet", "Hidden"],
        "STALE_CURSOR",
    );
    let field = run(
        r,
        &["inspect", "data.XLSX", "--fields", "--sheet", "流量 & API"],
    );
    assert_eq!(field["fields"]["status"], json!(["number"]));
    assert_eq!(field["fields"]["ok"], json!(["boolean"]));
    assert!(!field.to_string().contains("网页"));
}
#[test]
fn workbook_search_query_locations_counts_and_sparse_sheet_boundaries() {
    let w = workspace();
    let r = w.path();
    workbook(r, DATA);
    let got = run(
        r,
        &[
            "query",
            "data.XLSX",
            "--sheet",
            "流量 & API",
            "--where",
            "status >= 500",
            "--select",
            "service,status",
        ],
    );
    assert_eq!(
        got["items"],
        json!([{"at":{"row":2},"value":{"service":"api","status":503}},{"at":{"row":10},"value":{"service":"api","status":501}}])
    );
    let group = run(
        r,
        &[
            "query",
            "data.XLSX",
            "--where",
            "status >= 500",
            "--count-by",
            "service",
        ],
    );
    assert_eq!(group["count"], 2);
    assert_eq!(group["items"][0]["count"], 2, "{group}");
    let found = run(
        r,
        &["search", "data.XLSX", "--contains", "网页", "--locations"],
    );
    assert_eq!(found["items"], json!([{"at":{"row":9}}]));
    let exact = run(
        r,
        &[
            "query",
            "data.XLSX",
            "--where",
            "cost > 9007199254740992",
            "--count",
        ],
    );
    assert_eq!(exact["count"], 1);
    let small = decode(
        &cmd(
            r,
            &["query", "data.XLSX", "--count", "--max-scan-bytes", "4"],
        )
        .output()
        .unwrap(),
        5,
    );
    assert_eq!(small["exact"], false);
    workbook(
        r,
        r#"<row r="1048576"><c r="XFD1048576" t="str"><v>last</v></c></row>"#,
    );
    let last = run(r, &["read", "data.XLSX", "--cells", "XFD1048576"]);
    assert_eq!(last["items"][0]["value"], json!({"XFD":"last"}));
    assert_eq!(last["items"][0]["at"]["row"], 1048576);
}
#[test]
fn a_completed_search_or_count_only_covers_the_selected_worksheet() {
    use std::fs;
    let w = workspace();
    let r = w.path();
    // This fixture has two visible worksheets. The header is on Services only.
    fs::write(
        r.join("two.xlsx"),
        include_bytes!("../examples/traffic.xlsx"),
    )
    .unwrap();
    fs::write(r.join("text.log"), b"error_rate\n").unwrap();
    let mixed = run(
        r,
        &[
            "search",
            "text.log",
            "two.xlsx",
            "--contains",
            "error_rate",
            "--locations",
            "--compact",
        ],
    );
    let empty = &mixed["items"][1];
    assert_eq!(empty["state"], "done");
    assert_eq!(empty["items"], json!([]));
    assert_eq!(empty["sheet"], "Requests");
    assert_eq!(empty["sheets_not_scanned"], 1);
    assert!(mixed["items"][0].get("sheets_not_scanned").is_none());
    let first = run(
        r,
        &[
            "search",
            "two.xlsx",
            "--sheet",
            "Services",
            "--contains",
            "error_rate",
            "--first",
            "--locations",
        ],
    );
    assert_eq!(first["items"][0]["at"]["row"], 1);
    assert_eq!(first["sheets_not_scanned"], 1);
    let count = run(
        r,
        &[
            "query",
            "two.xlsx",
            "--where",
            "status >= 500",
            "--count",
            "--compact",
        ],
    );
    assert_eq!(count["count"], 6);
    assert_eq!(count["exact"], true);
    assert_eq!(count["sheets_not_scanned"], 1);
    let sheets = run(r, &["read", "two.xlsx", "--view", "sheets"]);
    assert_eq!(sheets["items"].as_array().unwrap().len(), 2);
    assert!(sheets.get("sheets_not_scanned").is_none());
}

#[test]
fn spreadsheet_errors_are_explicit_and_full_reads_stay_lossless() {
    let w = workspace();
    let r = w.path();
    workbook(r, DATA);
    for range in [
        "A0",
        "AAA",
        "XFE1",
        "A1:A1048577",
        "B1:A2",
        "A1:",
        "A1:Z2:Z3",
        "A1💥",
    ] {
        rejected(
            r,
            &["read", "data.XLSX", "--cells", range],
            "INVALID_ARGUMENT",
        );
    }
    for key in ["--full", "--offsets", "--ocr", "--reverse"] {
        rejected(
            r,
            &["read", "data.XLSX", "--cells", "A1", key],
            "INVALID_ARGUMENT",
        );
    }
    rejected(r, &["read", "data.XLSX", "--sheet", "Unknown"], "NOT_FOUND");
    rejected(
        r,
        &["query", "data.XLSX", "--select", "oops"],
        "INVALID_ARGUMENT",
    );
    let raw = run(r, &["read", "data.XLSX", "--full"]);
    assert!(raw["data_b64"].as_str().unwrap().starts_with("UEs"));
    for invalid in [
        r#"<row><c t="s"><v>2</v></c></row>"#,
        r#"<row r="2"><c r="C1"><v>5</v></c></row>"#,
        r#"<row><c t="b"><v>maybe</v></c></row>"#,
        r#"<row><c r="A1"/><c r="A1"/></row>"#,
    ] {
        workbook(r, invalid);
        rejected(r, &["read", "data.XLSX"], "INVALID_DATA");
    }
}
fn presentation(r: &Path, target: &str, content: &str) {
    let pres = format!(
        r#"<p:presentation xmlns:p="{P}" xmlns:k="{R}"><p:sldIdLst>
    <p:sldId id="260" k:id="slideB"/><p:sldId id="256" k:id="slideA"/>
    </p:sldIdLst></p:presentation>"#
    );
    let links = format!(
        r#"<Relationships xmlns="{PKG}">
    <Relationship Id="slideA" Type="{R}/slide" Target="/ppt/slides/slide1.xml"/>
    <Relationship Id="slideB" Type="{R}/slide" Target="{target}"/>
    </Relationships>"#
    );
    let slide = format!(
        r#"<p:sld xmlns:p="{P}" xmlns:a="{A}" show="0"><p:cSld><p:spTree><p:sp><p:txBody>{content}</p:txBody></p:sp></p:spTree></p:cSld></p:sld>"#
    );
    let blank = format!(r#"<p:sld xmlns:p="{P}"><p:cSld><p:spTree/></p:cSld></p:sld>"#);
    parts(
        &r.join("report.pptx"),
        &[
            ("ppt/presentation.xml", &pres),
            ("ppt/_rels/presentation.xml.rels", &links),
            ("ppt/slides/slide1.xml", &blank),
            ("ppt/slides/slide7.xml", &slide),
        ],
    );
}
const CONTENT: &str = r#"<a:p><a:r><a:t>流量</a:t></a:r><a:r><a:t> &amp; latency</a:t></a:r><a:br/><a:r><a:t>503</a:t></a:r></a:p><a:p><a:r><a:t>OK</a:t></a:r></a:p>"#;
#[test]
fn document_view_hints_only_follow_a_failed_interpretation() {
    let d = workspace();
    let p = d.path();
    let pdf = include_bytes!("../examples/incident.pdf");
    std::fs::write(p.join("a.pdf"), pdf).unwrap();
    std::fs::write(p.join("alias.pptx"), pdf).unwrap();
    presentation(
        p,
        "slides/slide7.xml",
        "<a:p><a:r><a:t>ok</a:t></a:r></a:p>",
    );
    for (file, selector, view) in [
        ("a.pdf", "--rows", "pages"),
        ("report.pptx", "--pages", "slides"),
    ] {
        let err = decode(&cmd(p, &["read", file, selector, "1"]).output().unwrap(), 3);
        assert_eq!(err["error"]["code"], "INVALID_DATA");
        assert!(
            err["error"]["message"]
                .as_str()
                .unwrap()
                .contains(&format!("--view {view}")),
            "{err}"
        );
        assert_eq!(run(p, &["read", file, "--view", view])["view"], view);
    }
    assert_eq!(
        run(p, &["read", "alias.pptx", "--pages", "1"])["view"],
        "pages"
    );
    std::fs::write(p.join("bad.pdf"), b"bad").unwrap();
    let err = decode(
        &cmd(p, &["read", "bad.pdf", "--pages", "1"])
            .output()
            .unwrap(),
        3,
    );
    assert!(
        err["error"]["message"]
            .as_str()
            .unwrap()
            .contains("parse PDF"),
        "{err}"
    );
}

#[test]
fn slides_respect_presentation_order_and_report_empty_text() {
    let w = workspace();
    let r = w.path();
    presentation(r, "slides/slide7.xml", CONTENT);
    assert_eq!(run(r, &["inspect", "report.pptx"])["format"], "pptx");
    let got = run(r, &["read", "report.pptx", "--slides", "1"]);
    assert_eq!(got["slide_count"], 2);
    assert_eq!(got["text_only"], true);
    assert_eq!(
        got["items"][0],
        json!({"at":{"slide":1},"hidden":true,"value":"流量 & latency\n503\nOK"})
    );
    let second = run(r, &["read", "report.pptx", "--slides", "2"]);
    assert_eq!(second["items"][0]["no_text"], true);
    let count = run(
        r,
        &["search", "report.pptx", "--contains", "503", "--count"],
    );
    assert_eq!(count["count"], 1);
    assert_eq!(count["slides_without_text"], 1);
    let none = run(r, &["search", "report.pptx", "--contains", "none"]);
    assert_eq!(none["slides_without_text"], 1);
    for invalid in [
        "../../ppt/slides/slide7.xml",
        "https://example.invalid/s.xml",
        "slides/missing.xml",
    ] {
        presentation(r, invalid, CONTENT);
        rejected(r, &["read", "report.pptx"], "INVALID_DATA");
    }
    presentation(r, "slides/slide7.xml", "<!DOCTYPE bogus>");
    rejected(r, &["read", "report.pptx"], "INVALID_DATA");
}
#[test]
fn office_mcp_ranges_queries_and_mixed_batches_match_cli() {
    let w = workspace();
    let r = w.path();
    workbook(r, DATA);
    presentation(r, "slides/slide7.xml", CONTENT);
    let mut requests = String::new();
    for (id,(tool,args)) in [
        ("io_read",json!({"resource":"report.pptx","view":"slides","range":{"first":2,"last":2}})),
        ("io_query",json!({"resource":"data.XLSX","sheet":"流量 & API","where":["status >= 500"],"count":true})),
        ("io_read",json!({"resource":"data.XLSX","cells":"A9:A9"})),
        ("io_read",json!({"resource":["data.XLSX","report.pptx"]})),
        ("io_inspect",json!({"resource":"data.XLSX","fields":true})),
        ("io_search",json!({"resource":"report.pptx","contains":"流量","locations":true})),
    ].into_iter().enumerate(){
        let msg=json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{
          "_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}},
          "name":tool,"arguments":args}});
        requests.push_str(&format!("{msg}\n"));
    }
    let out = pipe(r, &["mcp", "--root", "."], requests.as_bytes());
    let got = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|line| {
            let v: Value = serde_json::from_str(line).unwrap();
            assert!(v["result"]["structuredContent"].is_object(), "{v}");
            v["result"]["structuredContent"].clone()
        })
        .collect::<Vec<_>>();
    assert_eq!(got[0]["items"][0]["at"]["slide"], 2);
    assert_eq!(got[1]["count"], 2);
    assert_eq!(got[2]["items"][0]["value"]["A"], "网页&X");
    assert_eq!(got[3]["items"][1]["view"], "slides");
    assert_eq!(got[4]["sheet"], "流量 & API");
    assert_eq!(got[5]["items"][0]["at"]["slide"], 1);
}

#[test]
fn resident_mcp_rechecks_same_size_same_timestamp_content_and_respects_the_scan_cap() {
    use std::io::{BufRead, BufReader};
    use std::process::Stdio;
    let w = workspace();
    let r = w.path();
    let path = r.join("data.XLSX");
    fn body(number: &str) -> String {
        format!(r#"<row><c t="str"><v>name</v></c></row><row><c t="str"><v>{number}</v></c></row>"#)
    }
    workbook(r, &body("73121"));
    let len = path.metadata().unwrap().len();
    let modified = path.metadata().unwrap().modified().unwrap();
    let mut proc = cmd(r, &["mcp", "--root", "."])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = proc.stdin.take().unwrap();
    let mut stdout = BufReader::new(proc.stdout.take().unwrap());
    {
        let mut call = |name: &str, arguments: Value| {
            let msg = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{
                "_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}},
                "name":name,"arguments":arguments}});
            writeln!(stdin, "{msg}").unwrap();
            let mut line = String::new();
            stdout.read_line(&mut line).unwrap();
            let v: Value = serde_json::from_str(&line).unwrap();
            v["result"]["structuredContent"].clone()
        };
        let data = json!({"resource":"data.XLSX","cells":"A2"});
        assert_eq!(
            call("io_read", data.clone())["items"][0]["value"]["A"],
            "73121"
        );
        let other = call(
            "io_query",
            json!({"resource":"data.XLSX","select":["name"]}),
        );
        assert_eq!(other["items"][0]["value"]["name"], "73121");
        let partial = call(
            "io_query",
            json!({"resource":"data.XLSX","count":true,"max_scan_bytes":1}),
        );
        assert_eq!(partial["exact"], false);
        assert_eq!(
            call("io_read", json!({"resource":"data.XLSX","sheet":"Hidden"}))["items"][0]["value"]
                ["A"],
            "private"
        );
        assert_eq!(
            call("io_read", data.clone())["items"][0]["value"]["A"],
            "73121"
        );
        workbook(r, &body("73122"));
        let file = File::options().write(true).open(&path).unwrap();
        file.set_modified(modified).unwrap();
        drop(file);
        assert_eq!(path.metadata().unwrap().len(), len);
        assert_eq!(path.metadata().unwrap().modified().unwrap(), modified);
        assert_eq!(call("io_read", data)["items"][0]["value"]["A"], "73122");
    }
    drop(stdin);
    assert!(proc.wait().unwrap().success());
}

#[test]
fn slide_table_keeps_leading_empty_rows_in_one_column() {
    let w = workspace();
    let r = w.path();
    let table = r#"</p:txBody></p:sp><p:graphicFrame><a:graphic><a:graphicData><a:tbl>
        <a:tr><a:tc><a:txBody><a:p/></a:txBody></a:tc></a:tr>
        <a:tr><a:tc/></a:tr>
        <a:tr><a:tc><a:txBody><a:p><a:r><a:t>A</a:t></a:r></a:p></a:txBody></a:tc></a:tr>
        </a:tbl></a:graphicData></a:graphic></p:graphicFrame><p:sp><p:txBody>"#;
    presentation(r, "slides/slide7.xml", table);
    let doc = run(r, &["read", "report.pptx", "--slides", "1"]);
    assert_eq!(doc["items"][0]["value"], "\n\nA");
}

#[test]
fn slide_tables_keep_columns_and_empty_cells_in_the_extracted_text() {
    let w = workspace();
    let r = w.path();
    let table = r#"<a:p><a:r><a:t>Evidence</a:t></a:r></a:p></p:txBody></p:sp>
    <p:graphicFrame><a:graphic><a:graphicData><a:tbl>
    <a:tr>
      <a:tc><a:txBody><a:p><a:r><a:t>ID</a:t></a:r></a:p></a:txBody></a:tc>
      <a:tc><a:txBody><a:p><a:r><a:t>Note</a:t></a:r></a:p></a:txBody></a:tc>
      <a:tc><a:txBody><a:p><a:r><a:t>Status</a:t></a:r></a:p></a:txBody></a:tc>
    </a:tr>
    <a:tr>
      <a:tc><a:txBody><a:p><a:r><a:t>20</a:t></a:r></a:p></a:txBody></a:tc>
      <a:tc><a:txBody><a:p/></a:txBody></a:tc>
      <a:tc><a:txBody><a:p><a:r><a:t>50</a:t></a:r><a:r><a:t>3</a:t></a:r></a:p></a:txBody></a:tc>
    </a:tr>
    <a:tr>
      <a:tc><a:txBody><a:p><a:r><a:t>21</a:t></a:r></a:p></a:txBody></a:tc>
      <a:tc><a:txBody><a:p><a:r><a:t>Line one</a:t></a:r></a:p><a:p><a:r><a:t>Line two</a:t></a:r></a:p></a:txBody></a:tc>
      <a:tc/>
    </a:tr>
    </a:tbl></a:graphicData></a:graphic></p:graphicFrame>
    <p:sp><p:txBody><a:p><a:r><a:t>After</a:t></a:r></a:p>"#;
    presentation(r, "slides/slide7.xml", table);
    let got = run(r, &["read", "report.pptx", "--slides", "1"]);
    assert_eq!(
        got["items"][0]["value"],
        "Evidence\nID\tNote\tStatus\n20\t\t503\n21\tLine one\u{2028}Line two\t\nAfter"
    );
    let search = run(
        r,
        &[
            "search",
            "report.pptx",
            "--contains",
            "20\t\t503",
            "--locations",
        ],
    );
    assert_eq!(search["items"][0]["at"]["slide"], 1);
}

fn mcp_reads(r: &Path, calls: &[(&str, Value)]) -> Vec<Value> {
    let mut messages = String::new();
    for (id, (tool, args)) in calls.iter().enumerate() {
        let msg = json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{
            "_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}},
            "name":tool,"arguments":args}});
        messages.push_str(&format!("{msg}\n"));
    }
    let out = pipe(r, &["mcp", "--root", "."], messages.as_bytes());
    let results = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|line| {
            let v: Value = serde_json::from_str(line).unwrap();
            assert_eq!(v["result"]["isError"], false, "{v}");
            v["result"]["structuredContent"].clone()
        })
        .collect::<Vec<_>>();
    assert_eq!(results.len(), calls.len());
    results
}

#[test]
fn missing_sheet_hints_do_not_change_which_columns_fit_in_later_files() {
    let w = workspace();
    let d = w.path();
    workbook(d, "");
    for file in ["s1.xlsx", "s2.xlsx"] {
        std::fs::write(d.join(file), include_bytes!("../examples/traffic.xlsx")).unwrap();
    }
    // With the v0.9.8 batch envelope, the final worksheet fits in full.
    let out = cmd(
        d,
        &[
            "inspect",
            "data.XLSX",
            "s1.xlsx",
            "s2.xlsx",
            "--fields",
            "--sheet",
            "Requests",
            "--max-bytes",
            "864",
        ],
    )
    .output()
    .unwrap();
    let batch = decode(&out, 5);
    let items = &batch["items"];
    assert_eq!(items[0]["error"]["code"], "NOT_FOUND");
    assert_eq!(items[2]["fields"]["status"], json!(["number"]), "{batch}");
    assert_eq!(items[2]["truncated"], false);
}

#[test]
fn a_cached_sheet_validates_record_columns_only_through_the_requested_last_row() {
    let w = workspace();
    let r = w.path();
    workbook(
        r,
        &format!(r#"{DATA}<row r="100"><c r="E100" t="str"><v>note</v></c></row>"#),
    );
    let rows = json!({"resource":"data.XLSX","rows":"2-9"});
    let results = mcp_reads(
        r,
        &[
            ("io_query", rows.clone()),
            ("io_read", json!({"resource":"data.XLSX","limit":1})),
            ("io_query", rows),
        ],
    );
    assert_eq!(results[0]["items"].as_array().unwrap().len(), 2);
    assert_eq!(results[1]["state"], "more");
    assert_eq!(results[2]["items"], results[0]["items"]);
    rejected(
        r,
        &["query", "data.XLSX", "--rows", "2-100"],
        "INVALID_DATA",
    );
}

#[test]
fn selecting_cells_does_not_interpret_unrequested_values_or_poison_broader_queries() {
    let w = workspace();
    let r = w.path();
    let body = r#"<row r="1"><c r="A1" t="b"><v>bad</v></c></row>
    <row r="6"><c r="A6" t="s"><v>888</v></c><c r="B6"><v>42</v></c><c r="C6"><v>bad</v></c></row>
    <row r="7"><c r="A7" t="b"><v>bad</v></c></row>"#;
    workbook(r, body);
    let selected = run(r, &["read", "data.XLSX", "--cells", "B6"]);
    assert_eq!(
        selected["items"],
        json!([{"at":{"row":6},"value":{"B":42}}])
    );
    assert_eq!(
        run(r, &["read", "data.XLSX", "--cells", "B2:D5"])["items"],
        json!([])
    );
    rejected(
        r,
        &["read", "data.XLSX", "--cells", "A6:C6"],
        "INVALID_DATA",
    );
    rejected(r, &["read", "data.XLSX"], "INVALID_DATA");
    workbook(r, DATA);
    let results = mcp_reads(
        r,
        &[
            ("io_read", json!({"resource":"data.XLSX","cells":"D10"})),
            ("io_read", json!({"resource":"data.XLSX","cells":"B2:D2"})),
            ("io_inspect", json!({"resource":"data.XLSX","fields":true})),
            (
                "io_query",
                json!({"resource":"data.XLSX","where":["status >= 500"],"count":true}),
            ),
            ("io_read", json!({"resource":"data.XLSX","cells":"A9"})),
            (
                "io_read",
                json!({"resource":"data.XLSX","sheet":"Hidden","cells":"A1"}),
            ),
            ("io_read", json!({"resource":"data.XLSX","cells":"A1"})),
        ],
    );
    assert_eq!(results[0]["items"][0]["value"]["D"], 9007199254740993u64);
    assert_eq!(
        results[1]["items"][0]["value"],
        json!({"B":503,"C":false,"D":504})
    );
    assert_eq!(results[2]["rows"], 3);
    assert_eq!(results[3]["count"], 2);
    assert_eq!(results[4]["items"][0]["value"]["A"], "网页&X");
    assert_eq!(results[5]["items"][0]["value"]["A"], "private");
    assert_eq!(results[6]["items"][0]["value"]["A"], "service");
}

#[test]
fn worksheet_statistics_check_the_tail_and_keep_sparse_groups_and_ranges_distinct() {
    let w = workspace();
    let r = w.path();
    workbook(r, DATA);
    let rows = run(
        r,
        &["query", "data.XLSX", "--rows", "2-9", "--count-by", "ok"],
    );
    assert_eq!(rows["items"], json!([{"value":false,"count":1}]));
    assert_eq!(
        (rows["count"].as_u64(), rows["missing"].as_u64()),
        (Some(2), Some(1))
    );
    let cells = run(
        r,
        &[
            "search",
            "data.XLSX",
            "--cells",
            "A2:D9",
            "--contains",
            "api",
            "--count",
        ],
    );
    assert_eq!(cells["count"], 1);
    let mut messages = String::new();
    for (id, args) in [
        json!({"count_by":"service","limit":1}),
        json!({"count_by":"service","limit":3}),
        json!({"where":["status >= 500"],"count_by":"service"}),
        json!({"where":["status = 200"],"count":true}),
        json!({"where":["status = 500"],"count":true}),
        json!({"where":["status = 500"],"count":true,"max_scan_bytes":1}),
    ]
    .into_iter()
    .enumerate()
    {
        let mut args = args;
        args["resource"] = "data.XLSX".into();
        let msg = json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{
           "_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}},
           "name":"io_query","arguments":args}});
        messages.push_str(&format!("{msg}\n"));
    }
    let out = pipe(r, &["mcp", "--root", "."], messages.as_bytes());
    let reply = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|s| {
            let v: Value = serde_json::from_str(s).unwrap();
            v["result"]["structuredContent"].clone()
        })
        .collect::<Vec<_>>();
    assert_eq!(reply[0]["other"], 1);
    assert_eq!(reply[1]["other"], 0);
    assert_eq!(reply[1]["items"].as_array().unwrap().len(), 2);
    assert_eq!(reply[2]["count"], 2);
    assert_eq!(reply[3]["count"], 1);
    assert_eq!(reply[4]["count"], 0);
    assert_eq!(reply[5]["exact"], false);
    workbook(
        r,
        &format!(r#"{DATA}<row r="20"><c r="E20"><v>77</v></c></row>"#),
    );
    rejected(r, &["query", "data.XLSX", "--count"], "INVALID_DATA");
    workbook(r, r#"<row r="1"><c t="str"><v>id</v></c></row>"#);
    assert_eq!(run(r, &["query", "data.XLSX", "--count"])["count"], 0);
    rejected(
        r,
        &["query", "data.XLSX", "--count-by", "missing"],
        "INVALID_ARGUMENT",
    );
}

#[test]
fn a_first_worksheet_match_stops_at_the_selected_row_but_full_scans_check_the_tail() {
    let w = workspace();
    let root = w.path();
    workbook(
        root,
        &format!(r#"{DATA}<row r="11"><c r="B11" t="b"><v>bad</v></c></row>"#),
    );
    let response = run(
        root,
        &[
            "query",
            "data.XLSX",
            "--where",
            "status >= 500",
            "--first",
            "--select",
            "service,status",
        ],
    );
    assert_eq!(response["first"], true);
    assert_eq!(response["state"], "done");
    assert_eq!(
        response["items"],
        json!([{"at":{"row":2},"value":{"service":"api","status":503}}])
    );
    let position = run(
        root,
        &[
            "search",
            "data.XLSX",
            "--contains",
            "api",
            "--first",
            "--locations",
            "--cells",
            "A3:A11",
        ],
    );
    assert_eq!(position["items"], json!([{"at":{"row":10}}]));
    let selected = run(
        root,
        &["query", "data.XLSX", "--rows", "2-9", "--select", "service"],
    );
    assert_eq!(selected["items"].as_array().unwrap().len(), 2);
    let grouped = run(
        root,
        &[
            "query",
            "data.XLSX",
            "--rows",
            "2-9",
            "--count-by",
            "service",
        ],
    );
    assert_eq!(grouped["count"], 2);
    assert_eq!(grouped["exact"], true);
    for args in [
        vec!["query", "data.XLSX", "--where", "status >= 500", "--count"],
        vec!["query", "data.XLSX", "--where", "status = 418", "--first"],
        vec!["search", "data.XLSX", "--contains", "missing", "--first"],
        vec!["inspect", "data.XLSX", "--fields"],
    ] {
        rejected(root, &args, "INVALID_DATA");
    }
    // A failed parse before the first match must not be hidden either.
    workbook(
        root,
        &format!(r#"<row r="1"><c t="b"><v>bad</v></c></row>{DATA}"#),
    );
    rejected(
        root,
        &["search", "data.XLSX", "--contains", "api", "--first"],
        "INVALID_DATA",
    );
}

#[test]
fn resuming_a_fragment_of_the_first_match_still_stops_on_that_row() {
    let w = workspace();
    let r = w.path();
    let text = "日志".repeat(300);
    workbook(
        r,
        &format!(
            r#"
        <row r="1"><c r="A1" t="str"><v>msg</v></c></row>
        <row r="2"><c r="A2" t="str"><v>skip</v></c></row>
        <row r="9"><c r="A9" t="str"><v>{text}</v></c></row>
        <row r="10"><c r="A10" t="b"><v>bad</v></c></row>"#
        ),
    );
    let args = ["search", "data.XLSX", "-e", "日志", "--first", "--compact"];
    let first = run(r, &[&args[..], &["--max-bytes", "620"]].concat());
    assert_eq!(first["state"], "more");
    let token = first["next"].as_str().unwrap();
    let last = run(r, &[&args[..], &["--cursor", token]].concat());
    assert_eq!(last["state"], "done");
    let mut bytes = first["fragment"]["text"].as_str().unwrap().to_owned();
    assert_eq!(last["fragment"]["offset"], bytes.len());
    bytes.push_str(last["fragment"]["text"].as_str().unwrap());
    let item: Value = serde_json::from_str(&bytes).unwrap();
    assert_eq!(item, json!({"at":{"row":9},"value":{"A":text}}));
    rejected(
        r,
        &["search", "data.XLSX", "-e", "日志", "--count"],
        "INVALID_DATA",
    );
}

#[test]
fn worksheet_first_preserves_projection_formulas_and_no_match_across_cli_and_mcp() {
    let w = workspace();
    let root = w.path();
    workbook(root, DATA);
    let doc = run(
        root,
        &["search", "data.XLSX", "--contains", "504", "--first"],
    );
    assert_eq!(doc["items"][0]["formulas"]["D"], "B2+1");
    let none = run(
        root,
        &["query", "data.XLSX", "--where", "status = 404", "--first"],
    );
    assert_eq!(none["items"], json!([]));
    let expected = run(
        root,
        &[
            "query",
            "data.XLSX",
            "--where",
            "service = api",
            "--first",
            "--rows",
            "3-10",
            "--select",
            "cost",
        ],
    );
    assert_eq!(
        expected["items"],
        json!([{"at":{"row":10},"value":{"cost":9007199254740993u64}}])
    );
    let mut msgs = String::new();
    for (id, extra) in [
        json!({"count":true}),
        json!({"first":true,"where":["service = api"],"rows":"3-10","select":["cost"]}),
        json!({"first":true,"where":["status = 404"]}),
        json!({"count":true}),
    ]
    .into_iter()
    .enumerate()
    {
        let mut args = extra;
        args["resource"] = "data.XLSX".into();
        let msg = json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{
            "_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}},
            "name":"io_query","arguments":args}});
        msgs.push_str(&format!("{msg}\n"));
    }
    let out = pipe(root, &["mcp", "--root", "."], msgs.as_bytes());
    let replies = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|s| {
            let v: Value = serde_json::from_str(s).unwrap();
            v["result"]["structuredContent"].clone()
        })
        .collect::<Vec<_>>();
    assert_eq!(replies[0]["count"], 3);
    assert_eq!(replies[1], expected);
    assert_eq!(replies[2], none);
    assert_eq!(replies[3], replies[0]);
}

#[test]
fn slides_read_math_and_only_one_alternate_content_branch() {
    let w = workspace();
    let d = w.path();
    let wrapped = r#"<mc:AlternateContent xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"
        xmlns:a14="http://schemas.microsoft.com/office/drawing/2010/main"
        xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math"><mc:Choice Requires="a14">
        <a:p><a:r><a:t>Result = </a:t></a:r><a14:m><m:oMath><m:r><m:t>37.5±0.08</m:t></m:r></m:oMath></a14:m>
        <a:r><a:t> mg/L</a:t></a:r></a:p>
        <a:p><a14:m><m:oMath><m:f><m:num><m:r><m:t>1</m:t></m:r></m:num><m:den><m:r><m:t>2</m:t></m:r></m:den></m:f></m:oMath></a14:m></a:p>
        </mc:Choice><mc:Fallback><a:p><a:r><a:t>fallback-image</a:t></a:r></a:p></mc:Fallback></mc:AlternateContent>"#;
    presentation(d, "slides/slide7.xml", wrapped);
    let r = run(d, &["read", "report.pptx"]);
    assert_eq!(r["items"][0]["value"], "Result = 37.5±0.08 mg/L\n(1)/(2)");
    assert_eq!(r["items"][0]["hidden"], true);
    let v = run(
        d,
        &["search", "report.pptx", "--contains", "37.5", "--count"],
    );
    assert_eq!(v["count"], 1);
    assert_eq!(v["exact"], true);
}

#[test]
fn slides_unsupported_math_is_located_even_on_search_miss() {
    let w = workspace();
    let d = w.path();
    presentation(
        d,
        "slides/slide7.xml",
        r#"<a:p xmlns:eq="http://purl.oclc.org/ooxml/officeDocument/math"><a:r><a:t>12</a:t></a:r>
        <eq:oMath><eq:rad><eq:r><eq:t>25</eq:t></eq:r></eq:rad></eq:oMath><a:r><a:t>34</a:t></a:r></a:p>"#,
    );
    let r = run(d, &["read", "report.pptx"]);
    assert_eq!(r["items"][0]["value"], "12\u{fffc}34");
    assert_eq!(r["items"][0]["math_omitted"], true);
    let info = json!({"total":1,"slides":[1]});
    assert_eq!(r["math_omissions"], info);
    let v = decode(
        &pipe(
            d,
            &["search", "report.pptx", "--contains", "1234", "--count"],
            b"",
        ),
        5,
    );
    assert_eq!(v["count"], 0);
    assert_eq!(v["exact"], false);
    assert_eq!(v["math_omissions"], info);
    let check = json!({"steps":[{"id":"test","op":"search","resource":"report.pptx",
        "contains":"1234","count":true,"expect_count":0}]});
    let err = decode(
        &pipe(d, &["pipeline", "--stdin"], check.to_string().as_bytes()),
        5,
    );
    assert_eq!(err["error"]["code"], "INCOMPLETE_EXTRACTION");
    assert_eq!(err["failed"], "test");
    let miss = run(d, &["search", "report.pptx", "--contains", "missing"]);
    assert_eq!(miss["math_omissions"], info);
    assert!(run(d, &["read", "report.pptx", "--slides", "2"])
        .get("math_omissions")
        .is_none());
}

#[test]
fn worksheet_integers_with_padding_keep_sign_and_full_precision() {
    let d = workspace();
    let p = d.path();
    workbook(
        p,
        r#"<row><c t="str"><v>k</v></c><c t="str"><v>literal</v></c></row>
        <row><c t="n"><v>00503</v></c><c t="str"><v>00503</v></c></row>
        <row><c><v>+503</v></c></row><row><c><v>-00503</v></c></row>
        <row><c><v> +00018446744073709551617 </v></c></row>
        <row><c><v>-00018446744073709551617</v></c></row>
        <row><c><v>-000</v></c></row><row><c><v>+0</v></c></row>"#,
    );
    let r = run(p, &["read", "data.XLSX"]);
    assert_eq!(r["items"][1]["value"]["B"], "00503");
    let expected = [
        "503",
        "503",
        "-503",
        "18446744073709551617",
        "-18446744073709551617",
        "0",
        "0",
    ];
    for (i, val) in expected.iter().enumerate() {
        assert_eq!(&r["items"][i + 1]["value"]["A"].to_string(), val);
    }
    assert_eq!(
        run(p, &["query", "data.XLSX", "--where", "k>=503", "--count"])["count"],
        3
    );
    for token in ["+", "-", "+-503", "--503", "0-1", "0xA", "5e-400"] {
        workbook(p, &format!("<row><c><v>{token}</v></c></row>"));
        let v = decode(&pipe(p, &["read", "data.XLSX"], b""), 3);
        assert_eq!(v["error"]["code"], "INVALID_DATA", "{token} {v}");
    }
}

#[test]
fn worksheet_decimal_round_trips_do_not_change_json_or_integer_precision() {
    let w = workspace();
    let d = w.path();
    workbook(
        d,
        r#"<row><c t="str"><v>rate</v></c><c t="str"><v>raw</v></c><c t="str"><v>big</v></c></row>
        <row><c><v>0.05</v></c><c t="str"><v>0.07000000000000001</v></c><c><v>9007199254740993</v></c></row>
        <row><c><v>0.07000000000000001</v></c></row>
        <row><c><v>7.0000000000000007E-2</v></c></row>
        <row><c><f>11/10</f><v>1.1000000000000001</v></c></row>
        <row><c><v>0.28999999999999998</v></c></row>"#,
    );
    let v = run(d, &["read", "data.XLSX"]);
    let rows = v["items"].as_array().unwrap();
    assert_eq!(rows[1]["value"]["B"], "0.07000000000000001");
    assert_eq!(rows[1]["value"]["C"], 9007199254740993u64);
    assert_eq!(rows[2]["value"]["A"].to_string(), "0.07");
    assert_eq!(rows[3]["value"]["A"].to_string(), "0.07");
    assert_eq!(rows[4]["value"]["A"].to_string(), "1.1");
    assert_eq!(rows[5]["value"]["A"].to_string(), "0.29");
    for (expr, n) in [
        ("rate = 0.07", 2),
        ("rate <= 0.07", 3),
        ("rate > 0.07", 2),
        ("rate = 1.1", 1),
    ] {
        let c = run(d, &["query", "data.XLSX", "--where", expr, "--count"]);
        assert_eq!(c["count"], n, "{expr} {c}");
    }
    assert_eq!(
        run(d, &["search", "data.XLSX", "--contains", "0.07", "--count"])["count"],
        3
    );
    let j = decode(
        &pipe(
            d,
            &[
                "query",
                "-",
                "--as",
                "jsonl",
                "--where",
                "rate = 0.07",
                "--count",
            ],
            b"{\"rate\":0.07000000000000001}\n",
        ),
        0,
    );
    assert_eq!(j["count"], 0);
}

#[test]
fn chart_sheets_are_listed_but_default_data_uses_first_visible_worksheet() {
    let w = workspace();
    let d = w.path();
    let book = format!(
        r#"<workbook xmlns="{S}" xmlns:r="{R}"><sheets>
      <sheet name="Chart1" r:id="chart" sheetId="4"/><sheet name="Data" r:id="data" sheetId="5"/></sheets></workbook>"#
    );
    let links = format!(
        r#"<Relationships xmlns="{PKG}"><Relationship Type="{R}/chartsheet" Id="chart" Target="chartsheets/view.xml"/>
      <Relationship Type="{R}/worksheet" Id="data" Target="worksheets/sheet1.xml"/></Relationships>"#
    );
    let data = format!(
        r#"<worksheet xmlns="{S}"><sheetData><row><c t="str"><v>sales</v></c></row><row><c><v>10</v></c></row><row><c><v>20</v></c></row></sheetData></worksheet>"#
    );
    let chart = format!(r#"<chartsheet xmlns="{S}"/>"#);
    parts(
        &d.join("sales.xlsx"),
        &[
            ("xl/workbook.xml", &book),
            ("xl/_rels/workbook.xml.rels", &links),
            ("xl/worksheets/sheet1.xml", &data),
            ("xl/chartsheets/view.xml", &chart),
        ],
    );
    let list = run(d, &["read", "sales.xlsx", "--view", "sheets"]);
    assert_eq!(list["sheet_count"], 2);
    assert_eq!(list["items"][0]["kind"], "chartsheet");
    assert_eq!(list["items"][0]["value"], "Chart1");
    let v = run(d, &["read", "sales.xlsx"]);
    assert_eq!(v["sheet"], "Data");
    assert_eq!(v["items"][1]["value"]["A"], 10);
    assert_eq!(
        run(d, &["query", "sales.xlsx", "--sheet", "Data", "--count"])["count"],
        2
    );
    assert_eq!(
        run(d, &["inspect", "sales.xlsx", "--fields"])["fields"]["sales"],
        json!(["number"])
    );
    rejected(
        d,
        &["read", "sales.xlsx", "--sheet", "Chart1"],
        "UNSUPPORTED",
    );
    let request = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{
        "_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}},
        "name":"io_query","arguments":{"resource":"sales.xlsx","sheet":"Chart1","count":true}}});
    let reply = pipe(
        d,
        &["mcp", "--root", ".", "--tools", "query"],
        format!("{request}\n").as_bytes(),
    );
    let frame: Value = serde_json::from_slice(&reply.stdout).unwrap();
    let message = frame["result"]["structuredContent"]["error"]["message"]
        .as_str()
        .unwrap();
    assert!(
        message.contains("worksheet")
            && !message.contains("--view")
            && !message.contains("io_read"),
        "{message}"
    );
}

#[test]
fn shared_excel_formulas_follow_ranges_even_outside_a_cell_slice() {
    let w = workspace();
    let d = w.path();
    workbook(
        d,
        r#"<row r="2"><c r="B2"><f>A2*2</f><v>10</v></c></row>
    <row r="3"><c r="B3"><f t="shared" ref="B3:B5" si="0">A3*2</f><v>12</v></c></row>
    <row r="4"><c r="B4"><f t="shared" si="0"/><v>14</v></c></row>
    <row r="5"><c r="B5"><f t="shared" si="0"/><v>16</v></c></row>
    <row r="6"><c r="B6"><f t="shared" si="1" ref="B6:C7">SUM($A6:B$7,'A1''s sheet'!B6,$A$1,LOG10(A6),Table1[A1],"A6",A:B,6:7)</f><v>1</v></c></row>
    <row r="7"><c r="C7"><f t="shared" si="1"/><v>2</v></c></row>"#,
    );
    let doc = run(d, &["read", "data.XLSX"]);
    for i in 0..4 {
        assert_eq!(doc["items"][i]["formulas"]["B"], format!("A{}*2", i + 2));
    }
    let one = run(d, &["read", "data.XLSX", "--cells", "B5"]);
    assert_eq!(one["items"][0]["formulas"]["B"], "A5*2");
    let xy = run(d, &["read", "data.XLSX", "--cells", "C7"]);
    assert_eq!(
        xy["items"][0]["formulas"]["C"],
        r#"SUM($A7:C$7,'A1''s sheet'!C7,$A$1,LOG10(B7),Table1[A1],"A6",B:C,7:8)"#
    );
    assert_eq!(xy["items"][0]["value"]["C"], 2);
}

#[test]
fn shared_excel_ranges_distinguish_qualified_endpoints_from_sheet_spans() {
    let w = workspace();
    let d = w.path();
    workbook(
        d,
        r#"<row r="2"><c r="D2"><f t="shared" ref="D2:E3" si="0">SUM(Data!A2:Data!B2,Q1!$A2:Q1!B$2,Q1:Q3!A2,'Q1'!A2:'Q1'!B2,Data!A:Data!B,Data!2:Data!3,Data!A2:Data!B2+Data!ID)</f><v>7</v></c></row>
        <row r="3"><c r="E3"><f t="shared" si="0"/><v>15</v></c></row>"#,
    );
    let got = run(d, &["read", "data.XLSX", "--cells", "E3"]);
    assert_eq!(got["items"][0]["formulas"]["E"],
        "SUM(Data!B3:Data!C3,Q1!$A3:Q1!C$2,Q1:Q3!B3,'Q1'!B3:'Q1'!C3,Data!B:Data!C,Data!3:Data!4,Data!B3:Data!C3+Data!ID)");
    assert_eq!(got["items"][0]["value"]["E"], 15);
}

#[test]
fn shared_excel_ranges_do_not_translate_defined_names_next_to_a_colon() {
    let w = workspace();
    let d = w.path();
    workbook(
        d,
        r#"<row r="2"><c r="D2"><f t="shared" ref="D2:E3" si="0">SUM(ID:Price,Price:ID,ID:INDEX(A:A,2),Tax:A2,A2:Tax,Data!ID:Data!Price,A: B,A :B,1: 1,A1: B2,$A:C,1:$3)</f></c></row>
        <row r="3"><c r="E3"><f t="shared" si="0"/><v>8</v></c></row>"#,
    );
    let row = run(d, &["read", "data.XLSX", "--cells", "E3"]);
    assert_eq!(row["items"][0]["formulas"]["E"],
        "SUM(ID:Price,Price:ID,ID:INDEX(B:B,2),Tax:B3,B3:Tax,Data!ID:Data!Price,A: B,A :B,1: 1,B2: C3,$A:D,2:$3)");
    assert_eq!(row["items"][0]["value"]["E"], 8);
}

#[test]
fn shared_excel_ranges_allow_external_and_quoted_sheet_qualifiers() {
    let w = workspace();
    let d = w.path();
    workbook(
        d,
        r#"<row r="2"><c r="D2"><f t="shared" ref="D2:E3" si="0">SUM([1]Data!C:[1]Data!F,[1]Data!$5:[1]Data!6,'A''B'!C:'A''B'!F)</f></c></row>
        <row r="3"><c r="E3"><f t="shared" si="0"/></c></row>"#,
    );
    let got = run(d, &["read", "data.XLSX", "--cells", "E3"]);
    assert_eq!(
        got["items"][0]["formulas"]["E"],
        "SUM([1]Data!D:[1]Data!G,[1]Data!$5:[1]Data!7,'A''B'!D:'A''B'!G)"
    );
}

#[test]
fn shared_excel_formulas_use_the_actual_master_and_leave_holes_alone() {
    let w = workspace();
    let d = w.path();
    workbook(
        d,
        r#"<row r="2"><c r="B2"><f>A2*2</f><v>10</v></c></row>
        <row r="3"><c r="B3"><f t="shared" ref="B2:B5" si="0">A3*2</f><v>12</v></c><c r="D3" t="str"><v>Note</v></c></row>
        <row r="4"><c r="B4"><f t="shared" si="0"/><v>14</v></c><c r="D4"><f t="shared" ref="D3:D6" si="1">B4+C4</f><v>7</v></c></row>
        <row r="5"><c r="B5"><f t="shared" si="0"/><v>16</v></c></row>
        <row r="6"><c r="D6"><f t="shared" si="1"/><v>11</v></c></row>"#,
    );
    let doc = run(d, &["read", "data.XLSX"]);
    for (i, formula) in ["A2*2", "A3*2", "A4*2", "A5*2"].iter().enumerate() {
        assert_eq!(doc["items"][i]["formulas"]["B"], *formula);
    }
    assert_eq!(doc["items"][1]["value"]["D"], "Note");
    assert!(doc["items"][1]["formulas"].get("D").is_none());
    assert_eq!(doc["items"][4]["formulas"]["D"], "B6+C6");
    let one = run(d, &["read", "data.XLSX", "--cells", "B5"]);
    assert_eq!(one["items"][0]["formulas"], json!({"B":"A5*2"}));
    assert_eq!(one["items"][0]["value"], json!({"B":16}));
}

#[test]
fn shared_excel_formulas_can_move_left_of_a_master_outside_the_slice() {
    let w = workspace();
    let d = w.path();
    workbook(
        d,
        r#"<row r="1"><c r="G1"><f t="shared" ref="F1:G10" si="0">SUM(D1,$E1,F$7,$B$2,'Q1'!D1,B:C,1:2,"D1",Table1[D1],A1)</f><v>10</v></c></row>
        <row r="2"><c r="F2"><f t="shared" si="0"/><v>21</v></c></row>"#,
    );
    let one = run(d, &["read", "data.XLSX", "--cells", "F2"]);
    assert_eq!(
        one["items"][0]["formulas"]["F"],
        r#"SUM(C2,$E2,E$7,$B$2,'Q1'!C2,A:B,2:3,"D1",Table1[D1],#REF!)"#
    );
    assert_eq!(one["items"][0]["value"], json!({"F":21}));
    let full = run(d, &["read", "data.XLSX"]);
    assert_eq!(one["items"][0], full["items"][1]);
}

#[test]
fn shared_excel_followers_can_precede_the_master_in_sheet_order() {
    let w = workspace();
    let d = w.path();
    workbook(
        d,
        r#"<row r="1"><c r="B1"><f t="shared" ref="B1:B3" si="1">A1+1</f><v>5</v></c><c r="F1"><f t="shared" si="3"/><v>7</v></c></row>
        <row r="2"><c r="F2"><f t="shared" si="3"/><v>10</v></c><c r="G2"><f t="shared" ref="F1:G10" si="3">D2+$E2+F$7+$B$2+$D1</f><v>11</v></c></row>
        <row r="3"><c r="B3"><f t="shared" si="1"/><v>8</v></c><c r="F3"><f t="shared" si="3"/><v>12</v></c></row>"#,
    );
    let first = run(d, &["read", "data.XLSX", "--cells", "F1"]);
    assert_eq!(first["items"][0]["formulas"]["F"], "C1+$E1+E$7+$B$2+#REF!");
    let all = run(d, &["read", "data.XLSX"]);
    assert_eq!(first["items"][0]["value"], json!({"F":7}));
    assert_eq!(
        all["items"][0]["formulas"]["F"],
        first["items"][0]["formulas"]["F"]
    );
    assert_eq!(all["items"][2]["formulas"]["B"], "A3+1");
    assert_eq!(all["items"][1]["formulas"]["F"], "C2+$E2+E$7+$B$2+$D1");
    assert_eq!(all["items"][2]["formulas"]["F"], "C3+$E3+E$7+$B$2+$D2");
}

#[test]
fn shared_excel_formulas_reject_missing_duplicate_and_out_of_range_cells() {
    let w = workspace();
    for cells in [
        r#"<c r="B1"><f t="shared" si="0"/></c>"#,
        r#"<c r="B1"><f t="shared" si="0" ref="C1:D1">A1</f></c>"#,
        r#"<c r="B1"><f t="shared" si="0" ref="A1:B1">A1</f></c><c r="C1"><f t="shared" si="0"/></c>"#,
        r#"<c r="A1"><f t="shared" si="0"/></c><c r="B1"><f t="shared" si="0" ref="B1:C1">A1</f></c>"#,
        r#"<c r="A1"><f t="shared" si="0"/></c><c r="B1"><f t="shared" si="0" ref="A1:C1">A1</f></c><c r="C1"><f t="shared" si="0" ref="A1:C1">B1</f></c>"#,
    ] {
        workbook(w.path(), &format!("<row>{cells}</row>"));
        rejected(w.path(), &["read", "data.XLSX"], "INVALID_DATA");
    }
}

#[test]
fn quoted_sheet_and_absolute_cell_ranges_round_trip_with_separate_selectors() {
    let w = workspace();
    let d = w.path();
    workbook(d, DATA);
    let want = run(
        d,
        &[
            "read",
            "data.XLSX",
            "--sheet",
            "流量 & API",
            "--cells",
            "B2:D9",
            "--limit",
            "1",
        ],
    );
    for cells in ["'流量 & API'!$B$2:$D$9", "流量 & API!B$2:$D9"] {
        let got = run(d, &["read", "data.XLSX", "--cells", cells, "--limit", "1"]);
        assert_eq!(got, want);
    }
    let next = run(
        d,
        &[
            "read",
            "data.XLSX",
            "--cells",
            "'流量 & API'!B2:D9",
            "--cursor",
            want["next"].as_str().unwrap(),
        ],
    );
    assert_eq!(next["items"][0]["at"]["row"], 9);
    let hit = run(
        d,
        &[
            "search",
            "data.XLSX",
            "-e",
            "503",
            "--cells",
            "'流量 & API'!B2",
        ],
    );
    assert_eq!(hit["items"][0]["at"]["row"], 2);
    let same = run(
        d,
        &[
            "read",
            "data.XLSX",
            "--sheet",
            "流量 & API",
            "--cells",
            "'流量 & API'!$B2",
        ],
    );
    assert_eq!(same["items"][0]["value"]["B"], 503);
    let relative = run(d, &["read", "data.XLSX", "--cells", "$B$2"]);
    assert_eq!(relative["items"], same["items"]);
}

#[test]
fn sheet_qualifiers_preserve_literal_apostrophes_and_embedded_exclamations() {
    let w = workspace();
    let d = w.path();
    let book = format!(
        r#"<workbook xmlns="{S}" xmlns:r="{R}"><sheets><sheet name="O'Brien! Q1" sheetId="1" r:id="v"/></sheets></workbook>"#
    );
    let rels = format!(
        r#"<Relationships xmlns="{PKG}"><Relationship Id="v" Type="{R}/worksheet" Target="worksheets/main.xml"/></Relationships>"#
    );
    let data = format!(
        r#"<worksheet xmlns="{S}"><sheetData><row r="3"><c r="D3"><v>42</v></c></row></sheetData></worksheet>"#
    );
    parts(
        &d.join("test.xlsx"),
        &[
            ("xl/workbook.xml", &book),
            ("xl/_rels/workbook.xml.rels", &rels),
            ("xl/worksheets/main.xml", &data),
        ],
    );
    let got = run(d, &["read", "test.xlsx", "--cells", "'O''Brien! Q1'!D3"]);
    assert_eq!(got["sheet"], "O'Brien! Q1");
    assert_eq!(got["items"][0]["value"]["D"], 42);
}

#[test]
fn sheet_qualifiers_never_override_an_explicit_sheet_or_change_edit_targets() {
    let w = workspace();
    let d = w.path();
    workbook(d, DATA);
    let original = std::fs::read(d.join("data.XLSX")).unwrap();
    for spec in [
        "!A1",
        "''!A1",
        "'Hidden!A1",
        "'Hi'den'!A1",
        "Hidden!A1!B2",
        "[book.xlsx]Hidden!A1",
        "'A:B'!C22",
        "Hidden!A1:D1:B2",
        "$A$$1",
        "A$1$2",
        "A$B1",
        "$A$BC2",
        "A$1:C$D5",
        "'流量 & API'!A$B2",
        "$$A1",
        "$A$0",
        "$XFE1",
        "A1:A$",
        "Hidden!A1:Hidden!A2",
    ] {
        rejected(
            d,
            &["read", "data.XLSX", "--cells", spec],
            "INVALID_ARGUMENT",
        );
    }
    let clash = decode(
        &cmd(
            d,
            &[
                "read",
                "data.XLSX",
                "--sheet",
                "流量 & API",
                "--cells",
                "Hidden!A1",
            ],
        )
        .output()
        .unwrap(),
        2,
    );
    assert_eq!(clash["error"]["code"], "INVALID_ARGUMENT");
    let msg = clash["error"]["message"].as_str().unwrap();
    assert!(
        msg.contains("sheet") && !msg.contains("Hidden") && !msg.contains("private"),
        "{msg}"
    );
    assert_eq!(std::fs::read(d.join("data.XLSX")).unwrap(), original);
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/traffic.xlsx");
    let original = std::fs::read(sample).unwrap();
    std::fs::write(d.join("edit.xlsx"), &original).unwrap();
    for spec in ["Requests!C22", "$C$22"] {
        let reply = decode(
            &cmd(
                d,
                &[
                    "edit",
                    "edit.xlsx",
                    "--cells",
                    spec,
                    "--text",
                    "mutate",
                    "--dry-run",
                ],
            )
            .output()
            .unwrap(),
            2,
        );
        let message = reply["error"]["message"].as_str().unwrap();
        assert!(
            message.contains("--cells") && message.contains("--sheet") && !message.contains(spec),
            "{message}"
        );
    }
    let batch = br#"[{"sheet":"Requests","cells":"C22","json":"200"},{"cells":"Services!A1","text":"mutate"}]"#;
    let err = decode(
        &pipe(
            d,
            &["edit", "edit.xlsx", "--edits", "-", "--dry-run"],
            batch,
        ),
        2,
    );
    let msg = err["error"]["message"].as_str().unwrap();
    assert!(
        msg.contains("sheet") && msg.contains("cells") && !msg.contains("--"),
        "{msg}"
    );
    assert_eq!(std::fs::read(d.join("edit.xlsx")).unwrap(), original);
}

#[test]
fn misspelled_explicit_sheet_name_never_suggests_removing_a_nonexistent_prefix() {
    let w = workspace();
    let d = w.path();
    workbook(d, DATA);
    for verb in ["read", "search"] {
        let mut args = vec![
            verb,
            "data.XLSX",
            "--sheet",
            "Wrong",
            "--cells",
            "C3",
            "--max-bytes",
            "200",
        ];
        if verb == "search" {
            args.extend(["--contains", "x"]);
        }
        let bad = decode(&cmd(d, &args).output().unwrap(), 3);
        let msg = bad["error"]["message"].as_str().unwrap();
        assert!(
            msg.contains("--view sheets") && !msg.contains("remove"),
            "{bad}"
        );
    }
}
