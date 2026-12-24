mod aggregate;
pub(super) use aggregate::pipeline_counts;
mod cells;
pub(super) mod update;

use super::{
    bad,
    package::{Kind, Package},
    validate_resume,
    xml::{walk, Node, Ns},
};
use crate::{
    budget::Payload,
    contract::{Request, Span},
    error::{Fault, Result},
    page::{At, Item, Page, Pos},
    query::{contains_scalar, worksheet::Plan},
};
use cells::{column, Cell, Rect, Row};
use memchr::memmem::Finder;
use serde_json::{json, Map, Value};
use std::collections::{BTreeSet, HashSet};

struct Sheet {
    name: String,
    visibility: String,
    path: String,
    chart: bool,
}
impl Sheet {
    fn default_data(&self) -> bool {
        !self.chart && self.visibility == "visible"
    }
    fn worksheet(&self) -> Result<()> {
        if self.chart {
            return Err(Fault::unsupported(
                "A chart sheet has no cells. Select a worksheet from --view sheets.",
            ));
        }
        Ok(())
    }
    fn metadata(&self, sheet_count: usize) -> Value {
        let mut meta = json!({
            "sheet": self.name, "sheet_count": sheet_count,
            "visibility": self.visibility, "formula_mode": "cached"
        });
        // State and exact totals apply to this worksheet. Avoid leaking names
        // or cell data from any other sheet, including hidden ones.
        if sheet_count > 1 {
            meta["sheets_not_scanned"] = (sheet_count - 1).into();
        }
        meta
    }
}

pub(super) fn default_sheet(data: &[u8]) -> Result<String> {
    let mut package = Package::new(data)?;
    Book::open(&mut package)?
        .sheets
        .into_iter()
        .find(Sheet::default_data)
        .map(|s| s.name)
        .ok_or_else(bad)
}

struct Selection {
    first_visible: bool,
    sheet: Sheet,
    sheet_count: usize,
    shared: Vec<String>,
}
struct Book {
    sheets: Vec<Sheet>,
    strings: Option<String>,
}
impl Book {
    fn open(pkg: &mut Package) -> Result<Self> {
        let mut links = pkg.links(Kind::Sheets)?;
        let mut sheets = Vec::new();
        let mut names = HashSet::new();
        let mut list = false;
        walk(
            &pkg.part("xl/workbook.xml")?,
            Ns::Sheet,
            b"workbook",
            |depth, node| {
                match node {
                    Node::Start(t) if t.ns == Ns::Sheet => match (depth, t.name) {
                        (2, b"sheets") => list = true,
                        (3, b"sheet") if list => {
                            let name = t.required(b"name")?;
                            if name.len() > super::MAX_SHEET_NAME || !names.insert(name.clone()) {
                                return Err(bad());
                            }
                            let visibility = t
                                .attr(b"state")?
                                .map_or_else(|| "visible".to_owned(), |s| s.into_owned());
                            if !matches!(visibility.as_str(), "visible" | "hidden" | "veryHidden") {
                                return Err(bad());
                            }
                            let link = links.take(&t.rel_id()?)?;
                            sheets.push(Sheet {
                                name,
                                visibility,
                                path: link.path,
                                chart: link.chart,
                            });
                        }
                        _ => {}
                    },
                    Node::End if depth == 2 => list = false,
                    _ => {}
                }
                Ok(())
            },
        )?;
        if sheets.is_empty() {
            return Err(bad());
        }
        Ok(Self {
            sheets,
            strings: links.strings,
        })
    }
    fn list(&self, mut page: Page) -> Result<Payload> {
        let n = self.sheets.len();
        validate_resume(&page, Span::ALL, n as u64)?;
        page.annotate(json!({"sheet_count":n}));
        let start = page.resume.map_or(0, |p| p.index as usize);
        let mut sheets = self.sheets.iter().enumerate().skip(start);
        page.collect(|| {
            Ok(sheets.next().map(|(i, s)| {
                (
                    Pos {
                        index: i as u64,
                        ..Default::default()
                    },
                    json!({"at":{"sheet":i+1},"value":s.name,"visibility":s.visibility,
                        "kind":if s.chart {"chartsheet"} else {"worksheet"}}),
                )
            }))
        })
    }
    fn select(self, pkg: &mut Package, req: &Request) -> Result<Selection> {
        let sheet_count = self.sheets.len();
        let default_name = self
            .sheets
            .iter()
            .find(|s| s.default_data())
            .map(|s| s.name.clone());
        let sheet = self
            .sheets
            .into_iter()
            .find(|s| match req.s("sheet") {
                Some(name) => s.name == name,
                None => s.default_data(),
            })
            .ok_or_else(|| {
                Fault::new(
                    "NOT_FOUND",
                    "No matching worksheet. Use the sheets view to list names.",
                    3,
                )
            })?;
        sheet.worksheet()?;
        let shared = match self.strings {
            Some(path) => cells::strings(&pkg.part(&path)?)?,
            None => Vec::new(),
        };
        Ok(Selection {
            first_visible: default_name.as_deref() == Some(&sheet.name),
            sheet,
            sheet_count,
            shared,
        })
    }
    fn table(self, pkg: &mut Package, req: &Request, rect: Rect) -> Result<Table> {
        let Selection {
            sheet,
            first_visible,
            sheet_count,
            shared,
        } = self.select(pkg, req)?;
        let rows = pkg.decode_part(&sheet.path, rect.last <= 256, |xml| {
            cells::rows(&xml, &shared, rect)
        })?;
        Ok(Table {
            coverage: rect,
            first_visible,
            sheet,
            sheet_count,
            rows,
        })
    }
}
struct Table {
    coverage: Rect,
    first_visible: bool,
    sheet: Sheet,
    sheet_count: usize,
    rows: Vec<Row>,
}
fn invalid_header() -> Fault {
    Fault::data("The records view needs unique text headers on worksheet row 1 for every populated column. Use cells to read the sheet directly.")
}
struct Header<'a> {
    names: Vec<(u16, &'a str)>,
    known: Vec<bool>,
}
impl<'a> Header<'a> {
    fn parse(row: &'a Row) -> Result<Self> {
        if row.number != 1 {
            return Err(invalid_header());
        }
        let mut seen = HashSet::new();
        let mut names = Vec::new();
        let mut known =
            vec![false; usize::from(row.cells.last().ok_or_else(invalid_header)?.col) + 1];
        for c in &row.cells {
            let name = c
                .value
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(invalid_header)?;
            if name.len() > 4096 || !seen.insert(name) {
                return Err(invalid_header());
            }
            names.push((c.col, name));
            known[usize::from(c.col)] = true;
        }
        Ok(Self { names, known })
    }
}
fn validate_columns(row: &Row, known: &[bool]) -> Result<()> {
    if row
        .cells
        .iter()
        .any(|c| known.get(usize::from(c.col)) != Some(&true))
    {
        return Err(invalid_header());
    }
    Ok(())
}
impl Table {
    fn header(&self) -> Result<Vec<(u16, &str)>> {
        let first = self.rows.first().ok_or_else(invalid_header)?;
        let header = Header::parse(first)?;
        for row in self.rows.iter().skip(1) {
            validate_columns(row, &header.known)?;
        }
        Ok(header.names)
    }
}
struct SavedTable {
    table: std::sync::Arc<Table>,
    cost: usize,
}
impl crate::extraction::Retained for SavedTable {
    fn retained(&self) -> usize {
        self.cost
    }
}

// Store at most one sheet per workbook. Explicit names and the default
// selection must never alias two different worksheets from the same package.
fn load_table(
    cache: &crate::extraction::Cache,
    data: &[u8],
    req: &Request,
    rect: Rect,
) -> Result<std::sync::Arc<Table>> {
    use std::sync::Arc;
    cache.with::<Option<SavedTable>, _>(data, |slot| {
        if let Some(Some(saved)) = slot.as_deref() {
            let t = &saved.table;
            if t.coverage.covers(rect)
                && req
                    .s("sheet")
                    .map_or(t.first_visible, |s| s == t.sheet.name)
            {
                return Ok(t.clone());
            }
        }
        let mut pkg = Package::new(data)?;
        let table = Arc::new(Book::open(&mut pkg)?.table(&mut pkg, req, rect)?);
        if let Some(slot) = slot {
            let mut cost = table.rows.capacity() * std::mem::size_of::<Row>() + 2048;
            for r in &table.rows {
                cost += r.cells.capacity() * std::mem::size_of::<Cell>() + 32;
                cost += r
                    .cells
                    .iter()
                    .map(|c| {
                        let value = match &c.value {
                            Value::String(s) => s.capacity() + 32,
                            Value::Number(n) => n.as_str().len() + 32,
                            _ => 0,
                        };
                        value + c.formula.as_ref().map_or(0, |s| s.capacity() + 32)
                    })
                    .sum::<usize>();
                if cost > crate::extraction::MAX_PARSED {
                    return Ok(table);
                }
            }
            *slot = Some(SavedTable {
                table: Arc::clone(&table),
                cost,
            });
        }
        Ok(table)
    })
}

pub(crate) struct Schema {
    pub coverage: Value,
    pub fields: Vec<(String, BTreeSet<&'static str>)>,
    pub rows: usize,
}
pub(super) fn fields(
    cache: &crate::extraction::Cache,
    data: &[u8],
    req: &Request,
) -> Result<Schema> {
    let table = load_table(cache, data, req, Rect::ALL)?;
    let names = table.header()?;
    let mut types = vec![BTreeSet::new(); usize::from(names.last().ok_or_else(bad)?.0) + 1];
    for c in table.rows.iter().skip(1).flat_map(|r| &r.cells) {
        types[usize::from(c.col)].insert(match c.value {
            Value::String(_) => "string",
            Value::Number(_) => "number",
            Value::Bool(_) => "boolean",
            _ => "null",
        });
    }
    let fields = names
        .into_iter()
        .map(|(i, n)| (n.to_owned(), std::mem::take(&mut types[usize::from(i)])))
        .collect();
    Ok(Schema {
        coverage: table.sheet.metadata(table.sheet_count),
        fields,
        rows: table.rows.len() - 1,
    })
}

fn item(row: u64, cells: &[Cell], plan: Option<&Plan>, metadata_only: bool) -> Item {
    let at = At::Row { row };
    if metadata_only {
        return Item::Position { at };
    }
    let mut values = Map::new();
    let mut formulas = Map::new();
    for cell in cells {
        let key = match plan {
            Some(plan) => match plan.key(cell.col) {
                Some(s) => s.to_owned(),
                None => continue,
            },
            None => column(cell.col),
        };
        if plan.is_none() {
            if let Some(f) = &cell.formula {
                formulas.insert(key.clone(), f.as_str().into());
            }
        }
        values.insert(key, cell.value.clone());
    }
    let value = Value::Object(values);
    if formulas.is_empty() {
        Item::Located { at, value }
    } else {
        Item::Other(json!({"at":{"row":row},"value":value,"formulas":formulas}))
    }
}

pub(super) fn read(
    cache: &crate::extraction::Cache,
    data: &[u8],
    req: &Request,
    mut page: Page,
    view: &str,
    span: Span,
) -> Result<Payload> {
    if view == "sheets" {
        return Book::open(&mut Package::new(data)?)?.list(page);
    }
    let mut rect = Rect::parse(req.s("cells"))?;
    // A record range still needs the header. Nothing after its physical
    // last row can alter a value within the requested range.
    rect.last = rect.last.min(span.end);
    if req.aggregate() || req.args.contains_key("first") && page.resume.is_none() {
        return aggregate::read(cache, data, req, page, view, span, rect);
    }
    let table = load_table(cache, data, req, rect)?;
    let plan = if view == "records" {
        Some(Plan::new(req, &table.header()?)?)
    } else {
        None
    };
    let first = rect
        .first
        .max(span.start.saturating_add(1))
        .max(if plan.is_some() { 2 } else { 1 });
    let last = rect.last.min(span.end);
    validate_resume(
        &page,
        Span {
            start: first - 1,
            end: last,
        },
        last,
    )?;
    let start = page.resume.map_or(first, |p| p.index + 1);
    page.annotate(table.sheet.metadata(table.sheet_count));
    let lo = table.rows.partition_point(|r| r.number < start);
    let mut rows = table.rows[lo..].iter().take_while(|r| r.number <= last);
    let needle = req.s("contains").map(Finder::new);
    let next = || -> Result<Option<(Pos, Item)>> {
        for row in rows.by_ref() {
            let a = row.cells.partition_point(|c| c.col < rect.left);
            let b = row.cells.partition_point(|c| c.col <= rect.right);
            let cells = &row.cells[a..b];
            if cells.is_empty()
                || needle
                    .as_ref()
                    .is_some_and(|n| !cells.iter().any(|c| contains_scalar(&c.value, n)))
                || plan
                    .as_ref()
                    .is_some_and(|p| !p.matches(|col| row.get(col)))
            {
                continue;
            }
            let pos = Pos {
                index: row.number - 1,
                ..Default::default()
            };
            return Ok(Some((
                pos,
                item(row.number, cells, plan.as_ref(), req.metadata_only()),
            )));
        }
        Ok(None)
    };
    page.collect(next)
}
