//! A contiguous range of the original file, without a wrapper per line.
use super::{End, Page, Pos};
use crate::{
    budget::Payload,
    encoding::Encoding,
    error::{Fault, Result},
    tokens::Prefix,
};
use serde_json::Value;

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
        let build = |n, data: String| {
            let mut body = self.envelope(n as u64, n == bytes.len());
            body["data_b64"] = data.into();
            body
        };
        if bytes.is_empty() {
            return self.page.budget.pack(build(0, String::new()));
        }
        self.page.fit_data(bytes, bytes.len(), build)
    }

    pub fn text(mut self, text: &str, encoding: Encoding, marker: usize) -> Result<Payload> {
        self.page.base["encoding"] = encoding.name().into();
        if marker > 0 {
            self.page.base["bom"] = true.into();
        }
        let budget = self.page.budget;
        let mut prefix = Prefix::default();
        let header = |part: &str, last| {
            let raw = encoding.source_len(part);
            let mut body = self.envelope((marker + raw) as u64, last);
            body["text"] = "".into();
            body
        };
        let mut pack = |mut body: Value, part: &str| {
            let partial = body["state"] == "partial";
            body["text"] = part.into();
            let wire = body.to_string();
            if budget.token_limit().is_some() {
                prefix.start_at(wire.find(r#""text":"#).unwrap_or_default());
            }
            budget.pack_encoded(wire, partial, Some(&mut prefix))
        };
        // Completion can be cheaper than a shorter page with a cursor.
        let whole = header(text, true);
        let available = |body: &Value| {
            budget
                .encoded_limit()
                .saturating_sub(body.to_string().len() + 1)
        };
        if json_prefix(text, available(&whole)).len() == text.len() {
            if let Some(reply) = pack(whole, text) {
                return Ok(reply);
            }
        }

        // Reserve the largest possible offset and cursor before encoding the
        // first candidate. Byte-only pages usually fit in one serialization.
        // If even one scalar looks too large, try it with its actual cursor.
        let room = available(&header(text, false));
        let first_char = text.chars().next().map_or(0, char::len_utf8);
        let mut high = json_prefix(text, room).len().max(first_char);
        let mut low = 1;
        let mut best = None;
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
            if let Some(reply) = pack(header(part, n == text.len()), part) {
                best = Some(reply);
                low = n + 1;
            } else {
                high = n - 1;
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
