//! Validate write instructions before a JSON object can lose duplicate keys.
//! Compare decoded names, including escaped equivalents. Ordinary reads keep
//! their existing semantics. No user keys or values appear in diagnostics.
use crate::error::{Fault, Result};
use serde::{
    de::{self, MapAccess, SeqAccess, Visitor},
    Deserialize, Deserializer,
};
use std::{collections::HashSet, fmt};

// Reading a source for an edit must validate every token, including escapes
// in unused siblings. Only instructions forbid duplicate keys everywhere.
// Source ambiguity is checked on the selected path by document::select_text.
struct Check<const UNIQUE: bool>;
impl<'de, const UNIQUE: bool> Deserialize<'de> for Check<UNIQUE> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        d.deserialize_any(Self)
    }
}

impl<'de, const UNIQUE: bool> Visitor<'de> for Check<UNIQUE> {
    type Value = Self;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(if UNIQUE {
            "JSON with unique object keys"
        } else {
            "valid JSON"
        })
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> std::result::Result<Self, A::Error> {
        if UNIQUE {
            let mut names = HashSet::new();
            while let Some(name) = map.next_key::<String>()? {
                if !names.insert(name) {
                    return Err(de::Error::custom("duplicate object key"));
                }
                map.next_value::<Self>()?;
            }
        } else {
            while map.next_key::<Self>()?.is_some() {
                map.next_value::<Self>()?;
            }
        }
        Ok(self)
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> std::result::Result<Self, A::Error> {
        while seq.next_element::<Self>()?.is_some() {}
        Ok(self)
    }
    fn visit_bool<E>(self, _: bool) -> std::result::Result<Self, E> {
        Ok(self)
    }
    fn visit_str<E>(self, _: &str) -> std::result::Result<Self, E> {
        Ok(self)
    }
    fn visit_unit<E>(self) -> std::result::Result<Self, E> {
        Ok(self)
    }
    fn visit_i64<E>(self, _: i64) -> std::result::Result<Self, E> {
        Ok(self)
    }
    fn visit_u64<E>(self, _: u64) -> std::result::Result<Self, E> {
        Ok(self)
    }
    fn visit_f64<E>(self, _: f64) -> std::result::Result<Self, E> {
        Ok(self)
    }
}

pub(crate) fn valid(bytes: &[u8]) -> bool {
    serde_json::from_slice::<Check<true>>(bytes).is_ok()
}

pub(super) fn syntax(bytes: &[u8]) -> serde_json::Result<()> {
    serde_json::from_slice::<Check<false>>(bytes).map(|_| ())
}

/// Check at the *resulting* depth. Each unescaped slash identifies a parent
/// container. Empty arrays stand in for those parents without reading siblings.
pub(crate) fn replacement<'a>(raw: &'a str, path: &str, array: Option<&str>) -> Result<&'a str> {
    let depth = path.matches('/').count() + array.map_or(0, |base| 1 + base.matches('/').count());
    let value = raw.trim_matches([' ', '\t', '\n', '\r']);
    let bad = || {
        Fault::data(
            "Use a strict JSON value with unique keys within the destination's nesting limit.",
        )
    };
    if value.is_empty() || depth >= 128 {
        return Err(bad());
    }
    // A raw list of siblings such as "1,2" would pass the wrapped check.
    if !valid(value.as_bytes()) {
        return Err(bad());
    }
    if depth != 0 && value.starts_with(['[', '{']) {
        let mut check = Vec::with_capacity(value.len() + 2 * depth);
        check.resize(depth, b'[');
        check.extend_from_slice(value.as_bytes());
        check.resize(check.len() + depth, b']');
        if !valid(&check) {
            return Err(bad());
        }
    }
    Ok(value)
}
