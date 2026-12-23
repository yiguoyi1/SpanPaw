//! Record readers, JSON selection and lossless decimal predicates.
pub mod document;
mod json_filter;
mod literal;
mod pointer;
mod predicate;
pub(crate) mod unique;
pub(crate) mod worksheet;
use crate::{
    checkpoints::Layout,
    contract::Request,
    delimited::{Delimited, Dialect},
    error::{Fault, Result},
    source::Input,
};
use memchr::memmem::Finder;
use predicate::{Condition, Field};
use serde_json::Value;
use std::{
    borrow::Cow,
    cmp::Ordering,
    collections::{HashMap, HashSet},
};

fn malformed(err: serde_json::Error, where_: &str) -> Fault {
    Fault::data(format!(
        "Malformed JSON in {where_} at line {}, column {}.",
        err.line(),
        err.column()
    ))
}

pub(crate) fn json_value(bytes: &[u8], where_: &str) -> Result<Value> {
    literal::parse(bytes).map_err(|err| malformed(err, where_))
}

/// Locate edits on the original source without allocating a tree for every row.
/// Keep the ordinary literal parser for serde_json's special number keys.
pub(crate) fn validate_edit_source(bytes: &[u8]) -> Result<()> {
    if literal::has_number_key(bytes) {
        return json_value(bytes, "source").map(drop);
    }
    unique::syntax(bytes).map_err(|err| malformed(err, "source"))
}

fn validate_pointer(pointer: &str) -> Result<()> {
    let mut chars = pointer.chars();
    if !pointer.is_empty() && chars.next() != Some('/') {
        return Err(Fault::arg(
            "A JSON Pointer must be empty or start with '/'.",
        ));
    }
    while let Some(c) = chars.next() {
        if c == '~' && !matches!(chars.next(), Some('0' | '1')) {
            return Err(Fault::arg("Invalid JSON Pointer escape."));
        }
    }
    Ok(())
}

pub fn node(input: &mut Input, pointer: &str) -> Result<Value> {
    validate_pointer(pointer)?;
    let (enc, mut buf) = document::load(input)?;
    enc.decode(&mut buf, 0)?;
    let missing = || Fault::new("NOT_FOUND", "JSON Pointer does not select a value.", 3);
    if !pointer.is_empty() && buf.len() >= crate::source::BLOCK {
        if let Some(result) = pointer::select(&buf, pointer) {
            return result.ok_or_else(missing);
        }
    }
    let mut doc = literal::parse(&buf)
        .map_err(|err| document::syntax_error(err, input.text_format_hint()))?;
    let value = doc.pointer_mut(pointer).ok_or_else(missing)?;
    Ok(value.take())
}

/// An exact decimal key. Row values borrow their normalized mantissa.
/// The query operand is copied only once when the condition is compiled.
#[derive(Debug)]
struct Decimal<'a> {
    sign: i8,
    order: i64,
    significant: Cow<'a, str>,
}
impl<'a> Decimal<'a> {
    fn parse(s: &'a str) -> Option<Self> {
        let s = s.trim();
        let (sign, s) = if let Some(rest) = s.strip_prefix('-') {
            (-1, rest)
        } else {
            (1, s.strip_prefix('+').unwrap_or(s))
        };
        let (mantissa, exp) = match s.split_once(['e', 'E']) {
            Some((m, e)) => (m, i64::from(e.parse::<i32>().ok()?)),
            None => (s, 0),
        };
        let (left, right) = mantissa.split_once('.').unwrap_or((mantissa, ""));
        if (left.is_empty() && right.is_empty())
            || !left
                .bytes()
                .chain(right.bytes())
                .all(|b| b.is_ascii_digit())
        {
            return None;
        }
        let digits = mantissa.trim_matches(['0', '.']);
        if digits.is_empty() {
            return Some(Self {
                sign: 0,
                order: 0,
                significant: Cow::Borrowed(""),
            });
        }
        let integral = left.trim_start_matches('0');
        let order = if integral.is_empty() {
            exp - (right.len() - right.trim_start_matches('0').len()) as i64
        } else {
            exp + integral.len() as i64
        };
        Some(Self {
            sign,
            order,
            significant: Cow::Borrowed(digits),
        })
    }

    fn into_owned(self) -> Decimal<'static> {
        Decimal {
            sign: self.sign,
            order: self.order,
            significant: Cow::Owned(self.significant.into_owned()),
        }
    }

    fn digits(&self) -> impl Iterator<Item = u8> + '_ {
        self.significant.bytes().filter(|&b| b != b'.')
    }

    fn compare(&self, other: &Decimal<'_>) -> Ordering {
        if self.sign != other.sign {
            return self.sign.cmp(&other.sign);
        }
        let order = self
            .order
            .cmp(&other.order)
            .then_with(|| self.digits().cmp(other.digits()));
        if self.sign < 0 {
            order.reverse()
        } else {
            order
        }
    }
}

/// Group equivalent JSON numbers just like typed equality. The leading #
/// cannot collide with any serialized string, boolean or null.
pub fn numeric_group(text: &str) -> Result<String> {
    let decimal = Decimal::parse(text)
        .ok_or_else(|| Fault::data("Unsupported decimal exponent in count_by."))?;
    let digits = decimal.digits().map(char::from).collect::<String>();
    Ok(format!("#{}:{}:{}", decimal.sign, decimal.order, digits))
}

struct Columns {
    dialect: Dialect,
    hint: Option<u8>,
    reader: Delimited,
    header: Vec<String>,
    predicates: Vec<usize>,
    output: Vec<usize>,
}

pub enum Record {
    End,
    Skip,
    Item(Value),
}

pub struct Records {
    columns: Option<Columns>,
    filters: Vec<Condition>,
    projection: Vec<Field>,
    pointers: bool,
    scanned: bool,
    matched: bool,
    metadata_only: bool,
    editing: bool,
    first_only: bool,
    query: bool,
    buf: Vec<u8>,
}
impl Records {
    pub fn header(&self) -> Option<&[String]> {
        self.columns.as_ref().map(|cols| cols.header.as_slice())
    }

    pub fn describe_table(&self, out: &mut Value) {
        if let Some(cols) = &self.columns {
            cols.dialect.describe(out);
            if let Some(hint) = cols.hint {
                out["delimiter_hint"] = char::from(hint).to_string().into();
            }
        }
    }

    pub fn layout(&self) -> Layout {
        match &self.columns {
            Some(cols) => Layout::Delimited(cols.dialect),
            None => Layout::JsonLines,
        }
    }

    pub fn new(input: &mut Input, kind: &str, req: &Request) -> Result<Self> {
        let dialect = Dialect::for_format(kind, req);
        if dialect.is_none() && kind != "jsonl" {
            if let Some(format) = input.text_format_hint().filter(|_| kind == "text") {
                return Err(document::unsupported_text(format));
            }
            return Err(Fault::unsupported(
                "Records require CSV, TSV or JSONL. Use --as to specify the format.",
            ));
        }
        let pointers = req.args.contains_key("pointers");
        if pointers && dialect.is_some() {
            return Err(Fault::arg("JSON Pointers require JSONL or JSON arrays."));
        }
        let filters = req
            .args
            .get("where")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|v| Condition::parse(v, pointers, dialect.is_none()))
            .collect::<Result<Vec<_>>>()?;
        let projection_key = if req.filtered_write() {
            "report_fields"
        } else {
            "select"
        };
        let mut projection = req
            .args
            .get(projection_key)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|f| f.as_str().unwrap_or_default().to_owned())
            .collect::<Vec<_>>();
        if let Some(field) = req.s("count_by") {
            projection.push(field.to_owned());
        }
        if req.args.contains_key(projection_key) {
            unique_fields(&projection)?;
        }
        let columns = if let Some(dialect) = dialect {
            let mut reader = Delimited::default();
            let header = if dialect.header {
                let cells = reader
                    .read(input, dialect.sep)?
                    .ok_or_else(|| Fault::data("Missing header."))?;
                let names = cells.iter().map(str::to_owned).collect::<Vec<_>>();
                unique_fields(&names).map_err(|_| {
                    Fault::data(
                        "Blank or duplicate column names. For unnamed data use --no-header.",
                    )
                })?;
                names
            } else {
                let width = input.peek_first_record(|source| {
                    Ok(reader.read(source, dialect.sep)?.map_or(0, |row| row.len()))
                })?;
                (1..=width).map(|i| format!("col{i}")).collect()
            };
            let hint = if req.s("delimiter").is_none() {
                reader.separator_hint()
            } else {
                None
            };
            let known = header
                .iter()
                .enumerate()
                .map(|(i, k)| (k.as_str(), i))
                .collect::<HashMap<_, _>>();
            let index = |key: &str| {
                known
                    .get(key)
                    .copied()
                    .ok_or_else(|| dialect.missing_column(hint))
            };
            let predicates = filters
                .iter()
                .map(|c| index(&c.field.name))
                .collect::<Result<_>>()?;
            let output = if projection.is_empty() {
                (0..header.len()).collect()
            } else {
                projection.iter().map(|k| index(k)).collect::<Result<_>>()?
            };
            Some(Columns {
                dialect,
                hint,
                reader,
                header,
                predicates,
                output,
            })
        } else {
            None
        };
        Ok(Self {
            columns,
            filters,
            projection: projection
                .into_iter()
                .map(|s| Field::new(s, pointers))
                .collect::<Result<_>>()?,
            pointers,
            scanned: false,
            matched: false,
            metadata_only: req.op == crate::contract::Op::Edit || req.metadata_only(),
            editing: req.op == crate::contract::Op::Edit,
            first_only: req.args.contains_key("first"),
            query: matches!(
                req.op,
                crate::contract::Op::Query | crate::contract::Op::Edit
            ) || req.filtered_write(),
            buf: Vec::new(),
        })
    }

    pub fn next(
        &mut self,
        input: &mut Input,
        row: u64,
        selected: bool,
        needle: Option<&Finder<'_>>,
    ) -> Result<Record> {
        if let Some(cols) = &mut self.columns {
            let Some(fields) = cols.reader.read(input, cols.dialect.sep)? else {
                return Ok(Record::End);
            };
            if cols.header.len() != fields.len() {
                return Err(Fault::data(format!("Unexpected field count at row {row}.")));
            }
            if !selected
                || !self
                    .filters
                    .iter()
                    .zip(&cols.predicates)
                    .all(|(test, &i)| test.matches_text(fields.get(i)))
                || needle.is_some_and(|n| !fields.iter().any(|s| n.find(s.as_bytes()).is_some()))
            {
                return Ok(Record::Skip);
            }
            if self.metadata_only {
                return Ok(Record::Item(Value::Null));
            }
            let object = cols
                .output
                .iter()
                .map(|&i| {
                    (
                        cols.header[i].clone(),
                        Value::String(fields.get(i).to_owned()),
                    )
                })
                .collect();
            return Ok(Record::Item(Value::Object(object)));
        }
        if !input.line(&mut self.buf)? {
            return Ok(Record::End);
        }
        self.scanned |= selected;
        if !self.pointers {
            match json_filter::decision(&self.buf, selected, &mut self.filters, self.editing) {
                Some(false) => return Ok(Record::Skip),
                Some(true) if self.metadata_only && needle.is_none() => {
                    return Ok(Record::Item(Value::Null))
                }
                _ => {}
            }
        }
        let record = json_value(&self.buf, &format!("row {row}"))?;
        if self.editing {
            document::check_filters(crate::source::text(&self.buf, 0)?, &self.filters)?;
        }
        if !selected || needle.is_some_and(|n| !contains_scalar(&record, n)) {
            return Ok(Record::Skip);
        }
        Ok(match self.apply(record)? {
            Some(value) => Record::Item(value),
            None => Record::Skip,
        })
    }

    /// Validate field names only after an uninterrupted initial scan. Sparse
    /// records are valid, and an unmatched projection has no sample to check.
    pub fn finish(&self) -> Result<()> {
        if self.scanned {
            if let Some(test) = self.filters.iter().find(|test| !test.field.seen) {
                return Err(test.field.missing("the selected rows"));
            }
        }
        if self.matched {
            if let Some(field) = self.projection.iter().find(|f| !f.seen) {
                return Err(field.missing("the matching rows"));
            }
        }
        Ok(())
    }

    fn apply(&mut self, mut value: Value) -> Result<Option<Value>> {
        if !self.query {
            return Ok(Some(value));
        }
        if !value.is_object() {
            return Err(Fault::data("Query requires JSONL objects."));
        }
        let mut passes = true;
        for test in &mut self.filters {
            // Even after a failed comparison, note whether a later field exists.
            if passes || !test.field.seen {
                let actual = test.field.lookup(&value);
                passes = passes && actual.is_some_and(|v| test.matches_json(v));
            }
        }
        if !passes {
            return Ok(None);
        }
        self.matched = true;
        if self.projection.is_empty() {
            return Ok(Some(value));
        }
        let selected = if self.pointers {
            // Aliases and overlapping selections such as "a" and "/a/0"
            // must observe the original record regardless of projection order.
            self.projection
                .iter_mut()
                .filter_map(|f| f.lookup(&value).map(|v| (f.name.clone(), v.clone())))
                .collect()
        } else {
            let obj = value.as_object_mut().expect("checked object");
            self.projection
                .iter_mut()
                .filter_map(|f| {
                    let v = obj.remove(&f.name)?;
                    f.seen = true;
                    Some((f.name.clone(), v))
                })
                .collect()
        };
        if self.first_only {
            self.finish()?;
        }
        Ok(Some(Value::Object(selected)))
    }
}

fn unique_fields(fields: &[String]) -> Result<()> {
    let mut used = HashSet::new();
    if fields.is_empty()
        || fields
            .iter()
            .any(|k| k.trim().is_empty() || !used.insert(k))
    {
        return Err(Fault::arg("Select nonempty, distinct fields."));
    }
    Ok(())
}

// Search decoded field values, independent of JSON escaping and key names.
pub(crate) fn contains_scalar(value: &Value, needle: &Finder<'_>) -> bool {
    match value {
        Value::Array(values) => values.iter().any(|item| contains_scalar(item, needle)),
        Value::Object(fields) => fields.values().any(|item| contains_scalar(item, needle)),
        Value::String(s) => needle.find(s.as_bytes()).is_some(),
        other => needle.find(other.to_string().as_bytes()).is_some(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compare_exact_decimals() {
        for (a, b) in [
            ("-1.1", "-1.01"),
            ("-2", "0"),
            ("9.999", "10"),
            (".009", "1e-2"),
            ("1e+100000", "2e100000"),
            ("9007199254740992", "9007199254740993"),
            ("0000010.0200", "10.02000000000000000001"),
            ("-1.200000001", "-1.2"),
            ("-0.00000001", "-0"),
            ("1.113e-2147483648", "1.114e-2147483648"),
            ("1e+2147483646", "1e+2147483647"),
        ] {
            assert!(Decimal::parse(a)
                .unwrap()
                .compare(&Decimal::parse(b).unwrap())
                .is_lt())
        }
        for (a, b) in [
            ("001.00", "1e0"),
            ("-0", "+0.0"),
            ("1.020e3", "1020.00"),
            ("+.0000100020", "10002e-9"),
            ("-00020.", "-.2e2"),
            ("0e-302", "-.0000"),
            ("100.2100", "1.0021e2"),
        ] {
            assert!(Decimal::parse(a)
                .unwrap()
                .compare(&Decimal::parse(b).unwrap())
                .is_eq())
        }
        for s in [
            "1e",
            "NaN",
            ".",
            "-+1",
            "inf",
            "3.5.9",
            "1e2147483648",
            "1..0",
            "١",
        ] {
            assert!(Decimal::parse(s).is_none())
        }
    }
}
