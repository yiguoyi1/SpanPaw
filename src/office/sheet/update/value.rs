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
            if digits.trim_matches('0').len() > 15
                || !n.as_f64().is_some_and(|v| {
                    v == 0.0 || v.abs() >= f64::MIN_POSITIVE && v.abs() <= 9.99999999999999e307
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

fn encode(text: &str) -> Result<String> {
    let mut out = String::with_capacity(text.len());
    for (i, ch) in text.char_indices() {
        if ch == '_'
            && text.get(i + 1..i + 7).is_some_and(|s| {
                s.starts_with('x')
                    && s.ends_with('_')
                    && s.as_bytes()[1..5].iter().all(u8::is_ascii_hexdigit)
            })
        {
            out.push_str("_x005F_");
        } else if ch < ' ' && !matches!(ch, '\n' | '\t') {
            write!(&mut out, "_x{:04X}_", u32::from(ch)).unwrap();
        } else {
            out.push(ch);
        }
    }
    esc(&out)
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
        Value::String(s) => (
            Some("inlineStr"),
            format!(
                r#"<{prefix}is><{prefix}t xml:space="preserve">{}</{prefix}t></{prefix}is>"#,
                encode(s)?
            ),
        ),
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
