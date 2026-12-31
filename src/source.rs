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
pub(crate) const SCAN_BLOCK: usize = 4 * BLOCK;
pub const MAX_RECORD: usize = 8 * 1024 * 1024;
pub const MAX_DOCUMENT: usize = 32 * 1024 * 1024;

// Count bytes read by this test thread independently of logical scan charges.
#[cfg(test)]
thread_local! {
    pub(crate) static LOADED: Cell<u64> = const { Cell::new(0) };
    pub(crate) static TREE_OPENS: Cell<usize> = const { Cell::new(0) };
}

#[derive(Clone)]
pub struct Scan(Rc<Cell<u64>>);
impl Scan {
    pub(crate) fn remaining(&self) -> u64 {
        self.0.get()
    }
    pub(crate) fn charge(&self, bytes: u64) -> Result<()> {
        self.0
            .set(self.0.get().checked_sub(bytes).ok_or_else(Fault::scan)?);
        Ok(())
    }
    pub fn new(limit: Option<u64>) -> Self {
        Self(Rc::new(Cell::new(limit.unwrap_or(u64::MAX))))
    }
}

// Record formats inferred from a name use the same mapping in plan
// preflight and after content/encoding checks. A previous copy may supply
// a layout independent of its new extension.
pub(crate) fn record_extension(ext: &str) -> Option<&'static str> {
    match ext {
        "csv" => Some("csv"),
        "tsv" => Some("tsv"),
        "json" | "ipynb" | "geojson" | "har" => Some("json"),
        "jsonl" | "ndjson" => Some("jsonl"),
        _ => None,
    }
}

pub(crate) fn named_record_format(name: &str) -> Option<&'static str> {
    record_extension(&Path::new(name).extension()?.to_str()?.to_ascii_lowercase())
}

/// A caller's format takes precedence over a copied layout and the filename.
/// Content detection can reject a record format, but cannot infer a new one.
pub(crate) fn record_format(
    req: &Request,
    inherited: Option<&'static str>,
) -> Option<&'static str> {
    match req.s("as") {
        Some(value) => record_extension(value),
        None => inherited.or_else(|| named_record_format(req.logical_name())),
    }
}

pub(crate) fn validate_table(req: &Request, kind: &str) -> Result<()> {
    if req.table_options() && !matches!(kind, "csv" | "tsv") {
        return Err(Fault::arg(if req.mcp.is_some() {
            "Delimiter and no_header require CSV or TSV. Set as to csv or tsv for other names."
        } else {
            "Delimiter and no_header require CSV or TSV. Use --as csv or --as tsv for other names or stdin."
        }));
    }
    Ok(())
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
    // A handle may only be needed for a version check. Allocate on the
    // first physical read, within the file, window and remaining scan caps.
    block_size: usize,
    data: Vec<u8>,
    raw_start: Option<usize>,
    raw_prefix: Vec<u8>,
    pos: u64,
    start: usize,
    end: usize,
    eof: bool,
    encoding: Option<Encoding>,
    hint: Option<Encoding>,
    // Set only for a version-checked text selection reopened in this plan.
    pub(crate) starts_in_data: bool,
}

/// A resolved name is used only within one request, for both view selection
/// and opening the handle. Opening still checks the final path and type.
pub struct Resource<'a> {
    scope: &'a Scope,
    path: Option<PathBuf>,
    is_directory: bool,
}

/// A checked handle without a scan budget or an allocated read buffer.
/// Directory probes may open these in parallel, then attach the caller's
/// single scan budget in the thread that consumes them in path order.
pub(crate) struct Opened {
    handle: Handle,
    path: Option<PathBuf>,
    stamp: Option<scope::Stamp>,
    version: Option<String>,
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
        Ok(self.checked()?.buffered(scan, hint, capacity))
    }
    pub(crate) fn checked(self) -> Result<Opened> {
        if let Some(p) = self.path {
            let (file, stamp) = self.scope.open_stamped(&p)?;
            Ok(Opened::file(p, file, stamp))
        } else {
            Ok(Opened {
                handle: Handle::Pipe(io::stdin()),
                path: None,
                stamp: None,
                version: None,
            })
        }
    }
}

/// Only the handle and its original stamp survive a completed tree scan.
/// No read buffer or shared scan allowance crosses a worker boundary.
pub(crate) struct FileCheck {
    file: File,
    path: PathBuf,
    stamp: scope::Stamp,
}
impl FileCheck {
    pub(crate) fn verify(&self, scope: &Scope) -> Result<()> {
        verify_file(scope, &self.file, &self.path, &self.stamp)
    }
}

fn verify_file(scope: &Scope, f: &File, p: &Path, stamp: &scope::Stamp) -> Result<()> {
    if !stamp.matches(f)? || !scope.open_stamped(p).is_ok_and(|(_, now)| now == *stamp) {
        return Err(Fault::conflict());
    }
    Ok(())
}

impl Opened {
    fn file(path: PathBuf, file: File, stamp: scope::Stamp) -> Self {
        Self {
            handle: Handle::File(file),
            path: Some(path),
            version: Some(stamp.version()),
            stamp: Some(stamp),
        }
    }
    pub(crate) fn in_tree(root: &mut scope::Preflight<'_>, name: &str) -> Result<Self> {
        #[cfg(test)]
        TREE_OPENS.set(TREE_OPENS.get() + 1);
        let (path, file, stamp) = root.open_input(name)?;
        Ok(Self::file(path, file, stamp))
    }

    pub(crate) fn version(&self) -> Option<&str> {
        self.version.as_deref()
    }
    pub(crate) fn buffered(self, scan: Scan, hint: Option<Encoding>, capacity: usize) -> Input {
        let Self {
            handle,
            path,
            stamp,
            version,
        } = self;
        let len = stamp.as_ref().map(|s| s.len);
        Input {
            handle,
            path,
            member: None,
            stamp,
            version,
            len,
            scan,
            block_size: len.unwrap_or(capacity as u64).min(capacity as u64) as usize,
            data: Vec::new(),
            raw_start: None,
            raw_prefix: Vec::new(),
            pos: 0,
            start: 0,
            end: 0,
            eof: false,
            encoding: None,
            hint,
            starts_in_data: false,
        }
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
        self.starts_in_data = false;
        self.buffer_document(bytes);
    }

    /// Hand off an already loaded document to a parser without another file
    /// read. Keep the current identity and the bytes already charged to Scan.
    pub(crate) fn buffer_document(&mut self, bytes: Vec<u8>) {
        debug_assert_eq!(self.len, Some(bytes.len() as u64));
        debug_assert!(self.raw_start.is_none());
        self.data = bytes;
        self.pos = 0;
        self.start = 0;
        self.end = self.data.len();
        self.eof = true;
        self.encoding = None;
    }

    pub(crate) fn in_write_root(&self, scope: &Scope) -> bool {
        self.path.as_deref().is_some_and(|p| scope.can_create(p))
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

    /// Bytes already read against this input's scan allowance.
    pub(crate) fn buffered_bytes(&self) -> u64 {
        (self.end - self.start) as u64
    }
    /// A batch can borrow unused reply space without reading another block
    /// or letting an invalid tail displace an otherwise valid first page.
    pub(crate) fn can_finish_lines(&self) -> bool {
        if self.len != Some(self.pos + self.buffered_bytes()) {
            return false;
        }
        let rest = &self.data[self.start..self.end];
        match self.encoding {
            Some(Encoding::Utf8) => {
                self.check_nul(rest).is_ok() && std::str::from_utf8(rest).is_ok()
            }
            Some(enc) => enc.decode(&mut rest.to_vec(), self.pos).is_ok(),
            None => rest.is_empty(),
        }
    }
    pub(crate) fn can_scan_all(&self) -> bool {
        self.len.is_some_and(|n| {
            n.saturating_sub(self.pos)
                .saturating_sub(self.buffered_bytes())
                <= self.scan.remaining()
        })
    }
    pub fn finished(&self) -> bool {
        self.eof && self.start == self.end || self.len.is_some_and(|n| n <= self.pos)
    }
    pub fn verify(&self, scope: &Scope) -> Result<()> {
        if let (Handle::File(f), Some(p), Some(stamp)) = (&self.handle, &self.path, &self.stamp) {
            return verify_file(scope, f, p, stamp);
        }
        Ok(())
    }
    pub(crate) fn file_check(self) -> Result<FileCheck> {
        match (self.handle, self.path, self.stamp) {
            (Handle::File(file), Some(path), Some(stamp)) => Ok(FileCheck { file, path, stamp }),
            _ => Err(Fault::denied()),
        }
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
        self.fill_up_to(u64::MAX)
    }
    pub(crate) fn fill_up_to(&mut self, limit: u64) -> Result<&[u8]> {
        if self.start == self.end && !self.finished() {
            self.load(0, limit.min(self.block_size as u64) as usize)?;
        }
        Ok(&self.data[self.start..self.end])
    }
    /// Keep an unfinished token contiguous across reads. The caller supplies
    /// a verified file boundary, so a window may end before the file does.
    pub(crate) fn window(&mut self, min: usize, end: u64) -> Result<&[u8]> {
        debug_assert!(self.file().is_some() && self.raw_start.is_none());
        debug_assert!(self.pos <= end && self.len.is_some_and(|size| end <= size));
        let available = (end - self.pos) as usize;
        let target = min.min(available);
        if self.end - self.start < target {
            self.data.copy_within(self.start..self.end, 0);
            self.end -= self.start;
            self.start = 0;
            let limit = target.max(BLOCK).min(available);
            self.block_size = self.block_size.max(limit);
            while self.end < target {
                self.load(self.end, limit)?;
            }
        }
        Ok(&self.data[self.start..self.end.min(self.start + available)])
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
        if self.block_size == BLOCK
            && self.pos >= BLOCK as u64
            && self.len.is_some_and(|n| n - self.pos >= SCAN_BLOCK as u64)
            && self.scan.0.get() >= SCAN_BLOCK as u64
        {
            self.block_size = SCAN_BLOCK;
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
        // Appending to the buffer for lookahead must not replay bytes already
        // consumed, or lose a captured record that still borrows them.
        let start = if prefix == 0 { 0 } else { self.start };
        let max = remaining
            .min((limit - prefix) as u64)
            .min(self.len.unwrap_or(u64::MAX) - self.pos - (prefix - start) as u64)
            as usize;
        if self.data.len() < prefix + max {
            self.data.resize(prefix + max, 0);
        }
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
        self.start = start;
        self.end = prefix + n;
        self.eof = n == 0;
        #[cfg(test)]
        LOADED.set(LOADED.get() + n as u64);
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
        // A producer may split a marker across writes. A known interior
        // prefix is already data and must not spend scan budget probing it.
        while !self.starts_in_data
            && matches!(
                &self.data[self.start..self.end],
                [0xff] | [0xfe] | [0xef] | [0xef, 0xbb]
            )
            && !self.eof
            && self.len != Some(self.end as u64)
        {
            self.load(self.end, self.block_size)?;
        }
        let enc = if self.starts_in_data {
            self.hint.unwrap_or(Encoding::Utf8)
        } else {
            Encoding::detect(&self.data[self.start..self.end], self.hint)?
        };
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
    /// Small consecutive fields share the buffered reader, including when
    /// a marker straddles a block. The caller has checked the file length.
    pub(crate) fn header<const N: usize>(&mut self) -> Result<[u8; N]> {
        let mut bytes = [0; N];
        let mut dst = &mut bytes[..];
        while !dst.is_empty() {
            let block = self.fill()?;
            if block.is_empty() {
                return Err(Fault::conflict());
            }
            let n = dst.len().min(block.len());
            dst[..n].copy_from_slice(&block[..n]);
            self.advance(n);
            dst = &mut dst[n..];
        }
        Ok(bytes)
    }

    /// Return up to n bytes from the current position, stopping at EOF.
    pub fn bytes(&mut self, n: usize) -> Result<Vec<u8>> {
        let available = self.len.map_or(BLOCK, |len| {
            let prefetched = (self.end - self.start) as u64;
            let allowance = self.scan.remaining().saturating_add(prefetched);
            len.saturating_sub(self.pos)
                .min(allowance)
                .min(MAX_DOCUMENT as u64) as usize
        });
        let wanted = n.min(available);
        if self.start == 0
            && self.end <= wanted
            && (wanted == n || self.len == Some(self.pos + wanted as u64))
            && self.raw_start.is_none()
            && self.file().is_some()
        {
            return self.owned_window(wanted);
        }
        let mut bytes = Vec::with_capacity(wanted);
        while bytes.len() < n {
            let buf = self.fill()?;
            let take = buf.len().min(n - bytes.len());
            bytes.extend_from_slice(&buf[..take]);
            self.advance(take);
            if take == 0 {
                break;
            }
        }
        Ok(bytes)
    }
    /// Read one bounded range directly into its result vector. Keep any
    /// prefix used for detection and fill the rest directly from the same
    /// handle. Never bypass a stream, archive member or a short scan cap.
    fn owned_window(&mut self, len: usize) -> Result<Vec<u8>> {
        debug_assert!(self.start == 0 && self.end <= len);
        let mut bytes = std::mem::take(&mut self.data);
        bytes.truncate(self.end);
        let ready = self.end;
        self.end = 0;
        let base = self.pos;
        self.pos += ready as u64;
        if ready < len {
            let remaining = len - ready;
            bytes.reserve_exact(remaining);
            let read = self
                .file()
                .expect("local document")
                .take(remaining as u64)
                .read_to_end(&mut bytes);
            self.pos = base + bytes.len() as u64;
            #[cfg(test)]
            LOADED.set(LOADED.get() + (bytes.len() - ready) as u64);
            self.scan.charge((bytes.len() - ready) as u64)?;
            if read? != remaining {
                return Err(Fault::conflict());
            }
        }
        Ok(bytes)
    }
    pub(crate) fn allows_nul(&self) -> bool {
        self.hint.is_some()
    }
    pub(crate) fn check_nul(&self, line: &[u8]) -> Result<()> {
        if !self.allows_nul() && memchr::memchr(0, line).is_some() {
            return Err(ambiguous_text());
        }
        Ok(())
    }
    pub fn decode_line(&self, enc: Encoding, out: &mut Vec<u8>, offset: u64) -> Result<()> {
        if enc == Encoding::Utf8 {
            self.check_nul(out)?;
        }
        enc.decode_at(out, offset, offset == 0 && !self.starts_in_data)
    }
    /// A line already in the input buffer needs no copy. Its decoded view
    /// omits a leading UTF-8 BOM, while capture_record retains the full bytes.
    /// The normal reader handles split records, other encodings and EOF.
    pub fn line_view<'a>(&'a mut self, scratch: &'a mut Vec<u8>) -> Result<Option<&'a [u8]>> {
        self.view_line(scratch, None)
    }

    /// Keep the first physical line for the delimiter hint, then borrow
    /// subsequent UTF-8 lines. Report byte offsets past a stripped BOM.
    pub(crate) fn table_line<'a>(
        &'a mut self,
        scratch: &'a mut Vec<u8>,
        in_quotes: bool,
    ) -> Result<Option<(&'a [u8], u64)>> {
        let offset = self.pos;
        if offset == 0 {
            if !self.decoded_line(scratch, true)? {
                return Ok(None);
            }
            return Ok(Some((
                scratch,
                self.pos.saturating_sub(scratch.len() as u64),
            )));
        }
        Ok(self
            .view_line(scratch, Some(in_quotes))?
            .map(|line| (line, offset)))
    }

    fn view_line<'a>(
        &'a mut self,
        scratch: &'a mut Vec<u8>,
        table_quotes: Option<bool>,
    ) -> Result<Option<&'a [u8]>> {
        if self.encoding()? == Encoding::Utf8 {
            if self.start == self.end {
                self.fill()?;
            }
            let data = &self.data[self.start..self.end];
            let end = match table_quotes {
                None => memchr::memchr(b'\n', data).map(|i| i + 1),
                Some(quoted) => crate::delimited::segment_end(data, quoted),
            };
            if let Some(n) = end {
                if n > MAX_RECORD {
                    return Err(record_limit(self.pos));
                }
                self.check_nul(&data[..n])?;
                let start = self.start
                    + if self.pos == 0 && !self.starts_in_data && data.starts_with(b"\xef\xbb\xbf")
                    {
                        3
                    } else {
                        0
                    };
                self.advance(n);
                return Ok(Some(&self.data[start..self.start]));
            }
        }
        Ok(self
            .decoded_line(scratch, table_quotes.is_some())?
            .then_some(scratch.as_slice()))
    }
    pub fn line(&mut self, out: &mut Vec<u8>) -> Result<bool> {
        self.decoded_line(out, false)
    }
    fn decoded_line(&mut self, out: &mut Vec<u8>, allow_cr: bool) -> Result<bool> {
        let offset = self.pos;
        if !self.read_physical(out, allow_cr)? {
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
        self.read_physical(out, false)
    }
    fn read_physical(&mut self, out: &mut Vec<u8>, allow_cr: bool) -> Result<bool> {
        out.clear();
        let enc = self.encoding()?;
        let offset = self.pos;
        loop {
            let buf = self.fill()?;
            if buf.is_empty() {
                // A leading BOM alone is not a physical line. When a line
                // exists, raw transfers still keep the marker and terminator.
                let marker = if offset == 0 && !self.starts_in_data {
                    Encoding::marker_len(out)
                } else {
                    0
                };
                return Ok(out.len() > marker);
            }
            let end = enc.find_break(out, buf, allow_cr);
            let n = end.unwrap_or(buf.len());
            if out.len() + n > MAX_RECORD {
                return Err(record_limit(offset));
            }
            out.extend_from_slice(&buf[..n]);
            self.advance(n);
            if end.is_some() {
                if allow_cr {
                    let (cr, lf) = enc.line_breaks();
                    if out.ends_with(cr) && self.next_is(lf)? {
                        if out.len() + lf.len() > MAX_RECORD {
                            return Err(record_limit(offset));
                        }
                        out.extend_from_slice(lf);
                        self.advance(lf.len());
                    }
                }
                return Ok(true);
            }
        }
    }
    /// Look ahead one code unit. Only a split UTF-16 unit needs another
    /// byte when the current buffer still has unread data.
    fn next_is(&mut self, unit: &[u8]) -> Result<bool> {
        self.fill()?;
        if self.end - self.start == 1
            && unit.len() == 2
            && self.data[self.start] == unit[0]
            && !self.eof
            && self.len != Some(self.pos + 1)
        {
            self.load(self.end, self.end + 1)?;
        }
        Ok(self.data[self.start..self.end].starts_with(unit))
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
        // Apply before probing the encoding. A leading FF FE may even be
        // two literal Windows-1252 bytes in a headerless selection.
        self.starts_in_data |= req.args.contains_key("bom_as_data");
        let kind = self.detect_format(name, req)?;
        validate_table(req, kind)?;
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
        if let Some(kind) = record_extension(&ext) {
            return Ok(kind);
        }
        Ok(match ext.as_str() {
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
        "Invalid UTF-8 at item {at}. Set encoding, e.g. gbk (CLI --encoding gbk)."
    ))
}
pub fn bad_text_at_byte(at: u64) -> Fault {
    Fault::data(format!(
        "Invalid UTF-8 at byte {at}. Set encoding, e.g. gbk (CLI --encoding gbk)."
    ))
}
fn ambiguous_text() -> Fault {
    Fault::data("NUL in text. Set encoding to utf-8 for literal NUL, or utf-16le/utf-16be (CLI --encoding utf-16le).")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn workspace() -> tempfile::TempDir {
        tempfile::tempdir_in(
            std::env::var_os("TEST_TMPDIR")
                .map(std::path::PathBuf::from)
                .unwrap_or_else(std::env::temp_dir),
        )
        .unwrap()
    }

    #[test]
    fn tight_scan_only_allocates_the_bytes_it_can_read() {
        let tmp = workspace();
        let scope = Scope::open(tmp.path(), false, None).unwrap();
        std::fs::write(tmp.path().join("log"), vec![b'x'; SCAN_BLOCK]).unwrap();
        let limit = Scan::new(Some(16));
        let mut input = Resource::resolve(&scope, "log")
            .unwrap()
            .buffered(limit.clone(), None, SCAN_BLOCK)
            .unwrap();
        input.verify(&scope).unwrap();
        assert_eq!(
            input.data.capacity(),
            0,
            "metadata probe allocated a scan buffer"
        );
        assert_eq!(input.fill().unwrap(), &[b'x'; 16]);
        assert!(input.data.capacity() <= 16);
        input.advance(16);
        assert_eq!(limit.remaining(), 0);
        assert_eq!(input.fill().unwrap_err().code, Fault::scan().code);
    }

    #[test]
    fn a_complete_prefetched_document_is_handed_off_without_a_second_buffer() {
        let tmp = workspace();
        let scope = Scope::open(tmp.path(), false, None).unwrap();
        for n in [133, BLOCK, BLOCK * 3 + 17] {
            let raw: Vec<u8> = (0..n).map(|i| b'a' + (i % 23) as u8).collect();
            std::fs::write(tmp.path().join("doc"), &raw).unwrap();
            let scan = Scan::new(Some(n as u64 + 4));
            let mut input = Input::open(&scope, "doc", scan.clone(), None).unwrap();
            let first = input.fill().unwrap().as_ptr();
            let owned = input.bytes(MAX_DOCUMENT + 1).unwrap();
            if n <= BLOCK {
                assert_eq!(owned.as_ptr(), first);
            }
            assert_eq!(owned, raw);
            assert_eq!(scan.remaining(), 4);
            assert_eq!(input.position(), n as u64);
            assert!(input.finished());
            input.seek(0).unwrap();
            assert_eq!(input.bytes(4).unwrap(), raw[..4]);
            assert_eq!(scan.remaining(), 0);
            input.verify(&scope).unwrap();
        }
    }

    #[test]
    fn bounded_reads_only_charge_the_requested_window_and_resume_at_its_end() {
        let tmp = workspace();
        let scope = Scope::open(tmp.path(), false, None).unwrap();
        let data: Vec<u8> = (0..BLOCK * 5).map(|n| (n % 251) as u8).collect();
        std::fs::write(tmp.path().join("blocks"), &data).unwrap();
        let quota = (4 * BLOCK) as u64;
        let scan = Scan::new(Some(quota));
        let mut input = Input::open(&scope, "blocks", scan.clone(), None).unwrap();
        let start = 283;
        input.seek(start as u64).unwrap();
        assert_eq!(input.bytes(11).unwrap(), data[start..start + 11]);
        assert_eq!(scan.remaining(), quota - 11);
        assert_eq!(input.bytes(7).unwrap(), data[start + 11..start + 18]);
        assert_eq!(input.position(), (start + 18) as u64);
        input.seek(0).unwrap();
        // Format detection has already read the first block.
        input.fill().unwrap();
        let n = BLOCK + 9;
        assert_eq!(input.bytes(n).unwrap(), data[..n]);
        assert_eq!(input.position(), n as u64);
        assert_eq!(scan.remaining(), quota - (n + 18) as u64);
        assert_eq!(input.bytes(17).unwrap(), data[n..n + 17]);
        assert_eq!(scan.remaining(), quota - (n + 35) as u64);
        input.seek(0).unwrap();
        input.fill().unwrap();
        input.seek(BLOCK as u64 - 3).unwrap();
        assert_eq!(input.header::<6>().unwrap(), data[BLOCK - 3..BLOCK + 3]);
        assert_eq!(input.position(), (BLOCK + 3) as u64);
        input.verify(&scope).unwrap();
    }

    #[test]
    fn full_blob_reads_reject_short_files_and_preserve_the_scan_cap() {
        let tmp = workspace();
        let scope = Scope::open(tmp.path(), false, None).unwrap();
        let path = tmp.path().join("bin");
        std::fs::write(&path, vec![b'x'; 3 * BLOCK]).unwrap();
        let scan = Scan::new(Some((BLOCK + 11) as u64));
        let mut limited = Input::open(&scope, "bin", scan.clone(), None).unwrap();
        assert_eq!(
            limited.bytes(MAX_DOCUMENT).unwrap_err().code,
            Fault::scan().code
        );
        assert_eq!(limited.position(), (BLOCK + 11) as u64);
        assert_eq!(scan.remaining(), 0);

        let mut input = Input::open(&scope, "bin", Scan::new(None), None).unwrap();
        assert_eq!(input.fill().unwrap().len(), BLOCK);
        std::fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap()
            .set_len((BLOCK + 1) as u64)
            .unwrap();
        assert_eq!(
            input.bytes(MAX_DOCUMENT).unwrap_err().code,
            "VERSION_CONFLICT"
        );
    }

    #[test]
    fn a_split_utf16_lookahead_only_needs_bytes_that_can_still_match_lf() {
        let tmp = workspace();
        let scope = Scope::open(tmp.path(), false, None).unwrap();
        for enc in [Encoding::Utf16Le, Encoding::Utf16Be] {
            let row = enc.encode("1,2\r").unwrap();
            for next in ["中", "\n"] {
                let data = [row.clone(), enc.encode(next).unwrap()].concat();
                std::fs::write(tmp.path().join("t"), &data).unwrap();
                let scan = Scan::new(Some(row.len() as u64 + 1));
                let mut input = Input::open(&scope, "t", scan, Some(enc)).unwrap();
                let mut line = Vec::new();
                let result = input.table_line(&mut line, false);
                if next == "\n" {
                    assert_eq!(result.unwrap_err().code, Fault::scan().code);
                } else {
                    assert_eq!(result.unwrap().unwrap().0, b"1,2\r");
                    assert_eq!(input.position(), row.len() as u64);
                }
            }
        }
    }

    #[test]
    fn borrowed_table_segments_keep_quoted_cr_runs_together() {
        let tmp = workspace();
        let scope = Scope::open(tmp.path(), false, None).unwrap();
        let data = b"id,n\r1,\"a\r\rb\r\nc\rd\"\"e\rf\"\r2,\"x\nq\rp\"\r3,z\r";
        std::fs::write(tmp.path().join("t"), data).unwrap();
        let mut input = Input::open(&scope, "t", Scan::new(None), None).unwrap();
        let mut scratch = Vec::new();
        for (quoted, segment) in [
            (false, b"id,n\r".as_slice()),
            (false, b"1,\"a\r\rb\r\nc\rd\"\"e\rf\"\r"),
            (false, b"2,\"x\n"),
            (true, b"q\rp\"\r"),
            (false, b"3,z\r"),
        ] {
            let (value, offset) = input.table_line(&mut scratch, quoted).unwrap().unwrap();
            assert_eq!(value, segment);
            assert_eq!(offset + segment.len() as u64, input.position());
        }
    }

    #[test]
    fn table_terminators_survive_split_units_lookahead_and_record_replay() {
        use crate::delimited::{Delimited, FieldPlan};
        let tmp = workspace();
        let scope = Scope::open(tmp.path(), false, None).unwrap();
        let rows = ["a,1\r\n", "b,2\r", "c,č\r", "d,4\n", "e,5\r"];
        for enc in [Encoding::Utf8, Encoding::Utf16Le, Encoding::Utf16Be] {
            let data = enc.encode(&rows.concat()).unwrap();
            std::fs::write(tmp.path().join("table"), &data).unwrap();
            for size in 3..=17 {
                let limit = Scan::new(Some(data.len() as u64));
                let mut input = Resource::resolve(&scope, "table")
                    .unwrap()
                    .buffered(limit.clone(), Some(enc), size)
                    .unwrap();
                let mut reader = Delimited::default();
                let mut next = |src: &mut Input| {
                    reader.visit(src, b',', FieldPlan::ALL, |r| {
                        assert_eq!(r.width(), 2);
                        Ok(r.get(1).to_string())
                    })
                };
                assert_eq!(input.peek_first_record(&mut next).unwrap().unwrap(), "1");
                for row in rows {
                    let (value, head, tail) = input.capture_record(&mut next).unwrap();
                    assert_eq!(value.unwrap(), row[2..].trim_end());
                    assert_eq!([head, tail].concat(), enc.encode(row).unwrap());
                }
                assert!(input.finished());
                assert_eq!(limit.remaining(), 0);
            }
        }
    }

    #[test]
    fn line_view_borrows_utf8_and_keeps_original_evidence_across_refills() {
        let tmp = workspace();
        let scope = Scope::open(tmp.path(), false, None).unwrap();
        let head = b"\xef\xbb\xbf{\"ok\":true}\r\n";
        let long = format!("{}\n", "x".repeat(BLOCK + 9));
        let raw = [head.as_slice(), long.as_bytes(), b"\xef\xbb\xbfnext\nend"].concat();
        std::fs::write(tmp.path().join("rows"), &raw).unwrap();
        let limit = Scan::new(Some(raw.len() as u64));
        let mut input = Input::open(&scope, "rows", limit.clone(), None).unwrap();
        let mut scratch = Vec::new();
        let (_, prefix, tail) = input
            .capture_record(|src| {
                assert_eq!(src.line_view(&mut scratch)?.unwrap(), &head[3..]);
                Ok(())
            })
            .unwrap();
        assert!(prefix.is_empty() && scratch.is_empty());
        assert_eq!(tail, head);
        let (_, prefix, tail) = input
            .capture_record(|src| {
                assert_eq!(src.line_view(&mut scratch)?.unwrap(), long.as_bytes());
                Ok(())
            })
            .unwrap();
        assert_eq!([prefix, tail].concat(), long.as_bytes());
        assert_eq!(
            input.line_view(&mut scratch).unwrap().unwrap(),
            b"\xef\xbb\xbfnext\n"
        );
        assert_eq!(input.line_view(&mut scratch).unwrap().unwrap(), b"end");
        assert!(input.line_view(&mut scratch).unwrap().is_none());
        assert_eq!(limit.remaining(), 0);
    }

    #[test]
    fn line_view_respects_the_explicit_encoding_for_nul() {
        let tmp = workspace();
        let scope = Scope::open(tmp.path(), false, None).unwrap();
        std::fs::write(tmp.path().join("rows"), b"x\0y\n").unwrap();
        let mut scratch = Vec::new();
        let mut auto = Input::open(&scope, "rows", Scan::new(None), None).unwrap();
        assert_eq!(
            auto.line_view(&mut scratch).unwrap_err().code,
            "INVALID_DATA"
        );
        let mut declared =
            Input::open(&scope, "rows", Scan::new(None), Some(Encoding::Utf8)).unwrap();
        assert_eq!(
            declared.line_view(&mut scratch).unwrap().unwrap(),
            b"x\0y\n"
        );
    }
}
