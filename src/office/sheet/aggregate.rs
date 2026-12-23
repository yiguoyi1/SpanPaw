//! Reduce an XLSX query while decoding the worksheet. Retain the header,
//! a reusable row and a bounded histogram, not a table of cell objects.
use super::{cells, invalid_header, validate_columns, Book, Header, Package, Plan, Rect, Row};
use crate::{
    budget::Payload,
    contract::{Request, Span},
    error::Result,
    extraction::Cache,
    page::{Histogram, Item, Page, Pos},
    query::contains_scalar,
};
use memchr::memmem::Finder;
use serde_json::Value;
use std::cell::OnceCell;

#[derive(Default)]
struct Counts {
    total: u64,
    groups: Option<Histogram>,
}

#[derive(Default)]
struct Reduction {
    counts: Counts,
    first: Option<(Pos, Item)>,
}

struct Stored {
    key: Vec<u8>,
    records: bool,
    metadata: Value,
    counts: Counts,
}

impl crate::extraction::Retained for Stored {
    fn retained(&self) -> usize {
        self.key.capacity()
            + self.metadata.to_string().len()
            + 4096
            + self
                .counts
                .groups
                .as_ref()
                .map_or(0, Histogram::cache_bytes)
    }
}

impl Stored {
    fn render(&self, mut page: Page) -> Result<Payload> {
        page.annotate(self.metadata.clone());
        match &self.counts.groups {
            Some(groups) => groups.finish(&page, true),
            None => page.count_result(self.counts.total, true),
        }
    }
}

pub(super) fn read(
    cache: &Cache,
    data: &[u8],
    req: &Request,
    mut page: Page,
    view: &str,
    span: Span,
    rect: Rect,
) -> Result<Payload> {
    let records = view == "records";
    let first = req.args.contains_key("first");
    let reduce = || -> Result<(Value, Reduction)> {
        let mut pkg = Package::new(data)?;
        let source = Book::open(&mut pkg)?.select(&mut pkg, req)?;
        let result = pkg.decode_part(&source.sheet.path, first || rect.last <= 256, |xml| {
            scan(&xml, &source.shared, req, records, span, rect)
        })?;
        let metadata = source.sheet.metadata(source.sheet_count);
        Ok((metadata, result))
    };
    // Never reuse an early stop as a statistic, a table or proof of uniqueness.
    if first {
        let (metadata, mut selection) = reduce()?;
        page.annotate(metadata);
        return page.collect(|| Ok(selection.first.take()));
    }
    cache.with::<Option<Stored>, _>(data, |slot| {
        // Source equality and scan limits have already been checked. Include
        // the effective view, which Request::binding deliberately omits.
        // Apply the caller's current byte/token/limit policy on every call.
        let key = if slot.is_some() {
            req.binding()
        } else {
            Vec::new()
        };
        if let Some(Some(memo)) = slot.as_deref() {
            if memo.key == key && memo.records == records {
                return memo.render(page);
            }
        }
        let (metadata, result) = reduce()?;
        let memo = Stored {
            key,
            records,
            counts: result.counts,
            metadata,
        };
        let result = memo.render(page)?;
        if let Some(slot) = slot {
            *slot = Some(memo);
        }
        Ok(result)
    })
}

fn scan(
    xml: &[u8],
    shared: &[String],
    req: &Request,
    records: bool,
    span: Span,
    rect: Rect,
) -> Result<Reduction> {
    let header = OnceCell::new();
    let mut known = Vec::new();
    let mut plan = None::<Plan>;
    let mut group = None;
    let group_by = req.s("count_by");
    let mut result = Reduction::default();
    let counts = &mut result.counts;
    let first_only = req.args.contains_key("first");
    let needle = req.s("contains").map(Finder::new);
    cells::visit(xml, shared, rect, |row| {
        if records {
            if plan.is_none() {
                let first = header.get_or_init(|| Row {
                    number: row.number,
                    cells: std::mem::take(&mut row.cells),
                });
                let parsed = Header::parse(first)?;
                known = parsed.known;
                plan = Some(Plan::new(req, &parsed.names)?);
                if let Some(field) = group_by {
                    // Plan::new has verified the requested name.
                    group = parsed
                        .names
                        .iter()
                        .find(|(_, name)| *name == field)
                        .map(|(i, _)| *i);
                    counts.groups = Some(Histogram::default());
                }
                return Ok(false);
            }
            validate_columns(row, &known)?;
        }
        if row.number <= span.start
            || row.number > span.end
            || needle
                .as_ref()
                .is_some_and(|n| !row.cells.iter().any(|c| contains_scalar(&c.value, n)))
            || plan
                .as_ref()
                .is_some_and(|p| !p.matches(|col| row.get(col)))
        {
            return Ok(false);
        }
        if first_only {
            let pos = Pos {
                index: row.number - 1,
                ..Default::default()
            };
            result.first = Some((
                pos,
                super::item(row.number, &row.cells, plan.as_ref(), req.metadata_only()),
            ));
            return Ok(true);
        }
        if let (Some(buckets), Some(col)) = (&mut counts.groups, group) {
            buckets.add(row.get(col).cloned())?;
        } else {
            counts.total += 1;
        }
        Ok(false)
    })?;
    if records && plan.is_none() {
        return Err(invalid_header());
    }
    Ok(result)
}
