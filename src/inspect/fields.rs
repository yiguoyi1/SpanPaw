//! Bounded field discovery. Never include example row values in the output.
use crate::{
    budget::Budget,
    contract::Request,
    error::{Fault, Result},
    query::{self, Record, Records},
    source::Input,
};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};

const MAX_FIELDS: usize = 256;
const MAX_PATH_BYTES: usize = 512;
const MAX_DEPTH: usize = 12;
const MAX_ARRAY_ENTRIES: usize = 3;

#[derive(Default)]
struct Fields {
    types: BTreeMap<String, BTreeSet<&'static str>>,
    limits: BTreeSet<&'static str>,
}

impl Fields {
    fn add(&mut self, key: &str, kind: &'static str) -> bool {
        if key.len() > MAX_PATH_BYTES {
            self.limits.insert("path_limit");
            return false;
        }
        if self.types.len() >= MAX_FIELDS && !self.types.contains_key(key) {
            self.limits.insert("field_limit");
            return false;
        }
        self.types.entry(key.to_owned()).or_default().insert(kind);
        true
    }

    fn visit(&mut self, path: &str, value: &Value, depth: usize) {
        let kind = match value {
            Value::Null => "null",
            Value::Bool(_) => "boolean",
            Value::Number(_) => "number",
            Value::String(_) => "string",
            Value::Object(_) => "object",
            Value::Array(_) => "array",
        };
        // Do not spend space on the root of a normal JSONL object.
        if (depth != 0 || !value.is_object()) && !self.add(path, kind) {
            return;
        }
        if depth == MAX_DEPTH {
            if value.as_object().is_some_and(|o| !o.is_empty())
                || value.as_array().is_some_and(|a| !a.is_empty())
            {
                self.limits.insert("depth_limit");
            }
            return;
        }
        match value {
            Value::Object(row) => {
                if row.len() > MAX_FIELDS {
                    self.limits.insert("field_limit");
                }
                for (key, v) in row.iter().take(MAX_FIELDS) {
                    if path.len() + key.len() + 1 > MAX_PATH_BYTES {
                        self.limits.insert("path_limit");
                        continue;
                    }
                    let escaped = key.replace('~', "~0").replace('/', "~1");
                    self.visit(&format!("{path}/{escaped}"), v, depth + 1);
                }
            }
            Value::Array(items) => {
                if items.len() > MAX_ARRAY_ENTRIES {
                    self.limits.insert("array_limit");
                }
                for (i, v) in items.iter().take(MAX_ARRAY_ENTRIES).enumerate() {
                    self.visit(&format!("{path}/{i}"), v, depth + 1);
                }
            }
            _ => {}
        }
    }

    // Keep complete entries. A token cap can cut the list anywhere, but
    // must never turn a truncated schema into a claim of completeness.
    fn fit(self, mut out: Value, budget: Budget) -> Result<Value> {
        let fields: Vec<_> = self.types.into_iter().map(|(k, v)| (k, json!(v))).collect();
        let mut keep = |n: usize| {
            let mut reasons = self.limits.iter().copied().collect::<Vec<_>>();
            if n < fields.len() {
                reasons.push("budget");
            }
            out["truncated"] = (!reasons.is_empty()).into();
            out["fields"] = Value::Object(fields.iter().take(n).cloned().collect::<Map<_, _>>());
            if reasons.is_empty() {
                return budget.fits(&out);
            }
            out["truncation_reasons"] = json!(reasons);
            if budget.fits(&out) {
                return true;
            }
            // Never lose the only usable field or force a second page just
            // to include the explanation. The truncation flag is mandatory.
            if n <= 1 || n == fields.len() {
                out.as_object_mut()
                    .expect("field response")
                    .remove("truncation_reasons");
                return budget.fits(&out);
            }
            false
        };
        if !keep(fields.len()) {
            let mut low = 0;
            let mut high = fields.len();
            while low + 1 < high {
                let mid = (low + high) / 2;
                if keep(mid) {
                    low = mid;
                } else {
                    high = mid;
                }
            }
            if low == 0 || !keep(low) {
                return Err(Fault::budget());
            }
        }
        Ok(out)
    }
}

pub(super) fn discover(
    scope: &crate::scope::Scope,
    req: &Request,
    input: &mut Input,
    kind: &str,
    budget: Budget,
) -> Result<Value> {
    if kind != "jsonl" && req.num("sample_rows").is_some() {
        return Err(Fault::arg("sample_rows is for JSONL field discovery."));
    }
    let mut out = super::envelope(req);
    out["version"] = json!(input.version);
    out["format"] = kind.into();
    out["pointers"] = matches!(kind, "jsonl" | "json").into();
    req.describe_member(&mut out);
    if req.inferred_member_name {
        out["name_encoding_inferred"] = true.into();
    }
    let mut fields = Fields::default();
    match kind {
        "xlsx" => {
            let schema = crate::office::fields(req, input, &scope.caches.extraction)?;
            out["coverage"] = "sheet".into();
            out["header"] = true.into();
            if let Value::Object(coverage) = schema.coverage {
                out.as_object_mut()
                    .expect("field response")
                    .extend(coverage);
            }
            out["rows"] = schema.rows.into();
            for (name, kinds) in schema.fields {
                if kinds.is_empty() && fields.add(&name, "null") {
                    fields.types.get_mut(&name).unwrap().clear();
                }
                for kind in kinds {
                    fields.add(&name, kind);
                }
            }
        }
        "csv" | "tsv" => {
            let records = Records::new(input, kind, req)?;
            records.describe_table(&mut out);
            let columns = records.header().expect("delimited header");
            for name in columns {
                fields.add(name, "string");
            }
            out["coverage"] = if columns.is_empty() {
                "empty"
            } else if req.args.contains_key("no_header") {
                "first_row"
            } else {
                "header"
            }
            .into();
        }
        "jsonl" => {
            let mut records = Records::new(input, kind, req)?;
            let mut rows = 0;
            while rows < req.num("sample_rows").unwrap_or(32) {
                match records.next(input, rows + 1, true, None) {
                    Ok(Record::Item(value)) => fields.visit("", &value, 0),
                    Ok(Record::End) => break,
                    Ok(Record::Skip) => continue,
                    Err(e) if e.code == "SCAN_LIMIT" => {
                        out["state"] = "partial".into();
                        out["next"] = Value::Null;
                        break;
                    }
                    Err(e) => return Err(e),
                }
                rows += 1;
            }
            out["rows_sampled"] = rows.into();
            out["coverage"] = if input.finished() && out["state"] == "done" {
                "all"
            } else {
                "sample"
            }
            .into();
        }
        "json" => {
            let doc = query::node(input, "", req)?;
            fields.visit("", &doc, 0);
            out["coverage"] = "document".into();
        }
        _ if req.member().is_none()
            && req.s("as").is_none()
            && crate::archive::plain_zip(req.resource()) =>
        {
            return Err(Fault::unsupported(crate::archive::table_hint(req)));
        }
        _ => {
            if let Some(format) = input.text_format_hint().filter(|_| kind == "text") {
                return Err(query::document::unsupported_text(format, req));
            }
            return Err(Fault::unsupported(
                "Fields require CSV, TSV, JSON, JSONL or XLSX. Inspect with capabilities for other views.",
            ));
        }
    }
    if let Some(encoding) = input.known_encoding().filter(|_| kind != "xlsx") {
        out["encoding"] = encoding.name().into();
    }
    if req.args.contains_key("capabilities") {
        super::capabilities::file(req, scope, input, &mut out);
    }
    fields.fit(out, budget)
}
