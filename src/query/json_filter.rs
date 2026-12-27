//! Reject nonmatching JSONL records without materializing every field.
//! A miss must still be a valid record under the ordinary serde_json reader.
use super::Condition;
use memchr::{memchr2_iter, memchr_iter};
use serde::de::{Deserializer, IgnoredAny, MapAccess, Visitor};
use serde::Deserialize;
use serde_json::Value;
use std::fmt;

// A field used only in a condition or a group doesn't need an owned
// string. Keep serde_json's exact representation for numbers (including
// negative zero), escaped text, containers, booleans and null.
pub(super) enum Scalar<'a> {
    Text(&'a str),
    Integer(i128),
    Other(Value),
}

impl Scalar<'_> {
    pub(super) fn matches<E: serde::de::Error>(&self, test: &Condition) -> Result<bool, E> {
        // A failed fast probe falls back to the full object reader. It resolves
        // duplicate keys before deciding whether an exponent is unsupported.
        match self {
            Self::Text(text) => Some(test.matches_string(text)),
            Self::Integer(n) => test.matches_integer(*n),
            Self::Other(v) => test.matches_json(v),
        }
        .ok_or_else(|| E::custom(super::predicate::BAD_EXPONENT))
    }
}

struct FieldValue;
impl<'de> serde::Deserialize<'de> for Scalar<'de> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        d.deserialize_any(FieldValue)
    }
}
impl<'de> Visitor<'de> for FieldValue {
    type Value = Scalar<'de>;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a JSON value")
    }
    fn visit_borrowed_str<E>(self, text: &'de str) -> Result<Self::Value, E> {
        Ok(Scalar::Text(text))
    }
    fn visit_str<E>(self, text: &str) -> Result<Self::Value, E> {
        Ok(Scalar::Other(text.into()))
    }
    fn visit_i64<E>(self, n: i64) -> Result<Self::Value, E> {
        Ok(Scalar::Integer(n.into()))
    }
    fn visit_u64<E>(self, n: u64) -> Result<Self::Value, E> {
        Ok(Scalar::Integer(n.into()))
    }
    fn visit_f64<E>(self, n: f64) -> Result<Self::Value, E> {
        Ok(Scalar::Other(n.into()))
    }
    fn visit_bool<E>(self, b: bool) -> Result<Self::Value, E> {
        Ok(Scalar::Other(b.into()))
    }
    fn visit_unit<E>(self) -> Result<Self::Value, E> {
        Ok(Scalar::Other(Value::Null))
    }
    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
        Value::deserialize(serde::de::value::MapAccessDeserializer::new(map)).map(Scalar::Other)
    }
    fn visit_seq<A: serde::de::SeqAccess<'de>>(self, items: A) -> Result<Self::Value, A::Error> {
        Value::deserialize(serde::de::value::SeqAccessDeserializer::new(items)).map(Scalar::Other)
    }
}

struct Matches<'a, 'de> {
    tests: &'a mut [Condition],
    editing: bool,
    capture: Option<(&'a str, &'a mut Option<Scalar<'de>>)>,
}

impl<'de> Visitor<'de> for Matches<'_, 'de> {
    type Value = u64;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("an object")
    }
    fn visit_map<A: MapAccess<'de>>(mut self, mut row: A) -> Result<u64, A::Error> {
        let mut passed = 0u64;
        let mut seen = 0u64;
        while let Some(key) = row.next_key::<&str>()? {
            let first = self.tests.iter().position(|t| t.field.name == key);
            let take = self.capture.as_ref().is_some_and(|(name, _)| *name == key);
            if first.is_none() && !take {
                row.next_value::<IgnoredAny>()?;
                continue;
            }
            let value = row.next_value::<Scalar<'de>>()?;
            if let Some(i) = first {
                // An edit must reject ambiguity even on a miss. A read
                // evaluates every repeated key and keeps the last answer.
                if self.editing {
                    let bit = 1u64 << i;
                    if seen & bit != 0 {
                        return Err(serde::de::Error::custom("ambiguous filter key"));
                    }
                    seen |= bit;
                }
                for (i, test) in self.tests.iter_mut().enumerate().skip(i) {
                    if test.field.name == key {
                        let bit = 1u64 << i;
                        test.field.seen = true;
                        let ok = value.matches::<A::Error>(test)?;
                        if ok {
                            passed |= bit;
                        } else {
                            passed &= !bit;
                        }
                    }
                }
            }
            if take {
                if let Some((_, slot)) = &mut self.capture {
                    **slot = Some(value);
                }
            }
        }
        Ok(passed)
    }
}

/// Only a fully validated object can affect the histogram. A missing
/// field differs from a present null. Unsupported rows use the full reader.
pub(super) fn group<'a>(
    bytes: &'a [u8],
    field: &str,
    tests: &mut [Condition],
) -> Option<(bool, Option<Scalar<'a>>)> {
    group_checked(eligible(bytes)?, field, tests)
}

pub(super) fn add(
    groups: &mut crate::page::Histogram,
    value: Option<Scalar<'_>>,
) -> crate::error::Result<()> {
    match value {
        Some(Scalar::Text(text)) => groups.add_text(text),
        Some(Scalar::Integer(n)) => groups.add_integer(n),
        Some(Scalar::Other(v)) => groups.add(Some(&v)),
        None => groups.add(None),
    }
}

pub(super) type Group<'a> = (bool, Option<Scalar<'a>>);

fn group_one<'a>(
    reader: impl Deserializer<'a>,
    field: &str,
    tests: &mut [Condition],
) -> Option<Group<'a>> {
    if tests.len() > u64::BITS as usize {
        return None;
    }
    let mut value = None;
    let pass = reader
        .deserialize_map(Matches {
            tests,
            editing: false,
            capture: Some((field, &mut value)),
        })
        .ok()?;
    Some((pass.count_ones() as usize == tests.len(), value))
}

pub(super) fn group_checked<'a>(
    line: &'a str,
    field: &str,
    tests: &mut [Condition],
) -> Option<Group<'a>> {
    let mut reader = serde_json::Deserializer::from_str(line);
    let value = group_one(&mut reader, field, tests)?;
    reader.end().ok()?;
    Some(value)
}

/// An array has already been checked to its closing bracket. Parse just
/// one element and report its end along with the borrowed group value.
pub(super) fn array_group<'a>(
    tail: &'a [u8],
    field: &str,
    tests: &mut [Condition],
) -> Option<(Group<'a>, usize)> {
    let mut reader = serde_json::Deserializer::from_slice(tail);
    let value = group_one(&mut reader, field, tests)?;
    Some((value, reader.into_iter::<IgnoredAny>().byte_offset()))
}

/// IgnoredAny checks syntax but not surrogate pairing, serde_json's special
/// arbitrary-precision number keys or its normal recursion limit. Hand those
/// cases to the normal Value reader, including escaped dollar signs.
pub(super) fn eligible(bytes: &[u8]) -> Option<&str> {
    within_depth(checked_chars(bytes)?)
}

/// UTF-8, surrogate and reserved-key checks can be shared by a complete
/// window of newline-delimited rows. Syntax and depth are still per record.
pub(super) fn checked_chars(bytes: &[u8]) -> Option<&str> {
    let text = if bytes.len() >= 1024 {
        simdutf8::basic::from_utf8(bytes).ok()?
    } else {
        std::str::from_utf8(bytes).ok()?
    };
    checked_text(text)
}

/// Edit selection already has a decoded str. An ineligible or invalid source
/// still goes through the original parser for its precise diagnostic.
pub(super) fn fast_source(text: &str) -> bool {
    checked_text(text).and_then(within_depth).is_some()
        && serde_json::from_str::<IgnoredAny>(text).is_ok()
}

fn checked_text(text: &str) -> Option<&str> {
    let bytes = text.as_bytes();
    if memchr::memchr2(b'$', b'\\', bytes).is_none() {
        return Some(text);
    }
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
    Some(text)
}

pub(super) fn within_depth(text: &str) -> Option<&str> {
    let bytes = text.as_bytes();
    // Even 128 empty nested arrays would require at least 256 bytes.
    // Many small rows never need a depth scan. A document with many sibling
    // objects can still be shallow. The JSON deserializer verifies syntax.
    if bytes.len() >= 256 && memchr2_iter(b'[', b'{', bytes).nth(127).is_some() {
        let mut depth = 0usize;
        let mut input = bytes;
        while let Some((&b, tail)) = input.split_first() {
            input = tail;
            match b {
                b'"' => loop {
                    // Skip ordinary string content in blocks. An escaped
                    // quote and brackets inside strings never change depth.
                    let i = memchr::memchr2(b'\\', b'"', input)?;
                    if input[i] == b'"' {
                        input = &input[i + 1..];
                        break;
                    }
                    input = input.get(i + 2..)?;
                },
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

/// A small flat projection needs only the requested values. Borrow ordinary
/// keys and let the full reader handle escaped names. Repeated keys replace
/// the preceding value just as in serde_json::Value.
struct Project<'a>(&'a [super::Field]);

impl<'de> Visitor<'de> for Project<'_> {
    type Value = serde_json::Map<String, Value>;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("an object")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut row: A) -> Result<Self::Value, A::Error> {
        let mut out = Self::Value::new();
        while let Some(key) = row.next_key::<&str>()? {
            if self.0.iter().any(|field| field.name == key) {
                out.insert(key.to_owned(), row.next_value()?);
            } else {
                row.next_value::<IgnoredAny>()?;
            }
        }
        Ok(out)
    }
}

/// The source is either one line or a prefix of a previously validated array.
pub(super) fn project(
    bytes: &[u8],
    fields: &[super::Field],
    array: bool,
) -> Option<(Value, usize)> {
    if !array {
        eligible(bytes)?;
    }
    let mut reader = serde_json::Deserializer::from_slice(bytes);
    let obj = reader.deserialize_map(Project(fields)).ok()?;
    if !array {
        reader.end().ok()?;
    }
    Some((
        Value::Object(obj),
        reader.into_iter::<IgnoredAny>().byte_offset(),
    ))
}

/// For an already validated, eligible document, determine the next row's
/// end while evaluating its predicates. No allocation of unrelated fields.
/// Escaped names and unsupported predicates fall back to the ordinary parser.
pub(super) fn array_decision(
    tail: impl AsRef<[u8]>,
    tests: &mut [Condition],
    editing: bool,
) -> Option<(bool, usize)> {
    let (passed, len) = array_mask(tail.as_ref(), tests, editing)?;
    Some((passed.count_ones() as usize == tests.len(), len))
}

pub(super) fn array_mask(
    tail: &[u8],
    tests: &mut [Condition],
    editing: bool,
) -> Option<(u64, usize)> {
    if tests.is_empty() || tests.len() > u64::BITS as usize || !tail.starts_with(b"{") {
        return None;
    }
    let mut reader = serde_json::Deserializer::from_slice(tail);
    let passed = reader
        .deserialize_map(Matches {
            tests,
            editing,
            capture: None,
        })
        .ok()?;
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
    if selected && tests.len() > u64::BITS as usize {
        return None;
    }
    let text = eligible(bytes)?;
    if !selected {
        return serde_json::from_str::<IgnoredAny>(text).ok().map(|_| false);
    }
    decide_checked(text, tests, editing)
}

/// Call only after the same character and nesting checks as eligible().
/// Counting needs a complete object but no decoded map keys or values.
pub(super) fn decide_checked(text: &str, tests: &mut [Condition], editing: bool) -> Option<bool> {
    if tests.is_empty() {
        if !text
            .trim_start_matches([' ', '\r', '\n', '\t'])
            .starts_with('{')
        {
            return None;
        }
        return serde_json::from_str::<IgnoredAny>(text).ok().map(|_| true);
    }
    let pass = mask_checked(text, tests, editing)?;
    Some(pass.count_ones() as usize == tests.len())
}

/// One bit per predicate. The last occurrence of a duplicate key wins.
/// Call after the same character and depth checks as decide_checked.
pub(super) fn mask_checked(text: &str, tests: &mut [Condition], editing: bool) -> Option<u64> {
    debug_assert!(tests.len() <= u64::BITS as usize);
    let mut reader = serde_json::Deserializer::from_str(text);
    let pass = reader
        .deserialize_map(Matches {
            tests,
            editing,
            capture: None,
        })
        .ok()?;
    reader.end().ok()?;
    Some(pass)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grouped_array_probe_returns_one_borrowed_label_and_its_limit() {
        let first = r#"{"k":"before","k":"keep","v":"one","v":"two","unused":[1,2]}"#;
        let input = format!("{first},  {{\"k\":\"skip\"}}]");
        let mut tests = vec![Condition::parse(&serde_json::json!("k=keep"), false, true).unwrap()];
        let ((pass, value), end) = array_group(input.as_bytes(), "v", &mut tests).unwrap();
        assert!(pass);
        assert_eq!(end, first.len());
        assert!(matches!(value, Some(Scalar::Text("two"))));
        assert!(array_group(br#"{"v":42"#, "v", &mut tests).is_none());
        assert!(array_group(br#"["not","a","row"]"#, "v", &mut tests).is_none());
        assert!(group_checked(&input, "v", &mut tests).is_none());
    }

    #[test]
    fn integer_predicates_agree_with_the_exact_json_comparator() {
        for expr in [
            "n=0",
            "n!=1",
            "n=0001",
            "n=+1",
            "n=-0",
            "n=1e0",
            "n>1.25",
            "n<1e9",
            "n>=-123",
            "n<=+03",
            "n===1.0",
            r#"n!=="2""#,
            "n!==null",
            "n===-0",
            "n!==true",
            "n===9007199254740993",
            "n>9007199254740992",
            "n<=18446744073709551615",
            "n>=18446744073709551616",
            "n<-9223372036854775808",
            "n<1e99",
        ] {
            let test = Condition::parse(&serde_json::json!(expr), false, true).unwrap();
            for n in [
                i64::MIN as i128,
                -123,
                -1,
                0,
                1,
                2,
                3,
                9007199254740992,
                9007199254740993,
                u64::MAX as i128,
            ] {
                let raw = format!(r#"{{"n":{n}}}"#);
                let (pass, value) = group(raw.as_bytes(), "n", &mut [test.clone()]).unwrap();
                assert!(matches!(value,Some(Scalar::Integer(v)) if v==n));
                let expected: Value = serde_json::from_str(&n.to_string()).unwrap();
                assert_eq!(Some(pass), test.matches_json(&expected), "{expr}, {n}");
            }
        }
    }

    #[test]
    fn grouping_borrows_plain_values_and_preserves_typed_duplicates() {
        let row = br#" {"tag":"a","tag":"b","ok":true} "#;
        let (pass, field) = group(row, "tag", &mut []).unwrap();
        assert!(pass);
        let Some(Scalar::Text(text)) = field else {
            panic!("unexpected allocation")
        };
        assert_eq!(text, "b");
        assert!(row.as_ptr_range().contains(&text.as_ptr()));
        let mut filters =
            [Condition::parse(&serde_json::json!(r#"tag === "b""#), false, true).unwrap()];
        assert!(group(row, "tag", &mut filters).unwrap().0);
        assert!(
            !group(br#"{"tag":"b","tag":null}"#, "tag", &mut filters)
                .unwrap()
                .0
        );
        for raw in [
            r#""a\u000ab""#,
            r#"922337203685477580800123"#,
            "123.00e-80",
            "-0",
            "false",
            "null",
            "[1,2]",
            r#"{"a":1}"#,
        ] {
            let row = format!(r#"{{"key":{raw}}}"#);
            let (_, slot) = group(row.as_bytes(), "key", &mut []).unwrap();
            let Some(Scalar::Other(value)) = slot else {
                panic!("expected materialized value for {raw}")
            };
            let expected = serde_json::from_str::<Value>(raw).unwrap();
            assert_eq!(value.to_string(), expected.to_string());
        }
        assert!(group(br#"{"key":1} trailing"#, "key", &mut []).is_none());
        assert!(group(br#"{"key":"v","x":"\udc00"}"#, "key", &mut []).is_none());
        assert!(group(br#"{"\u006bey":"v"}"#, "key", &mut []).is_none());
        assert!(group(br#"{"unknown":null}"#, "key", &mut [])
            .unwrap()
            .1
            .is_none());
    }

    #[test]
    fn fast_source_validation_agrees_with_strict_syntax_or_falls_back() {
        let source = br#"{"a":[true,false,null,1000.50e-2,"value\n\u0061"],"b":{"ok":3}}"#;
        assert!(fast_source(std::str::from_utf8(source).unwrap()));
        for i in 0..source.len() {
            for ch in 0..=127u8 {
                let mut variant = source.to_vec();
                variant[i] = ch;
                let text = std::str::from_utf8(&variant).unwrap();
                if fast_source(text) {
                    assert!(crate::query::unique::syntax(&variant).is_ok(), "{text:?}");
                }
            }
        }
        for suspect in [
            r#"{"bad":"\udc00"}"#,
            r#"{"x":1,"tail":[null,]}"#,
            r#"{"nested":{"$serde_json::private::Number":"1"}}"#,
        ] {
            assert!(!fast_source(suspect));
        }
        let deep = format!("{}0{}", "[".repeat(128), "]".repeat(128));
        assert!(!fast_source(&deep));
    }

    #[test]
    fn quoted_brackets_and_escaped_quotes_do_not_change_depth() {
        let long = r#""[{{\"\\\"}}]",""#.repeat(320);
        let quoted = serde_json::to_string(&long).unwrap();
        let shallow = format!(r#"[{quoted},{{"x":{quoted}}}]"#);
        assert!(eligible(shallow.as_bytes()).is_some());
        let deep = format!(r#"[{quoted},{}0{}]"#, "[".repeat(127), "]".repeat(127));
        assert!(eligible(deep.as_bytes()).is_none());
    }

    #[test]
    fn validated_object_counts_need_no_materialized_fields() {
        let row = br#" {"id":9007199254740993,"nested":[1,2,3],"msg":"unchanged"} "#;
        assert_eq!(decision(row, true, &mut [], false), Some(true));
        assert_eq!(decision(b"[1,2]", true, &mut [], false), None);
        assert_eq!(decision(b"{}{}", true, &mut [], false), None);
    }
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
