//! A bounded histogram of matching scalar fields. No rows or buffers survive
//! the iteration. The first occurrence of each value breaks ties deterministically.
use super::{End, Page};
use crate::{
    budget::Payload,
    error::{Fault, Result},
    query::ScalarKey,
};
use serde_json::{json, Value};
use std::collections::HashMap;

const MAX_GROUPS: usize = 4096;
const MAX_KEY_BYTES: usize = 1024;

fn key_limit() -> Fault {
    Fault::limit("Group values may use up to 1024 JSON bytes.")
}

impl Page {
    /// A reader can hand the histogram a borrowed field while its source
    /// buffer is still live. Only distinct values need storage.
    pub fn grouped(&self, mut next: impl FnMut(&mut Histogram) -> Result<bool>) -> Result<Payload> {
        let mut groups = Histogram::default();
        let exact = loop {
            match next(&mut groups) {
                Ok(true) => continue,
                Ok(false) => break true,
                Err(e) if e.code == "SCAN_LIMIT" => break false,
                Err(e) => return Err(e),
            }
        };
        groups.finish(self, exact)
    }
}

struct Tally {
    first: u64,
    count: u64,
}

#[derive(serde::Serialize)]
#[serde(untagged)]
enum Label<'a> {
    Text(&'a str),
    Scalar(&'a Value),
}

/// Text is kept just once and looked up by borrowed str. Other scalars have
/// their own namespace so that "null" and null (or "1" and 1) stay distinct.
/// Both tables share the 4,096-key cap and the same encounter order.
#[derive(Default)]
pub(crate) struct Histogram {
    text: HashMap<String, Tally>,
    scalars: HashMap<ScalarKey, (Tally, Value)>,
    total: u64,
    missing: u64,
}

impl Histogram {
    pub(crate) fn distinct(&self) -> usize {
        self.text.len() + self.scalars.len()
    }

    pub(crate) fn has_matches(&self) -> bool {
        self.total != 0
    }

    /// Merge in input order. Shift the local ordinal by the number of
    /// previous matches (including missing values), keeping the first
    /// spelling for numerically equivalent labels.
    pub(crate) fn merge(&mut self, other: Self) -> Result<()> {
        let offset = self.total;
        self.total += other.total;
        self.missing += other.missing;
        for (name, mut tally) in other.text {
            tally.first += offset;
            self.text
                .entry(name)
                .and_modify(|t| t.count += tally.count)
                .or_insert(tally);
        }
        for (name, (mut tally, value)) in other.scalars {
            tally.first += offset;
            self.scalars
                .entry(name)
                .and_modify(|(t, _)| t.count += tally.count)
                .or_insert((tally, value));
        }
        self.check_capacity()
    }

    fn check_capacity(&self) -> Result<()> {
        if self.distinct() > MAX_GROUPS {
            return Err(Fault::limit(
                "More than 4096 groups. Narrow the query or choose a field with fewer values.",
            ));
        }
        Ok(())
    }

    pub fn add_text(&mut self, text: &str) -> Result<()> {
        self.total += 1;
        if text.len() + 2 > MAX_KEY_BYTES {
            return Err(key_limit());
        }
        if let Some(hit) = self.text.get_mut(text) {
            hit.count += 1;
            return Ok(());
        }
        // Escapes and the surrounding quotes count against the JSON cap.
        if serde_json::to_string(text).expect("string").len() > MAX_KEY_BYTES {
            return Err(key_limit());
        }
        self.text.insert(
            text.to_owned(),
            Tally {
                first: self.total,
                count: 1,
            },
        );
        self.check_capacity()
    }

    pub fn add_integer(&mut self, value: i128) -> Result<()> {
        self.add_scalar(ScalarKey::Integer(value), || Value::from(value))
    }

    pub fn add(&mut self, value: Option<&Value>) -> Result<()> {
        let Some(value) = value else {
            self.total += 1;
            self.missing += 1;
            return Ok(());
        };
        let key = match value {
            Value::String(s) => return self.add_text(s),
            Value::Bool(b) => ScalarKey::Bool(*b),
            Value::Null => ScalarKey::Null,
            Value::Number(n) => {
                if n.as_str().len() > MAX_KEY_BYTES {
                    return Err(key_limit());
                }
                crate::query::numeric_group(n.as_str())?
            }
            _ => {
                return Err(Fault::data(
                    "count_by requires a scalar. Select a nested field with pointers.",
                ))
            }
        };
        self.add_scalar(key, || value.clone())
    }

    fn add_scalar(&mut self, key: ScalarKey, label: impl FnOnce() -> Value) -> Result<()> {
        self.total += 1;
        self.scalars
            .entry(key)
            .or_insert_with(|| {
                (
                    Tally {
                        first: self.total,
                        count: 0,
                    },
                    label(),
                )
            })
            .0
            .count += 1;
        self.check_capacity()
    }

    pub fn cache_bytes(&self) -> usize {
        self.text.capacity() * (std::mem::size_of::<Tally>() + 64)
            + self.text.keys().map(String::capacity).sum::<usize>()
            + self.scalars.capacity() * (std::mem::size_of::<(ScalarKey, Tally, Value)>() + 40)
            + self
                .scalars
                .iter()
                .map(|(key, (_, value))| {
                    let bytes = match key {
                        ScalarKey::Decimal { digits, .. } => digits.capacity(),
                        _ => 0,
                    };
                    bytes
                        + match value {
                            Value::Number(n) => n.as_str().len() + 32,
                            _ => 0,
                        }
                })
                .sum::<usize>()
    }

    pub fn finish(&self, page: &Page, exact: bool) -> Result<Payload> {
        let mut ranked = self
            .text
            .iter()
            .map(|(s, t)| (t, Label::Text(s)))
            .chain(self.scalars.values().map(|(t, v)| (t, Label::Scalar(v))))
            .collect::<Vec<_>>();
        ranked.sort_unstable_by(|(a, _), (b, _)| b.count.cmp(&a.count).then(a.first.cmp(&b.first)));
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
        for (group, value) in ranked.into_iter().take(page.limit) {
            unreported -= group.count;
            others.push(unreported);
            items.push(json!({"value":value,"count":group.count}));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_numbers_share_groups_with_exact_decimal_notation() {
        use crate::query::{numeric_group, ScalarKey};
        let mut groups = Histogram::default();
        for (text, n) in [
            ("200.0", 200_i128),
            ("5.03e2", 503),
            ("-0.000e+77", 0),
            ("-9223372036854775808.00", i64::MIN.into()),
            ("18446744073709551615.0", u64::MAX.into()),
            ("-170141183460469231731687303715884105728", i128::MIN),
            ("170141183460469231731687303715884105727.00", i128::MAX),
        ] {
            assert_eq!(numeric_group(text).unwrap(), ScalarKey::Integer(n));
            groups
                .add(Some(&serde_json::from_str(text).unwrap()))
                .unwrap();
            groups.add_integer(n).unwrap();
            assert_eq!(groups.scalars[&ScalarKey::Integer(n)].0.count, 2);
        }
        assert_eq!(groups.distinct(), 7);
        for text in [
            "1e-10",
            "0.00001",
            "1.00000000000000001",
            "1e1000000",
            "170141183460469231731687303715884105728",
            "-170141183460469231731687303715884105729",
        ] {
            assert!(!matches!(
                numeric_group(text).unwrap(),
                ScalarKey::Integer(_)
            ));
        }
        assert_ne!(
            numeric_group("0.0001").unwrap(),
            numeric_group("1e-5").unwrap()
        );
        assert_eq!(
            numeric_group("0.00001").unwrap(),
            numeric_group("1e-5").unwrap()
        );
    }

    #[test]
    fn merging_chunks_keeps_earliest_spelling_and_global_tie_order() {
        let mut early = Histogram::default();
        let mut late = Histogram::default();
        early.add(None).unwrap();
        early
            .add(Some(&serde_json::from_str("1.00").unwrap()))
            .unwrap();
        early.add_text("z").unwrap();
        late.add_text("z").unwrap();
        late.add(Some(&json!(1))).unwrap();
        late.add(Some(&Value::Null)).unwrap();
        late.add(None).unwrap();
        late.add_text("1").unwrap();
        early.merge(late).unwrap();
        assert_eq!((early.total, early.missing, early.distinct()), (8, 2, 4));
        let (n, v) = &early.scalars[&crate::query::numeric_group("1").unwrap()];
        assert_eq!((n.first, n.count), (2, 2));
        assert_eq!(v.to_string(), "1.00");
        assert_eq!((early.text["z"].first, early.text["z"].count), (3, 2));
        assert_eq!(early.scalars[&ScalarKey::Null].0.first, 6);
        assert_eq!(early.text["1"].first, 8);
    }

    #[test]
    fn merging_does_not_reset_the_distinct_limit() {
        let mut a = Histogram::default();
        let mut b = Histogram::default();
        for n in 0..MAX_GROUPS {
            a.add_text(&n.to_string()).unwrap();
        }
        b.add_text("extra").unwrap();
        assert!(a.merge(b).is_err());
    }

    #[test]
    fn repeated_text_keys_retain_one_copy_per_distinct_label() {
        let mut groups = Histogram::default();
        for i in 0..2048 {
            let label = format!("{:04}-{}", i % 1024, "k".repeat(895));
            groups.add(Some(&Value::String(label))).unwrap();
        }
        assert_eq!(groups.total, 2048);
        // 900 KiB of raw text plus counters and hash table capacity.
        assert!(
            groups.cache_bytes() < 1536 * 1024,
            "cache retains {} bytes",
            groups.cache_bytes()
        );
    }
}
