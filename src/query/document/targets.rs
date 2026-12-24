//! Locate original JSON slices for a batch of guarded edits. Each parent
//! is visited once for all requested children, keeping only borrowed slices.
use super::{ambiguous, children, decode, missing, select_text, validate_pointer};
use crate::error::Result;
use std::collections::{BTreeMap, HashMap};

#[derive(Default)]
struct Branch<'p, 'd> {
    pending: Vec<(usize, &'p str)>,
    value: Option<&'d str>,
    duplicate: bool,
}

/// Keep failures per request. A later missing or duplicate key must not
/// change which earlier error is reported. Never expand an unbounded pointer
/// into a tree: consume the next segment only if its parent actually exists.
pub(crate) fn select_many<'d, 'p>(
    source: &'d str,
    paths: impl ExactSizeIterator<Item = &'p str>,
) -> Result<Vec<Result<&'d str>>> {
    let mut answers = Vec::with_capacity(paths.len());
    let mut valid = Vec::with_capacity(paths.len());
    for (i, path) in paths.enumerate() {
        if let Err(e) = validate_pointer(path) {
            answers.push(Some(Err(e)));
        } else {
            valid.push((i, path));
            answers.push(None);
        }
    }

    let root = source.trim_matches([' ', '\t', '\n', '\r']);
    let mut stack = vec![(root, valid)];
    while let Some((parent, group)) = stack.pop() {
        if let [(i, path)] = group.as_slice() {
            answers[*i] = Some(select_text(parent, path, true));
            continue;
        }
        let mut names = HashMap::<_, Branch>::new();
        let mut indices = BTreeMap::<usize, Branch>::new();
        for (i, path) in group {
            let Some(rest) = path.strip_prefix('/') else {
                answers[i] = Some(Ok(parent));
                continue;
            };
            let (encoded, tail) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
            let key = decode(encoded);
            let target = match parent.as_bytes()[0] {
                b'{' => names.entry(key).or_default(),
                b'[' => {
                    let Some(index) = super::super::pointer::array_index(&key) else {
                        continue;
                    };
                    indices.entry(index).or_default()
                }
                _ => continue,
            };
            target.pending.push((i, tail));
        }
        if names.is_empty() && indices.is_empty() {
            continue;
        }
        let last = indices.keys().next_back().copied().unwrap_or(0);
        children(parent, |name, index, value| {
            let branch = match name {
                Some(field) => names.get_mut(field),
                None => indices.get_mut(&index),
            };
            if let Some(b) = branch {
                b.duplicate |= b.value.replace(value).is_some();
            }
            // Objects must be checked to the end for duplicate keys.
            name.is_some() || index < last
        })?;
        for branch in names.into_values().chain(indices.into_values()) {
            if branch.duplicate {
                for (i, _) in branch.pending {
                    answers[i] = Some(Err(ambiguous()));
                }
            } else if let Some(value) = branch.value {
                stack.push((value, branch.pending));
            }
        }
    }
    Ok(answers
        .into_iter()
        .map(|r| r.unwrap_or_else(|| Err(missing())))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::super::{select_many, select_text};

    #[test]
    fn shared_paths_keep_individual_ambiguity_and_order() {
        let source = r#" {"items":[{"v":9007199254740993123456,"k":"ABC"},{"v":"二","k":false}],
            "dupe":1,"d\u0075pe":2,"a/b":{"~":true},"":{"a":0},"0":"zero","1":[],"01":-0,"$serde_json::private::Number":4} "#;
        let paths = [
            "/items/1/v",
            "/items/0/k",
            "/items/0/v",
            "/items/1/k",
            "/items/0",
            "/items/0/v",
            "/items/01/v",
            "/items/+1",
            "/items/2",
            "/items/0/k/abc",
            "/dupe/below",
            "/dupe",
            "/a~1b/~0",
            "/a~2",
            "/0",
            "/01",
            "/1",
            "/1/-",
            "//a",
            "/",
            "/unknown",
            "/missing/too",
            "/$serde_json::private::Number",
            "",
            "bad",
        ];
        for requests in [paths.to_vec(), paths.into_iter().rev().collect()] {
            let results = select_many(source, requests.iter().copied()).unwrap();
            assert_eq!(requests.len(), results.len());
            for (path, got) in requests.iter().zip(results) {
                let reference = select_text(source, path, true);
                assert_eq!(
                    reference.map_err(|err| err.code),
                    got.map_err(|err| err.code),
                    "{path}"
                );
            }
        }
    }

    #[test]
    fn repeated_paths_do_not_change_literal_ranges_or_expand_missing_ancestors() {
        let source = r#"{"k":{"list":[{"a":1.200e+03},{"a":-0},{"a":"\u6C49"}]}}"#;
        let long = "/k".repeat(65536);
        let paths = ["/k/list/0/a", "/k/list/1/a", "/k/list/2/a", &long, &long];
        let results = select_many(source, paths.into_iter()).unwrap();
        for (value, expected) in results.into_iter().zip([
            Some("1.200e+03"),
            Some("-0"),
            Some(r#""\u6C49""#),
            None,
            None,
        ]) {
            assert_eq!(value.ok(), expected);
        }
    }
}
