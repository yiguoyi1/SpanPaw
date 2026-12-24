//! A contiguous range of the original file, without a wrapper per line.
use super::{End, Page, Pos};
use crate::{
    budget::Payload,
    encoding::Encoding,
    error::{Fault, Result},
    tokens::Prefix,
};
use serde_json::Value;

/// Keep the decoded text borrowed across all budget probes. Preserve the
/// canonical field order and JSON escaping used by an owned Value.
struct PageText<'a>(&'a Value, &'a str);

impl serde::Serialize for PageText<'_> {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let fields = self.0.as_object().expect("text envelope");
        let mut map = serializer.serialize_map(Some(fields.len()))?;
        for (name, value) in fields {
            if name == "text" {
                map.serialize_entry(name, self.1)?;
            } else {
                map.serialize_entry(name, value)?;
            }
        }
        map.end()
    }
}

pub struct Full {
    page: Page,
    pos: Pos,
    eof: bool,
    limited: bool,
}

impl Page {
    pub fn full(mut self, pos: Pos, size: Option<u64>, eof: bool, limited: bool) -> Full {
        self.base.as_object_mut().expect("envelope").remove("items");
        self.base["start"] = pos.offset.into();
        self.base["size_bytes"] = size.into();
        Full {
            page: self,
            pos,
            eof,
            limited,
        }
    }
}

impl Full {
    fn envelope(&self, bytes: u64, last: bool) -> Value {
        let offset = self.pos.offset + bytes;
        let end = if last && self.eof {
            End::Done
        } else if last && self.limited {
            End::Partial
        } else {
            self.page.more(Pos { offset, ..self.pos })
        };
        let mut body = self.page.envelope(end);
        body["end"] = offset.into();
        body
    }

    pub fn binary(self, bytes: &[u8]) -> Result<Payload> {
        let build = |n| {
            let mut body = self.envelope(n as u64, n == bytes.len());
            body["data_b64"] = "".into();
            body
        };
        if bytes.is_empty() {
            return self.page.budget.pack(build(0));
        }
        self.page.fit_data(bytes, bytes.len(), build)
    }

    pub fn text(
        mut self,
        text: &str,
        encoding: Encoding,
        marker: usize,
        raw_len: usize,
    ) -> Result<Payload> {
        self.page.base["encoding"] = encoding.name().into();
        if marker > 0 {
            self.page.base["bom"] = true.into();
        }
        let budget = self.page.budget;
        let mut prefix = Prefix::default();
        let header = |raw: usize, last| {
            let mut body = self.envelope((marker + raw) as u64, last);
            body["text"] = "".into();
            body
        };
        let mut pack = |body: Value, part: &str| {
            let wire = serde_json::to_string(&PageText(&body, part)).expect("text page");
            if budget.token_limit().is_some() {
                prefix.start_at(wire.find(r#""text":"#).unwrap_or_default());
            }
            budget.pack_encoded(wire, &body, Some(&mut prefix))
        };
        // Completion can be cheaper than a shorter page with a cursor.
        let whole = header(raw_len, true);
        let available = |body: &Value| {
            budget
                .encoded_limit()
                .saturating_sub(body.to_string().len() + 1)
        };
        let whole_room = available(&whole);
        if text.len() <= whole_room && json_prefix(text, whole_room).len() == text.len() {
            if let Some(reply) = pack(whole, text) {
                return Ok(reply);
            }
        }

        // Reserve the largest possible offset and cursor before encoding the
        // first candidate. Byte-only pages usually fit in one serialization.
        // If even one scalar looks too large, try it with its actual cursor.
        let room = if self.eof || self.limited {
            available(&header(raw_len, false))
        } else {
            whole_room
        };
        let first_char = text.chars().next().map_or(0, char::len_utf8);
        let mut high = json_prefix(text, room).len().max(first_char);
        let mut low = 1;
        let mut best = None;
        let mut left = (0, 0);
        let mut right = (text.len(), raw_len);
        let mut first = true;
        while low <= high {
            let mid = if first { high } else { low + (high - low) / 2 };
            first = false;
            let mut n = mid;
            while !text.is_char_boundary(n) {
                n -= 1;
            }
            if n < low {
                low = mid + 1;
                continue;
            }
            let part = &text[..n];
            // The whole page either exceeded the byte limit or was already
            // rejected by the exact token counter above.
            if n == text.len() {
                high = n - 1;
                continue;
            }
            let raw = measure_between(text, n, left, right, |s| encoding.source_len(s));
            if let Some(reply) = pack(header(raw, false), part) {
                best = Some(reply);
                low = n + 1;
                left = (n, raw);
            } else {
                high = n - 1;
                right = (n, raw);
            }
        }
        best.ok_or_else(Fault::budget)
    }
}

/// Length of a prefix which can fit in a JSON string. Skip JSON escaping
/// entirely for an oversized tail of control characters.
fn json_prefix(text: &str, mut space: usize) -> &str {
    if text.len() <= space / 6 {
        return text;
    }
    for (i, b) in text.bytes().enumerate() {
        let width = match b {
            b'"' | b'\\' | 8 | 9 | 10 | 12 | 13 => 2,
            0..=31 => 6,
            _ => 1,
        };
        let Some(left) = space.checked_sub(width) else {
            let mut end = i;
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            return &text[..end];
        };
        space = left;
    }
    text
}

/// Endpoints pair decoded UTF-8 boundaries with their original byte offsets.
/// Legacy decoding has already verified an exact round trip. Measure only
/// the nearer gap so token-budget probes don't re-encode an entire prefix.
fn measure_between(
    text: &str,
    n: usize,
    lo: (usize, usize),
    hi: (usize, usize),
    measure: impl FnOnce(&str) -> usize,
) -> usize {
    if n - lo.0 <= hi.0 - n {
        lo.1 + measure(&text[lo.0..n])
    } else {
        hi.1 - measure(&text[n..hi.0])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn borrowed_text_matches_json_and_every_escaped_byte_boundary() {
        let controls: String = (0..=31).map(char::from).collect();
        let text = format!("{controls}☁️🎶\"text\":\"\"\\/\r\n一二三");
        let meta = serde_json::json!({"text":"","resource":"r \"text\":\"\"","op":"read","v":1});
        let mut expected = meta.clone();
        expected["text"] = text.clone().into();
        let wire = serde_json::to_string(&PageText(&meta, &text)).unwrap();
        assert_eq!(wire, expected.to_string());
        assert_eq!(meta["text"], "");
        let len = |s: &str| serde_json::to_string(s).unwrap().len() - 2;
        for cap in 0..=len(&text) + 2 {
            let got = json_prefix(&text, cap);
            assert!(len(got) <= cap);
            if let Some(c) = text[got.len()..].chars().next() {
                assert!(len(&text[..got.len() + c.len_utf8()]) > cap);
            }
        }
    }

    #[test]
    fn page_probes_measure_only_the_nearest_unresolved_interval() {
        for enc in [
            Encoding::Utf8,
            Encoding::Utf16Le,
            Encoding::Gb18030,
            Encoding::Gbk,
            Encoding::Windows1252,
        ] {
            let block = match enc {
                Encoding::Gbk => "文本描述 & 1234。\r\n",
                Encoding::Windows1252 => "café € 012345\r\n",
                _ => "💡文本描述 & 1234。\r\n",
            };
            let text = block.repeat(1024);
            let mut work = 0;
            let mut lo = (0, 0);
            let mut hi = (text.len(), enc.source_len(&text));
            for i in [1023, 513, 768, 640, 704, 672, 688, 680, 684, 682, 683] {
                let n = i * block.len();
                let raw = measure_between(&text, n, lo, hi, |piece| {
                    work += piece.len();
                    enc.source_len(piece)
                });
                assert_eq!(raw, enc.source_len(&text[..n]));
                if i < 683 {
                    lo = (n, raw);
                } else {
                    hi = (n, raw);
                }
            }
            assert!(
                work <= text.len(),
                "{enc:?}: measured {work} for {} bytes",
                text.len()
            );
        }
    }
}
