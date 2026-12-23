//! Built-in Type 1 Symbol has its own character codes. lopdf 0.42 otherwise
//! falls back to StandardEncoding and silently turns a micro sign into "m".
use lopdf::{dictionary, Dictionary, Object, Stream};
use std::sync::LazyLock;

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

// Resolve the fallback only for fonts that are actually selected. A form
// may declare its own inline font or reuse a name from the surrounding page.
pub(super) fn effective_font(font: &Dictionary) -> &Dictionary {
    static SYMBOL: LazyLock<Dictionary> = LazyLock::new(|| {
        dictionary! {
            "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Symbol",
            "ToUnicode" => Stream::new(Dictionary::new(), CMAP.to_vec())
        }
    });
    if needs_map(font) {
        &SYMBOL
    } else {
        font
    }
}
