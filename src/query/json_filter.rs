//! Reject nonmatching JSONL records without materializing every field.
//! A miss must still be a valid record under the ordinary serde_json reader.
use super::Condition;
use memchr::{memchr2_iter, memchr_iter};
use serde::de::{Deserializer, IgnoredAny, MapAccess, Visitor};
use serde_json::Value;
use std::fmt;

struct Matches<'a>(&'a mut [Condition], bool);

impl<'de> Visitor<'de> for Matches<'_> {
    type Value = bool;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("an object")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut row: A) -> Result<bool, A::Error> {
        // Duplicate keys use the last value. Re-evaluate every predicate on
        // the key, including two bounds on the same numeric field.
        let mut passed = 0u64;
        let mut seen = 0u64;
        while let Some(key) = row.next_key::<&str>()? {
            let Some(i) = self.0.iter().position(|test| test.field.name == key) else {
                row.next_value::<IgnoredAny>()?;
                continue;
            };
            // For an edit a repeated predicate key needs the exact path
            // checker, including on a row that would otherwise be skipped.
            if self.1 {
                let bit = 1u64 << i;
                if seen & bit != 0 {
                    return Err(serde::de::Error::custom("ambiguous filter key"));
                }
                seen |= bit;
            }
            let value = row.next_value::<Value>()?;
            for (i, test) in self.0.iter_mut().enumerate().skip(i) {
                if test.field.name == key {
                    let bit = 1u64 << i;
                    test.field.seen = true;
                    if test.matches_json(&value) {
                        passed |= bit;
                    } else {
                        passed &= !bit;
                    }
                }
            }
        }
        Ok(passed.count_ones() as usize == self.0.len())
    }
}

/// IgnoredAny checks syntax but not surrogate pairing, serde_json's special
/// arbitrary-precision number keys or its normal recursion limit. Hand those
/// cases to the normal Value reader, including escaped dollar signs.
pub(super) fn eligible(bytes: &[u8]) -> Option<&str> {
    let text = if bytes.len() >= 1024 {
        simdutf8::basic::from_utf8(bytes).ok()?
    } else {
        std::str::from_utf8(bytes).ok()?
    };
    if super::literal::has_number_key(bytes)
        || memchr_iter(b'\\', bytes).any(|i| {
            matches!(
                &bytes[i + 1..],
                [b'u', b'd' | b'D', b'8'..=b'9' | b'a'..=b'f' | b'A'..=b'F', ..]
            )
        })
    {
        return None;
    }
    // Many small rows never need a depth scan. A document with many sibling
    // objects can still be shallow. The JSON deserializer verifies syntax.
    if memchr2_iter(b'[', b'{', bytes).nth(127).is_some() {
        let mut depth = 0usize;
        let mut string = false;
        let mut input = bytes.iter();
        while let Some(&b) = input.next() {
            match b {
                b'\\' if string => {
                    input.next();
                }
                b'"' => string = !string,
                _ if string => {}
                b'[' | b'{' => {
                    depth += 1;
                    if depth >= 128 {
                        return None;
                    }
                }
                b']' | b'}' => depth = depth.checked_sub(1)?,
                _ => {}
            }
        }
    }
    Some(text)
}

/// For an already validated, eligible document, determine the next row's
/// end while evaluating its predicates. No allocation of unrelated fields.
/// Escaped names and unsupported predicates fall back to the ordinary parser.
pub(super) fn array_decision(
    tail: &str,
    tests: &mut [Condition],
    editing: bool,
) -> Option<(bool, usize)> {
    if tests.is_empty() || tests.len() > u64::BITS as usize || !tail.starts_with('{') {
        return None;
    }
    let mut reader = serde_json::Deserializer::from_str(tail);
    let passed = reader.deserialize_map(Matches(tests, editing)).ok()?;
    let len = reader.into_iter::<IgnoredAny>().byte_offset();
    Some((passed, len))
}

/// Some(true) can answer a metadata-only query without building a second
/// representation. Unknown or malformed rows go through the ordinary reader.
pub(super) fn decision(
    bytes: &[u8],
    selected: bool,
    tests: &mut [Condition],
    editing: bool,
) -> Option<bool> {
    if selected && (tests.is_empty() || tests.len() > u64::BITS as usize) {
        return None;
    }
    let text = eligible(bytes)?;
    if !selected {
        return serde_json::from_str::<IgnoredAny>(text).ok().map(|_| false);
    }
    let mut reader = serde_json::Deserializer::from_str(text);
    let pass = reader.deserialize_map(Matches(tests, editing)).ok()?;
    reader.end().ok()?;
    Some(pass)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordinary_dollars_keep_the_streaming_validation_path() {
        for input in [
            r#"[{"s":"$10"}]"#,
            r#"[{"s":"\u002410"}]"#,
            r#"{"$schema":"$schema","value":"$serde_json::private::Number"}"#,
            r#"{"$numberDecimal":"123","message":"\"$test"}"#,
        ] {
            assert_eq!(eligible(input.as_bytes()), Some(input));
        }
        for input in [
            r#"{"a":{"$serde_json::private::Number":"1"}}"#,
            r#"[{"\u0024serde_json::private::Number":"1"}]"#,
            r#"{"a":"\ud800"}"#,
        ] {
            assert!(eligible(input.as_bytes()).is_none());
        }
    }
}

#[cfg(test)]
mod array_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn validated_map_probe_reads_exactly_one_element_and_keeps_last_duplicate() {
        let mut tests = vec![
            Condition::parse(&json!("id >= 700"), false, true).unwrap(),
            Condition::parse(&json!("id < 900"), false, true).unwrap(),
        ];
        let row = r#"{"id":777,"desc":"多字节, ]}","id":950,"nested":[{"id":701}]}"#;
        let tail = format!(r#"{row} , {{"id":777}}"#);
        assert_eq!(
            array_decision(&tail, &mut tests, false),
            Some((false, row.len()))
        );
        assert!(tests.iter().all(|t| t.field.seen));
        let row = r#"{"id":701,"id":723}"#;
        assert_eq!(
            array_decision(row, &mut tests, false),
            Some((true, row.len()))
        );
        assert_eq!(
            array_decision(r#"{"\u0069d":701}"#, &mut tests, false),
            None
        );
        assert_eq!(array_decision("7", &mut tests, false), None);
    }
}
