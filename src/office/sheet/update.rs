//! Single-workbook edits. All requested coordinates refer to the original
//! workbook. Each affected part is staged once, after every guard succeeds.
use super::{cells, column, Book, Rect, Sheet};
use crate::{
    error::{Fault, Result},
    office::{
        change::{
            base,
            xml::{self, esc, HEAD, R, REL, X},
            Parts,
        },
        package::Package,
    },
    transfer::structured::{self, Change, Format, Job, Report, Step},
};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
mod patch;
mod value;

const DOC: &str = "xl/workbook.xml";
type Cells = BTreeMap<u16, Value>;
type Grid = BTreeMap<u64, Cells>;
type Key = (u64, u16);
fn address(row: u64, col: u16) -> String {
    format!("{}{row}", column(col))
}
fn bad() -> Fault {
    Fault::data("Invalid or ambiguous XLSX worksheet structure.")
}
fn protected() -> Fault {
    Fault::unsupported("Cannot edit a protected workbook or worksheet.")
}
fn formula() -> Fault {
    Fault::unsupported("Choose input cells outside formulas and array ranges. Recalculate in a spreadsheet application.")
}
fn large() -> Fault {
    Fault::limit("At most 4096 cells per edit batch.")
}
fn locate<'a>(sheets: &'a [Sheet], wanted: Option<&str>) -> Result<&'a Sheet> {
    let sheet = sheets
        .iter()
        .find(|s| wanted.map_or(s.default_data(), |name| name == s.name))
        .ok_or_else(|| {
            Fault::arg("Specify an existing sheet name or use the first visible worksheet.")
        })?;
    sheet.worksheet()?;
    Ok(sheet)
}
fn create(body: &str, typed: bool, name: &str, report: &mut Report) -> Result<Parts> {
    if name.trim().is_empty()
        || name.encode_utf16().count() > 31
        || name.starts_with('\'')
        || name.ends_with('\'')
        || name.contains([':', '\\', '/', '?', '*', '[', ']'])
        || name.chars().any(char::is_control)
        || name.eq_ignore_ascii_case("History")
    {
        return Err(Fault::arg(
            "Use a valid Excel worksheet name of up to 31 characters.",
        ));
    }
    let grid = value::input(body, typed)?;
    let mut parts = base(
        Format::Book,
        r#"<Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>"#,
    );
    let title = esc(name)?;
    parts.insert(DOC.into(),format!(r#"{HEAD}<workbook xmlns="{X}" xmlns:r="{R}"><sheets><sheet name="{title}" sheetId="1" r:id="rId1"/></sheets></workbook>"#).into_bytes());
    parts.insert("xl/_rels/workbook.xml.rels".into(),format!(r#"{HEAD}<Relationships xmlns="{REL}"><Relationship Id="rId1" Type="{R}/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#).into_bytes());
    let rows = value::rows(&grid, "")?;
    let corner = address(
        grid.len() as u64,
        grid.values().map(|c| c.len() as u16).max().unwrap_or(1),
    );
    let xml=format!(r#"{HEAD}<worksheet xmlns="{X}"><dimension ref="A1:{corner}"/><sheetData>{rows}</sheetData></worksheet>"#).into_bytes();
    cells::visit(&xml, &[], Rect::ALL, |_| Ok(false))?;
    parts.insert("xl/worksheets/sheet1.xml".into(), xml);
    report.info.insert("sheet".into(), name.into());
    report.info.insert("rows_written".into(), grid.len().into());
    Ok(parts)
}

struct Target {
    index: usize,
    value: Option<Value>,
    previous: Value,
    convert_from: Option<&'static str>,
}
#[derive(Default)]
struct Plan {
    targets: BTreeMap<Key, Target>,
}
impl Plan {
    fn add(&mut self, step: &Step, index: usize, total: &mut u64) -> Result<()> {
        let rect = Rect::parse(step.cells)?;
        let cols = usize::from(rect.right - rect.left + 1);
        let rows = rect.last - rect.first + 1;
        *total += rows * cols as u64;
        if *total > 4096 {
            return Err(large());
        }
        let shape = || {
            Fault::arg(
                "Use one scalar for one cell or a JSON matrix exactly matching the cell rectangle.",
            )
        };
        let multiple = cols > 1 || rows > 1;
        for row in rect.first..=rect.last {
            for col in rect.left..=rect.right {
                let val = match &step.change {
                    Change::Clear => Some(Value::Null),
                    Change::Text { value, .. } if !multiple => Some(Value::String((*value).into())),
                    Change::Cell(Value::Array(grid)) if grid.len() == rows as usize => {
                        let values = grid[(row - rect.first) as usize]
                            .as_array()
                            .filter(|r| r.len() == cols)
                            .ok_or_else(shape)?;
                        Some(values[usize::from(col - rect.left)].clone())
                    }
                    Change::Cell(v) if !multiple => Some(v.clone()),
                    Change::Literal { .. } => None,
                    _ => return Err(shape()),
                };
                if let Some(v) = &val {
                    value::scalar(v)?;
                }
                let target = Target {
                    index,
                    value: val,
                    previous: Value::Null,
                    convert_from: None,
                };
                if self.targets.insert((row, col), target).is_some() {
                    return Err(structured::overlap());
                }
            }
        }
        Ok(())
    }
    fn materialize(
        mut self,
        sheet: &Sheet,
        xml: &[u8],
        shared: &[String],
        steps: &[Step],
        report: &mut Report,
    ) -> Result<Grid> {
        if self.targets.is_empty() {
            return Ok(Grid::new());
        }
        cells::visit(xml, shared, Rect::ALL, |row| {
            for c in &mut row.cells {
                if let Some(t) = self.targets.get_mut(&(row.number, c.col)) {
                    if c.formula.is_some() {
                        return Err(formula());
                    }
                    // Explicit text assignments convert the stored type even
                    // for equal values. Literal edits convert only on a change.
                    if t.value.as_ref().is_some_and(Value::is_string)
                        || matches!(steps[t.index].change, Change::Literal { old, new, .. } if old != new)
                    {
                        t.convert_from = match c.kind {
                            cells::Type::Date => Some("date"),
                            cells::Type::Error => Some("error"),
                            _ => None,
                        };
                    }
                    t.previous = c.value.take();
                }
            }
            Ok(false)
        })?;
        let mut grid = Grid::new();
        for ((row, col), t) in self.targets {
            let mut location = json!({"sheet":sheet.name,"cell":address(row,col)});
            if let Some(kind) = t.convert_from.filter(|_| report.show) {
                location["before_type"] = kind.into();
                location["after_type"] = "text".into();
            }
            let new = if let Some(val) = t.value {
                let size = val.as_str().map_or_else(|| val.to_string().len(), str::len);
                report.record(t.index, size, location, &t.previous, &val)?;
                val
            } else {
                let step = &steps[t.index];
                let Change::Literal { old, new, .. } = step.change else {
                    return Err(bad());
                };
                let Some(text) = t.previous.as_str() else {
                    continue;
                };
                let hits = structured::matches(text, old)?;
                if hits.is_empty() {
                    continue;
                }
                let mut output = String::new();
                let mut at = 0;
                for hit in hits {
                    let mut place = location.clone();
                    place["text_byte"] = hit.start.into();
                    report.literal(t.index, step, place)?;
                    output.push_str(&text[at..hit.start]);
                    output.push_str(new);
                    at = hit.end;
                }
                output.push_str(&text[at..]);
                Value::String(output)
            };
            if new != t.previous || t.convert_from.is_some() {
                grid.entry(row).or_default().insert(col, new);
            }
        }
        Ok(grid)
    }
}
fn append_rows(
    body: &str,
    typed: bool,
    xml: &[u8],
    shared: &[String],
    report: &mut Report,
) -> Result<Grid> {
    let last = cells::visit(xml, shared, Rect::ALL, |_| Ok(false))?;
    let grid = value::input(body, typed)?;
    if last + grid.len() as u64 > cells::MAX_ROW {
        return Err(Fault::arg(
            "No room after the last defined worksheet row. Check blank or hidden rows.",
        ));
    }
    report.info.insert("first_row".into(), (last + 1).into());
    report.info.insert("rows_written".into(), grid.len().into());
    Ok(grid.into_iter().map(|(n, cols)| (last + n, cols)).collect())
}

pub(in crate::office) fn run(
    pkg: Option<&mut Package>,
    job: Job,
    report: &mut Report,
) -> Result<Parts> {
    if let (None, Job::Make { body, sheet, typed }) = (&pkg, job) {
        return create(body, typed, sheet.unwrap_or("Sheet1"), report);
    }
    let pkg = pkg.ok_or_else(bad)?;
    let Book { sheets, strings } = Book::open(pkg)?;
    let workbook = patch::workbook(&pkg.part(DOC)?)?;
    let shared = if let Some(path) = strings {
        cells::strings(&pkg.part(&path)?)?
    } else {
        vec![]
    };
    let mut selected = BTreeMap::<&str, Plan>::new();
    match job {
        Job::Edit(steps) => {
            let mut total = 0;
            for (i, step) in steps.iter().enumerate() {
                let sheet = locate(&sheets, step.sheet)?;
                selected
                    .entry(&sheet.name)
                    .or_default()
                    .add(step, i, &mut total)?;
            }
        }
        Job::Make { sheet, .. } => {
            selected.insert(&locate(&sheets, sheet)?.name, Plan::default());
        }
    }
    if let Some(&name) = selected.keys().next().filter(|_| selected.len() == 1) {
        report.info.insert("sheet".into(), name.into());
    }
    let mut seen = BTreeSet::new();
    let mut sources = Vec::new();
    let mut changed = false;
    for sheet in &sheets {
        if !seen.insert(sheet.path.to_ascii_lowercase()) {
            return Err(bad());
        }
        if sheet.chart {
            continue;
        }
        let xml = pkg.part(&sheet.path)?;
        let selected = selected.remove(sheet.name.as_str());
        let active = selected.is_some();
        let grid = match (selected, job) {
            (None, _) => Grid::new(),
            (Some(plan), Job::Edit(steps)) => {
                plan.materialize(sheet, &xml, &shared, steps, report)?
            }
            (Some(_), Job::Make { body, typed, .. }) => {
                append_rows(body, typed, &xml, &shared, report)?
            }
        };
        changed |= !grid.is_empty();
        sources.push((sheet, xml, grid, active));
    }
    if let Job::Edit(steps) = job {
        report.check(steps)?;
    }
    let mut parts = Parts::new();
    let mut formulas = 0;
    for (sheet, xml, grid, active) in sources {
        let (out, count) = patch::sheet(pkg, &sheet.path, &xml, grid, active, changed)?;
        formulas += count;
        if let Some(data) = out {
            if active {
                cells::visit(&data, &shared, Rect::ALL, |_| Ok(false))?;
            }
            parts.insert(sheet.path.clone(), data);
        }
    }
    if formulas > 0 && changed {
        parts.insert(DOC.into(), workbook);
        report
            .info
            .insert("recalculation_required".into(), true.into());
        report.info.insert("formula_cells".into(), formulas.into());
    }
    Ok(parts)
}
