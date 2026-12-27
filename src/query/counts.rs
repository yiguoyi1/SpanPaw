//! Count several independent filters while validating each logical row once.
//! A bit belongs to a predicate, not to a row. No matched data is retained.
use super::{json_filter, parse_filters, pointer::Matcher, Condition, FieldPlan, Record, Records};
use crate::{
    contract::Request,
    error::{Fault, Result},
    source::Input,
};

pub(super) fn tally(passed: u64, masks: &[u64], counts: &mut [u64]) {
    for (&required, n) in masks.iter().zip(counts) {
        *n += u64::from(passed & required == required);
    }
}

pub(super) fn checked(line: &str, tests: &mut [Condition], path: Option<&Matcher>) -> Option<u64> {
    if let Some(path) = path {
        path.checked(line, tests)
    } else if tests.is_empty() {
        json_filter::decide_checked(line, tests, false).map(|_| 0)
    } else {
        json_filter::mask_checked(line, tests, false)
    }
}

impl Records {
    /// The caller has checked layout compatibility and the combined filter
    /// limit. A later invalid column or comparison must not hide an earlier
    /// error. Stop extending the group and leave that step to its own reader.
    pub(crate) fn counts(
        input: &mut Input,
        kind: &str,
        requests: &[&Request],
    ) -> Result<Vec<Result<u64>>> {
        if kind == "json" {
            return super::document::Document::read(input)?
                .rows(input, requests[0])?
                .counts(requests);
        }
        let mut rows = Self::new(input, kind, requests[0])?;
        let masks = rows.masks(requests);
        let mut totals = vec![0; masks.len()];
        input.encoding()?;
        if let Some(cols) = &mut rows.columns {
            let indices = std::mem::take(&mut cols.predicates);
            cols.fields = FieldPlan::new(cols.header.len(), &indices, &[]);
            let mut row = 1;
            loop {
                let record = cols.visit(input, row, true, &[], None, |_, _, fields| {
                    let mut bits = 0;
                    for (i, (test, &col)) in rows.filters.iter().zip(&indices).enumerate() {
                        bits |= u64::from(test.matches_text(fields.get(col))) << i;
                    }
                    tally(bits, &masks, &mut totals);
                    Ok(())
                })?;
                if matches!(record, Record::End) {
                    break;
                }
                row += 1;
            }
        } else {
            rows.count_objects(input, &masks, &mut totals)?;
        }
        Ok(rows.finish_counts(totals, masks))
    }

    pub(super) fn masks(&mut self, requests: &[&Request]) -> Vec<u64> {
        let mut seen: Vec<_> = super::filter_values(requests[0]).iter().collect();
        // The exclusive end can be 64. Empty masks count every row.
        let mut masks = vec![((1u128 << seen.len()) - 1) as u64];
        for req in &requests[1..] {
            let Ok(parsed) = parse_filters(req, self.columns.is_none()) else {
                break;
            };
            // A repeated condition (for example status>=500 in each service
            // count) needs only one comparison per row. Keep first-seen order
            // for missing-field diagnostics. Layout and pointer mode agree.
            let mut filters = Vec::with_capacity(parsed.len());
            let mut required = 0;
            for (raw, test) in super::filter_values(req).iter().zip(parsed) {
                let index = seen.iter().position(|v| *v == raw).unwrap_or_else(|| {
                    seen.push(raw);
                    filters.push(test);
                    seen.len() - 1
                });
                required |= 1u64 << index;
            }
            if let Some(cols) = &mut self.columns {
                let Some(indices) = filters
                    .iter()
                    .map(|t| cols.header.iter().position(|name| *name == t.field.name))
                    .collect::<Option<Vec<_>>>()
                else {
                    break;
                };
                cols.predicates.extend(indices);
            }
            self.filters.extend(filters);
            masks.push(required);
        }
        // The first step alone no longer describes all requested paths.
        if self.pointers {
            self.compiled = Matcher::new(&self.filters);
        }
        masks
    }

    pub(super) fn finish_counts(&self, totals: Vec<u64>, masks: Vec<u64>) -> Vec<Result<u64>> {
        // Invalid numbers and missing fields belong only to steps that used them.
        // An unfiltered count also participates, with an empty bit mask.
        totals
            .into_iter()
            .zip(masks)
            .map(|(n, required)| {
                if self.invalid_numbers & required != 0 {
                    return Err(Fault::data(super::predicate::BAD_EXPONENT));
                }
                if self.scanned {
                    for (i, test) in self.filters.iter().enumerate() {
                        if required & (1 << i) != 0 && !test.field.seen {
                            return Err(test.field.missing("the selected rows"));
                        }
                    }
                }
                Ok(n)
            })
            .collect()
    }

    pub(super) fn object_bits(&mut self, obj: &serde_json::Value) -> u64 {
        let mut bits = 0;
        for (i, test) in self.filters.iter_mut().enumerate() {
            if let Some(value) = test.field.lookup(obj) {
                match test.matches_json(value) {
                    Some(true) => bits |= 1 << i,
                    Some(false) => {}
                    None => self.invalid_numbers |= 1 << i,
                }
            }
        }
        bits
    }

    fn count_objects(
        &mut self,
        input: &mut Input,
        masks: &[u64],
        totals: &mut [u64],
    ) -> Result<()> {
        let mut row = self.jsonl_counts(input, masks, totals)?;
        while let Some(line) = input.line_view(&mut self.buf)? {
            self.scanned = true;
            row += 1;
            let fast = if !self.pointers || self.compiled.is_some() {
                json_filter::eligible(line)
                    .and_then(|s| checked(s, &mut self.filters, self.compiled.as_ref()))
            } else {
                None
            };
            let passed = match fast {
                Some(bits) => bits,
                None => {
                    let obj = super::json_value(line, &format!("row {row}"))?;
                    if !obj.is_object() {
                        return Err(Fault::data("Query requires JSONL objects."));
                    }
                    self.object_bits(&obj)
                }
            };
            tally(passed, masks, totals);
        }
        Ok(())
    }
}
