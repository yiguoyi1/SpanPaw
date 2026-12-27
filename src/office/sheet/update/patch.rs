//! Splice cell XML at its original coordinates. Shared strings stay shared.
//! Changes invalidate formula caches even in sheets that were not selected.
use super::{
    address, bad, cells, formula, protected, value,
    xml::{self, Patch, Tag, X},
    Cells, Grid, Key, Rect,
};
use crate::{
    error::{Fault, Result},
    office::{
        package::{Kind, Package},
        xml::{rel_id, walk, Node, Ns},
    },
};
use std::collections::BTreeSet;

pub(super) fn workbook(xml: &[u8]) -> Result<Vec<u8>> {
    let mut patch = None;
    let mut insert = None;
    xml::visit(xml, |parents, t, close, end| {
        if t.is(X, "workbookProtection") || t.is(X, "fileSharing") {
            // Some producers always write an empty workbookProtection tag.
            let flags = [
                "lockStructure",
                "lockWindows",
                "lockRevision",
                "readOnlyRecommended",
            ];
            for name in flags {
                if t.attr(name)?
                    .is_some_and(|v| !matches!(v.as_str(), "false" | "0" | "off"))
                {
                    return Err(protected());
                }
            }
            for key in [
                "workbookPassword",
                "revisionsPassword",
                "workbookHashValue",
                "revisionsHashValue",
                "reservationPassword",
                "hashValue",
            ] {
                if t.attr(key)?.is_some() {
                    return Err(protected());
                }
            }
        }
        if parents.len() == 1 {
            if t.is(X, "calcPr") {
                if patch.is_some() {
                    return Err(bad());
                }
                let attrs = t.opening(&[
                    ("fullCalcOnLoad", Some("1")),
                    ("forceFullCalc", Some("1")),
                    ("calcCompleted", Some("0")),
                    ("calcId", Some("0")),
                ])?;
                let body = std::str::from_utf8(&xml[t.body..close]).map_err(|_| bad())?;
                patch = Some((t.start..end, format!("{attrs}{body}</{}>", t.name()?)));
            } else if matches!(
                t.local(),
                b"oleSize"
                    | b"customWorkbookViews"
                    | b"pivotCaches"
                    | b"smartTagPr"
                    | b"smartTagTypes"
                    | b"webPublishing"
                    | b"fileRecoveryPr"
                    | b"webPublishObjects"
                    | b"extLst"
            ) {
                insert.get_or_insert(t.start);
            }
        }
        if parents.is_empty() && t.is(X, "workbook") && patch.is_none() {
            let pos = insert.unwrap_or(close);
            patch = Some((
                pos..pos,
                format!(
                    r#"<{}calcPr calcId="0" fullCalcOnLoad="1" forceFullCalc="1" calcCompleted="0"/>"#,
                    t.prefix()?
                ),
            ));
        }
        Ok(())
    })?;
    xml::splice(xml, vec![patch.ok_or_else(bad)?])
}

fn unsupported() -> Fault {
    Fault::unsupported(
        "Editing requires explicit Excel coordinates and ordinary unprotected cells.",
    )
}
fn row_number(t: &Tag) -> Result<u64> {
    t.attr_view("r")?
        .ok_or_else(unsupported)?
        .parse()
        .map_err(|_| bad())
}
fn coord(t: &Tag) -> Result<Key> {
    let (col, row) = cells::address(&t.attr_view("r")?.ok_or_else(unsupported)?).ok_or_else(bad)?;
    Ok((row, col))
}
fn range(t: &Tag) -> Result<Rect> {
    let s = t.attr_view("ref")?.ok_or_else(bad)?;
    Rect::parse(Some(&s)).map_err(|_| bad())
}
fn add_inside(t: &Tag, close: usize, end: usize, body: String) -> Result<Patch> {
    if t.empty {
        Ok((
            t.start..end,
            format!("{}{body}</{}>", t.opening(&[])?, t.name()?),
        ))
    } else {
        Ok((close..close, body))
    }
}
fn check_prefix<'a>(t: &'a Tag) -> Result<&'a str> {
    let prefix = t.prefix()?;
    if prefix.len() > 128 {
        return Err(unsupported());
    }
    Ok(prefix)
}
fn check_range(keys: &BTreeSet<Key>, rect: Rect, merge: bool) -> Result<()> {
    for &(row, col) in keys.range((rect.first, 0)..=(rect.last, cells::MAX_COL)) {
        if col >= rect.left && col <= rect.right {
            if !merge {
                return Err(formula());
            }
            if (row, col) != (rect.first, rect.left) {
                return Err(Fault::unsupported(
                    "Write only the top-left cell of a merged Excel range.",
                ));
            }
        }
    }
    Ok(())
}

struct Patcher {
    remaining: Grid,
    keys: BTreeSet<Key>,
    patches: Vec<Patch>,
    row_end: Option<usize>,
    bounds: Option<(Key, Key)>,
}
impl Patcher {
    fn new(remaining: Grid) -> Self {
        let keys = remaining
            .iter()
            .flat_map(|(&row, cols)| cols.keys().map(move |&c| (row, c)))
            .collect();
        let bounds = remaining
            .first_key_value()
            .zip(remaining.last_key_value())
            .map(|((&first, _), (&last, _))| {
                let lo = remaining
                    .values()
                    .flat_map(Cells::keys)
                    .min()
                    .copied()
                    .unwrap_or(1);
                let hi = remaining
                    .values()
                    .flat_map(Cells::keys)
                    .max()
                    .copied()
                    .unwrap_or(1);
                ((first, lo), (last, hi))
            });
        Self {
            remaining,
            keys,
            patches: vec![],
            row_end: None,
            bounds,
        }
    }
    fn dimension(&mut self, t: &Tag, end: usize) -> Result<()> {
        let Some(((top, left), (bottom, right))) = self.bounds else {
            return Ok(());
        };
        let old = range(t)?;
        if old.first <= top && old.last >= bottom && old.left <= left && old.right >= right {
            return Ok(());
        }
        let r = format!(
            "{}:{}",
            address(top.min(old.first), left.min(old.left)),
            address(bottom.max(old.last), right.max(old.right))
        );
        self.patches.push((
            t.start..end,
            format!("{}</{}>", t.opening(&[("ref", Some(&r))])?, t.name()?),
        ));
        Ok(())
    }
    fn cell(&mut self, t: &Tag, end: usize, parent: &Tag) -> Result<()> {
        let (row, col) = coord(t)?;
        let Some(cols) = self.remaining.get_mut(&row) else {
            return Ok(());
        };
        let mut before = String::new();
        while cols.first_key_value().is_some_and(|(&c, _)| c < col) {
            let (n, v) = cols.pop_first().ok_or_else(bad)?;
            before.push_str(&value::cell(check_prefix(parent)?, None, row, n, &v)?);
        }
        if !before.is_empty() {
            self.patches.push((t.start..t.start, before));
        }
        if let Some(v) = cols.remove(&col) {
            let replacement = value::cell(check_prefix(t)?, Some(t), row, col, &v)?;
            self.patches.push((t.start..end, replacement));
        }
        Ok(())
    }
    fn row(&mut self, t: &Tag, close: usize, end: usize, parent: &Tag) -> Result<()> {
        let n = row_number(t)?;
        let close = self.row_end.take().unwrap_or(close);
        let mut insert = String::new();
        while self
            .remaining
            .first_key_value()
            .is_some_and(|(&r, _)| r < n)
        {
            let (r, cells) = self.remaining.pop_first().ok_or_else(bad)?;
            insert.push_str(&value::row_xml(r, &cells, check_prefix(parent)?)?);
        }
        if !insert.is_empty() {
            self.patches.push((t.start..t.start, insert));
        }
        if let Some(cols) = self.remaining.remove(&n) {
            let mut append = String::new();
            for (col, v) in cols {
                append.push_str(&value::cell(check_prefix(t)?, None, n, col, &v)?);
            }
            if !append.is_empty() {
                self.patches.push(add_inside(t, close, end, append)?);
            }
            if !t.empty && t.attr_view("spans")?.is_some() {
                self.patches
                    .push((t.start..t.body, t.opening(&[("spans", None)])?));
            }
        }
        Ok(())
    }
}

// A cell patch cannot also rewrite table column names, references or totals.
// Consult only tables linked by the selected sheet, and only when changing cells.
fn check_table(keys: &BTreeSet<Key>, part: &[u8]) -> Result<()> {
    walk(part, Ns::Sheet, b"table", |depth, node| {
        if let (1, Node::Start(t)) = (depth, node) {
            let rect = Rect::parse(Some(&t.required(b"ref")?)).map_err(|_| bad())?;
            let headers = t
                .attr(b"headerRowCount")?
                .map_or(Ok(1u64), |s| s.parse().map_err(|_| bad()))?;
            let totals = t
                .attr(b"totalsRowCount")?
                .map_or(Ok(0u64), |s| s.parse().map_err(|_| bad()))?;
            let height = rect.last - rect.first + 1;
            if headers > height || totals > height - headers {
                return Err(bad());
            }
            let hits = |from, end| {
                keys.range((from, 0)..(end, 0))
                    .any(|&(_, col)| (rect.left..=rect.right).contains(&col))
            };
            if hits(rect.first, rect.first + headers) {
                return Err(Fault::unsupported(
                    "Cannot edit an Excel table header as a cell. Rename the column with a spreadsheet editor to update structured references.",
                ));
            }
            if hits(rect.last + 1 - totals, rect.last + 1) {
                return Err(Fault::unsupported(
                    "Cannot edit an Excel table totals row as cells. Use a spreadsheet editor to update the table's labels and formulas.",
                ));
            }
        }
        Ok(())
    })
}

pub(super) fn sheet(
    pkg: &mut Package,
    path: &str,
    xml: &[u8],
    grid: Grid,
    active: bool,
    changed: bool,
) -> Result<(Option<Vec<u8>>, usize)> {
    let mut p = Patcher::new(grid);
    let mut formulas = 0;
    let mut has_formula = false;
    let mut cached = None;
    let mut seen = false;
    let mut protected_sheet = false;
    let mut tables = None;
    xml::visit_parts(xml, false, |parents, t, close, end, resolver| {
        let parent = parents.last();
        if !p.keys.is_empty()
            && t.is(X, "tablePart")
            && parent.is_some_and(|a| a.is(X, "tableParts"))
        {
            if tables.is_none() {
                tables = Some(pkg.links(Kind::Tables(path))?);
            }
            let id = rel_id(&t.raw, resolver)?;
            let table = tables.as_mut().ok_or_else(bad)?.take(&id)?;
            check_table(&p.keys, &pkg.part(&table.path)?)?;
        }
        let is_cell = parents.len() == 3
            && t.is(X, "c")
            && parents[2].is(X, "row")
            && parents[1].is(X, "sheetData");
        if t.is(X, "sheetProtection") {
            protected_sheet = true;
        }
        if parents.len() == 4
            && parents[3].is(X, "c")
            && parents[2].is(X, "row")
            && parents[1].is(X, "sheetData")
        {
            if t.is(X, "f") {
                if has_formula {
                    return Err(bad());
                }
                // Spill and data-table result cells may carry cached XML
                // without a formula of their own. Clearing just the anchor
                // would leave the old results visible to the next reader.
                if changed
                    && !matches!(
                        t.attr_view("t")?.as_deref(),
                        None | Some("normal" | "shared")
                    )
                {
                    return Err(Fault::unsupported("Cannot safely invalidate an array or data-table formula. Use the workbook's calculation engine."));
                }
                has_formula = true;
                if active && t.attr_view("ref")?.is_some() {
                    check_range(&p.keys, range(t)?, false)?;
                }
            } else if t.is(X, "v") {
                if cached.replace(t.start..end).is_some() {
                    return Err(bad());
                }
            } else if active && t.is(X, "extLst") && p.keys.contains(&coord(&parents[3])?) {
                return Err(unsupported());
            }
        }
        if is_cell {
            if has_formula {
                formulas += 1;
                if active && p.keys.contains(&coord(t)?) {
                    return Err(formula());
                }
                if changed {
                    if let Some(range) = cached.take() {
                        p.patches.push((range, String::new()));
                    }
                }
            }
            cached = None;
            has_formula = false;
            if active {
                p.cell(t, end, &parents[2])?;
            }
        }
        if !active {
            return Ok(());
        }
        if parents.len() == 1 && t.is(X, "dimension") {
            p.dimension(t, end)?;
        }
        if t.is(X, "mergeCell") {
            check_range(&p.keys, range(t)?, true)?;
        }
        if t.is(X, "extLst") && parent.is_some_and(|a| a.is(X, "row")) {
            p.row_end = Some(t.start);
        }
        if parents.len() == 2 && t.is(X, "row") && parents[1].is(X, "sheetData") {
            p.row(t, close, end, &parents[1])?;
        }
        if parents.len() == 1 && t.is(X, "sheetData") {
            seen = true;
            if !p.remaining.is_empty() {
                let rows = value::rows(&p.remaining, check_prefix(t)?)?;
                p.patches.push(add_inside(t, close, end, rows)?);
            }
        }
        Ok(())
    })?;
    if active && !seen {
        return Err(bad());
    }
    if protected_sheet && (active || !p.patches.is_empty()) {
        return Err(protected());
    }
    let output = if p.patches.is_empty() {
        None
    } else {
        Some(xml::splice(xml, p.patches)?)
    };
    Ok((output, formulas))
}
