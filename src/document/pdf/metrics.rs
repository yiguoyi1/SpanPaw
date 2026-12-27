//! Horizontal glyph advances used solely for estimating gaps between
//! positioned text runs. Font metrics are not a source of Unicode text.
use lopdf::{Dictionary, Document, Object};

enum Widths<'a> {
    Same(f64),
    List(&'a [Object]),
}
struct Range<'a> {
    first: u16,
    last: u16,
    values: Widths<'a>,
}

pub(super) struct Metrics<'a> {
    double: bool,
    scale: f64,
    fallback: f64,
    ranges: Vec<Range<'a>>,
    standard: Option<&'static [u16; 95]>,
}

fn numeric(obj: &Object) -> Option<f64> {
    let n = f64::from(obj.as_float().ok()?);
    n.is_finite().then_some(n)
}
fn number(dict: &Dictionary, key: &[u8], doc: &Document) -> Option<f64> {
    numeric(dict.get_deref(key, doc).ok()?)
}
fn array<'a>(dict: &'a Dictionary, key: &[u8], doc: &'a Document) -> Option<&'a [Object]> {
    Some(dict.get_deref(key, doc).ok()?.as_array().ok()?)
}
fn cid(value: &Object) -> Option<u16> {
    u16::try_from(value.as_i64().ok()?).ok()
}

impl<'a> Metrics<'a> {
    pub fn new(f: &'a Dictionary, doc: &'a Document) -> Self {
        let name = |k: &[u8]| {
            f.get_deref(k, doc)
                .and_then(Object::as_name)
                .unwrap_or_default()
        };
        let double = name(b"Subtype") == b"Type0";
        let base = name(b"BaseFont")
            .rsplit(|&b| b == b'+')
            .next()
            .unwrap_or_default();
        let standard: Option<&'static [u16; 95]> = match base {
            b"Helvetica" | b"Helvetica-Oblique" => Some(&HELVETICA),
            b"Helvetica-Bold" | b"Helvetica-BoldOblique" => Some(&HELVETICA_BOLD),
            b"Times-Roman" => Some(&TIMES),
            b"Times-Bold" => Some(&TIMES_BOLD),
            b"Times-Italic" => Some(&TIMES_ITALIC),
            b"Times-BoldItalic" => Some(&TIMES_BOLD_ITALIC),
            _ => None,
        };
        let mut m = Self {
            double,
            scale: 0.001,
            fallback: if double {
                1000.0
            } else if base.starts_with(b"Courier") {
                600.0
            } else {
                556.0
            },
            ranges: Vec::new(),
            standard,
        };
        if !double {
            if name(b"Subtype") == b"Type3" {
                if let Some(x) = array(f, b"FontMatrix", doc)
                    .and_then(|v| v.first())
                    .and_then(numeric)
                {
                    if x != 0.0 {
                        m.scale = x.abs();
                    }
                }
            }
            if let Ok(desc) = doc.get_dict_in_dict(f, b"FontDescriptor") {
                if let Some(n) = number(desc, b"MissingWidth", doc) {
                    m.fallback = n;
                }
            }
            if let Some(widths) = array(f, b"Widths", doc) {
                let first = number(f, b"FirstChar", doc).unwrap_or_default() as u16;
                m.ranges.push(Range {
                    first,
                    last: 255,
                    values: Widths::List(widths),
                });
            }
        } else if let Some(descendant) = array(f, b"DescendantFonts", doc)
            .and_then(|v| v.first())
            .and_then(|obj| doc.dereference(obj).ok()?.1.as_dict().ok())
        {
            m.fallback = number(descendant, b"DW", doc).unwrap_or(1000.0);
            if let Some(widths) = array(descendant, b"W", doc) {
                m.cid_ranges(widths, doc);
            }
        }
        m
    }
    // Both forms of the CID W array. Keep sparse ranges instead of
    // allocating an entry for every possible code in the font.
    fn cid_ranges(&mut self, widths: &'a [Object], doc: &'a Document) -> Option<()> {
        let mut iter = widths.iter();
        while let Some(start) = iter.next() {
            let first = cid(start)?;
            if self.ranges.last().is_some_and(|r| r.last >= first) {
                break;
            }
            let next = doc.dereference(iter.next()?).ok()?.1;
            let (last, values) = if let Object::Array(list) = next {
                let len = u16::try_from(list.len().checked_sub(1)?).ok()?;
                (first.checked_add(len)?, Widths::List(list))
            } else {
                (cid(next)?, Widths::Same(numeric(iter.next()?)?))
            };
            if last < first {
                break;
            }
            self.ranges.push(Range {
                first,
                last,
                values,
            });
        }
        Some(())
    }
    fn width(&self, code: u16) -> f64 {
        let i = self.ranges.partition_point(|v| v.last < code);
        let value = self
            .ranges
            .get(i)
            .filter(|v| code >= v.first)
            .and_then(|r| match r.values {
                Widths::Same(x) => Some(x),
                Widths::List(items) => items.get((code - r.first) as usize).and_then(numeric),
            })
            .or_else(|| {
                self.standard?
                    .get(usize::from(code).checked_sub(32)?)
                    .copied()
                    .map(f64::from)
            });
        self.scale * value.unwrap_or(self.fallback)
    }
    // Some print engines use Tc to place the last letter of one word
    // and the first of the next inside a single string. A negative Tw
    // can also reduce a literal space to a kerning adjustment.
    pub fn spacing(
        &self,
        text: &mut String,
        start: usize,
        data: &[u8],
        state: super::State<'_>,
    ) -> bool {
        let em = state.size.abs();
        if self.double || em < 1e-6 {
            return false;
        }
        let spread = state.char_space > 0.20 * em;
        let collapse = state.word_space < 0.0
            && self.width(32) * em + state.char_space + state.word_space < 0.08 * em;
        if !(spread || collapse) || text[start..].chars().count() != data.len() {
            return false;
        }
        let mut adjusted = String::new();
        for (ch, &code) in text[start..].chars().zip(data) {
            if collapse && code == 32 && ch == ' ' {
                continue;
            }
            if spread
                && !adjusted.is_empty()
                && !adjusted.ends_with(char::is_whitespace)
                && !ch.is_whitespace()
            {
                adjusted.push(' ');
            }
            adjusted.push(ch);
        }
        if text[start..] == adjusted {
            return false;
        }
        text.truncate(start);
        text.push_str(&adjusted);
        true
    }
    pub fn advance(&self, data: &[u8], size: f64, tc: f64, tw: f64) -> f64 {
        if self.double {
            data.chunks_exact(2)
                .map(|pair| self.width(u16::from_be_bytes([pair[0], pair[1]])) * size + tc)
                .sum()
        } else {
            data.iter()
                .map(|&b| self.width(u16::from(b)) * size + tc + if b == 32 { tw } else { 0.0 })
                .sum()
        }
    }
}

// Measured ASCII advances (space through '~') for the Base 14 faces,
// in 1/1000 em. The fixed-pitch Courier family uses 600 throughout.
pub(in crate::document) const HELVETICA: [u16; 95] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556,
    556, 556, 556, 556, 556, 556, 556, 278, 278, 584, 584, 584, 556, 1015, 667, 667, 722, 722, 667,
    611, 778, 722, 278, 500, 667, 556, 833, 722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667,
    667, 611, 278, 278, 278, 469, 556, 333, 556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500,
    222, 833, 556, 556, 556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584,
];
const HELVETICA_BOLD: [u16; 95] = [
    278, 333, 474, 556, 556, 889, 722, 238, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556,
    556, 556, 556, 556, 556, 556, 556, 333, 333, 584, 584, 584, 611, 975, 722, 722, 722, 722, 667,
    611, 778, 722, 278, 556, 722, 611, 833, 722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667,
    667, 611, 333, 278, 333, 584, 556, 333, 556, 611, 556, 611, 556, 333, 611, 611, 278, 278, 556,
    278, 889, 611, 611, 611, 611, 389, 556, 333, 611, 556, 778, 556, 556, 500, 389, 280, 389, 584,
];
const TIMES: [u16; 95] = [
    250, 333, 408, 500, 500, 833, 778, 180, 333, 333, 500, 564, 250, 333, 250, 278, 500, 500, 500,
    500, 500, 500, 500, 500, 500, 500, 278, 278, 564, 564, 564, 444, 921, 722, 667, 667, 722, 611,
    556, 722, 722, 333, 389, 722, 611, 889, 722, 722, 556, 722, 667, 556, 611, 722, 722, 944, 722,
    722, 611, 333, 278, 333, 469, 500, 333, 444, 500, 444, 500, 444, 333, 500, 500, 278, 278, 500,
    278, 778, 500, 500, 500, 500, 333, 389, 278, 500, 500, 722, 500, 500, 444, 480, 200, 480, 541,
];
const TIMES_BOLD: [u16; 95] = [
    250, 333, 555, 500, 500, 1000, 833, 278, 333, 333, 500, 570, 250, 333, 250, 278, 500, 500, 500,
    500, 500, 500, 500, 500, 500, 500, 333, 333, 570, 570, 570, 500, 930, 722, 667, 722, 722, 667,
    611, 778, 778, 389, 500, 778, 667, 944, 722, 778, 611, 778, 722, 556, 667, 722, 722, 1000, 722,
    722, 667, 333, 278, 333, 581, 500, 333, 500, 556, 444, 556, 444, 333, 500, 556, 278, 333, 556,
    278, 833, 556, 500, 556, 556, 444, 389, 333, 556, 500, 722, 500, 500, 444, 394, 220, 394, 520,
];
const TIMES_ITALIC: [u16; 95] = [
    250, 333, 420, 500, 500, 833, 778, 214, 333, 333, 500, 675, 250, 333, 250, 278, 500, 500, 500,
    500, 500, 500, 500, 500, 500, 500, 333, 333, 675, 675, 675, 500, 920, 611, 611, 667, 722, 611,
    611, 722, 722, 333, 444, 667, 556, 833, 667, 722, 611, 722, 611, 500, 556, 722, 611, 833, 611,
    556, 556, 389, 278, 389, 422, 500, 333, 500, 500, 444, 500, 444, 278, 500, 500, 278, 278, 444,
    278, 722, 500, 500, 500, 500, 389, 389, 278, 500, 444, 667, 444, 444, 389, 400, 275, 400, 541,
];
const TIMES_BOLD_ITALIC: [u16; 95] = [
    250, 389, 555, 500, 500, 833, 778, 278, 333, 333, 500, 570, 250, 333, 250, 278, 500, 500, 500,
    500, 500, 500, 500, 500, 500, 500, 333, 333, 570, 570, 570, 500, 832, 667, 667, 667, 722, 667,
    667, 722, 778, 389, 500, 667, 611, 889, 722, 722, 611, 722, 667, 556, 611, 722, 667, 889, 667,
    611, 611, 333, 278, 333, 570, 500, 333, 500, 500, 444, 500, 444, 333, 500, 556, 278, 278, 500,
    278, 778, 556, 500, 500, 500, 389, 389, 278, 556, 444, 667, 500, 444, 389, 348, 220, 348, 570,
];
