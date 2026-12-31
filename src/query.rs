//! Record readers, JSON selection and lossless decimal predicates.
mod counts;
pub mod document;
mod json_filter;
mod jsonl;
pub(crate) use jsonl::WINDOW as JSONL_WINDOW;
mod literal;
mod pointer;
mod predicate;
pub(crate) mod unique;
pub(crate) mod worksheet;
use crate::{
    checkpoints::Layout,
    contract::{Op, Request},
    delimited::{Delimited, Dialect, FieldPlan},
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

/// Share actionable routing errors between standalone queries and plan
/// validation. An explicit record format still allows an unusual suffix.
pub(crate) fn check_source(req: &Request) -> Result<()> {
    if req.s("as").is_some() {
        return Ok(());
    }
    if !req.zip_workbook && crate::archive::zip_name(req.resource()) && req.member().is_none() {
        return Err(Fault::arg("Select an exact ZIP member to query."));
    }
    if let Some(hint) = non_record_hint(req) {
        return Err(Fault::unsupported(hint));
    }
    Ok(())
}

pub(crate) fn unsupported_records(json_fields: bool) -> Fault {
    Fault::unsupported(if json_fields {
        "Records require CSV, TSV or JSONL. Set as to specify the format."
    } else {
        "Records require CSV, TSV or JSONL. Use --as to specify the format."
    })
}

fn non_record_hint(req: &Request) -> Option<&'static str> {
    let name = req.logical_name();
    if crate::document::is_docx(name)
        || crate::document::is_pdf(name)
        || crate::office::format(name) == Some("pptx")
    {
        return Some(match req.mcp {
            None => "Use search with a literal and count for document text. Query needs records.",
            Some(s) if s.has(Op::Search) => {
                "Query needs records. Use io_search with contains and count:true."
            }
            Some(s) if s.has(Op::Read) => "Query needs records. Use io_read for document text.",
            Some(_) => "Query needs a file with records.",
        });
    }
    if crate::image::change::supported(name) {
        return Some(match req.mcp {
            None => "Use read with max_edge (--max-edge) for an image preview or ocr for text. Query needs records.",
            Some(s) if s.has(Op::Read) => "Query needs records. Use io_read with max_edge for an image preview.",
            Some(_) => "Images have no records to query.",
        });
    }
    None
}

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
pub(crate) fn validate_edit_source(text: &str) -> Result<()> {
    if json_filter::fast_source(text) {
        return Ok(());
    }
    let bytes = text.as_bytes();
    if literal::has_number_key(bytes) {
        return json_value(bytes, "source").map(drop);
    }
    unique::syntax(bytes).map_err(|err| malformed(err, "source"))
}

/// Check syntax before execution or on an early scan limit. Whether a
/// column actually exists still depends on the selected rows.
pub(crate) fn validate_predicates(req: &Request, kind: Option<&str>) -> Result<()> {
    for test in filter_values(req) {
        Condition::parse(
            test,
            req.args.contains_key("pointers"),
            !matches!(kind, Some("csv" | "tsv")),
        )?;
    }
    Ok(())
}

pub(crate) fn validate_pointer(pointer: &str) -> Result<()> {
    let mut chars = pointer.chars();
    if !pointer.is_empty() && chars.next() != Some('/') {
        return Err(Fault::arg(
            "Use a JSON Pointer like /targets/0/name, or an empty string for the root.",
        )
        .with_brief("Use a JSON Pointer like /targets/0/name."));
    }
    while let Some(c) = chars.next() {
        if c == '~' && !matches!(chars.next(), Some('0' | '1')) {
            return Err(Fault::arg(
                "Use ~0 for '~' and ~1 for '/' inside a JSON Pointer key.",
            ));
        }
    }
    Ok(())
}

pub fn node(input: &mut Input, pointer: &str, req: &Request) -> Result<Value> {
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
        .map_err(|err| document::syntax_error(err, input.text_format_hint(), req, &buf))?;
    let value = doc.pointer_mut(pointer).ok_or_else(missing)?;
    Ok(value.take())
}

/// An exact decimal key. Row values borrow their normalized mantissa.
/// The query operand is copied only once when the condition is compiled.
#[derive(Debug, Clone)]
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
        // The common integer case needs only a digit check and two
        // borrowed slices. Keep all digits even beyond machine precision.
        if !s.is_empty() && s.as_bytes().iter().all(u8::is_ascii_digit) {
            let n = s.trim_start_matches('0');
            return Some(Self {
                sign: if n.is_empty() { 0 } else { sign },
                order: n.len() as i64,
                significant: Cow::Borrowed(n.trim_end_matches('0')),
            });
        }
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

    /// An integer written with an exponent or decimal point must share the
    /// same bucket as its plain spelling. Keep fractions and wider integers
    /// in exact decimal form, even for exponents far outside machine range.
    fn integer(&self) -> Option<i128> {
        if self.sign == 0 {
            return Some(0);
        }
        if !(1..=39).contains(&self.order) {
            return None;
        }
        let mut left = self.order;
        let mut number = 0i128;
        for b in self.digits() {
            left -= 1;
            let digit = i128::from(self.sign) * i128::from(b - b'0');
            number = number.checked_mul(10)?.checked_add(digit)?;
        }
        if left < 0 {
            return None;
        }
        for _ in 0..left {
            number = number.checked_mul(10)?;
        }
        Some(number)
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

/// JSON numbers such as 4.0 and 40e-1 denote integers. Avoid rounding
/// a nearby fraction or an out-of-range coordinate through floating point.
pub(crate) fn exact_u64(value: &Value) -> Option<u64> {
    let Value::Number(n) = value else { return None };
    n.as_u64()
        .or_else(|| Decimal::parse(n.as_str())?.integer()?.try_into().ok())
}

#[derive(Debug, Eq, PartialEq, Hash)]
pub(crate) enum ScalarKey {
    Null,
    Bool(bool),
    Integer(i128),
    Decimal {
        sign: i8,
        order: i64,
        digits: String,
    },
}

/// Group equivalent JSON numbers just like typed equality. Only the first
/// spelling of a distinct group needs a serialized label for the response.
pub(crate) fn numeric_group(text: &str) -> Result<ScalarKey> {
    let decimal = Decimal::parse(text)
        .ok_or_else(|| Fault::data("Unsupported decimal exponent in count_by."))?;
    if let Some(n) = decimal.integer() {
        return Ok(ScalarKey::Integer(n));
    }
    Ok(ScalarKey::Decimal {
        sign: decimal.sign,
        order: decimal.order,
        digits: decimal.digits().map(char::from).collect(),
    })
}

struct Columns {
    dialect: Dialect,
    hint: Option<u8>,
    reader: Delimited,
    header: Vec<String>,
    fields: FieldPlan,
    predicates: Vec<usize>,
    output: Vec<usize>,
}

impl Columns {
    fn visit<T>(
        &mut self,
        input: &mut Input,
        row: u64,
        selected: bool,
        filters: &[Condition],
        needle: Option<&Finder<'_>>,
        use_fields: impl FnOnce(&[String], &[usize], crate::delimited::Cells<'_>) -> Result<T>,
    ) -> Result<Record<T>> {
        let plan = if !selected {
            FieldPlan::WIDTH
        } else if needle.is_some() {
            FieldPlan::ALL
        } else {
            self.fields
        };
        Ok(self
            .reader
            .visit(input, self.dialect.sep, plan, |fields| {
                if self.header.len() != fields.width() {
                    return Err(Fault::data(format!("Unexpected field count at row {row}.")));
                }
                if !selected
                    || !filters
                        .iter()
                        .zip(&self.predicates)
                        .all(|(test, &i)| test.matches_text(fields.get(i)))
                    || needle
                        .is_some_and(|n| !fields.iter().any(|s| n.find(s.as_bytes()).is_some()))
                {
                    return Ok(Record::Skip);
                }
                use_fields(&self.header, &self.output, fields).map(Record::Item)
            })?
            .unwrap_or(Record::End))
    }
}

pub enum Record<T = Value> {
    End,
    Skip,
    Item(T),
}

fn filter_values(req: &Request) -> &[Value] {
    req.args
        .get("where")
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

fn parse_filters(req: &Request, json: bool) -> Result<Vec<Condition>> {
    let pointers = req.args.contains_key("pointers");
    filter_values(req)
        .iter()
        .map(|v| Condition::parse(v, pointers, json))
        .collect()
}

pub struct Records {
    columns: Option<Columns>,
    filters: Vec<Condition>,
    compiled: Option<pointer::Matcher>,
    // A fused scan can discover an unsupported number in a later step.
    invalid_numbers: u64,
    projection: Vec<Field>,
    pointers: bool,
    scanned: bool,
    matched: bool,
    metadata_only: bool,
    editing: bool,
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
            if kind == "json" {
                match req.op {
                    Op::Read => return Err(req.json_record_view_error()),
                    Op::Search => {
                        return Err(Fault::unsupported(if req.mcp.is_some() {
                            "To search the text of a JSON document, set view to lines."
                        } else {
                            "To search the text of a JSON document, use --view lines."
                        }))
                    }
                    _ => {}
                }
            }
            if let Some(format) = input.text_format_hint().filter(|_| kind == "text") {
                return Err(document::unsupported_text(format, req));
            }
            return Err(unsupported_records(req.mcp.is_some()));
        }
        let pointers = req.args.contains_key("pointers");
        if pointers && dialect.is_some() {
            return Err(Fault::arg("JSON Pointers require JSONL or JSON arrays."));
        }
        let filters = parse_filters(req, dialect.is_none())?;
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
        if let Some(field) = req.group_field() {
            projection.push(field.to_owned());
        }
        if req.args.contains_key(projection_key) {
            unique_fields(&projection)?;
        }
        let metadata_only = req.op == crate::contract::Op::Edit || req.metadata_only();
        let columns = if let Some(dialect) = dialect {
            let mut reader = Delimited::default();
            let header = if dialect.header {
                let names = reader
                    .visit(input, dialect.sep, FieldPlan::ALL, |cells| {
                        Ok(cells.iter().map(str::to_owned).collect::<Vec<_>>())
                    })?
                    .ok_or_else(|| Fault::data("Missing header."))?;
                unique_fields(&names).map_err(|_| {
                    Fault::data(format!(
                        "Blank or duplicate column names. {}",
                        crate::delimited::no_header_hint(req),
                    ))
                })?;
                names
            } else {
                let width = input.peek_first_record(|source| {
                    Ok(reader
                        .visit(source, dialect.sep, FieldPlan::ALL, |row| Ok(row.width()))?
                        .unwrap_or(0))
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
                    .ok_or_else(|| dialect.missing_column(req, hint))
            };
            let predicates: Vec<usize> = filters
                .iter()
                .map(|c| index(&c.field.name))
                .collect::<Result<_>>()?;
            let output: Vec<usize> = if projection.is_empty() && metadata_only {
                Vec::new()
            } else if projection.is_empty() {
                (0..header.len()).collect()
            } else {
                projection.iter().map(|k| index(k)).collect::<Result<_>>()?
            };
            let fields = FieldPlan::new(header.len(), &predicates, &output);
            Some(Columns {
                fields,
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
        let compiled = if pointers && req.metadata_only() && req.op != crate::contract::Op::Edit {
            pointer::Matcher::new(&filters)
        } else {
            None
        };
        Ok(Self {
            columns,
            filters,
            compiled,
            invalid_numbers: 0,
            projection: projection
                .into_iter()
                .map(|s| Field::new(s, pointers))
                .collect::<Result<_>>()?,
            pointers,
            scanned: false,
            matched: false,
            metadata_only,
            editing: req.op == crate::contract::Op::Edit,
            query: matches!(
                req.op,
                crate::contract::Op::Query | crate::contract::Op::Edit
            ) || req.filtered_write(),
            buf: Vec::new(),
        })
    }

    /// Consume one complete row, including any quoted line breaks. The
    /// caller records the physical checkpoint even when a predicate misses.
    pub(crate) fn tally(
        &mut self,
        input: &mut Input,
        row: u64,
        selected: bool,
        field: &str,
        groups: &mut crate::page::Histogram,
    ) -> Result<bool> {
        if let Some(cols) = &mut self.columns {
            // count_by is the only projection. Column discovery has already
            // checked that the group exists, including for unnamed tables.
            let record = cols.visit(
                input,
                row,
                selected,
                &self.filters,
                None,
                |_, output, cells| groups.add_text(cells.get(output[0])),
            )?;
            return Ok(!matches!(record, Record::End));
        }
        if selected && !self.pointers && self.projection.len() == 1 {
            let Some(line) = input.line_view(&mut self.buf)? else {
                return Ok(false);
            };
            self.scanned = true;
            if let Some((pass, slot)) = json_filter::group(line, field, &mut self.filters) {
                if pass {
                    self.matched = true;
                    self.projection[0].seen |= slot.is_some();
                    json_filter::add(groups, slot)?;
                }
            } else {
                let value = json_value(line, &format!("row {row}"))?;
                if let Some(hit) = self.apply(value)? {
                    groups.add(hit.get(field))?;
                }
            }
            return Ok(true);
        }
        match self.next(input, row, selected, None)? {
            Record::End => return Ok(false),
            Record::Skip => {}
            Record::Item(value) => groups.add(value.get(field))?,
        }
        Ok(true)
    }

    pub fn next(
        &mut self,
        input: &mut Input,
        row: u64,
        selected: bool,
        needle: Option<&Finder<'_>>,
    ) -> Result<Record> {
        if let Some(cols) = &mut self.columns {
            return cols.visit(
                input,
                row,
                selected,
                &self.filters,
                needle,
                |header, output, fields| {
                    if self.metadata_only {
                        return Ok(Value::Null);
                    }
                    let object = output
                        .iter()
                        .map(|&i| (header[i].clone(), Value::String(fields.get(i).to_owned())))
                        .collect();
                    Ok(Value::Object(object))
                },
            );
        }
        let project = selected && needle.is_none() && self.can_project();
        let Some(line) = input.line_view(&mut self.buf)? else {
            return Ok(Record::End);
        };
        self.scanned |= selected;
        if project {
            if let Some((value, _)) = json_filter::project(line, &self.projection, false) {
                return Ok(Record::Item(self.projected(value)));
            }
        }
        // Counting JSONL objects only needs validation. Reuse the map
        // visitor even without predicates; ordinary value reads still parse once.
        let metadata = self.metadata_only && needle.is_none();
        if metadata && selected {
            if let Some(passes) = self
                .compiled
                .as_ref()
                .and_then(|p| jsonl::pointer_match(p, line, &mut self.filters))
            {
                return Ok(if passes {
                    Record::Item(Value::Null)
                } else {
                    Record::Skip
                });
            }
        }
        if !self.pointers && (metadata || !selected || !self.filters.is_empty()) {
            match json_filter::decision(line, selected, &mut self.filters, self.editing) {
                Some(false) => return Ok(Record::Skip),
                Some(true) if metadata => return Ok(Record::Item(Value::Null)),
                _ => {}
            }
        }
        let record = json_value(line, &format!("row {row}"))?;
        if self.editing {
            document::check_filters(crate::source::text(line, 0)?, &self.filters)?;
        }
        if !selected || needle.is_some_and(|n| !contains_scalar(&record, n)) {
            return Ok(Record::Skip);
        }
        Ok(match self.apply(record)? {
            Some(value) => Record::Item(value),
            None => Record::Skip,
        })
    }

    /// Only a completed scan can establish that a field is missing.
    /// A first match, like an ordinary page, may contain sparse records.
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

    fn can_project(&self) -> bool {
        self.query
            && !self.metadata_only
            && !self.pointers
            && self.filters.is_empty()
            && (1..=16).contains(&self.projection.len())
    }

    fn projected(&mut self, value: Value) -> Value {
        self.scanned = true;
        self.matched = true;
        for field in &mut self.projection {
            field.seen |= value.get(&field.name).is_some();
        }
        value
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
            // Check every requested field even after a miss, just like a shared count.
            passes &= match test.field.lookup(&value) {
                Some(v) => test
                    .matches_json(v)
                    .ok_or_else(|| Fault::data(predicate::BAD_EXPONENT))?,
                None => false,
            };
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
            ("-000000", "0e100"),
            ("+000100", "1e2"),
            ("9007199254740993000000", "9007199254740993e6"),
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
