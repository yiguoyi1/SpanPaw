//! Compile the requested fields into a shared prefix tree. At most 64
//! predicates contribute one bit each. A branch contains no record data.
use super::{array_index, Compiled, Select};
use crate::query::{
    json_filter::{self, Scalar},
    Condition,
};
use serde::{
    de::{DeserializeSeed, IgnoredAny, MapAccess, SeqAccess, Visitor},
    Deserialize, Deserializer,
};
use std::fmt;

pub(in crate::query) enum Matcher {
    One(Compiled),
    Many(Branch),
}

#[derive(Default)]
pub(in crate::query) struct Branch {
    key: String,
    index: Option<usize>,
    mask: u64,
    children: Vec<Branch>,
}

impl Matcher {
    pub(in crate::query) fn new(tests: &[Condition]) -> Option<Self> {
        let first = &tests.first()?.field;
        if tests.len() > u64::BITS as usize {
            return None;
        }
        if first.pointer && tests.iter().all(|t| t.field.name == first.name) {
            return Compiled::new(&first.name).map(Self::One);
        }
        let mut root = Branch::default();
        for (i, test) in tests.iter().enumerate() {
            let field = &test.field;
            let keys = if field.pointer {
                Compiled::new(&field.name)?.0
            } else {
                vec![field.name.clone()]
            };
            // Leave very deep paths and parent-plus-child comparisons to
            // the full value reader. Never approximate a missing child.
            if keys.len() > 32 {
                return None;
            }
            let mut node = &mut root;
            for key in keys {
                if node.mask != 0 && node.children.is_empty() {
                    return None;
                }
                node.mask |= 1 << i;
                let pos = node
                    .children
                    .iter()
                    .position(|b| b.key == key)
                    .unwrap_or_else(|| {
                        node.children.push(Branch {
                            index: array_index(&key),
                            key,
                            ..Default::default()
                        });
                        node.children.len() - 1
                    });
                node = &mut node.children[pos];
            }
            if !node.children.is_empty() {
                return None;
            }
            node.mask |= 1 << i;
        }
        Some(Self::Many(root))
    }

    pub(in crate::query) fn record(&self, bytes: &[u8], tests: &mut [Condition]) -> Option<u64> {
        match self {
            Self::One(path) => single(path.record(bytes)?, tests),
            Self::Many(_) => self.checked(json_filter::eligible(bytes)?, tests),
        }
    }

    pub(in crate::query) fn checked(&self, text: &str, tests: &mut [Condition]) -> Option<u64> {
        match self {
            Self::One(path) => single(path.checked_record(text)?, tests),
            Self::Many(root) => {
                let mut decoder = serde_json::Deserializer::from_str(text);
                let result = decoder.deserialize_map(Probe(root, tests)).ok()?;
                decoder.end().ok()?;
                Some(result.apply(tests))
            }
        }
    }

    pub(in crate::query) fn array(
        &self,
        bytes: &[u8],
        tests: &mut [Condition],
    ) -> Option<(u64, usize)> {
        let mut decoder = serde_json::Deserializer::from_slice(bytes);
        let passed = match self {
            Self::One(path) => single(decoder.deserialize_map(Select(&path.0)).ok()?, tests)?,
            Self::Many(root) => decoder
                .deserialize_map(Probe(root, tests))
                .ok()?
                .apply(tests),
        };
        Some((passed, decoder.into_iter::<IgnoredAny>().byte_offset()))
    }
}

fn single(value: Option<serde_json::Value>, tests: &mut [Condition]) -> Option<u64> {
    let Some(value) = value else { return Some(0) };
    let mut passed = 0;
    for (i, test) in tests.iter_mut().enumerate() {
        test.field.seen = true;
        passed |= u64::from(test.matches_json(&value)?) << i;
    }
    Some(passed)
}

#[derive(Default)]
struct Bits {
    seen: u64,
    passed: u64,
}

impl Bits {
    // A repeated parent replaces *all* its previous children. Only publish
    // presence after the complete record has been accepted.
    fn replace(&mut self, mask: u64, child: Self) {
        self.seen = (self.seen & !mask) | child.seen;
        self.passed = (self.passed & !mask) | child.passed;
    }

    fn apply(self, tests: &mut [Condition]) -> u64 {
        for (i, test) in tests.iter_mut().enumerate() {
            test.field.seen |= self.seen & (1 << i) != 0;
        }
        self.passed
    }
}

struct Probe<'a>(&'a Branch, &'a [Condition]);

impl<'de> DeserializeSeed<'de> for Probe<'_> {
    type Value = Bits;

    fn deserialize<D: Deserializer<'de>>(self, decoder: D) -> Result<Bits, D::Error> {
        if !self.0.children.is_empty() {
            return decoder.deserialize_any(self);
        }
        let value = Scalar::deserialize(decoder)?;
        let mut passed = 0;
        let mut rest = self.0.mask;
        while rest != 0 {
            let i = rest.trailing_zeros() as usize;
            passed |= u64::from(value.matches::<D::Error>(&self.1[i])?) << i;
            rest &= rest - 1;
        }
        Ok(Bits {
            seen: self.0.mask,
            passed,
        })
    }
}

impl<'de> Visitor<'de> for Probe<'_> {
    type Value = Bits;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("an object or array")
    }
    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Bits, M::Error> {
        let mut bits = Bits::default();
        while let Some(key) = map.next_key::<&str>()? {
            if let Some(child) = self.0.children.iter().find(|b| b.key == key) {
                bits.replace(child.mask, map.next_value_seed(Probe(child, self.1))?);
            } else {
                map.next_value::<IgnoredAny>()?;
            }
        }
        Ok(bits)
    }

    fn visit_seq<S: SeqAccess<'de>>(self, mut seq: S) -> Result<Bits, S::Error> {
        let mut bits = Bits::default();
        let mut i = 0;
        loop {
            if let Some(child) = self.0.children.iter().find(|b| b.index == Some(i)) {
                let Some(item) = seq.next_element_seed(Probe(child, self.1))? else {
                    break;
                };
                bits.replace(child.mask, item);
            } else if seq.next_element::<IgnoredAny>()?.is_none() {
                break;
            }
            i += 1;
        }
        Ok(bits)
    }
}
