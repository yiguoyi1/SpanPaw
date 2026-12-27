//! Strict delimited records. Plain fields borrow the decoded physical line.
//! For quoted records reuse one string and store ranges into it. Neither path
//! builds per-cell Strings or JSON objects until a row passes all predicates.
use crate::{
    contract::{Op, Request},
    error::{Fault, Result},
    source::{self, Input, MAX_RECORD},
};
use memchr::{memchr, memchr2, memchr_iter};
use std::ops::Range;

/// Physical row layout also identifies the MCP checkpoint index.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Dialect {
    pub sep: u8,
    pub header: bool,
}

/// The marker may straddle a refill. Only inspect the original bytes so
/// a quoted field whose decoded value starts with U+FEFF needs no hint.
pub(crate) fn starts_with_marker(head: &[u8], tail: &[u8]) -> bool {
    let mut prefix = [0; 3];
    for (dst, &byte) in prefix.iter_mut().zip(head.iter().chain(tail)) {
        *dst = byte;
    }
    crate::encoding::Encoding::marker(&prefix).is_some()
}

/// Joining nonadjacent records can turn a bare CR and an empty LF row
/// into one CRLF terminator. Remember the header seam separately because
/// two consumers of the same selection may choose different headers.
#[derive(Default)]
pub(crate) struct RecordJoins {
    after_cr: bool,
    merges_header: bool,
    merges_rows: bool,
}

impl RecordJoins {
    pub fn push(
        &mut self,
        enc: crate::encoding::Encoding,
        head: &[u8],
        tail: &[u8],
        first_row: bool,
    ) {
        let (cr, lf) = enc.line_breaks();
        if self.after_cr && head.len() + tail.len() == lf.len() && head.iter().chain(tail).eq(lf) {
            if first_row {
                self.merges_header = true;
            } else {
                self.merges_rows = true;
            }
        }
        // A UTF-16 unit can straddle the two source buffers.
        self.after_cr = head
            .iter()
            .chain(tail)
            .rev()
            .take(cr.len())
            .eq(cr.iter().rev());
    }

    pub fn check(&self, include_header: bool) -> Result<()> {
        if self.merges_rows || (include_header && self.merges_header) {
            return Err(Fault::data(
                "Copy would merge a CR with an empty LF row. Export the ranges separately.",
            ));
        }
        Ok(())
    }
}

pub(crate) fn no_header_hint(req: &Request) -> &'static str {
    if req.mcp.is_some() {
        "Set no_header:true if headerless."
    } else {
        "For unnamed data use --no-header."
    }
}

impl Dialect {
    pub fn for_format(kind: &str, req: &Request) -> Option<Self> {
        let default = match kind {
            "csv" => b',',
            "tsv" => b'\t',
            _ => return None,
        };
        Some(Self {
            sep: req.s("delimiter").map_or(default, |s| s.as_bytes()[0]),
            header: !req.args.contains_key("no_header"),
        })
    }

    // The first physical record might be data. Suggest a field lookup
    // without including its contents or the requested value in an error.
    pub fn missing_column(self, req: &Request, hint: Option<u8>) -> Fault {
        if let Some(sep) = hint {
            let name = if sep == b'\t' {
                "tab".to_owned()
            } else {
                char::from(sep).to_string()
            };
            let option = if req.mcp.is_some() {
                format!(r#""delimiter":"{name}""#)
            } else {
                format!("--delimiter '{name}'")
            };
            return Fault::arg(format!("Only one column parsed. Check {option}."));
        }
        if !self.header {
            return Fault::arg("Unknown column. Use generated names col1, col2, ...");
        }
        let message = match req.mcp {
            None => "Column missing from the header. Check names with inspect FILE --fields.",
            Some(tools) if tools.has(Op::Inspect) => {
                "Unknown column. Use io_inspect with fields:true."
            }
            Some(_) => "Column missing from the header. Check column names and delimiter.",
        };
        Fault::arg(format!("{message} {}", no_header_hint(req)))
            .with_brief("Unknown column. Check the header.")
    }

    pub fn describe(self, out: &mut serde_json::Value) {
        out["delimiter"] = char::from(self.sep).to_string().into();
        out["header"] = self.header.into();
    }
}

#[derive(Default)]
pub struct Delimited {
    line: Vec<u8>,
    joined: String,
    fields: Vec<Range<usize>>,
}

/// Index columns from both ends and count separators across the largest
/// unused run. Compute this once from the header and the request.
#[derive(Clone, Copy)]
pub(crate) struct FieldPlan {
    front: usize,
    back: usize,
}

impl FieldPlan {
    pub const ALL: Self = Self {
        front: usize::MAX,
        back: 0,
    };
    pub const WIDTH: Self = Self { front: 0, back: 0 };

    pub fn new(width: usize, predicates: &[usize], output: &[usize]) -> Self {
        if output.len() == width {
            return Self::ALL;
        }
        let mut used: Vec<_> = predicates.iter().chain(output).copied().collect();
        used.sort_unstable();
        let mut plan = Self::ALL;
        let (mut start, mut largest) = (0, 0);
        for i in used.into_iter().chain([width]) {
            let gap = i.saturating_sub(start);
            if gap > largest {
                largest = gap;
                plan = Self {
                    front: start,
                    back: width - i,
                };
            }
            start = i + 1;
        }
        plan
    }
}

pub struct Cells<'a> {
    data: &'a str,
    fields: &'a [Range<usize>],
    width: usize,
    front: usize,
}

impl<'a> Cells<'a> {
    /// Physical width, including columns outside the indexed ranges.
    pub fn width(&self) -> usize {
        self.width
    }

    pub fn get(&self, i: usize) -> &'a str {
        let slot = if i < self.front {
            i
        } else {
            self.front + (self.width - 1 - i)
        };
        &self.data[self.fields[slot].clone()]
    }

    pub fn iter(&self) -> impl Iterator<Item = &'a str> + '_ {
        debug_assert_eq!(self.width, self.fields.len());
        self.fields.iter().map(|range| &self.data[range.clone()])
    }
}

fn end_field(fields: &mut Vec<Range<usize>>, start: usize, end: usize) -> Result<()> {
    if fields.len() >= 65_536 {
        return Err(Fault::limit("More than 65536 fields."));
    }
    fields.push(start..end);
    Ok(())
}

fn invalid(start: u64) -> Fault {
    Fault::data(format!("Malformed delimited record at byte {start}."))
}

/// Usually stop at LF or CRLF. For a bare CR, count quotes only
/// in the unexamined prefix. Escaped pairs cancel. Keep embedded CRs in the
/// same slice when possible. The field parser still validates all quoting.
pub(crate) fn segment_end(data: &[u8], mut quoted: bool) -> Option<usize> {
    let mut from = 0;
    while let Some(i) = memchr2(b'\r', b'\n', &data[from..]) {
        let at = from + i;
        if data[at] == b'\n' {
            return Some(at + 1);
        }
        match data.get(at + 1) {
            Some(b'\n') => return Some(at + 2),
            None => break, // CRLF may straddle a refill.
            _ => {}
        }
        quoted ^= memchr_iter(b'"', &data[from..at]).count() % 2 != 0;
        if !quoted {
            return Some(at + 1);
        }
        // Inside a field, all breaks up to the next quote are literal.
        // Include that quote in the next parity check (it may be doubled).
        let tail = &data[at + 1..];
        from = at + 1 + memchr(b'"', tail).unwrap_or(tail.len());
    }
    // At a buffer edge, yield through the last known embedded break.
    // This avoids rescanning a long quoted field once for every CR.
    memchr::memrchr2(b'\r', b'\n', &data[..from]).map(|i| i + 1)
}

/// Strip the final break only. Plain text and JSONL remain LF-based.
pub(crate) fn strip_terminator(line: &[u8]) -> &[u8] {
    line.strip_suffix(b"\r")
        .unwrap_or_else(|| source::strip_eol(line))
}

/// Index only the ends the request may access. Count all remaining
/// delimiters, even on a count-only miss, to preserve row-width checks.
fn plain<'a>(
    line: &'a [u8],
    sep: u8,
    plan: FieldPlan,
    fields: &'a mut Vec<Range<usize>>,
    offset: u64,
) -> Result<Cells<'a>> {
    let body = strip_terminator(line);
    let data = std::str::from_utf8(body)
        .map_err(|e| source::bad_text_at_byte(offset + e.valid_up_to() as u64))?;
    let mut pos = 0;
    let mut ends = memchr_iter(sep, body);
    for end in ends.by_ref().take(plan.front) {
        end_field(fields, pos, end)?;
        pos = end + 1;
    }
    let width = if fields.len() < plan.front {
        end_field(fields, pos, body.len())?;
        fields.len()
    } else {
        let mut end = body.len();
        for at in ends.by_ref().rev().take(plan.back) {
            end_field(fields, at + 1, end)?;
            end = at;
        }
        let width = fields.len() + 1 + ends.count();
        if width > 65_536 {
            return Err(Fault::limit("More than 65536 fields."));
        }
        width
    };
    Ok(Cells {
        data,
        fields,
        front: plan.front,
        width,
    })
}

impl Delimited {
    /// A single unquoted field can suggest a separator. Never reinterpret
    /// the input on that basis: the file may really have just one column.
    pub fn separator_hint(&self) -> Option<u8> {
        if self.fields.len() != 1 || self.line.contains(&b'"') {
            return None;
        }
        let mut candidates = b";|\t,".iter().copied().filter(|c| self.line.contains(c));
        let first = candidates.next()?;
        candidates.next().is_none().then_some(first)
    }

    /// The first line supplies a delimiter hint. Borrow later UTF-8 lines
    /// from Input. Only decoded or split lines require scratch storage.
    pub(crate) fn visit<T>(
        &mut self,
        input: &mut Input,
        sep: u8,
        plan: FieldPlan,
        consume: impl FnOnce(Cells<'_>) -> Result<T>,
    ) -> Result<Option<T>> {
        let start = input.position();
        let mut continuation = None;
        self.fields.clear();
        loop {
            let Some((line, offset)) = input.table_line(&mut self.line, continuation.is_some())?
            else {
                return if continuation.is_none() {
                    Ok(None)
                } else {
                    Err(invalid(start))
                };
            };
            if continuation.is_none() {
                if memchr(b'"', line).is_none() {
                    return consume(plain(line, sep, plan, &mut self.fields, offset)?).map(Some);
                }
                self.joined.clear();
            }
            let text = std::str::from_utf8(line)
                .map_err(|e| source::bad_text_at_byte(offset + e.valid_up_to() as u64))?;
            continuation = quoted_line(
                text,
                sep,
                start,
                continuation,
                &mut self.joined,
                &mut self.fields,
            )?;
            if input.position() - start > MAX_RECORD as u64 {
                return Err(source::record_limit(start));
            }
            if continuation.is_none() {
                return consume(Cells {
                    data: &self.joined,
                    fields: &self.fields,
                    width: self.fields.len(),
                    front: usize::MAX,
                })
                .map(Some);
            }
        }
    }
}

/// A closing quote must be followed by a delimiter or the end of the
/// physical line. Only an open quote can continue onto the next line.
fn quoted_line(
    text: &str,
    sep: u8,
    start: u64,
    continuation: Option<usize>,
    joined: &mut String,
    fields: &mut Vec<Range<usize>>,
) -> Result<Option<usize>> {
    let mut at = 0;
    let mut cell = continuation.unwrap_or(0);
    let mut quoted = continuation.is_some();
    let line = text.as_bytes();
    let end = strip_terminator(line).len();
    let body = &line[..end];
    while at < end {
        if quoted {
            let Some(next) = memchr(b'"', &body[at..]) else {
                break;
            };
            joined.push_str(&text[at..at + next]);
            at += next + 1;
            if body.get(at) == Some(&b'"') {
                joined.push('"');
                at += 1;
                continue;
            }
            quoted = false;
            if at == end {
                break;
            }
            if body[at] != sep {
                return Err(invalid(start));
            }
        } else if body[at] == b'"' {
            quoted = true;
            at += 1;
            continue;
        } else {
            let width = memchr2(sep, b'"', &body[at..]).unwrap_or(end - at);
            joined.push_str(&text[at..at + width]);
            at += width;
            if at == end {
                break;
            }
            if body[at] != sep {
                return Err(invalid(start));
            }
        }
        // Both paths end here only after a full field and its separator.
        if fields.len() == 65_535 {
            return Err(Fault::limit("More than 65536 fields."));
        }
        end_field(fields, cell, joined.len())?;
        cell = joined.len();
        at += 1;
    }
    if !quoted {
        end_field(fields, cell, joined.len())?;
        return Ok(None);
    }
    if end == text.len() {
        return Err(invalid(start));
    }
    // Append the rest of the quoted field and its physical terminator together.
    joined.push_str(&text[at..]);
    Ok(Some(cell))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{scope::Scope, source::Scan};
    use std::path::PathBuf;

    #[test]
    fn record_joins_track_both_halves_of_split_utf16_terminators() {
        use crate::encoding::Encoding;
        for enc in [Encoding::Utf16Le, Encoding::Utf16Be] {
            let (cr, lf) = enc.line_breaks();
            for a in 0..=cr.len() {
                for b in 0..=lf.len() {
                    let mut joins = RecordJoins::default();
                    joins.push(enc, &cr[..a], &cr[a..], false);
                    joins.push(enc, &lf[..b], &lf[b..], true);
                    assert!(joins.check(true).is_err());
                    assert!(joins.check(false).is_ok());
                    joins.push(enc, &cr[..a], &cr[a..], false);
                    joins.push(enc, &lf[..b], &lf[b..], false);
                    assert!(joins.check(false).is_err());
                }
            }
        }
    }

    #[test]
    fn sparse_columns_keep_original_positions_from_either_end() {
        let mut fields = vec![];
        for n in 1..=10 {
            let values = (0..n)
                .map(|i| {
                    if i % 3 == 0 {
                        String::new()
                    } else {
                        format!("字段 {i}")
                    }
                })
                .collect::<Vec<_>>();
            let text = values.join(";");
            for mask in 0..(1usize << n) {
                let mut need = (0..n)
                    .rev()
                    .filter(|i| mask & (1 << i) != 0)
                    .collect::<Vec<_>>();
                if let Some(i) = need.first().copied() {
                    need.push(i);
                }
                let plan = FieldPlan::new(n, &need, &[]);
                fields.clear();
                let cells = plain(text.as_bytes(), b';', plan, &mut fields, 0).unwrap();
                assert_eq!(cells.width(), n);
                for i in &need {
                    assert_eq!(cells.get(*i), values[*i]);
                }
            }
        }
        let plan = FieldPlan::new(128, &[127, 1], &[0, 127]);
        assert_eq!((plan.front, plan.back), (2, 1));
        fields.clear();
        let long = "x,".repeat(127) + "last";
        let row = plain(long.as_bytes(), b',', plan, &mut fields, 0).unwrap();
        assert_eq!(row.fields.len(), 3);
        assert_eq!(row.get(127), "last");
    }

    #[test]
    fn projecting_a_prefix_still_checks_the_complete_record() {
        let tmp = tempfile::tempdir_in(
            std::env::var_os("TEST_TMPDIR")
                .map(PathBuf::from)
                .unwrap_or_else(std::env::temp_dir),
        )
        .unwrap();
        let path = tmp.path().join("t.csv");
        let scope = Scope::open(tmp.path(), false, None).unwrap();
        let mut reader = Delimited::default();
        std::fs::write(&path, b"a,b,c,d\n1,2,3,\n2,\"x,\ny\",3,4\n3,4,\xff,6\n").unwrap();
        let mut input = Input::open(&scope, "t.csv", Scan::new(None), None).unwrap();
        for n in [usize::MAX, 1, 0] {
            reader
                .visit(&mut input, b',', FieldPlan { front: n, back: 0 }, |row| {
                    assert_eq!(row.width(), 4);
                    if n == 1 {
                        assert_eq!(row.fields.len(), 1);
                        assert_eq!(row.get(0), "1");
                    }
                    Ok(())
                })
                .unwrap()
                .unwrap();
        }
        assert!(reader
            .visit(&mut input, b',', FieldPlan::WIDTH, |_| Ok(()))
            .is_err());
        drop(input);
        std::fs::write(&path, vec![b','; 65_536]).unwrap();
        let mut input = Input::open(&scope, "t.csv", Scan::new(None), None).unwrap();
        assert!(reader
            .visit(&mut input, b',', FieldPlan::WIDTH, |_| Ok(()))
            .is_err());
    }

    #[test]
    fn plain_rows_borrow_the_buffer_and_quoted_rows_keep_original_bytes() {
        let tmp = tempfile::tempdir_in(
            std::env::var_os("TEST_TMPDIR")
                .map(PathBuf::from)
                .unwrap_or_else(std::env::temp_dir),
        )
        .unwrap();
        let raw = b"k,v\r\n1,abc\r\n2,\"x,\ny\"\r\n3,final";
        std::fs::write(tmp.path().join("t.csv"), raw).unwrap();
        let scope = Scope::open(tmp.path(), false, None).unwrap();
        let mut input = Input::open(&scope, "t.csv", Scan::new(None), None).unwrap();
        let mut reader = Delimited::default();
        assert_eq!(
            reader
                .visit(&mut input, b',', FieldPlan::ALL, |r| Ok(r.width()))
                .unwrap()
                .unwrap(),
            2
        );
        reader.line = Vec::new();
        for (idx, (body, encoded)) in [
            ("abc", b"1,abc\r\n".as_slice()),
            ("x,\ny", b"2,\"x,\ny\"\r\n"),
            ("final", b"3,final"),
        ]
        .into_iter()
        .enumerate()
        {
            let (seen, first, last) = input
                .capture_record(|input| {
                    reader.visit(input, b',', FieldPlan::ALL, |cells| {
                        assert_eq!(cells.width(), 2);
                        assert_eq!(cells.get(1), body);
                        Ok(true)
                    })
                })
                .unwrap();
            assert_eq!(seen, Some(true));
            assert_eq!([first, last].concat(), encoded);
            if idx == 0 {
                assert_eq!(reader.line.capacity(), 0);
            }
        }
        assert_eq!(input.position(), raw.len() as u64);
    }
}
