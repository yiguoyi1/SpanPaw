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

#[derive(Default)]
pub(super) struct Shared {
    groups: HashMap<u32, (Rect, String)>,
}

impl Shared {
    pub fn resolve(
        &mut self,
        index: u32,
        range: Option<Rect>,
        col: u16,
        row: u64,
        text: &mut String,
    ) -> Result<()> {
        if let Some(range) = range {
            if text.is_empty()
                || range.left != col
                || range.first != row
                || self.groups.contains_key(&index)
            {
                return Err(invalid());
            }
            if self.groups.len() >= MAX_CELLS || text.len() > MAX_RECORD {
                return Err(Fault::limit("Too many or oversized shared formulas."));
            }
            self.groups.insert(index, (range, text.clone()));
        } else {
            let (range, source) = self.groups.get(&index).ok_or_else(invalid)?;
            if !(range.left..=range.right).contains(&col)
                || !(range.first..=range.last).contains(&row)
            {
                return Err(invalid());
            }
            *text = translate(source, col - range.left, row - range.first)?;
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

fn reference(s: &[u8], start: usize, dx: u16, dy: u64) -> Option<(usize, String)> {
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
    // An entire column or row has meaning only as an endpoint of a range.
    if (col == 0 || row == 0) && !(s.get(i) == Some(&b':') || start > 0 && s[start - 1] == b':') {
        return None;
    }
    if s.get(i)
        .is_some_and(|&b| name(b) || matches!(b, b'!' | b'(' | b'[' | b'$'))
    {
        return None;
    }
    // A sheet name such as Q1:Q3!A1 is not a cell range.
    if s.get(i) == Some(&b':') && s[i + 1..].iter().find(|&&c| !name(c)) == Some(&b'!') {
        return None;
    }
    let mut value = String::new();
    if col != 0 {
        if fixed {
            value.push('$');
        } else {
            col += dx;
        }
        if col > MAX_COL {
            return Some((i, "#REF!".into()));
        }
        let mut c = column(col);
        if s[letters].is_ascii_lowercase() {
            c.make_ascii_lowercase();
        }
        value.push_str(&c);
    }
    if row != 0 {
        if absolute_row {
            value.push('$');
        } else {
            row += dy;
        }
        if row > MAX_ROW {
            return Some((i, "#REF!".into()));
        }
        value.push_str(&row.to_string());
    }
    Some((i, value))
}

fn translate(text: &str, dx: u16, dy: u64) -> Result<String> {
    let s = text.as_bytes();
    let mut out = String::with_capacity(s.len());
    let (mut i, mut plain) = (0, 0);
    while i < s.len() {
        match s[i] {
            q @ (b'\'' | b'"') => {
                i += 1;
                loop {
                    if i >= s.len() {
                        return Err(invalid());
                    }
                    i += 1;
                    if s[i - 1] == q {
                        if s.get(i) != Some(&q) {
                            break;
                        }
                        i += 1;
                    }
                }
            }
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
                if let Some((end, replaced)) = reference(s, i, dx, dy) {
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
