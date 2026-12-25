//! Match adjacent lines in either direction. A cursor names the start of the
//! window plus the number of lines to the center, so previous hits can be
//! replayed as context without returning them twice.
use super::{snippet, At, Input, Item, Page, Payload, Pos, Request};
use crate::{
    encoding::Encoding,
    error::{Fault, Result},
    source::{self, MAX_RECORD},
};
use memchr::memmem::Finder;
use serde_json::{json, Value};
use std::collections::VecDeque;

pub(super) fn forward(req: &Request, page: &Page, input: &mut Input) -> Result<Payload> {
    let enc = input.encoding()?;
    if let Some(pos) = page.resume {
        input.seek_text(pos.offset)?;
    }
    collect(req, page, enc, input.position(), |buf| {
        Ok(input.line(buf)?.then_some(input.position()))
    })
}

fn limit() -> Fault {
    Fault::limit("Context exceeds 8 MiB of text. Request fewer lines or a shorter snippet.")
}

pub(super) fn collect(
    req: &Request,
    page: &Page,
    enc: Encoding,
    edge: u64,
    mut read: impl FnMut(&mut Vec<u8>) -> Result<Option<u64>>,
) -> Result<Payload> {
    let mut window = Window::new(req, page.resume.unwrap_or_default(), edge)?;
    page.collect(|| window.next(enc, &mut read))
}

pub(super) struct Window<'a> {
    needle: Finder<'a>,
    count: usize,
    reverse: bool,
    radius: Option<u64>,
    index: u64,
    edge: u64,
    skip: u64,
    previous: VecDeque<(Pos, String)>,
    previous_bytes: usize,
    needed: usize,
    pending: VecDeque<(u64, Vec<u8>)>,
    buf: Vec<u8>,
}

impl<'a> Window<'a> {
    pub(super) fn new(req: &'a Request, pos: Pos, edge: u64) -> Result<Self> {
        let count = req.num("context").expect("validated context") as usize;
        if pos.other > count as u64 || pos.index > u64::MAX - count as u64 - 1 {
            return Err(Fault::stale());
        }
        Ok(Self {
            needle: Finder::new(req.s("contains").expect("validated search").as_bytes()),
            count,
            reverse: req.args.contains_key("reverse"),
            radius: req.num("snippet"),
            index: pos.index,
            edge,
            skip: pos.other,
            previous: VecDeque::with_capacity(count),
            previous_bytes: 0,
            needed: 0,
            pending: VecDeque::with_capacity(count),
            buf: Vec::new(),
        })
    }

    pub(super) fn next(
        &mut self,
        enc: Encoding,
        mut read: impl FnMut(&mut Vec<u8>) -> Result<Option<u64>>,
    ) -> Result<Option<(Pos, Value)>> {
        loop {
            let pos = Pos {
                index: self.index,
                offset: self.edge,
                ..Default::default()
            };
            let boundary = if let Some((end, raw)) = self.pending.pop_front() {
                self.buf = raw;
                end
            } else if let Some(end) = read(&mut self.buf)? {
                end
            } else {
                return Ok(None);
            };
            let (start, end) = (self.edge.min(boundary), self.edge.max(boundary));
            self.edge = boundary;
            self.index = self.index.checked_add(1).ok_or_else(Fault::stale)?;
            let line = source::strip_eol(&self.buf);
            let text = source::text(line, self.index)?;
            let found = if self.skip > 0 {
                self.skip -= 1;
                None
            } else {
                self.needle.find(line)
            };
            let result = if let Some(found) = found {
                if self.previous.len() != self.needed {
                    return Err(limit());
                }
                let at = if self.reverse {
                    At::ReverseLine {
                        from_end: self.index,
                        start,
                        end,
                    }
                } else {
                    At::LineRange {
                        line: self.index,
                        start,
                        end,
                    }
                };
                let radius = self.radius.unwrap_or(u64::MAX).min(line.len() as u64) as usize;
                let Item::Other(mut item) = snippet(
                    &self.buf,
                    found..found + self.needle.needle().len(),
                    radius,
                    enc,
                    self.index,
                    at,
                    end,
                )?
                else {
                    unreachable!()
                };
                let mut bytes = self.previous_bytes + item["value"].as_str().map_or(0, str::len);
                if bytes > MAX_RECORD {
                    return Err(limit());
                }
                let mut resume = self.previous.front().map_or(pos, |(p, _)| *p);
                resume.other = self.previous.len() as u64;
                let mut before = self
                    .previous
                    .iter()
                    .map(|(_, s)| Value::String(s.clone()))
                    .collect::<Vec<_>>();
                let mut after = Vec::with_capacity(self.count);
                let mut far = self.edge;
                for n in 0..self.count {
                    // Lookahead is also the next set of possible matches.
                    if self.pending.len() == n {
                        let mut raw = Vec::new();
                        let Some(boundary) = read(&mut raw)? else {
                            break;
                        };
                        self.pending.push_back((boundary, raw));
                    }
                    let (boundary, raw) = &self.pending[n];
                    far = *boundary;
                    let s = source::text(source::strip_eol(raw), self.index + n as u64 + 1)?;
                    bytes += s.len();
                    if bytes > MAX_RECORD {
                        return Err(limit());
                    }
                    after.push(Value::String(s.to_owned()));
                }
                if self.reverse {
                    before.reverse();
                    after.reverse();
                    std::mem::swap(&mut before, &mut after);
                }
                let mut block =
                    json!({"start":resume.offset.min(far),"end":resume.offset.max(far)});
                block["before"] = Value::Array(before);
                block["after"] = Value::Array(after);
                item["context"] = block;
                Some((resume, item))
            } else {
                None
            };
            // Carry at most one window of decoded neighbors. Reuse small
            // allocations and evict oversized history, never silently clip it.
            self.needed = (self.needed + 1).min(self.count);
            let mut saved = String::new();
            while self.previous.len() >= self.count || self.previous_bytes + text.len() > MAX_RECORD
            {
                let (_, mut old) = self.previous.pop_front().ok_or_else(limit)?;
                self.previous_bytes -= old.len();
                if old.capacity() <= 4096 {
                    old.clear();
                    saved = old;
                }
            }
            self.previous_bytes += text.len();
            saved.push_str(text);
            self.previous.push_back((pos, saved));
            if result.is_some() {
                return Ok(result);
            }
        }
    }
}
