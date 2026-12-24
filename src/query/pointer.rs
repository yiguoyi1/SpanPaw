//! Select a node without allocating the other branches of a large document.
//! The decoder must reach the end, even after finding a matching member.
mod filters;
use super::json_filter;
pub(super) use filters::Matcher;
use serde::{
    de::{DeserializeSeed, IgnoredAny, MapAccess, SeqAccess, Visitor},
    Deserialize, Deserializer,
};
use serde_json::Value;
use std::fmt;

/// Outer None requests the original parser. An inner None is a verified miss.
pub(super) fn select(bytes: &[u8], pointer: &str) -> Option<Option<Value>> {
    let compiled = Compiled::new(pointer)?;
    let mut decoder = serde_json::Deserializer::from_str(json_filter::eligible(bytes)?);
    let value = Select(&compiled.0).deserialize(&mut decoder).ok()?;
    decoder.end().ok()?;
    Some(value)
}

/// Reuse decoded path components across records. Only the target subtree
/// is materialized. The reader still validates the entire object.
pub(super) struct Compiled(Vec<String>);

impl Compiled {
    pub fn new(pointer: &str) -> Option<Self> {
        if pointer.contains('$') {
            // Never expose serde_json's synthetic number representation to a pointer.
            return None;
        }
        let keys: Vec<_> = pointer
            .strip_prefix('/')?
            .split('/')
            .take(128)
            .map(|s| s.replace("~1", "/").replace("~0", "~"))
            .collect();
        (keys.len() < 128).then_some(Self(keys))
    }

    pub fn record(&self, bytes: &[u8]) -> Option<Option<Value>> {
        self.checked_record(json_filter::eligible(bytes)?)
    }

    pub(super) fn checked_record(&self, text: &str) -> Option<Option<Value>> {
        let mut decoder = serde_json::Deserializer::from_str(text);
        // A JSONL query accepts objects only, even when the pointer could
        // also address an array. Any doubt falls back to the ordinary reader.
        let value = decoder.deserialize_map(Select(&self.0)).ok()?;
        decoder.end().ok()?;
        Some(value)
    }
}

struct Select<'a>(&'a [String]);

impl<'de> DeserializeSeed<'de> for Select<'_> {
    type Value = Option<Value>;

    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
        if self.0.is_empty() {
            Value::deserialize(d).map(Some)
        } else {
            d.deserialize_any(self)
        }
    }
}

impl<'de> Visitor<'de> for Select<'_> {
    type Value = Option<Value>;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("an array or object")
    }

    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
        let mut value = None;
        while let Some(key) = map.next_key::<&str>()? {
            if key == self.0[0] {
                // Duplicate keys take the last value, even when that value
                // no longer contains the requested child.
                value = map.next_value_seed(Select(&self.0[1..]))?;
            } else {
                map.next_value::<IgnoredAny>()?;
            }
        }
        Ok(value)
    }

    fn visit_seq<S: SeqAccess<'de>>(self, mut seq: S) -> Result<Self::Value, S::Error> {
        let key = &self.0[0];
        let index = array_index(key);
        let mut value = None;
        let mut i = 0;
        loop {
            if Some(i) == index {
                let Some(selected) = seq.next_element_seed(Select(&self.0[1..]))? else {
                    break;
                };
                value = selected;
            } else if seq.next_element::<IgnoredAny>()?.is_none() {
                break;
            }
            i += 1;
        }
        Ok(value)
    }
}

pub(super) fn array_index(key: &str) -> Option<usize> {
    key.parse::<usize>()
        .ok()
        .filter(|_| !key.starts_with('+') && (key.len() == 1 || !key.starts_with('0')))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compiled_record_paths_handle_escapes_arrays_and_duplicate_parents() {
        let field = Compiled::new("/a~1b/0/~0ok").unwrap();
        let row = br#"{"a/b":[{"~ok":9007199254740993}],"other":[1,2,3]}"#;
        assert_eq!(
            field.record(row),
            Some(Some(Value::from(9007199254740993u64)))
        );
        assert_eq!(
            field.record(br#"{"a/b":[{"~ok":3}],"a/b":[{}]}"#),
            Some(None)
        );
        assert_eq!(
            field.record(br#"{"a/b":[{"~ok":null}]}"#),
            Some(Some(Value::Null))
        );
        assert_eq!(field.record(br#"{"a/b":[{"~ok":2}]} trailing"#), None);
        assert_eq!(field.record(b"[]"), None);
        assert_eq!(field.record(br#"{"a/b":[{"~ok":0}],"bad":"\ud800"}"#), None);
        assert_eq!(field.record(br#"{"a\u002fb":[{"~ok":0}]}"#), None);
        assert!(Compiled::new("/$serde_json::private::Number").is_none());
    }
}
