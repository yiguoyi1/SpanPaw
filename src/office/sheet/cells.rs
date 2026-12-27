//! Sparse cells, in source order. The maximum address XFD1048576 never
//! allocates a dense matrix. Formula results are the stored values only.
mod formula;
use super::{bad, walk, Node, Ns};
use crate::{
    error::{Fault, Result},
    source::{MAX_DOCUMENT, MAX_RECORD},
};
use serde_json::{Number, Value};
use std::str::FromStr;

pub(super) const MAX_COL: u16 = 16384;
pub(super) const MAX_ROW: u64 = 1_048_576;
const MAX_CELLS: usize = 500_000;
pub(super) struct Cell {
    pub col: u16,
    pub kind: Type,
    pub value: Value,
    pub formula: Option<String>,
}
pub(super) struct Row {
    pub number: u64,
    pub cells: Vec<Cell>,
}
impl Row {
    pub fn get(&self, col: u16) -> Option<&Value> {
        self.cells
            .binary_search_by_key(&col, |c| c.col)
            .ok()
            .map(|i| &self.cells[i].value)
    }
}
pub(super) fn column(mut n: u16) -> String {
    let mut buf = [0; 3];
    let mut i = 3;
    while n != 0 {
        n -= 1;
        i -= 1;
        buf[i] = b'A' + (n % 26) as u8;
        n /= 26;
    }
    std::str::from_utf8(&buf[i..]).unwrap().to_owned()
}
pub(super) fn address(text: &str) -> Option<(u16, u64)> {
    let mut col = 0u16;
    let mut i = 0;
    for b in text.bytes().take_while(u8::is_ascii_alphabetic) {
        if i >= 3 {
            return None;
        }
        col = col * 26 + u16::from(b.to_ascii_uppercase() - b'A' + 1);
        i += 1;
    }
    let number = &text[i..];
    if !(1..=MAX_COL).contains(&col)
        || number.is_empty()
        || number.starts_with('0')
        || !number.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let row = number.parse().ok()?;
    (row <= MAX_ROW).then_some((col, row))
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Rect {
    pub left: u16,
    pub right: u16,
    pub first: u64,
    pub last: u64,
}
impl Rect {
    pub const ALL: Self = Self {
        left: 1,
        right: MAX_COL,
        first: 1,
        last: MAX_ROW,
    };
    fn contains(self, col: u16, row: u64) -> bool {
        (self.left..=self.right).contains(&col) && (self.first..=self.last).contains(&row)
    }
    fn intersects(self, other: Self) -> bool {
        self.left <= other.right
            && self.right >= other.left
            && self.first <= other.last
            && self.last >= other.first
    }
    pub fn covers(&self, other: Self) -> bool {
        self.first <= other.first
            && self.last >= other.last
            && self.left <= other.left
            && self.right >= other.right
    }
    pub fn parse(range: Option<&str>) -> Result<Self> {
        let Some(s) = range else {
            return Ok(Self::ALL);
        };
        let invalid =
            || Fault::arg("Use an A1 cell or top-left:bottom-right range within A1:XFD1048576.");
        let (a, b) = s.split_once(':').unwrap_or((s, s));
        let (left, first) = address(a).ok_or_else(invalid)?;
        let (right, last) = address(b).ok_or_else(invalid)?;
        if right < left || last < first {
            return Err(invalid());
        }
        Ok(Self {
            left,
            right,
            first,
            last,
        })
    }
}

// ST_Xstring is encoded per XML text element. Decode after XML entities
// have been resolved but before joining this element to the next rich run.
fn decode_xstring(buf: &mut String, start: usize) {
    fn unit(s: &str) -> Option<u16> {
        let hex = s.strip_prefix("_x")?.get(..5)?.strip_suffix('_')?;
        if !hex.as_bytes().iter().all(u8::is_ascii_hexdigit) {
            return None;
        }
        u16::from_str_radix(hex, 16).ok()
    }

    let text = &buf[start..];
    if text.len() < 7 {
        return;
    }
    let mut decoded = String::new();
    let mut copied = 0;
    for (i, _) in text.match_indices("_x") {
        if i < copied {
            continue;
        }
        let tail = &text[i..];
        let Some(first) = unit(tail) else { continue };
        if first == 0x005f && unit(&tail[6..]).is_some() {
            // In _x005F_x0030_x005F_x0031_ the closing underscore starts a
            // second guard. Two consecutive guards before another token are
            // ambiguous. Keep the original non-overlapping reading in that case.
            let next = &tail[12..];
            let shared = unit(next) == Some(0x005f)
                && unit(&next[6..]).is_some_and(|v| v != 0x005f || unit(&next[12..]).is_none());
            let end = if shared { 12 } else { 13 };
            decoded.push_str(&text[copied..i]);
            decoded.push_str(&tail[6..end]);
            copied = i + end;
            continue;
        }
        let (ch, len) = if let Some(ch) = char::from_u32(first.into()) {
            (ch, 7)
        } else {
            // Accept paired UTF-16 escapes. Preserve unpaired ones verbatim.
            let Some(second) = unit(&tail[7..]) else {
                continue;
            };
            let Some(Ok(ch)) = char::decode_utf16([first, second]).next() else {
                continue;
            };
            (ch, 14)
        };
        decoded.push_str(&text[copied..i]);
        decoded.push(ch);
        copied = i + len;
    }
    if copied != 0 {
        decoded.push_str(&text[copied..]);
        buf.truncate(start);
        buf.push_str(&decoded);
    }
}

pub(super) fn strings(xml: &[u8]) -> Result<Vec<String>> {
    let mut items = Vec::new();
    let (mut inside, mut text, mut skip) = (0, 0, 0);
    let mut start = 0;
    let mut buf = String::new();
    walk(xml, Ns::Sheet, b"sst", |depth, node| {
        match node {
            Node::Start(t) if t.ns == Ns::Sheet && skip == 0 => match t.name {
                b"si" if depth == 2 => inside = depth,
                b"rPh" | b"extLst" => skip = depth,
                b"t" if inside != 0 => {
                    text = depth;
                    start = buf.len();
                }
                _ => {}
            },
            Node::Text(s) if text != 0 && depth == text => buf.push_str(s),
            Node::End => {
                if depth == text {
                    decode_xstring(&mut buf, start);
                    text = 0;
                }
                if depth == skip {
                    skip = 0;
                }
                if depth == inside {
                    if items.len() >= MAX_CELLS || buf.len() > MAX_RECORD {
                        return Err(Fault::limit("Too many or oversized shared strings."));
                    }
                    items.push(std::mem::take(&mut buf));
                    inside = 0;
                }
            }
            _ => {}
        }
        Ok(())
    })?;
    Ok(items)
}
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Type {
    Number,
    Shared,
    Error,
    Date,
    CachedString,
    Inline,
    Bool,
}
impl Type {
    fn parse(kind: &str) -> Result<Self> {
        Ok(match kind {
            "n" => Self::Number,
            "s" => Self::Shared,
            "b" => Self::Bool,
            "str" => Self::CachedString,
            "e" => Self::Error,
            "d" => Self::Date,
            "inlineStr" => Self::Inline,
            _ => return Err(bad()),
        })
    }
    fn value(self, raw: &mut String, shared: &[String]) -> Result<Value> {
        let trimmed = raw.trim();
        Ok(match self {
            Self::Error | Self::Date | Self::CachedString | Self::Inline => {
                Value::String(std::mem::take(raw))
            }
            _ if trimmed.is_empty() => Value::Null,
            Self::Bool => match trimmed {
                "0" | "false" => Value::Bool(false),
                "1" | "true" => Value::Bool(true),
                _ => return Err(bad()),
            },
            Self::Shared => {
                let id = trimmed.parse::<usize>().map_err(|_| bad())?;
                Value::String(shared.get(id).ok_or_else(bad)?.clone())
            }
            Self::Number => Value::Number(worksheet_number(trimmed)?),
        })
    }
}
/// Excel writers often serialize a binary64 fractional value with 17
/// significant digits. Canonicalize that representation only at the XLSX
/// boundary. Keep literal integer IDs (including those above 2^53) exact.
fn worksheet_number(s: &str) -> Result<Number> {
    if !s.as_bytes().iter().any(|b| matches!(b, b'.' | b'e' | b'E')) {
        return Number::from_str(s).or_else(|_| {
            // A worksheet can use a leading plus or padded digits. JSON
            // cannot. Normalize only that spelling, without a float round trip.
            let digits = s.strip_prefix(['+', '-']).unwrap_or(s);
            if digits.is_empty() || !digits.bytes().all(|d| d.is_ascii_digit()) {
                return Err(bad());
            }
            let digits = digits.trim_start_matches('0');
            if digits.is_empty() {
                Ok(Number::from(0))
            } else if s.starts_with('-') {
                Number::from_str(&format!("-{digits}")).map_err(|_| bad())
            } else {
                Number::from_str(digits).map_err(|_| bad())
            }
        });
    }
    let value = s.parse::<f64>().map_err(|_| bad())?;
    // Never silently turn an underflowing, nonzero input into zero.
    if value == 0.0
        && s.bytes()
            .take_while(|b| !matches!(b, b'e' | b'E'))
            .any(|b| matches!(b, b'1'..=b'9'))
    {
        return Err(bad());
    }
    Number::from_f64(value).ok_or_else(bad)
}
pub(super) fn rows(xml: &[u8], shared: &[String], rect: Rect) -> Result<Vec<Row>> {
    let mut rows = Vec::new();
    visit(xml, shared, rect, |row| {
        rows.push(Row {
            number: row.number,
            cells: std::mem::take(&mut row.cells),
        });
        Ok(false)
    })?;
    Ok(rows)
}

/// Yield nonempty rows to the caller. Return the last physical row visited,
/// including styled, hidden or blank rows, so an append never reuses one.
pub(super) fn visit(
    xml: &[u8],
    shared: &[String],
    rect: Rect,
    mut accept: impl FnMut(&mut Row) -> Result<bool>,
) -> Result<u64> {
    scan(
        xml,
        shared,
        rect,
        &mut formula::Shared::default(),
        Some(&mut accept),
    )
}

// A missing master can be below or to the right of its first follower.
// The optional second pass reuses the very same namespace and cell parser,
// but reads only shared formula definitions and never delivers a row.
fn scan<F: FnMut(&mut Row) -> Result<bool>>(
    xml: &[u8],
    shared: &[String],
    rect: Rect,
    formulas: &mut formula::Shared,
    mut accept: Option<&mut F>,
) -> Result<u64> {
    let masters_only = accept.is_none();
    let mut row = Row {
        number: 0,
        cells: Vec::new(),
    };
    let mut col = 0u16;
    let (mut data, mut seen, mut active, mut in_cell, mut value, mut calc, mut skip) =
        (false, false, false, false, 0, 0, 0);
    let mut typ = Type::Number;
    let mut raw = String::new();
    let mut start = 0;
    let mut formula: Option<String> = None;
    let mut group = None;
    let mut selected = false;
    // Keep earlier masters for small slices without retaining other values.
    let outside = masters_only
        || (rect.first > 1 || rect.left > 1) && memchr::memmem::find(xml, b"shared").is_some();
    let mut has_value = false;
    let (mut bytes, mut count) = (0usize, 0usize);
    super::super::xml::walk_until(xml, Ns::Sheet, b"worksheet", |depth, node| {
        if skip != 0 {
            if depth == skip && matches!(node, Node::End) {
                skip = 0;
            }
            return Ok(false);
        }
        match node {
            Node::Start(t) if t.ns == Ns::Sheet => match (depth, t.name) {
                (2, b"sheetData") => {
                    if seen {
                        return Err(bad());
                    }
                    seen = true;
                    data = true;
                }
                (3, b"row") if data => {
                    let next = t
                        .attr(b"r")?
                        .map_or(Ok(row.number + 1), |n| n.parse().map_err(|_| bad()))?;
                    if next <= row.number || next > MAX_ROW {
                        return Err(bad());
                    }
                    if !masters_only && next > rect.last {
                        return Ok(true);
                    }
                    row.number = next;
                    if next < rect.first && !outside {
                        skip = depth;
                        return Ok(false);
                    }
                    active = true;
                    col = 0;
                }
                (4, b"c") if active => {
                    let (next, r) = match t.attr(b"r")? {
                        Some(s) => address(&s).ok_or_else(bad)?,
                        None => (col + 1, row.number),
                    };
                    if next <= col || next > MAX_COL || r != row.number {
                        return Err(bad());
                    }
                    col = next;
                    selected = !masters_only && rect.contains(col, row.number);
                    if !selected && !outside {
                        skip = depth;
                        return Ok(false);
                    }
                    if selected {
                        typ = Type::parse(t.attr(b"t")?.as_deref().unwrap_or("n"))?;
                    }
                    in_cell = true;
                    raw.clear();
                    has_value = false;
                    formula = None;
                }
                (5, b"f") if in_cell => {
                    if formula.is_some() {
                        return Err(bad());
                    }
                    if t.attr(b"t")?.as_deref() == Some("shared") {
                        let range = t
                            .attr(b"ref")?
                            .map(|s| Rect::parse(Some(&s)).map_err(|_| bad()))
                            .transpose()?;
                        if !selected
                            && !range.is_some_and(|r| {
                                rect.intersects(r) || rect.contains(col, row.number)
                            })
                        {
                            return Ok(false);
                        }
                        let index = t.required(b"si")?.parse::<u32>().map_err(|_| bad())?;
                        group = Some((index, range));
                    } else if !selected {
                        return Ok(false);
                    }
                    calc = depth;
                    formula = Some(String::new());
                }
                (5, b"v") if in_cell && selected => {
                    if has_value {
                        return Err(bad());
                    }
                    value = depth;
                    start = raw.len();
                    has_value = true;
                }
                (5, b"is") if in_cell && selected && typ == Type::Inline => has_value = true,
                (_, b"t") if in_cell && typ == Type::Inline && has_value => {
                    value = depth;
                    start = raw.len();
                }
                (_, b"rPh" | b"extLst") => skip = depth,
                _ => {}
            },
            Node::Text(s) if value != 0 && depth == value => raw.push_str(s),
            Node::Text(s) if calc != 0 && depth == calc => {
                formula.as_mut().ok_or_else(bad)?.push_str(s)
            }
            Node::End => {
                if depth == value {
                    if matches!(typ, Type::Inline | Type::CachedString) {
                        decode_xstring(&mut raw, start);
                    }
                    value = 0;
                }
                if depth == calc {
                    calc = 0;
                    if let Some((index, range)) = group.take() {
                        formulas.resolve(
                            index,
                            range,
                            col,
                            row.number,
                            formula.as_mut().ok_or_else(bad)?,
                            |masters| scan::<F>(xml, &[], rect, masters, None).map(|_| ()),
                        )?;
                    }
                }
                match depth {
                    4 if in_cell => {
                        in_cell = false;
                        if !selected || !has_value && formula.is_none() {
                            return Ok(false);
                        }
                        let value = if has_value && !(formula.is_some() && raw.is_empty()) {
                            typ.value(&mut raw, shared)?
                        } else {
                            Value::Null
                        };
                        let len = value.as_str().map_or(raw.len(), str::len)
                            + formula.as_ref().map_or(0, String::len);
                        count += 1;
                        bytes += len;
                        if len > MAX_RECORD || count > MAX_CELLS || bytes > MAX_DOCUMENT {
                            return Err(Fault::limit("Worksheet exceeds 500000 cells, 32 MiB of values or 8 MiB in one cell."));
                        }
                        row.cells.push(Cell {
                            col,
                            kind: typ,
                            value,
                            formula: formula.take(),
                        });
                    }
                    3 if active => {
                        active = false;
                        if let Some(accept) = &mut accept {
                            if !row.cells.is_empty() {
                                if accept(&mut row)? {
                                    return Ok(true);
                                }
                                row.cells.clear();
                            }
                            if row.number == rect.last && rect != Rect::ALL {
                                return Ok(true);
                            }
                        }
                    }
                    2 => data = false,
                    _ => {}
                }
            }
            _ => {}
        }
        Ok(false)
    })?;
    if !seen {
        return Err(bad());
    }
    Ok(row.number)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visit_delivers_sparse_rows_as_parsed_and_propagates_tail_errors() {
        let xml=br#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>
        <row r="1"><c t="str"><v>header</v></c></row>
        <row r="40"><c r="D40"><v>35</v></c></row>
        <row r="80"><c r="C80" t="b"><v>oops</v></c></row>
        </sheetData></worksheet>"#;
        let mut seen = Vec::new();
        let err = visit(xml, &[], Rect::ALL, |row| {
            assert_eq!(row.cells.len(), 1);
            seen.push((row.number, row.cells[0].col));
            Ok(false)
        })
        .unwrap_err();
        assert_eq!(seen, [(1, 1), (40, 4)]);
        assert_eq!(err.code, "INVALID_DATA");
    }
}
