//! Reduce an XLSX query while decoding the worksheet. Retain the header,
//! a reusable row and a bounded histogram, not a table of cell objects.
use super::{cells, invalid_header, validate_columns, Book, Header, Package, Plan, Rect, Row};
use crate::{
    budget::Payload,
    contract::{Request, Span},
    document::DocumentReply,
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
    additional: Vec<Result<u64>>,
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
) -> Result<DocumentReply> {
    let records = view == "records";
    let first = req.args.contains_key("first");
    let reduce = || reduce(data, &[req], records, span, rect);
    // Never reuse an early stop as a statistic, a table or proof of uniqueness.
    if first {
        let (metadata, mut selection) = reduce()?;
        page.annotate(metadata);
        let hits = page.gather(|| Ok(selection.first.take()))?;
        return DocumentReply::window(req, page, hits, None);
    }
    cache
        .with::<Option<Stored>, _>(data, |slot| {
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
        .map(DocumentReply::Items)
}

/// Only counts on the same sheet and view can be grouped. Resolve column
/// names once per filter and keep later errors attached to their own step.
pub(crate) fn pipeline_counts(
    data: &[u8],
    requests: &[&Request],
) -> Result<crate::office::SheetCounts> {
    let records = requests[0].op == crate::contract::Op::Query;
    let (mut coverage, result) = reduce(data, requests, records, Span::ALL, Rect::parse(None)?)?;
    coverage["view"] = if records { "records" } else { "cells" }.into();
    let totals = std::iter::once(Ok(result.counts.total))
        .chain(result.additional)
        .collect();
    Ok(crate::office::SheetCounts { coverage, totals })
}

fn reduce(
    data: &[u8],
    requests: &[&Request],
    records: bool,
    span: Span,
    rect: Rect,
) -> Result<(Value, Reduction)> {
    let req = requests[0];
    let mut pkg = Package::new(data)?;
    let source = Book::open(&mut pkg)?.select(&mut pkg, req)?;
    let prefix = req.args.contains_key("first") || rect.last <= 256;
    let result = pkg.decode_part(&source.sheet.path, prefix, |xml| {
        scan(&xml, &source.shared, requests, records, span, rect)
    })?;
    Ok((source.sheet.metadata(source.sheet_count), result))
}

fn scan(
    xml: &[u8],
    shared: &[String],
    requests: &[&Request],
    records: bool,
    span: Span,
    rect: Rect,
) -> Result<Reduction> {
    let (req, rest) = requests.split_first().expect("at least one reduction");
    let header = OnceCell::new();
    let mut known = Vec::new();
    let mut plan = None::<Plan>;
    let mut group = None;
    let group_by = req.group_field();
    let mut result = Reduction::default();
    let mut other_plans = Vec::new();
    let other_needles = rest
        .iter()
        .filter_map(|r| r.s("contains").map(Finder::new))
        .collect::<Vec<_>>();
    result
        .additional
        .extend(other_needles.iter().map(|_| Ok(0)));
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
                for query in rest {
                    match Plan::new(query, &parsed.names) {
                        Ok(filter) => {
                            other_plans.push((result.additional.len(), filter));
                            result.additional.push(Ok(0));
                        }
                        Err(fault) => result.additional.push(Err(fault)),
                    }
                }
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
        if row.number <= span.start || row.number > span.end {
            return Ok(false);
        }
        for (i, filter) in &other_plans {
            if let Ok(total) = &mut result.additional[*i] {
                match filter.matches(|col| row.get(col)) {
                    Ok(hit) => *total += u64::from(hit),
                    Err(err) => result.additional[*i] = Err(err),
                }
            }
        }
        for (finder, total) in other_needles.iter().zip(&mut result.additional) {
            if row.cells.iter().any(|c| contains_scalar(&c.value, finder)) {
                *total.as_mut().expect("literal") += 1;
            }
        }
        if needle
            .as_ref()
            .is_some_and(|n| !row.cells.iter().any(|c| contains_scalar(&c.value, n)))
            || !plan
                .as_ref()
                .map_or(Ok(true), |p| p.matches(|col| row.get(col)))?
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
            buckets.add(row.get(col))?;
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
