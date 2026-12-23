//! Bounded sequential data, range seeking and source version checks.
use crate::{
    contract::{Op, Request},
    encoding::Encoding,
    error::{Fault, Result},
    scope::{self, Scope},
};
use std::{
    cell::Cell,
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    rc::Rc,
};

pub const BLOCK: usize = 64 * 1024;
const SCAN_BLOCK: usize = 4 * BLOCK;
pub const MAX_RECORD: usize = 8 * 1024 * 1024;
pub const MAX_DOCUMENT: usize = 32 * 1024 * 1024;

#[derive(Clone)]
pub struct Scan(Rc<Cell<u64>>);
impl Scan {
    pub fn new(limit: Option<u64>) -> Self {
        Self(Rc::new(Cell::new(limit.unwrap_or(u64::MAX))))
    }
}

enum Handle {
    File(File),
    Pipe(io::Stdin),
}
pub struct Input {
    handle: Handle,
    path: Option<PathBuf>,
    member: Option<String>,
    stamp: Option<scope::Stamp>,
    pub version: Option<String>,
    pub len: Option<u64>,
    scan: Scan,
    data: Vec<u8>,
    raw_start: Option<usize>,
    raw_prefix: Vec<u8>,
    pos: u64,
    start: usize,
    end: usize,
    eof: bool,
    encoding: Option<Encoding>,
    hint: Option<Encoding>,
}

/// A resolved name is used only within one request, for both view selection
/// and opening the handle. Opening still checks the final path and type.
pub struct Resource<'a> {
    scope: &'a Scope,
    path: Option<PathBuf>,
    is_directory: bool,
}

impl<'a> Resource<'a> {
    pub fn resolve(scope: &'a Scope, name: &str) -> Result<Self> {
        let (path, is_directory) = if name == "-" {
            if scope.mcp {
                return Err(Fault::denied());
            }
            (None, false)
        } else {
            let (path, dir) = scope.resolve_input(name)?;
            (Some(path), dir)
        };
        Ok(Self {
            scope,
            path,
            is_directory,
        })
    }

    pub fn directory(&self) -> Option<&Path> {
        self.path.as_deref().filter(|_| self.is_directory)
    }

    pub fn open(self, scan: Scan, hint: Option<Encoding>) -> Result<Input> {
        self.buffered(scan, hint, BLOCK)
    }
    pub fn buffered(self, scan: Scan, hint: Option<Encoding>, capacity: usize) -> Result<Input> {
        let (handle, path, stamp) = if let Some(p) = self.path {
            let (f, stamp) = self.scope.open_stamped(&p)?;
            (Handle::File(f), Some(p), Some(stamp))
        } else {
            (Handle::Pipe(io::stdin()), None, None)
        };
        let version = stamp.as_ref().map(scope::Stamp::version);
        let len = stamp.as_ref().map(|s| s.len);
        Ok(Input {
            handle,
            path,
            member: None,
            stamp,
            version,
            len,
            scan,
            data: vec![0; len.unwrap_or(capacity as u64).min(capacity as u64) as usize],
            raw_start: None,
            raw_prefix: Vec::new(),
            pos: 0,
            start: 0,
            end: 0,
            eof: false,
            encoding: None,
            hint,
        })
    }
}
impl Input {
    pub fn open(scope: &Scope, name: &str, scan: Scan, hint: Option<Encoding>) -> Result<Self> {
        Resource::resolve(scope, name)?.open(scan, hint)
    }
    pub fn position(&self) -> u64 {
        self.pos
    }
    /// A selected member is a bounded, seekable in-memory source. Retain the
    /// original file handle for the final stamp check, never for logical I/O.
    pub fn select_member(&mut self, name: &str, bytes: Vec<u8>) {
        debug_assert!(self.path.is_some() && self.member.is_none());
        self.member = Some(name.to_owned());
        self.len = Some(bytes.len() as u64);
        // A page belongs to this member of this particular archive. Two
        // identical files can have different roles in a package.
        self.version = self
            .version
            .as_deref()
            .map(|outer| scope::member_tag(outer, name, &bytes));
        self.data = bytes;
        self.pos = 0;
        self.start = 0;
        self.end = self.data.len();
        self.eof = true;
        self.encoding = None;
    }

    pub fn member_bytes(&self) -> Option<&[u8]> {
        self.member.as_ref().map(|_| self.data.as_slice())
    }
    pub fn file(&self) -> Option<&File> {
        if self.member.is_some() {
            return None;
        }
        if let Handle::File(f) = &self.handle {
            Some(f)
        } else {
            None
        }
    }
    pub fn is_pipe(&self) -> bool {
        self.len.is_none()
    }
    /// Independent positions for read-ahead. Only the same in-scope file
    /// version is usable. Failure merely disables speculative reads.
    pub fn reopen(&self, scope: &Scope) -> Option<File> {
        if self.member.is_some() {
            return None;
        }
        let file = scope.open_file(self.path.as_ref()?).ok()?;
        (scope::version(&file).ok()? == *self.version.as_ref()?).then_some(file)
    }
    pub fn finished(&self) -> bool {
        self.eof && self.start == self.end || self.len.is_some_and(|n| n <= self.pos)
    }
    pub fn verify(&self, scope: &Scope) -> Result<()> {
        if let (Handle::File(f), Some(p), Some(stamp)) = (&self.handle, &self.path, &self.stamp) {
            if !stamp.matches(f)? || !scope.open_stamped(p).is_ok_and(|(_, now)| now == *stamp) {
                return Err(Fault::conflict());
            }
        }
        Ok(())
    }
    pub fn seek(&mut self, to: u64) -> Result<()> {
        if self.len.is_some_and(|n| to > n) {
            return Err(Fault::stale());
        }
        if self.member.is_some() {
            self.pos = to;
            self.start = to as usize;
            return Ok(());
        }
        if (self.pos..=self.pos + (self.end - self.start) as u64).contains(&to) {
            self.advance((to - self.pos) as usize);
            return Ok(());
        }
        if let Handle::File(f) = &mut self.handle {
            f.seek(SeekFrom::Start(to))?;
            self.pos = to;
            self.start = 0;
            self.end = 0;
            self.eof = false;
        } else {
            if to < self.pos {
                return Err(Fault::unsupported("Cannot rewind a stream."));
            }
            while self.pos < to {
                let n = self
                    .fill()?
                    .len()
                    .min((to - self.pos).min(BLOCK as u64) as usize);
                if n == 0 {
                    break;
                }
                self.advance(n);
            }
        }
        Ok(())
    }
    pub fn fill(&mut self) -> Result<&[u8]> {
        if self.start == self.end && !self.finished() {
            self.load(0, self.data.len())?;
        }
        Ok(&self.data[self.start..self.end])
    }
    /// Both files share one scan allowance. Only prefetch within the requested
    /// block and keep enough bytes for the other file until one side ends.
    pub fn comparison<'a>(
        &'a mut self,
        other: &'a mut Self,
        block: usize,
    ) -> Result<(&'a [u8], &'a [u8])> {
        if self.start == self.end && other.start == other.end {
            let both = !self.finished() && !other.finished();
            let allowance = self.scan.0.get() / if both { 2 } else { 1 };
            let cap = allowance.min(block as u64) as usize;
            self.load_file_block(cap)?;
            other.load_file_block(cap)?;
        }
        Ok((
            &self.data[self.start..self.end],
            &other.data[other.start..other.end],
        ))
    }

    fn load_file_block(&mut self, cap: usize) -> Result<()> {
        let remaining = self.len.expect("diff requires files") - self.pos;
        if remaining == 0 {
            return Ok(());
        }
        if cap == 0 {
            return Err(Fault::scan());
        }
        let target = remaining.min(cap as u64) as usize;
        let mut prefix = 0;
        // A short filesystem read must not create a new difference boundary.
        while prefix < target {
            self.load(prefix, target)?;
            prefix = self.end;
        }
        Ok(())
    }

    /// Grow only once a sequential line scan has gone past its first block.
    /// Probes, short reads, streams and tight scan caps keep the small buffer.
    pub fn scan_block(&mut self) -> Result<&[u8]> {
        if self.data.len() == BLOCK
            && self.pos >= BLOCK as u64
            && self.len.is_some_and(|n| n - self.pos >= SCAN_BLOCK as u64)
            && self.scan.0.get() >= SCAN_BLOCK as u64
        {
            self.data.resize(SCAN_BLOCK, 0);
        }
        self.fill()
    }
    /// Preserve the bytes consumed by one sequential record read. Most rows
    /// borrow their original bytes from the read buffer. Only a row crossing
    /// a refill needs scratch space. No seeking, second pass or re-encoding.
    pub fn capture_record<T>(
        &mut self,
        read: impl FnOnce(&mut Self) -> Result<T>,
    ) -> Result<(T, &[u8], &[u8])> {
        self.raw_prefix.clear();
        self.raw_start = Some(self.start);
        let result = read(self);
        let from = self.raw_start.take().expect("active record");
        let value = result?;
        Ok((value, &self.raw_prefix, &self.data[from..self.start]))
    }

    /// Determine the width of an unnamed table without consuming row one.
    /// Restore the buffered prefix, including the BOM, even on non-seekable
    /// input. A record crossing a refill is the only case that needs a copy.
    /// Replaying buffered bytes must not charge the scan allowance twice.
    pub fn peek_first_record<T>(&mut self, read: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        debug_assert_eq!(self.pos, 0);
        debug_assert_eq!(self.start, 0);
        debug_assert!(self.raw_start.is_none());
        let (value, _, _) = self.capture_record(read)?;
        if !self.raw_prefix.is_empty() {
            self.raw_prefix.extend_from_slice(&self.data[..self.end]);
            self.data = std::mem::take(&mut self.raw_prefix);
            self.end = self.data.len();
        }
        self.start = 0;
        self.pos = 0;
        Ok(value)
    }

    fn load(&mut self, prefix: usize, limit: usize) -> Result<()> {
        let remaining = self.scan.0.get();
        if remaining == 0 {
            return Err(Fault::scan());
        }
        if prefix == 0 {
            if let Some(from) = &mut self.raw_start {
                let consumed = &self.data[*from..self.start];
                if self.raw_prefix.len() + consumed.len() > MAX_RECORD {
                    return Err(Fault::limit("Logical record exceeds 8 MiB."));
                }
                self.raw_prefix.extend_from_slice(consumed);
                *from = 0;
            }
        }
        let max = remaining
            .min((limit - prefix) as u64)
            .min(self.len.unwrap_or(u64::MAX) - self.pos - prefix as u64)
            as usize;
        let n = loop {
            let buf = &mut self.data[prefix..prefix + max];
            let r = match &mut self.handle {
                Handle::File(f) => f.read(buf),
                Handle::Pipe(s) => s.read(buf),
            };
            match r {
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                _ => break r?,
            }
        };
        if n == 0 && self.len.is_some() {
            return Err(Fault::conflict());
        }
        self.start = 0;
        self.end = prefix + n;
        self.eof = n == 0;
        self.scan.0.set(remaining - n as u64);
        Ok(())
    }
    pub fn known_encoding(&self) -> Option<Encoding> {
        self.encoding
    }
    pub fn encoding(&mut self) -> Result<Encoding> {
        if let Some(enc) = self.encoding {
            return Ok(enc);
        }
        if self.pos != 0 {
            return Err(Fault::stale());
        }
        self.fill()?;
        // A producer may split a marker across multiple writes.
        while matches!(
            &self.data[self.start..self.end],
            [0xff] | [0xfe] | [0xef] | [0xef, 0xbb]
        ) && !self.eof
            && self.len != Some(self.end as u64)
        {
            self.load(self.end, self.data.len())?;
        }
        let enc = Encoding::detect(&self.data[self.start..self.end], self.hint)?;
        self.encoding = Some(enc);
        Ok(enc)
    }
    pub fn seek_text(&mut self, offset: u64) -> Result<()> {
        let enc = self.encoding()?;
        if enc.is_wide() && offset % 2 != 0 {
            return Err(Fault::stale());
        }
        self.seek(offset)
    }
    pub fn advance(&mut self, n: usize) {
        debug_assert!(n <= self.end - self.start);
        self.start += n;
        self.pos += n as u64;
    }
    /// Copy at most n bytes. A pipe may yield fewer bytes without ending.
    pub fn bytes(&mut self, n: usize, wait_for_full: bool) -> Result<Vec<u8>> {
        let available = self.len.map_or(BLOCK, |len| {
            len.saturating_sub(self.pos).min((4 << 20) as u64) as usize
        });
        let mut bytes = Vec::with_capacity(n.min(available));
        while bytes.len() < n {
            let buf = self.fill()?;
            let take = buf.len().min(n - bytes.len());
            bytes.extend_from_slice(&buf[..take]);
            self.advance(take);
            if take == 0 || !wait_for_full {
                break;
            }
        }
        Ok(bytes)
    }
    pub fn decode_line(&self, enc: Encoding, out: &mut Vec<u8>, offset: u64) -> Result<()> {
        if self.hint.is_none() && enc == Encoding::Utf8 && memchr::memchr(0, out).is_some() {
            return Err(ambiguous_text());
        }
        enc.decode(out, offset)
    }
    pub fn line(&mut self, out: &mut Vec<u8>) -> Result<bool> {
        let offset = self.pos;
        if !self.raw_line(out)? {
            return Ok(false);
        }
        let enc = self.encoding()?;
        self.decode_line(enc, out, offset)?;
        if out.len() > MAX_RECORD {
            return Err(record_limit(offset));
        }
        Ok(!out.is_empty())
    }
    /// Include the physical terminator and BOM. A transfer never re-encodes data.
    pub fn raw_line(&mut self, out: &mut Vec<u8>) -> Result<bool> {
        out.clear();
        let enc = self.encoding()?;
        let offset = self.pos;
        loop {
            let buf = self.fill()?;
            if buf.is_empty() {
                // A leading BOM alone is not a physical line. When a line
                // exists, raw transfers still keep the marker and terminator.
                let marker = if offset == 0 {
                    Encoding::marker_len(out)
                } else {
                    0
                };
                return Ok(out.len() > marker);
            }
            let end = enc.line_end(out, buf);
            let n = end.unwrap_or(buf.len());
            if out.len() + n > MAX_RECORD {
                return Err(record_limit(offset));
            }
            out.extend_from_slice(&buf[..n]);
            self.advance(n);
            if end.is_some() {
                return Ok(true);
            }
        }
    }
    /// For diagnostics only. A valid JSON document can have any name.
    pub fn text_format_hint(&self) -> Option<&'static str> {
        let ext = self
            .member
            .as_deref()
            .map(Path::new)
            .or(self.path.as_deref())?
            .extension()?
            .to_str()?;
        match ext.to_ascii_lowercase().as_str() {
            "toml" => Some("TOML"),
            "yaml" | "yml" => Some("YAML"),
            "jsonc" => Some("JSONC"),
            "json5" => Some("JSON5"),
            "ini" => Some("INI"),
            "xml" => Some("XML"),
            "md" | "markdown" => Some("Markdown"),
            _ => None,
        }
    }

    pub fn format(&mut self, name: &str, req: &Request) -> Result<&'static str> {
        let kind = self.detect_format(name, req)?;
        if req.table_options() && !matches!(kind, "csv" | "tsv") {
            return Err(Fault::arg("Delimiter and no_header require CSV or TSV. Use --as csv or --as tsv for other names or stdin."));
        }
        Ok(kind)
    }
    fn detect_format(&mut self, name: &str, req: &Request) -> Result<&'static str> {
        if let Some(s) = req.s("as") {
            return Ok(match s {
                "csv" => "csv",
                "tsv" => "tsv",
                "jsonl" => "jsonl",
                "json" => "json",
                "text" => "text",
                _ => "binary",
            });
        }
        let full = req.args.contains_key("full");
        if self.is_pipe() && !full {
            return Ok(if self.hint.is_some() {
                "text"
            } else {
                "binary"
            });
        }
        let ext = Path::new(name)
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        let enc = self.encoding()?;
        let size = self.len;
        let explicit = self.hint.is_some();
        let sample = self.fill()?;
        if !explicit && enc == Encoding::Utf8 {
            // Only a text record request needs encoding diagnostics. An
            // XLSX inspected for fields is still a binary package here.
            let records = req.op == Op::Query
                || req.s("view") == Some("records")
                || req.args.contains_key("fields")
                    && matches!(ext.as_str(), "csv" | "tsv" | "jsonl" | "ndjson" | "json")
                || req.args.contains_key("where")
                || req.s("rows").is_some()
                || req.table_options();
            if memchr::memchr(0, sample).is_some() {
                return if records {
                    Err(ambiguous_text())
                } else {
                    Ok("binary")
                };
            }
            if let Err(e) = std::str::from_utf8(sample) {
                if e.error_len().is_some() || Some(sample.len() as u64) == size {
                    return if records {
                        Err(bad_text_at_byte(e.valid_up_to() as u64))
                    } else {
                        Ok("binary")
                    };
                }
            }
        }
        Ok(match ext.as_str() {
            "csv" => "csv",
            "tsv" => "tsv",
            "json" | "ipynb" | "geojson" | "har" => "json",
            "jsonl" | "ndjson" => "jsonl",
            _ if explicit => "text",
            "bin" | "pdf" | "zip" | "xlsx" | "docx" | "pptx" | "exe" | "dat" | "jpg" | "png"
            | "gif" | "mp3" | "mp4" | "gz" => "binary",
            _ if sample.starts_with(b"%PDF-") || sample.starts_with(b"PK\x03\x04") => "binary",
            _ if full
                || !sample.is_empty()
                || matches!(
                    ext.as_str(),
                    "txt" | "log" | "rs" | "md" | "py" | "conf" | "toml"
                ) =>
            {
                "text"
            }
            _ => "binary",
        })
    }
}

pub fn record_limit(offset: u64) -> Fault {
    Fault::limit(format!(
        "Logical item at byte {offset} exceeds 8 MiB. Use the bytes view."
    ))
}
pub fn strip_eol(line: &[u8]) -> &[u8] {
    if let Some(body) = line.strip_suffix(b"\n") {
        body.strip_suffix(b"\r").unwrap_or(body)
    } else {
        line
    }
}
pub fn text(bytes: &[u8], at: u64) -> Result<&str> {
    std::str::from_utf8(bytes).map_err(|_| invalid_utf8(at))
}

pub fn invalid_utf8(at: u64) -> Fault {
    Fault::data(format!(
        "Invalid UTF-8 at item {at}. Specify the encoding (e.g. --encoding gbk) or use bytes."
    ))
}
pub fn bad_text_at_byte(at: u64) -> Fault {
    Fault::data(format!(
        "Invalid UTF-8 at byte {at}. Specify the encoding (e.g. --encoding gbk) or use bytes."
    ))
}
fn ambiguous_text() -> Fault {
    Fault::data("NUL in unmarked text. For UTF-16 use --encoding utf-16le or --encoding utf-16be. Otherwise specify the encoding or read bytes.")
}
