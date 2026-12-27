//! A span set is meaningful only for one version of one local file. No
//! constructor accepts offsets from the wire. Coalesce neighbours, never gaps.
use crate::{
    contract::{Op, Request, Span},
    delimited::{Dialect, RecordJoins},
    encoding::Encoding,
    error::{Fault, Result},
    line_scan::LineScan,
    query::{Record, Records},
    scope::Scope,
    source::{self, Input, Scan},
};
use memchr::memmem::Finder;
use serde_json::{json, Value};

// A seek per small hit is expensive. In a 64 MiB warm scan, jumping
// across 16 KiB gaps saved reads and time, while 4 KiB gaps favoured
// sequential reads. This only affects prefetch, never selected bytes.
const SEEK_GAP: u64 = 16 * 1024;

/// Facts lost when a span no longer carries its original BOM, header or
/// filename. The plan reuses these only after checking the output version.
/// Standalone exports report the same settings for a later process.
#[derive(Clone, Copy, Default)]
pub(crate) struct Reopen {
    // A marker at an interior source offset is data, even at byte zero of a copy.
    pub starts_in_data: bool,
    first_row_marker: bool,
    encoding: Option<Encoding>,
    records: Option<&'static str>,
    table: Option<Dialect>,
}

impl Reopen {
    pub fn for_text(encoding: Option<Encoding>) -> Self {
        Self {
            encoding,
            ..Self::default()
        }
    }

    pub fn for_records(req: &Request, kind: &'static str) -> Self {
        let mut table = Dialect::for_format(kind, req);
        // Direct exports omit the header unless requested. A record edit keeps it.
        if let Some(t) = &mut table {
            if req.op == Op::Write {
                t.header = req.args.contains_key("include_header");
            }
        }
        Self {
            starts_in_data: false,
            first_row_marker: false,
            encoding: req.encoding,
            records: Some(kind),
            table,
        }
    }

    pub fn apply(self, req: &mut Request, explicit_header: bool) {
        if req.s("bytes").is_some() {
            return;
        }
        req.encoding = req.encoding.or(self.encoding);
        let Some(format) = self.records else {
            return;
        };
        if req.op != Op::Query && req.s("rows").is_none()
            || req.s("as").is_some_and(|v| v != format)
        {
            return;
        }
        req.args.insert("as".into(), format.into());
        if let Some(table) = self.table {
            req.args
                .entry("delimiter")
                .or_insert_with(|| char::from(table.sep).to_string().into());
            if !explicit_header && !table.header {
                req.args.insert("no_header".into(), true.into());
            }
        }
    }
    /// Describe the output dialect even when the bytes cannot identify it.
    pub fn describe_export(
        mut self,
        encoding: Encoding,
        starts_in_data: bool,
        head: &[u8],
        tail: &[u8],
        receipt: &mut Value,
    ) {
        if self.table.is_none() {
            if self.records.is_none()
                && starts_in_data
                && crate::delimited::starts_with_marker(head, tail)
            {
                receipt["bom_as_data"] = true.into();
            }
            return;
        }
        self.encoding = Some(encoding);
        self.starts_in_data = starts_in_data;
        self.first_row_marker = starts_in_data && crate::delimited::starts_with_marker(head, tail);
        self.describe(receipt);
    }

    pub fn describe(self, receipt: &mut Value) {
        if let Some(enc) = self.encoding.filter(|e| *e != Encoding::Utf8) {
            receipt["encoding"] = enc.name().into();
        }
        if let Some(table) = self.table {
            table.describe(receipt);
            receipt["format"] = self.records.into();
        }
        if self.starts_in_data && self.first_row_marker && !self.table.is_some_and(|t| t.header) {
            receipt["bom_as_data"] = true.into();
        }
    }
}

pub(crate) struct SpanSet {
    reopen: Reopen,
    joins: RecordJoins,
    pub source: String,
    pub version: String,
    changed: Option<(i64, i64)>,
    pub count: u64,
    header: u64,
    literal_header_marker: bool,
    bytes: u64,
    ranges: Vec<Span>,
    copy: Option<Box<[u8]>>,
}

// Cache small copies for later consumers. If the selection outgrows that
// allowance, forward the prefix and all subsequent bytes to adjacent writes.
// The offsets are always retained for independent verification.
type Forward<'a> = &'a mut dyn FnMut(&[u8], usize) -> bool;

struct Capture<'a> {
    limit: usize,
    saved: Option<Vec<u8>>,
    forward: Option<Forward<'a>>,
    header: usize,
}

impl Capture<'_> {
    fn active(&self) -> bool {
        self.saved.is_some() || self.forward.is_some()
    }
    fn append(&mut self, head: &[u8], tail: &[u8]) {
        if let Some(buf) = &mut self.saved {
            let needed = buf.len() + head.len() + tail.len();
            if needed <= self.limit {
                // A large source need not yield a large selection. Keep the
                // growth geometric, without rounding above the shared budget.
                if needed > buf.capacity() {
                    let next = needed.max(4096).max(buf.capacity() * 2).min(self.limit);
                    buf.reserve_exact(next - buf.len());
                }
                buf.extend_from_slice(head);
                buf.extend_from_slice(tail);
                return;
            }
        }
        let saved = self.saved.take();
        if let Some(send) = &mut self.forward {
            for data in [saved.as_deref().unwrap_or_default(), head, tail] {
                if !data.is_empty() {
                    let header = self.header.min(data.len());
                    self.header -= header;
                    if !send(data, header) {
                        self.forward = None;
                        break;
                    }
                }
            }
        }
    }
}

impl SpanSet {
    pub fn select(
        req: &Request,
        input: &mut Input,
        mut slots: Option<&mut usize>,
        copy_left: Option<&mut usize>,
        forward: Option<Forward<'_>>,
    ) -> Result<Self> {
        let mut set = Self {
            reopen: Reopen::default(),
            joins: RecordJoins::default(),
            source: req.resource().to_owned(),
            version: input.version.clone().ok_or_else(Fault::denied)?,
            changed: if slots.is_some() {
                input.file().and_then(crate::scope::change_time)
            } else {
                None
            },
            count: 0,
            header: 0,
            literal_header_marker: false,
            bytes: 0,
            ranges: Vec::new(),
            copy: None,
        };
        let selection = req.selection()?;
        let window = selection.map_or(Span::ALL, |(_, span)| span);
        if matches!(selection, Some(("bytes", _))) {
            if window.end > input.len.ok_or_else(Fault::denied)? {
                return Err(short());
            }
            set.push(window, &mut slots)?;
            return Ok(set);
        }

        let limit = copy_left
            .as_deref()
            .copied()
            .unwrap_or(0)
            .min(input.len.unwrap_or(0).min(usize::MAX as u64) as usize);
        let mut copy = Capture {
            limit,
            saved: (limit > 0).then(Vec::new),
            forward,
            header: 0,
        };
        let kind = if req.s("path").is_some() {
            Some("json")
        } else if req.op == Op::Query || req.s("rows").is_some() {
            Some(input.format(req.logical_name(), req)?)
        } else {
            None
        };
        set.reopen.records = kind;
        set.reopen.starts_in_data = input.starts_in_data;
        if kind == Some("json") {
            set.document(req, input, &mut slots, &mut copy)?;
            return Ok(set.retain(copy_left, copy.saved));
        }
        // The record parser validates an entire logical row (including
        // quoted newlines). count=true disables projection of matched values.
        let enc = input.encoding()?;
        let mut rows = if let Some(kind) = kind {
            set.reopen.table = Dialect::for_format(kind, req);
            // Headerless tables peek and replay row one internally.
            let rows = if copy_left.is_some() && set.reopen.table.is_some_and(|d| d.header) {
                let (rows, head, tail) = input.capture_record(|r| Records::new(r, kind, req))?;
                set.literal_header_marker =
                    set.reopen.starts_in_data && crate::delimited::starts_with_marker(head, tail);
                set.joins.push(enc, head, tail, false);
                copy.header = head.len() + tail.len();
                copy.append(head, tail);
                rows
            } else {
                Records::new(input, kind, req)?
            };
            set.header = input.position();
            Some(rows)
        } else {
            None
        };
        set.reopen.encoding = Some(enc);
        let contains = req.s("contains");
        let mut lines = LineScan::new(enc, contains, None);
        let needle = contains.map(|s| Finder::new(s.as_bytes()));
        let mut line = Vec::new();
        let mut index = 0;
        if selection.is_none() {
            let count_only = slots.is_none() && !copy.active();
            let mut hit = |start: u64, data: &[u8], _: u64, n: u64| {
                if set.count == 0 && kind.is_none() {
                    set.reopen.first_row_marker = Encoding::marker(data).is_some();
                }
                set.push(
                    Span {
                        start,
                        end: start + data.len() as u64,
                    },
                    &mut slots,
                )?;
                set.count += n - 1;
                if copy.active() {
                    copy.append(data, &[]);
                }
                Ok(())
            };
            if let Some(rows) = rows.as_mut() {
                index = if count_only {
                    rows.jsonl_count(input, &mut set.count)?
                } else {
                    rows.jsonl_prefix(input, hit)?
                };
            } else if req.op == Op::Search {
                index = if count_only {
                    lines.count_prefix(input, None, &mut set.count)?
                } else {
                    lines.matching_prefix(input, None, &mut hit)?
                };
            }
        }
        // An uncached copy may be replayed much later. Remember the first
        // selected record's prefix while we still have its original bytes.
        let exporting_table = copy_left.is_some() && set.reopen.table.is_some();
        // Keep checking even if the copy cache fills or forwarding stops.
        let single_column = exporting_table
            && rows
                .as_ref()
                .and_then(Records::header)
                .is_some_and(|h| h.len() == 1);
        while index < window.end {
            if rows.is_none() && (index < window.start || needle.is_some()) {
                index = lines.skip(input, index, window, None)?;
                if index == window.end {
                    break;
                }
            }
            let start = input.position();
            index += 1;
            let mut read = |input: &mut Input| -> Result<Record> {
                if let Some(rows) = &mut rows {
                    return rows.next(input, index, index > window.start, None);
                }
                let Some(view) = input.line_view(&mut line)? else {
                    return Ok(Record::End);
                };
                let text = source::strip_eol(view);
                source::text(text, index)?;
                if index <= window.start || needle.as_ref().is_some_and(|n| n.find(text).is_none())
                {
                    return Ok(Record::Skip);
                }
                Ok(Record::Item(Value::Null))
            };
            let first_row =
                set.count == 0 && (exporting_table || (kind.is_none() && copy_left.is_some()));
            let event = if copy.active() || first_row || single_column {
                let (event, head, tail) = input.capture_record(read)?;
                if matches!(event, Record::Item(_)) {
                    if single_column {
                        set.joins.push(enc, head, tail, first_row);
                    }
                    if first_row {
                        set.reopen.first_row_marker =
                            crate::delimited::starts_with_marker(head, tail);
                    }
                    copy.append(head, tail);
                }
                event
            } else {
                read(input)?
            };
            match event {
                Record::End => {
                    index -= 1;
                    break;
                }
                Record::Skip => continue,
                Record::Item(_) => {}
            }
            set.push(
                Span {
                    start,
                    end: input.position(),
                },
                &mut slots,
            )?;
        }
        if let Some(rows) = rows {
            rows.finish()?;
        }
        if selection.is_some() && index < window.end {
            return Err(short());
        }
        Ok(set.retain(copy_left, copy.saved))
    }

    fn retain(mut self, copy_left: Option<&mut usize>, saved: Option<Vec<u8>>) -> Self {
        if let (Some(remaining), Some(bytes)) = (copy_left, saved) {
            debug_assert_eq!(bytes.len() as u64, self.header + self.bytes);
            *remaining -= bytes.len();
            self.copy = Some(bytes.into_boxed_slice());
        }
        self
    }

    // A JSON document has no record terminators to concatenate. Preserve
    // exactly one original node, or count arbitrary object matches.
    fn document(
        &mut self,
        req: &Request,
        input: &mut Input,
        slots: &mut Option<&mut usize>,
        copy: &mut Capture<'_>,
    ) -> Result<()> {
        if req.s("rows").is_some() {
            return Err(req.json_rows_error());
        }
        let doc = crate::query::document::Document::read(input)?;
        self.reopen.encoding = input.known_encoding();
        if let Some(path) = req.s("path") {
            let (start, raw) = doc.raw_node(path, req)?;
            self.push(
                Span {
                    start: start as u64,
                    end: (start + raw.len()) as u64,
                },
                slots,
            )?;
            copy.append(raw, &[]);
            return Ok(());
        }
        let mut rows = doc.rows(input, req)?;
        let one = || {
            Fault::new(
                "MATCH_COUNT",
                "A JSON array reference needs one match. Count matches or read the array by path.",
                4,
            )
        };
        let mut selected = None;
        while let Some(hit) = rows.next(Span::ALL)? {
            if slots.is_some() && selected.replace(hit.raw).is_some() {
                return Err(one());
            }
            self.push(
                Span {
                    start: hit.start,
                    end: hit.end,
                },
                slots,
            )?;
        }
        rows.finish()?;
        if slots.is_some() {
            copy.append(selected.ok_or_else(one)?, &[]);
        }
        Ok(())
    }

    pub fn release_copy(&mut self) -> usize {
        self.copy.take().map_or(0, |buf| buf.len())
    }

    pub fn buffered_copy(&self, header: Option<bool>) -> Option<&[u8]> {
        let bytes = self.copy.as_deref()?;
        Some(if header == Some(false) {
            &bytes[self.header as usize..]
        } else {
            bytes
        })
    }

    fn push(&mut self, span: Span, slots: &mut Option<&mut usize>) -> Result<()> {
        self.count += 1;
        self.bytes += span.end - span.start;
        if let Some(left) = slots {
            if let Some(last) = self.ranges.last_mut().filter(|prev| prev.end == span.start) {
                last.end = span.end;
                return Ok(());
            }
            **left = left.checked_sub(1).ok_or_else(|| {
                Fault::limit(
                "Too many disjoint ranges. Narrow the selection or use a streaming filtered write."
            )
            })?;
            self.ranges.push(span);
        }
        Ok(())
    }

    /// Compare original data positions, independent of the unit that selected
    /// them. A quoted CSV record can occupy several lines. A separately copied
    /// header is not a selected record, and two empty sets prove no citation.
    pub(crate) fn require_same_ranges(&self, previous: &Self) -> Result<()> {
        if self.version != previous.version || self.changed != previous.changed {
            return Err(Fault::conflict());
        }
        if self.bytes == 0 || self.ranges.is_empty() || self.ranges != previous.ranges {
            return Err(Fault::new(
                "RANGE_MISMATCH",
                "Expected the same nonempty source ranges. Recheck the citation.",
                4,
            ));
        }
        Ok(())
    }

    pub fn summary(&self, retained: bool) -> Value {
        let mut out = json!({"count":self.count,"exact":true,"version":self.version});
        if retained {
            out["ranges"] = self.ranges.len().into();
            out["bytes"] = self.bytes.into();
            if self.header != 0 {
                out["header_bytes"] = self.header.into();
            }
        }
        out
    }

    pub fn reopen(&self, header: Option<bool>) -> Reopen {
        let mut layout = self.reopen;
        if layout.encoding.is_some() && (self.header == 0 || header == Some(false)) {
            layout.starts_in_data |= self.ranges.first().is_some_and(|s| s.start != 0);
        }
        if let Some(table) = layout.table.as_mut() {
            table.header &= header != Some(false);
        }
        layout
    }

    pub fn export_size(&self, header: Option<bool>) -> Result<u64> {
        // Only headerless tables can be reopened with bom_as_data. Refuse
        // just the writer that would publish a different column name.
        if header != Some(false) && self.literal_header_marker {
            return Err(Fault::data(
                "A literal BOM at the start of this header would be misread on reopen. Use include_header:false to export the data rows.",
            ));
        }
        self.joins.check(header != Some(false))?;
        self.size(header)
    }

    pub fn size(&self, header: Option<bool>) -> Result<u64> {
        if self.bytes == 0 {
            return Err(Fault::new(
                "MATCH_COUNT",
                "No selected records. No file created.",
                4,
            ));
        }
        if header == Some(true) && self.header == 0 {
            return Err(Fault::arg("This reference has no table header."));
        }
        Ok(self.bytes
            + if header == Some(false) {
                0
            } else {
                self.header
            })
    }

    /// Open a fresh handle under the same grant and compare its stamp before
    /// spending any more scan budget. The caller verifies again at publication.
    pub fn open(&self, scope: &Scope, scan: Scan) -> Result<Input> {
        let input = Input::open(scope, &self.source, scan, None).map_err(|err| {
            if err.code == "NOT_FOUND" {
                Fault::conflict()
            } else {
                err
            }
        })?;
        self.check(&input)?;
        Ok(input)
    }

    fn check(&self, input: &Input) -> Result<()> {
        if input.version.as_ref() != Some(&self.version)
            || self.changed.is_some()
                && self.changed != input.file().and_then(crate::scope::change_time)
        {
            return Err(Fault::conflict());
        }
        Ok(())
    }

    /// Recheck both the path and the source behind a buffered or staged
    /// export. A restored mtime must not silently revive stale evidence.
    pub fn verify(&self, input: &Input, scope: &Scope) -> Result<()> {
        input.verify(scope)?;
        self.check(input)
    }

    /// Independent comparisons always read the original ranges.
    /// Limit read-ahead to the end of the last selected interval.
    pub fn visit(
        &self,
        input: &mut Input,
        header: Option<bool>,
        allowance: u64,
        mut consume: impl FnMut(&[u8]) -> Result<bool>,
    ) -> Result<bool> {
        let prefix = (self.header > 0 && header != Some(false)).then_some(Span {
            start: 0,
            end: self.header,
        });
        let mut spans = prefix.into_iter().chain(self.ranges.iter().copied());
        let mut extra = allowance.saturating_sub(self.size(header)?);
        let mut until = 0;
        while let Some(span) = spans.next() {
            input.seek(span.start)?;
            while input.position() < span.end {
                let pos = input.position();
                // Look ahead at most one block. Pay for gaps only when we
                // can still read every selected byte and its comparison peer.
                if pos >= until {
                    let end = pos.saturating_add(source::BLOCK as u64);
                    until = span.end.min(end);
                    if until < end && extra > 0 {
                        for next in spans.clone() {
                            let gap = next.start - until;
                            if gap >= SEEK_GAP || gap > extra || next.start >= end {
                                break;
                            }
                            extra -= gap;
                            until = next.end.min(end);
                            if until == end {
                                break;
                            }
                        }
                    }
                }
                let buf = input.fill_up_to(until - pos)?;
                if buf.is_empty() {
                    return Err(Fault::conflict());
                }
                let n = (span.end - pos).min(buf.len() as u64) as usize;
                if !consume(&buf[..n])? {
                    return Ok(false);
                }
                input.advance(n);
            }
        }
        Ok(true)
    }
}

fn short() -> Fault {
    Fault::data("The requested range is incomplete.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sparse_selection_allocates_by_payload_and_forwards_the_prefix_once() {
        let mut forwarded = Vec::new();
        let mut send = |part: &[u8], header: usize| {
            forwarded.extend_from_slice(&part[header..]);
            true
        };
        let limit = 1024 * 1024 - 777;
        let mut capture = Capture {
            limit,
            saved: Some(Vec::new()),
            forward: Some(&mut send),
            header: 3,
        };
        capture.append(b"h,", b"i");
        capture.append(b"yes", b"\n");
        assert!(capture.saved.as_ref().unwrap().capacity() <= 8192);
        for _ in 0..(limit - 7) / 4096 {
            capture.append(&[b'f'; 4096], b"");
            assert!(capture.saved.as_ref().unwrap().capacity() <= limit);
        }
        let room = limit - capture.saved.as_ref().unwrap().len();
        capture.append(&vec![b'f'; room], b"");
        assert_eq!(capture.saved.as_ref().unwrap().len(), limit);
        capture.append(b"x", b"y");
        capture.append(b"z", b"");
        assert!(capture.saved.is_none());
        assert_eq!(&forwarded[..4], b"yes\n");
        assert!(forwarded[4..limit - 3].iter().all(|&c| c == b'f'));
        assert_eq!(&forwarded[limit - 3..], b"xyz");
    }

    #[test]
    fn restored_mtime_does_not_revive_a_buffered_selection() {
        use std::fs;
        let tmp = tempfile::tempdir_in(
            std::env::var_os("TEST_TMPDIR")
                .map(std::path::PathBuf::from)
                .unwrap_or_else(std::env::temp_dir),
        )
        .unwrap();
        let scope = Scope::open(tmp.path(), false, None).unwrap();
        let file = tmp.path().join("event.log");
        fs::write(&file, b"OK\nERR one\n").unwrap();
        let before = fs::metadata(&file).unwrap().modified().unwrap();
        let args = json!({"resource":"event.log","contains":"ERR","count":true});
        let req = Request::parse(Op::Search, args.as_object().unwrap().clone(), false).unwrap();
        let mut input = Input::open(&scope, "event.log", Scan::new(None), None).unwrap();
        let changed = input.file().and_then(crate::scope::change_time);
        let mut slots = 1;
        let mut space = 1024;
        let set =
            SpanSet::select(&req, &mut input, Some(&mut slots), Some(&mut space), None).unwrap();
        assert_eq!(set.buffered_copy(None), Some(&b"ERR one\n"[..]));
        assert!(set.open(&scope, Scan::new(None)).is_ok());
        drop(input);

        std::thread::sleep(std::time::Duration::from_millis(25));
        fs::write(&file, b"OK\nERR two\n").unwrap();
        fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(before)
            .unwrap();
        let reopened = Input::open(&scope, "event.log", Scan::new(None), None).unwrap();
        if changed.is_some() && changed != reopened.file().and_then(crate::scope::change_time) {
            let err = set
                .open(&scope, Scan::new(None))
                .err()
                .expect("old evidence must be rejected");
            assert_eq!(err.code, "VERSION_CONFLICT");
        }
    }

    #[test]
    fn proof_groups_nearby_intervals_but_skips_the_gap_between_groups() {
        let tmp = tempfile::tempdir_in(
            std::env::var_os("TEST_TMPDIR")
                .map(std::path::PathBuf::from)
                .unwrap_or_else(std::env::temp_dir),
        )
        .unwrap();
        let scope = Scope::open(tmp.path(), false, None).unwrap();
        let mut raw = vec![b'.'; 33000];
        let bounds = [(0, 10), (16, 32), (32768, 32778), (32784, 32800)];
        let mut set = SpanSet {
            source: "data".into(),
            version: String::new(),
            changed: None,
            reopen: Reopen::default(),
            joins: RecordJoins::default(),
            header: 0,
            literal_header_marker: false,
            count: 0,
            bytes: 0,
            ranges: vec![],
            copy: None,
        };
        let mut slots = 4;
        for (start, end) in bounds {
            raw[start as usize..end as usize].fill(b'A');
            set.push(Span { start, end }, &mut Some(&mut slots))
                .unwrap();
        }
        std::fs::write(tmp.path().join("data"), &raw).unwrap();
        for (allowance, charged) in [(33000, 64), (52, 52)] {
            let scan = Scan::new(Some(allowance));
            let mut input = Input::open(&scope, "data", scan.clone(), None).unwrap();
            let mut bytes = Vec::new();
            assert!(set
                .visit(&mut input, None, allowance, |s| {
                    bytes.extend_from_slice(s);
                    Ok(true)
                })
                .unwrap());
            assert_eq!(bytes, [b'A'; 52]);
            assert_eq!(allowance - scan.remaining(), charged);
        }
    }
}
