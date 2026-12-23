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
fn built_in() -> &'static Dictionary {
    static SYMBOL: LazyLock<Dictionary> = LazyLock::new(|| {
        dictionary! {
            "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Symbol",
            "ToUnicode" => Stream::new(Dictionary::new(), CMAP.to_vec())
        }
    });
    &SYMBOL
}

pub(super) fn effective_font(font: &Dictionary) -> &Dictionary {
    if needs_map(font) {
        built_in()
    } else {
        font
    }
}

// Reuse the checked-in Adobe mapping for Word's w:sym. That element
// stores the font code either directly or with a high byte of F0.
pub(crate) fn word_char(font: &str, value: &str) -> Option<char> {
    let n = u16::from_str_radix(value, 16).ok()?;
    if !matches!(n >> 8, 0 | 0xf0) {
        return None;
    }
    let code = n as u8;
    if font.eq_ignore_ascii_case("Symbol") {
        static TABLE: LazyLock<[Option<char>; 256]> = LazyLock::new(|| {
            let doc = lopdf::Document::new();
            let Ok(map) = built_in().get_font_encoding(&doc) else {
                return [None; 256];
            };
            std::array::from_fn(|i| {
                let mut s = String::new();
                map.write_to_string(&[i as u8], &mut s).ok()?;
                match s.chars().next()? {
                    // The two Unicode alternatives for Symbol 0x6D are
                    // the micro sign and Greek small mu. Word uses mu.
                    'µ' => Some('μ'),
                    '\u{fffd}' => None,
                    c if !('\u{e000}'..='\u{f8ff}').contains(&c) => Some(c),
                    _ => None,
                }
            })
        });
        return TABLE[code as usize];
    }
    // Common checklist symbols, preserving state even where Unicode
    // doesn't distinguish the original weight of the mark.
    if font.eq_ignore_ascii_case("Wingdings 2") {
        return match code {
            0x4f => Some('✗'),
            0x50 => Some('✓'),
            0x51 | 0x53 | 0x54 => Some('☒'),
            0x52 => Some('☑'),
            0xa3 => Some('☐'),
            _ => None,
        };
    }
    if font.eq_ignore_ascii_case("Wingdings") {
        return match code {
            0xfb => Some('✗'),
            0xfc => Some('✓'),
            0xfd => Some('☒'),
            0xfe => Some('☑'),
            _ => None,
        };
    }
    None
}
