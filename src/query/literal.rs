//! Keep literal JSON objects distinct from serde_json's private representation
//! for arbitrary-precision numbers. Never change the buffer used for offsets.
use memchr::memchr2_iter;
use serde_json::Value;

const NUMBER: &str = "$serde_json::private::Number";

/// In valid JSON the opening quote of a string cannot follow a backslash.
/// Match both spellings of an initial dollar, excluding escaped quotes in text.
fn dollar_strings(bytes: &[u8]) -> impl Iterator<Item = usize> + '_ {
    memchr2_iter(b'$', b'\\', bytes).filter(|&i| {
        i > 0
            && bytes[i - 1] == b'"'
            && (i == 1 || bytes[i - 2] != b'\\')
            && (bytes[i] == b'$' || bytes[i..].starts_with(br"\u0024"))
    })
}

pub(super) fn has_number_key(bytes: &[u8]) -> bool {
    dollar_strings(bytes).any(|i| {
        // Only the first key of an object can be interpreted as the marker.
        if bytes[..i - 1]
            .iter()
            .rev()
            .find(|b| !b.is_ascii_whitespace())
            != Some(&b'{')
        {
            return false;
        }
        // Even fully escaped ASCII needs at most six bytes per character.
        let end = bytes.len().min(i + 6 * NUMBER.len() + 1);
        matches!(serde_json::Deserializer::from_slice(&bytes[i-1..end])
            .into_iter::<String>().next(), Some(Ok(name)) if name == NUMBER)
    })
}

pub(super) fn parse(bytes: &[u8]) -> serde_json::Result<Value> {
    if !has_number_key(bytes) {
        return serde_json::from_slice(bytes);
    }
    // Double every initial dollar on this rare path. This is reversible even
    // for duplicate keys, escaped dollars and names already starting with $$.
    let mut escaped = Vec::with_capacity(bytes.len());
    let mut start = 0;
    for i in dollar_strings(bytes) {
        escaped.extend_from_slice(&bytes[start..i]);
        escaped.push(b'$');
        start = i;
    }
    escaped.extend_from_slice(&bytes[start..]);
    let mut value = serde_json::from_slice(&escaped)?;
    restore(&mut value);
    Ok(value)
}

fn restore(value: &mut Value) {
    match value {
        Value::String(s) if s.starts_with("$$") => {
            s.remove(0);
        }
        Value::Array(items) => items.iter_mut().for_each(restore),
        Value::Object(fields) => {
            for (mut name, mut val) in std::mem::take(fields) {
                if name.starts_with("$$") {
                    name.remove(0);
                }
                restore(&mut val);
                fields.insert(name, val);
            }
        }
        _ => {}
    }
}
