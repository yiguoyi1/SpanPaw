//! Reconstruct the A1 text of a filled formula. This is a lexical translation,
//! never a calculation. Quoted literals, sheet names and structured references
//! are opaque. Only relative row/column components move.
use super::{column, Rect, MAX_CELLS, MAX_COL, MAX_ROW};
use crate::{
    error::{Fault, Result},
    source::MAX_RECORD,
};
use std::collections::HashMap;

fn invalid() -> Fault {
    Fault::data(
        "Missing, ambiguous or invalid XLSX shared formula. Check its si, ref and master cell.",
    )
}

struct Master {
    range: Rect,
    col: u16,
    row: u64,
    text: String,
}

#[derive(Default)]
pub(super) struct Shared {
    groups: HashMap<u32, Master>,
    indexed: bool,
}

impl Shared {
    pub fn resolve(
        &mut self,
        index: u32,
        range: Option<Rect>,
        col: u16,
        row: u64,
        text: &mut String,
        index_masters: impl FnOnce(&mut Self) -> Result<()>,
    ) -> Result<()> {
        if let Some(range) = range {
            if self.indexed {
                // The index pass already registered and validated this cell.
                return Ok(());
            }
            if text.is_empty() || !range.contains(col, row) || self.groups.contains_key(&index) {
                return Err(invalid());
            }
            if self.groups.len() >= MAX_CELLS || text.len() > MAX_RECORD {
                return Err(Fault::limit("Too many or oversized shared formulas."));
            }
            self.groups.insert(
                index,
                Master {
                    range,
                    col,
                    row,
                    text: text.clone(),
                },
            );
        } else {
            let master = match self.groups.get(&index) {
                Some(master) => master,
                None if !self.indexed => {
                    // Only a forward reference needs a second pass. Rebuild
                    // once from scratch so duplicate masters still fail.
                    self.groups.clear();
                    index_masters(self)?;
                    self.indexed = true;
                    self.groups.get(&index).ok_or_else(invalid)?
                }
                None => return Err(invalid()),
            };
            if !master.range.contains(col, row) {
                return Err(invalid());
            }
            // The ref rectangle can include holes. Translate from the actual
            // formula cell. Sheet limits are 16,384 columns and 1,048,576 rows.
            let dx = col as i16 - master.col as i16;
            let dy = row as i64 - master.row as i64;
            *text = translate(&master.text, dx, dy)?;
        }
        Ok(())
    }
}

fn name(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'\\' | 128..=255)
}

fn dollar(s: &[u8], i: &mut usize) -> bool {
    if s.get(*i) == Some(&b'$') {
        *i += 1;
        true
    } else {
        false
    }
}

fn quoted_end(s: &[u8], start: usize) -> Option<usize> {
    let quote = s[start];
    let mut i = start + 1;
    loop {
        i += s[i..].iter().position(|&b| b == quote)? + 1;
        if s.get(i) != Some(&quote) {
            return Some(i);
        }
        i += 1;
    }
}

// A whole row or column can have a second sheet qualifier, as in
// Data!A:Data!C. Locate it once, directly after a translated endpoint.
fn qualified_endpoint(s: &[u8], colon: usize) -> Option<usize> {
    let mut i = colon + 1;
    if s.get(i) == Some(&b'\'') {
        i = quoted_end(s, i)?;
    } else {
        if s.get(i) == Some(&b'[') {
            // An external workbook index such as [1]Data.
            i += s[i..].iter().position(|&b| b == b']')? + 1;
        }
        i += s[i..].iter().position(|&b| !name(b))?;
    }
    (s.get(i) == Some(&b'!')).then_some(i + 1)
}

struct Address {
    end: usize,
    col: u16,
    row: u64,
    fixed: bool,
    absolute_row: bool,
    lowercase: bool,
}

fn address(s: &[u8], start: usize) -> Option<Address> {
    let mut i = start;
    let fixed = dollar(s, &mut i);
    let letters = i;
    let mut col = 0u16;
    while let Some(&b) = s.get(i).filter(|b| b.is_ascii_alphabetic()) {
        if i - letters >= 3 {
            return None;
        }
        col = col * 26 + u16::from(b.to_ascii_uppercase() - b'A' + 1);
        i += 1;
    }
    if col > MAX_COL {
        return None;
    }
    let absolute_row = if col == 0 { fixed } else { dollar(s, &mut i) };
    let digits = i;
    let mut row = 0u64;
    while let Some(&b) = s.get(i).filter(|b| b.is_ascii_digit()) {
        if i == digits && b == b'0' {
            return None;
        }
        row = row * 10 + u64::from(b - b'0');
        if row > MAX_ROW {
            return None;
        }
        i += 1;
    }
    if col == 0 && row == 0 || row == 0 && absolute_row {
        return None;
    }
    if s.get(i)
        .is_some_and(|&b| name(b) || matches!(b, b'!' | b'(' | b'[' | b'$'))
    {
        return None;
    }
    // Q1:Q3!A1 spans sheets. In Data!Q1:Data!Q3 the first Q1
    // already follows a sheet name, so both endpoints must move.
    if s.get(i) == Some(&b':')
        && (start == 0 || s[start - 1] != b'!')
        && s[i + 1..].iter().find(|&&c| !name(c)) == Some(&b'!')
    {
        return None;
    }
    Some(Address {
        end: i,
        col,
        row,
        fixed,
        absolute_row,
        lowercase: s[letters].is_ascii_lowercase(),
    })
}

fn reference(
    s: &[u8],
    start: usize,
    range_end: &mut Option<usize>,
    dx: i16,
    dy: i64,
) -> Option<(usize, String)> {
    let Address {
        end: i,
        mut col,
        mut row,
        fixed,
        absolute_row,
        lowercase,
    } = address(s, start)?;
    // A single name (ID:Price) or number is not a whole column or row.
    // Require a pair of like endpoints before shifting either one.
    if (col == 0 || row == 0) && *range_end != Some(start) {
        if s.get(i) != Some(&b':') {
            return None;
        }
        let next = qualified_endpoint(s, i).unwrap_or(i + 1);
        let other = address(s, next)?;
        if col == 0 && other.col != 0 || row == 0 && other.row != 0 {
            return None;
        }
        *range_end = Some(next);
    }
    let mut value = String::new();
    if col != 0 {
        if fixed {
            value.push('$');
        } else {
            col = col.saturating_add_signed(dx);
        }
        if !(1..=MAX_COL).contains(&col) {
            return Some((i, "#REF!".into()));
        }
        let mut c = column(col);
        if lowercase {
            c.make_ascii_lowercase();
        }
        value.push_str(&c);
    }
    if row != 0 {
        if absolute_row {
            value.push('$');
        } else {
            row = row.saturating_add_signed(dy);
        }
        if !(1..=MAX_ROW).contains(&row) {
            return Some((i, "#REF!".into()));
        }
        value.push_str(&row.to_string());
    }
    Some((i, value))
}

fn translate(text: &str, dx: i16, dy: i64) -> Result<String> {
    let s = text.as_bytes();
    let mut out = String::with_capacity(s.len());
    let (mut i, mut plain) = (0, 0);
    let mut range_end = None;
    while i < s.len() {
        match s[i] {
            b'\'' | b'"' => i = quoted_end(s, i).ok_or_else(invalid)?,
            b'[' => {
                let mut depth = 1usize;
                i += 1;
                while depth != 0 {
                    match s.get(i) {
                        Some(b'[') => depth += 1,
                        Some(b']') => depth -= 1,
                        Some(b'\'') if i + 1 < s.len() => i += 1,
                        Some(_) => {}
                        None => return Err(invalid()),
                    }
                    i += 1;
                }
            }
            b if (b == b'$' || b.is_ascii_alphanumeric())
                && (i == 0 || !name(s[i - 1]) && s[i - 1] != b'$') =>
            {
                if let Some((end, replaced)) = reference(s, i, &mut range_end, dx, dy) {
                    out.push_str(&text[plain..i]);
                    out.push_str(&replaced);
                    if out.len() > MAX_RECORD {
                        return Err(Fault::limit("Translated formula exceeds 8 MiB."));
                    }
                    plain = end;
                    i = end;
                } else {
                    i += 1;
                }
            }
            _ => i += 1,
        }
    }
    out.push_str(&text[plain..]);
    Ok(out)
}
