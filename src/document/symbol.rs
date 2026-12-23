//! Built-in Type 1 Symbol has its own character codes. lopdf 0.42 otherwise
//! falls back to StandardEncoding and silently turns a micro sign into "m".
use lopdf::{Dictionary, Document, Error, Object, ObjectId, Stream};

// Adobe Symbol Encoding to Unicode, version 1.0 (Unicode, Inc.).
// https://www.unicode.org/Public/MAPPINGS/VENDORS/ADOBE/symbol.txt
// Use the first Unicode alternative for ambiguous codes (0x6D = U+00B5).
// Map unassigned bytes to U+FFFD so they never consume adjacent codes.
const CMAP: &[u8] = include_bytes!("symbol.cmap");

fn needs_map(font: &Dictionary) -> bool {
    matches!(font.get(b"BaseFont"), Ok(Object::Name(name)) if name == b"Symbol")
        && font.has_type(b"Font")
        && matches!(font.get(b"Subtype"), Ok(Object::Name(name)) if name == b"Type1")
        && !font.has(b"Encoding")
        && !font.has(b"ToUnicode")
        && !font.has(b"FontDescriptor")
}

// A font can be indirect, or nested directly under Resources / Font / name.
// Each indirect object is visited once. Never chase references recursively.
fn attach(dict: &mut Dictionary, depth: u8, id: ObjectId) -> bool {
    if needs_map(dict) {
        dict.set("ToUnicode", id);
        return true;
    }
    let mut changed = false;
    if depth > 0 {
        for (_, child) in dict.iter_mut() {
            if let Object::Dictionary(child) = child {
                changed |= attach(child, depth - 1, id);
            }
        }
    }
    changed
}

pub(super) fn install(doc: &mut Document) -> lopdf::Result<()> {
    let highest = doc.objects.keys().next_back().map_or(0, |key| key.0);
    let next = doc.max_id.max(highest).checked_add(1);
    let id = (next.unwrap_or_default(), 0);
    let mut used = false;
    for object in doc.objects.values_mut() {
        if let Object::Dictionary(dict) = object {
            used |= attach(dict, 3, id);
        }
    }
    if used {
        // One shared stream in the private extraction tree, never the source PDF.
        doc.max_id = next.ok_or_else(|| Error::Syntax("Invalid PDF object number".into()))?;
        doc.objects
            .insert(id, Stream::new(Dictionary::new(), CMAP.to_vec()).into());
    }
    Ok(())
}
