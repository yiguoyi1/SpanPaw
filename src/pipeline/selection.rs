//! CLI only. A report supplies a bounded list of target lines. Never pass
//! arbitrary fields through as edit options, and never expand a path/glob.
use super::{plan, MAX_PLAN};
use crate::{
    encoding::Encoding,
    error::{Fault, Result},
    transfer::edit,
};
use serde_json::{json, Map, Value};
use std::path::{Component, Path};

struct Selection<'a> {
    path: &'a str,
    version: &'a str,
    lines: Vec<u64>,
}

fn bad_page() -> Fault {
    Fault::arg("Use a nonempty, done directory search page with per-file versions. Omit --first and --packed. Only supplied lines will be selected.")
}

fn version(v: &Value) -> Result<&str> {
    v.as_str()
        .filter(|s| !s.is_empty() && s.len() <= 128)
        .ok_or_else(bad_page)
}

// Accept a full or compact tree page. All instruction fields come from
// the command line, never from values, snippets or context in the report.
fn selections(page: &Map<String, Value>) -> Result<Vec<Selection<'_>>> {
    // Explain how to recover without echoing arbitrary report text or
    // silently broadening the approved selection by scanning again here.
    if page.contains_key("continued") || page.get("state").is_some_and(|s| s == "more") {
        return Err(Fault::arg("Use one complete page. Restart search without --cursor using --locations --limit 1024 --max-bytes 1048576, or split by file."));
    }
    if page.get("state").is_some_and(|s| s == "partial") {
        return Err(Fault::arg("Search was partial. Narrow the scope or review --max-scan-bytes, then search again from the start."));
    }
    if page.contains_key("first") || page.contains_key("columns") || page.contains_key("count") {
        return Err(Fault::arg("Search again with --locations. Omit --first, --packed and --count to keep every selected line and file version."));
    }
    let full = page.get("op").is_some_and(|s| s == "search")
        && page.get("view").is_some_and(|s| s == "tree")
        && page.get("resource").is_some_and(Value::is_string);
    let compact = ["op", "view", "resource"]
        .iter()
        .all(|k| !page.contains_key(*k));
    if !(full || compact)
        || page.get("v").is_none_or(|v| v != 1)
        || page.get("state").is_none_or(|s| s != "done")
        || page.get("next").is_none_or(|n| !n.is_null())
        || page.keys().any(|k| {
            !matches!(
                k.as_str(),
                "v" | "op"
                    | "resource"
                    | "view"
                    | "files"
                    | "encoding"
                    | "version"
                    | "items"
                    | "state"
                    | "next"
            )
        })
    {
        return Err(bad_page());
    }
    let files = page
        .get("files")
        .and_then(Value::as_u64)
        .ok_or_else(bad_page)?;
    version(page.get("version").ok_or_else(bad_page)?)?;
    let rows = page
        .get("items")
        .and_then(Value::as_array)
        .ok_or_else(bad_page)?;
    if rows.is_empty() {
        return Err(Fault::arg(
            "No matching lines to edit. Check the search scope and literal before retrying.",
        ));
    }
    let mut result: Vec<Selection<'_>> = Vec::new();
    for hit in rows {
        if hit.get("fragment").is_some() {
            return Err(Fault::arg("A fragmented line cannot be edited from this report. Search again with --locations."));
        }
        let at = &hit["at"];
        let path = at["path"]
            .as_str()
            .filter(|s| {
                !s.is_empty()
                    && *s != "-"
                    && Path::new(s)
                        .components()
                        .all(|p| matches!(p, Component::Normal(_)))
            })
            .ok_or_else(bad_page)?;
        let line = at["line"]
            .as_u64()
            .filter(|n| *n > 0)
            .ok_or_else(bad_page)?;
        let pin = version(&hit["version"])?;
        if let Some(file) = result.iter_mut().find(|f| f.path == path) {
            if file.version != pin || file.lines.contains(&line) {
                return Err(Fault::arg(
                    "Use distinct lines from one version of each file.",
                ));
            }
            if file.lines.len() == edit::MAX_STEPS {
                return Err(Fault::limit("Select at most 64 lines per file."));
            }
            file.lines.push(line);
        } else {
            if result.len() == plan::MAX_STEPS {
                return Err(Fault::limit("Select at most 16 files."));
            }
            result.push(Selection {
                path,
                version: pin,
                lines: vec![line],
            });
        }
    }
    if result.len() as u64 > files {
        return Err(bad_page());
    }
    Ok(result)
}

pub(super) fn steps(page: &Map<String, Value>, pairs: &Value) -> Result<Vec<Value>> {
    let old = pairs[0][0].as_str().expect("CLI pair");
    let new = pairs[0][1].as_str().expect("CLI pair");
    if pairs.get(1).is_some() || old.is_empty() || old.contains(['\r', '\n']) {
        return Err(Fault::arg(
            "Use one --replace OLD NEW with one nonempty, single-line OLD per selected line.",
        ));
    }
    let files = selections(page)?;
    let encoding = page
        .get("encoding")
        .map(|v| Encoding::parse(v.as_str().ok_or_else(bad_page)?))
        .transpose()?;
    // Reject oversized expansions before replicating either argument.
    // The common final check includes IDs, paths and all JSON overhead.
    let n: usize = files.iter().map(|f| f.lines.len()).sum();
    if (old.len() + new.len()).saturating_mul(n) > MAX_PLAN as usize {
        return Err(Fault::limit("Expanded pipeline exceeds 1 MiB."));
    }
    let mut steps = Vec::with_capacity(files.len());
    for (i, file) in files.into_iter().enumerate() {
        let edits = file
            .lines
            .into_iter()
            .map(|line| json!({"old":old,"new":new,"lines":line.to_string()}))
            .collect();
        let mut step = json!({"id":format!("file{}",i+1),"op":"edit","resource":file.path,"if_version":file.version});
        if let Some(enc) = encoding {
            step["encoding"] = enc.name().into();
        }
        step["edits"] = Value::Array(edits);
        steps.push(step);
    }
    Ok(steps)
}
