//! A suffix reader for recent log entries. A reverse position counts complete
//! lines from EOF, avoiding a full-file line count just to label one hit.
use super::{snippet, At, Input, Item, Page, Payload, Pos, Request};
use crate::{
    encoding::Encoding,
    error::{Fault, Result},
    source::{self, BLOCK, MAX_RECORD},
};
use memchr::{memmem::Finder, memrchr};
use std::io::{Read, Seek, SeekFrom};

struct Reverse<'a> {
    input: &'a Input,
    encoding: Encoding,
    head: Vec<u8>,
    block: Vec<u8>,
    start: u64,
    remaining: u64,
}

fn fetch(input: &Input, start: u64, out: &mut [u8]) -> Result<()> {
    if let Some(data) = input.member_bytes() {
        let start = start as usize;
        let segment = data
            .get(start..start + out.len())
            .ok_or_else(Fault::stale)?;
        out.copy_from_slice(segment);
        return Ok(());
    }
    let mut file = input
        .file()
        .ok_or_else(|| Fault::arg("Reverse requires a seekable file."))?;
    file.seek(SeekFrom::Start(start))?;
    file.read_exact(out).map_err(|e| {
        if e.kind() == std::io::ErrorKind::UnexpectedEof {
            Fault::conflict()
        } else {
            e.into()
        }
    })
}

impl<'a> Reverse<'a> {
    fn new(input: &'a Input, req: &Request, page: &Page) -> Result<Self> {
        let len = input
            .len
            .ok_or_else(|| Fault::arg("Reverse requires a seekable file."))?;
        let cap = req.num("max_scan_bytes").unwrap_or(u64::MAX);
        // Retain the BOM probe and reuse it if the scan reaches the beginning.
        // Even a budget equal to the file size can finish in one pass.
        let probe = len.min(3);
        if cap < probe {
            return Err(Fault::scan());
        }
        let mut head = vec![0; probe as usize];
        fetch(input, 0, &mut head)?;
        let encoding = Encoding::detect(&head, req.encoding)?;
        if encoding.is_wide() && len % 2 != 0 {
            return Err(Fault::data("Incomplete UTF-16 code unit at end of file."));
        }
        let start = page.resume.map_or(len, |pos| pos.offset);
        if page.resume.is_some()
            && (start == 0 || start > len || encoding.is_wide() && start % 2 != 0)
        {
            return Err(Fault::stale());
        }
        Ok(Self {
            input,
            encoding,
            head,
            block: Vec::new(),
            start,
            remaining: cap - probe,
        })
    }

    fn position(&self) -> u64 {
        self.start + self.block.len() as u64
    }

    fn refill(&mut self) -> Result<()> {
        let end = self.start;
        let uncached = end.saturating_sub(self.head.len() as u64);
        let mut n = end.min(BLOCK as u64);
        if self.remaining < uncached {
            n = n.min(self.remaining);
        }
        if self.encoding.is_wide() {
            n -= n % 2;
        }
        if n == 0 {
            return Err(Fault::scan());
        }
        self.start = end - n;
        self.block.resize(n as usize, 0);
        let cached = n.saturating_sub(uncached) as usize;
        if cached > 0 {
            let off = self.start as usize;
            self.block[..cached].copy_from_slice(&self.head[off..off + cached]);
        }
        if cached < self.block.len() {
            fetch(
                self.input,
                self.start + cached as u64,
                &mut self.block[cached..],
            )?;
            self.remaining -= n - cached as u64;
        }
        Ok(())
    }

    fn previous(&mut self, raw: &mut Vec<u8>) -> Result<bool> {
        raw.clear();
        if self.position() == 0 {
            return Ok(false);
        }
        let unit = if !self.encoding.is_wide() { 1 } else { 2 };
        loop {
            if self.block.is_empty() {
                self.refill()?;
            }
            // Ignore the possible terminator of the current physical line.
            let upto = self.block.len() - if raw.is_empty() { unit } else { 0 };
            let prefix = &self.block[..upto];
            let boundary = match self.encoding {
                Encoding::Utf8 | Encoding::Gbk | Encoding::Gb18030 | Encoding::Windows1252 => {
                    memrchr(b'\n', prefix).map(|p| p + 1)
                }
                Encoding::Utf16Le => prefix
                    .chunks_exact(2)
                    .rposition(|s| s == [10, 0])
                    .map(|p| (p + 1) * 2),
                Encoding::Utf16Be => prefix
                    .chunks_exact(2)
                    .rposition(|s| s == [0, 10])
                    .map(|p| (p + 1) * 2),
            };
            let offset = boundary.unwrap_or(0);
            let bytes = &self.block[offset..];
            if raw.len() + bytes.len() > MAX_RECORD {
                return Err(Fault::limit(
                    "Physical line exceeds 8 MiB. Use the bytes view.",
                ));
            }
            let finished = boundary.is_some() || self.start == 0;
            if raw.is_empty() && finished {
                raw.extend_from_slice(bytes);
            } else {
                raw.extend(bytes.iter().rev());
                if finished {
                    raw.reverse();
                }
            }
            self.block.truncate(offset);
            if finished {
                break;
            }
        }
        self.input
            .decode_line(self.encoding, raw, self.position())?;
        if raw.len() > MAX_RECORD {
            return Err(source::record_limit(self.position()));
        }
        Ok(!raw.is_empty())
    }
}

pub(super) fn read(req: &Request, page: &Page, input: &Input) -> Result<Payload> {
    let mut reader = Reverse::new(input, req, page)?;
    if req.num("context").is_some() {
        return super::context::collect(req, page, reader.encoding, reader.position(), |buf| {
            Ok(reader.previous(buf)?.then_some(reader.position()))
        });
    }
    let mut index = page.resume.map_or(0, |p| p.index);
    let needle = req.s("contains").map(|s| Finder::new(s.as_bytes()));
    let mut buf = Vec::new();
    let mut next = || loop {
        let pos = Pos {
            index,
            offset: reader.position(),
            ..Default::default()
        };
        if !reader.previous(&mut buf)? {
            return Ok(None);
        }
        index += 1;
        let line = source::strip_eol(&buf);
        let at = At::ReverseLine {
            from_end: index,
            start: reader.position(),
            end: pos.offset,
        };
        if let Some(needle) = &needle {
            let Some(found) = needle.find(line) else {
                source::text(line, index)?;
                continue;
            };
            if let Some(radius) = req.num("snippet") {
                let hit = found..found + needle.needle().len();
                let item = snippet(
                    &buf,
                    hit,
                    radius.min(line.len() as u64) as usize,
                    reader.encoding,
                    index,
                    at,
                    pos.offset,
                )?;
                return Ok(Some((pos, item)));
            }
        }
        let value = source::text(line, index)?;
        let item = if req.metadata_only() {
            Item::Position { at }
        } else {
            Item::Located {
                at,
                value: value.into(),
            }
        };
        return Ok(Some((pos, item)));
    };
    if req.args.contains_key("count") {
        page.count(|| next().map(|item| item.is_some()))
    } else {
        page.collect(next)
    }
}
