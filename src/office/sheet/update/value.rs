//! Excel values are written with explicit XML types. A leading = in a string
//! is always data. Never copy user text to a formula or a relationship.
use super::{
    address,
    xml::{esc, Tag},
    Grid,
};
use crate::{
    error::{Fault, Result},
    office::sheet::cells::{MAX_COL, MAX_ROW},
};
use serde_json::Value;
use std::fmt::Write;

pub(super) fn scalar(value: &Value) -> Result<()> {
    match value {
        Value::String(s) if s.encode_utf16().take(32768).count() > 32767 => {
            Err(Fault::arg("Excel cell text exceeds 32767 UTF-16 units."))
        }
        Value::Number(n) => {
            let raw = n.to_string();
            let digits = raw
                .split(['e', 'E'])
                .next()
                .unwrap_or("")
                .trim_start_matches('-')
                .replace('.', "");
            let significant = digits.trim_matches('0');
            // A nonzero mantissa can round to zero before the range check.
            if significant.len() > 15
                || !n.as_f64().is_some_and(|v| {
                    (v == 0.0 && significant.is_empty())
                        || (f64::MIN_POSITIVE..=9.99999999999999e307).contains(&v.abs())
                })
            {
                return Err(Fault::arg(
                    "Use text for numbers outside Excel's range or 15 significant digits.",
                ));
            }
            Ok(())
        }
        Value::Array(_) | Value::Object(_) => Err(Fault::arg(
            "Each Excel cell must be a string, number, boolean or null.",
        )),
        _ => Ok(()),
    }
}

fn inline(prefix: &str, text: &str) -> Result<String> {
    fn hex_prefix(b: &[u8]) -> bool {
        b.len() == 6 && b.starts_with(b"_x") && b[2..].iter().all(u8::is_ascii_hexdigit)
    }
    let push_run = |runs: &mut String, value: &str| -> Result<()> {
        write!(
            runs,
            r#"<{prefix}r><{prefix}t xml:space="preserve">{}</{prefix}t></{prefix}r>"#,
            esc(value)?
        )
        .unwrap();
        Ok(())
    };
    let bytes = text.as_bytes();
    let mut runs = String::new();
    let mut out = String::with_capacity(text.len());
    for (i, ch) in text.char_indices() {
        if ch == '_' && bytes.get(i + 6) == Some(&b'_') && hex_prefix(&bytes[i..i + 6]) {
            // A literal _x005F_ sharing the previous token's last underscore
            // can look like an extra guard. End this run on that underscore.
            if bytes[i + 2..i + 6].eq_ignore_ascii_case(b"005F")
                && hex_prefix(&bytes[i.saturating_sub(6)..i])
            {
                out.push('_');
                push_run(&mut runs, &out)?;
                out.clear();
            } else {
                out.push_str("_x005F_");
            }
        } else if ch < ' ' && !matches!(ch, '\n' | '\t') {
            // The escape's opening underscore would complete a literal
            // _xHHHH prefix. Separate the two tokens at an XML text boundary.
            if hex_prefix(&bytes[i.saturating_sub(6)..i]) {
                push_run(&mut runs, &out)?;
                out.clear();
            }
            write!(&mut out, "_x{:04X}_", u32::from(ch)).unwrap();
        } else {
            out.push(ch);
        }
    }
    if runs.is_empty() {
        return Ok(format!(
            r#"<{prefix}is><{prefix}t xml:space="preserve">{}</{prefix}t></{prefix}is>"#,
            esc(&out)?
        ));
    }
    push_run(&mut runs, &out)?;
    Ok(format!("<{prefix}is>{runs}</{prefix}is>"))
}

pub(super) fn cell(
    prefix: &str,
    tag: Option<&Tag>,
    row: u64,
    col: u16,
    value: &Value,
) -> Result<String> {
    scalar(value)?;
    let (kind, body) = match value {
        Value::String(s) => (Some("inlineStr"), inline(prefix, s)?),
        Value::Number(n) => (Some("n"), format!("<{prefix}v>{n}</{prefix}v>")),
        Value::Bool(b) => (
            Some("b"),
            format!("<{prefix}v>{}</{prefix}v>", u8::from(*b)),
        ),
        Value::Null => (None, String::new()),
        _ => unreachable!(),
    };
    let opening = if let Some(t) = tag {
        if t.attr("cm")?.is_some() || t.attr("vm")?.is_some() {
            return Err(Fault::unsupported(
                "A cell with linked metadata cannot be overwritten.",
            ));
        }
        t.opening(&[("t", kind)])?
    } else if let Some(k) = kind {
        format!(r#"<{prefix}c r="{}" t="{k}">"#, address(row, col))
    } else {
        return Ok(String::new());
    };
    Ok(format!("{opening}{body}</{prefix}c>"))
}
const MAX_VALUES: usize = 100_000;
pub(super) fn input(text: &str, typed: bool) -> Result<Grid> {
    let invalid = || Fault::arg("Use a nonempty JSON matrix of cell values or tab-separated text.");
    let large = || Fault::limit("Write at most 100000 cells per request within A1:XFD1048576.");
    let mut grid = Grid::new();
    let mut count = 0usize;
    let mut add = |row: usize, values: Vec<Value>| -> Result<()> {
        count += values.len();
        if values.is_empty() {
            return Err(invalid());
        }
        if count > MAX_VALUES || values.len() > MAX_COL as usize || row >= MAX_ROW as usize {
            return Err(large());
        }
        let mut cells = super::Cells::new();
        for (i, val) in values.into_iter().enumerate() {
            scalar(&val)?;
            cells.insert((i + 1) as u16, val);
        }
        grid.insert(row as u64 + 1, cells);
        Ok(())
    };
    if typed {
        if text.len() > 8 * 1024 * 1024 {
            return Err(large());
        }
        let Value::Array(rows) = crate::query::json_value(text.as_bytes(), "Excel rows")? else {
            return Err(invalid());
        };
        for (i, row) in rows.into_iter().enumerate() {
            let Value::Array(cells) = row else {
                return Err(invalid());
            };
            add(i, cells)?;
        }
    } else {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        for (i, row) in text
            .strip_suffix('\n')
            .unwrap_or(&text)
            .split('\n')
            .enumerate()
        {
            add(
                i,
                row.split('\t')
                    .take(MAX_COL as usize + 1)
                    .map(|s| Value::String(s.into()))
                    .collect(),
            )?;
        }
    }
    if grid.is_empty() {
        return Err(invalid());
    }
    Ok(grid)
}
pub(super) fn rows(grid: &Grid, prefix: &str) -> Result<String> {
    let mut out = String::new();
    for (&n, cols) in grid {
        out.push_str(&row_xml(n, cols, prefix)?);
        if out.len() > crate::source::MAX_DOCUMENT {
            return Err(Fault::limit("Excel data exceeds 32 MiB."));
        }
    }
    Ok(out)
}
pub(super) fn row_xml(n: u64, cols: &super::Cells, prefix: &str) -> Result<String> {
    let mut out = format!(r#"<{prefix}row r="{n}">"#);
    for (&col, val) in cols {
        out.push_str(&cell(prefix, None, n, col, val)?);
    }
    out.push_str(&format!("</{prefix}row>"));
    Ok(out)
}
