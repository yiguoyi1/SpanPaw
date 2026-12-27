//! New PDF pages use real text operators, not a raster image or overlay.
//! For East Asian lines use the registered horizontal UniGB character map.
use super::{bad, into_pdf};
use crate::error::{Fault, Result};
use lopdf::{
    content::{Content, Operation},
    dictionary, Dictionary, Document, Object, ObjectId, Stream,
};
use std::fmt::Write;

fn cmap() -> Vec<u8> {
    let mut text=String::from("/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName /SpanPaw-UCS def\n/CMapType 2 def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n");
    let blocks = (0u8..=0xff)
        .filter(|c| matches!(c,0..=4|0x20..=0x9f|0xf9..=0xfa|0xff))
        .collect::<Vec<_>>();
    for group in blocks.chunks(100) {
        writeln!(&mut text, "{} beginbfrange", group.len()).unwrap();
        for block in group {
            writeln!(&mut text, "<{block:02X}00> <{block:02X}FF> <{block:02X}00>").unwrap();
        }
        text.push_str("endbfrange\n");
    }
    text.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
    text.into_bytes()
}
fn chinese_font(doc: &mut Document) -> ObjectId {
    let desc = doc.add_object(dictionary! {
        "Type"=>"FontDescriptor","FontName"=>"STSong-Light","Flags"=>6,
        "FontBBox"=>vec![(-25).into(),(-254).into(),1000.into(),880.into()],
        "Ascent"=>880,"Descent"=>-120,"CapHeight"=>700,"StemV"=>58,"ItalicAngle"=>0
    });
    let cid=doc.add_object(dictionary!{
        "Type"=>"Font","Subtype"=>"CIDFontType0","BaseFont"=>"STSong-Light",
        "CIDSystemInfo"=>dictionary!{"Registry"=>Object::string_literal("Adobe"),"Ordering"=>Object::string_literal("GB1"),"Supplement"=>4},
        "FontDescriptor"=>desc,"DW"=>1000,"W"=>vec![1.into(),95.into(),500.into()]
    });
    let mapping = doc.add_object(Stream::new(Dictionary::new(), cmap()));
    doc.add_object(dictionary! {
        "Type"=>"Font","Subtype"=>"Type0","BaseFont"=>"STSong-Light","Encoding"=>"UniGB-UCS2-H",
        "DescendantFonts"=>vec![cid.into()],"ToUnicode"=>mapping
    })
}
pub(super) fn gb_bytes(text: &str) -> Option<Vec<u8>> {
    if text.chars().any(|c|!matches!(c,' '..='~'|'\u{b0}'|'\u{b1}'|'\u{b7}'|'\u{391}'..='\u{3a1}'|'\u{3a3}'..='\u{3c9}'|'\u{2013}'..='\u{2016}'|'\u{2018}'..='\u{201d}'|'\u{2026}'|'\u{2103}'|'\u{3000}'..='\u{303f}'|'\u{4e00}'..='\u{9fa5}'|'\u{ff01}'..='\u{ff5e}')){
        return None;
    }
    Some(text.encode_utf16().flat_map(u16::to_be_bytes).collect())
}

const LINES: usize = 39;
const FONT_SIZE: u32 = 12;
// Use 480 points of a 595-point page, measured in thousandths of an em.
const LINE_WIDTH: u32 = 480_000 / FONT_SIZE;
fn lines(body: &str) -> Result<Vec<Vec<String>>> {
    let mut pages = Vec::new();
    for section in body.split('\u{c}') {
        let mut page = Vec::new();
        for paragraph in section.split('\n') {
            let mut line = String::new();
            let mut units = 0;
            for ch in paragraph.chars() {
                if ch.is_control() {
                    return Err(Fault::unsupported("Remove unsupported control characters from the PDF input. Tabs, line breaks and form feeds are allowed."));
                }
                // Font selection happens after wrapping. Keep the previous
                // minimum advance for ASCII (also covers 500-unit CID Latin)
                // and allow a full em for non-ASCII in either supported face.
                let width = match ch {
                    ' '..='~' => u32::from(super::pdf::HELVETICA[ch as usize - 32]).max(600),
                    _ => 1000,
                };
                if units + width > LINE_WIDTH {
                    page.push(std::mem::take(&mut line));
                    units = 0;
                }
                if page.len() == LINES {
                    pages.push(std::mem::take(&mut page));
                }
                if pages.len() >= 1000 {
                    return Err(Fault::limit("Write at most 1000 new PDF pages."));
                }
                line.push(ch);
                units += width;
            }
            if page.len() == LINES {
                pages.push(std::mem::take(&mut page));
            }
            page.push(line);
            if pages.len() >= 1000 {
                return Err(Fault::limit("Write at most 1000 new PDF pages."));
            }
        }
        pages.push(page);
    }
    Ok(pages)
}
fn page_text(page: &[String], number: usize, latin: &lopdf::Encoding<'_>) -> Result<Vec<u8>> {
    let mut operations = Vec::new();
    operations.push(Operation::new("BT", vec![]));
    for (i, line) in page.iter().enumerate() {
        if line.is_empty() {
            continue;
        }
        let candidate = Document::encode_text(latin, line);
        let (name, bytes) = if Document::decode_text(latin, &candidate).is_ok_and(|s| s == *line) {
            ("F1", candidate)
        } else {
            let bytes = gb_bytes(line).ok_or_else(|| Fault::unsupported(format!(
                "No built-in PDF font can encode page {number}, line {} after wrapping. Simplify that line or write a DOCX file.",
                i + 1
            )))?;
            ("F2", bytes)
        };
        operations.push(Operation::new(
            "Tf",
            vec![Object::Name(name.as_bytes().to_vec()), FONT_SIZE.into()],
        ));
        operations.push(Operation::new(
            "Tm",
            vec![
                1.into(),
                0.into(),
                0.into(),
                1.into(),
                52.into(),
                (780 - i as i32 * 19).into(),
            ],
        ));
        operations.push(Operation::new(
            "Tj",
            vec![Object::String(bytes, lopdf::StringFormat::Hexadecimal)],
        ));
        operations.push(Operation::new("T*", vec![]));
    }
    operations.push(Operation::new("ET", vec![]));
    Content { operations }.encode().map_err(into_pdf)
}
pub(super) fn add(doc: &mut Document, count: usize, body: &str) -> Result<Vec<(ObjectId, String)>> {
    let body = body
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace('\t', "    ");
    if body.len() > crate::source::MAX_DOCUMENT {
        return Err(Fault::limit("PDF input exceeds 32 MiB."));
    }
    let pages = lines(&body)?;
    if count + pages.len() > 10_000 {
        return Err(Fault::limit("PDF exceeds 10000 pages."));
    }
    let (root, mut kids, inherited_crop) = if count == 0 {
        let root = doc.new_object_id();
        let catalog = doc.add_object(dictionary! {"Type"=>"Catalog","Pages"=>root});
        doc.trailer.set("Root", catalog);
        doc.objects
            .insert(root, dictionary! {"Type"=>"Pages"}.into());
        (root, Vec::new(), false)
    } else {
        let root = doc
            .catalog()
            .and_then(|d| d.get(b"Pages"))
            .and_then(Object::as_reference)
            .map_err(into_pdf)?;
        let tree = doc.get_dictionary(root).map_err(into_pdf)?;
        if tree
            .get_deref(b"Count", doc)
            .and_then(Object::as_i64)
            .map_err(into_pdf)?
            != count as i64
        {
            return Err(bad());
        }
        let kids = tree
            .get_deref(b"Kids", doc)
            .and_then(Object::as_array)
            .map_err(into_pdf)?
            .clone();
        (root, kids, tree.has(b"CropBox"))
    };
    let latin=doc.add_object(dictionary!{"Type"=>"Font","Subtype"=>"Type1","BaseFont"=>"Helvetica","Encoding"=>"WinAnsiEncoding"});
    let mut fonts = dictionary! {"F1"=>latin};
    if !body.is_ascii() {
        fonts.set("F2", chinese_font(doc));
    }
    let resources = doc.add_object(dictionary! {"Font"=>fonts});
    let mut created = Vec::with_capacity(pages.len());
    for page in &pages {
        let font = doc
            .get_dictionary(latin)
            .map_err(into_pdf)?
            .get_font_encoding(doc)
            .map_err(into_pdf)?;
        let content = page_text(page, count + created.len() + 1, &font)?;
        let stream = doc.add_object(Stream::new(Dictionary::new(), content));
        let bounds = || vec![0.into(), 0.into(), 595.into(), 842.into()];
        let mut page_dict = dictionary! {
            "Type"=>"Page","Parent"=>root,"Resources"=>resources,"Contents"=>stream,
            "MediaBox"=>bounds(),"Rotate"=>0
        };
        // A parent CropBox for existing pages can hide the entire new page.
        if inherited_crop {
            page_dict.set("CropBox", bounds());
        }
        let id = doc.add_object(page_dict);
        kids.push(id.into());
        let mut text = String::new();
        for line in page.iter().filter(|line| !line.is_empty()) {
            text.push_str(line);
            text.push('\n');
        }
        created.push((id, text));
    }
    let tree = doc.get_dictionary_mut(root).map_err(into_pdf)?;
    tree.set("Count", (count + created.len()) as i64);
    tree.set("Kids", kids);
    Ok(created)
}
