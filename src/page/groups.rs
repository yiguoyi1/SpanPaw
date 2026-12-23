//! A bounded histogram of matching scalar fields. No rows or buffers survive
//! the iteration. The first occurrence of each value breaks ties deterministically.
use super::{End, Item, Page, Pos};
use crate::{
    budget::Payload,
    error::{Fault, Result},
};
use serde_json::{json, Value};
use std::collections::HashMap;

const MAX_GROUPS: usize = 4096;
const MAX_KEY_BYTES: usize = 1024;

struct Bucket {
    value: Value,
    first: u64,
    count: u64,
}

impl Page {
    pub fn grouped(
        &self,
        field: &str,
        mut next: impl FnMut() -> Result<Option<(Pos, Item)>>,
    ) -> Result<Payload> {
        let mut groups = Histogram::default();
        let exact = loop {
            let mut record = match next() {
                Ok(Some((_, Item::Located { value, .. }))) => value,
                Ok(Some(_)) => return Err(Fault::data("Expected a record for count_by.")),
                Ok(None) => break true,
                Err(e) if e.code == "SCAN_LIMIT" => break false,
                Err(e) => return Err(e),
            };
            groups.add(record.as_object_mut().and_then(|obj| obj.remove(field)))?;
        };
        groups.finish(self, exact)
    }
}

/// Both pull-based record readers and streaming worksheet callbacks feed
/// the same bounds, tie breaking, missing-value and budget policy.
#[derive(Default)]
pub(crate) struct Histogram {
    groups: HashMap<String, Bucket>,
    total: u64,
    missing: u64,
}
impl Histogram {
    pub fn add(&mut self, value: Option<Value>) -> Result<()> {
        self.total += 1;
        let Some(value) = value else {
            self.missing += 1;
            return Ok(());
        };
        if value.is_object() || value.is_array() {
            return Err(Fault::data(
                "count_by requires a scalar. Select a nested field with pointers.",
            ));
        }
        if value.as_str().is_some_and(|s| s.len() > MAX_KEY_BYTES) {
            return Err(Fault::limit("Group values may use up to 1024 JSON bytes."));
        }
        let mut key = value.to_string();
        if key.len() > MAX_KEY_BYTES {
            return Err(Fault::limit("Group values may use up to 1024 JSON bytes."));
        }
        if value.is_number() {
            key = crate::query::numeric_group(&key)?;
        }
        self.groups
            .entry(key)
            .or_insert(Bucket {
                value,
                first: self.total,
                count: 0,
            })
            .count += 1;
        if self.groups.len() > MAX_GROUPS {
            return Err(Fault::limit(
                "More than 4096 groups. Narrow the query or choose a field with fewer values.",
            ));
        }
        Ok(())
    }
    pub fn cache_bytes(&self) -> usize {
        self.groups.capacity() * (std::mem::size_of::<Bucket>() + 64)
            + self
                .groups
                .iter()
                .map(|(key, b)| {
                    key.capacity()
                        + match &b.value {
                            Value::String(s) => s.capacity() + 32,
                            Value::Number(n) => n.as_str().len() + 32,
                            _ => 0,
                        }
                })
                .sum::<usize>()
    }
    pub fn finish(&self, page: &Page, exact: bool) -> Result<Payload> {
        let mut ranked = self.groups.values().collect::<Vec<_>>();
        ranked.sort_unstable_by(|a, b| b.count.cmp(&a.count).then(a.first.cmp(&b.first)));
        let total = self.total;
        let missing = self.missing;
        let mut base = page.envelope(if exact { End::Done } else { End::Partial });
        base["count"] = total.into();
        base["exact"] = exact.into();
        base["distinct"] = ranked.len().into();
        base["missing"] = missing.into();
        let mut unreported = total - missing;
        let mut others = vec![unreported];
        let mut items = Vec::new();
        for group in ranked.into_iter().take(page.limit) {
            unreported -= group.count;
            others.push(unreported);
            items.push(json!({"value":group.value,"count":group.count}));
        }
        let candidate = |n: usize| {
            let mut v = base.clone();
            v["items"] = Value::Array(items[..n].to_vec());
            v["other"] = others[n].into();
            page.budget.pack(v)
        };
        if let Ok(all) = candidate(items.len()) {
            return Ok(all);
        }
        // A nonempty histogram must display at least its most frequent key.
        // Trim whole groups only, accounting for all omitted rows in other.
        let (mut lo, mut hi) = (1, items.len());
        let mut best = None;
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if let Ok(body) = candidate(mid) {
                best = Some(body);
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        best.ok_or_else(Fault::budget)
    }
}
