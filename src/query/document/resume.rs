//! Short-lived proof of a fully validated UTF-8 array. A cursor is portable
//! and its checksum is public. Only exact continuations issued by this server
//! may skip validation. No file bytes, paths or query values are retained.
use super::{item, matched, probe, Rows};
use crate::{
    budget::Payload,
    contract::{Request, Span},
    encoding::Encoding,
    error::{Fault, Result},
    page::Page,
    query::Records,
    scope::change_time,
    source::{self, Input, BLOCK, MAX_DOCUMENT, MAX_RECORD},
};
use serde::de::IgnoredAny;
use std::{cell::RefCell, collections::VecDeque};

const CURSORS: usize = 64;

#[derive(Clone, Copy)]
pub(super) struct Bounds {
    first: u64,
    end: u64,
    eligible: bool,
}

impl Bounds {
    pub(super) fn validated(rows: &Rows<'_>) -> Self {
        debug_assert!(rows.enc == Encoding::Utf8);
        Self {
            first: rows.byte as u64,
            end: (rows.byte + rows.remaining.len()) as u64,
            eligible: rows.eligible,
        }
    }
}

struct Issued {
    token: String,
    version: String,
    changed: (i64, i64),
    bounds: Bounds,
}

pub(crate) struct Visit {
    changed: (i64, i64),
    pub(super) bounds: Option<Bounds>,
}

#[derive(Default)]
pub(crate) struct ArrayCache(RefCell<VecDeque<Issued>>);

impl ArrayCache {
    /// A hit identifies the already checked file format. Page::new must also
    /// bind this exact token to the requested view, pointer and predicates
    /// before using these positions. No file bytes are needed for this lookup.
    pub(crate) fn resume(&self, input: &Input, token: &str) -> Option<Visit> {
        let recent = self.0.borrow();
        let entry = recent.iter().rev().find(|entry| {
            entry.token == token && Some(entry.version.as_str()) == input.version.as_deref()
        })?;
        let changed = input.file().and_then(change_time)?;
        (changed == entry.changed).then_some(Visit {
            changed,
            bounds: Some(entry.bounds),
        })
    }

    pub(crate) fn begin(&self, input: &mut Input) -> Result<Option<Visit>> {
        if !input
            .len
            .is_some_and(|len| (2 * BLOCK as u64..=MAX_DOCUMENT as u64).contains(&len))
            || input.file().is_none()
            || input.encoding()? != Encoding::Utf8
        {
            return Ok(None);
        }
        Ok(input.file().and_then(change_time).map(|changed| Visit {
            changed,
            bounds: None,
        }))
    }

    /// Called only after the file handle and its current path both passed
    /// Input::verify. Check the stronger change indicator on exit too.
    pub(crate) fn finish(&self, input: &Input, visit: Visit, payload: &Payload) -> Result<()> {
        if input.file().and_then(change_time) != Some(visit.changed) {
            return Err(Fault::conflict());
        }
        if let (Some(token), Some(bounds), Some(version)) =
            (payload.next(), visit.bounds, &input.version)
        {
            let mut cursors = self.0.borrow_mut();
            if cursors.len() == CURSORS {
                cursors.pop_front();
            }
            cursors.push_back(Issued {
                token: token.to_owned(),
                version: version.clone(),
                changed: visit.changed,
                bounds,
            });
        }
        Ok(())
    }
}

/// Bound read-ahead using the preceding rows, while allowing a full scan
/// if the next row is larger than expected. One extra row establishes more.
/// Never use this estimate to identify a record or decide the end of input.
fn prefetch_end(req: &Request, pos: crate::page::Pos, bounds: Bounds) -> u64 {
    if pos.index == 0 || pos.fragment != 0 || req.args.contains_key("where") {
        return bounds.end;
    }
    let stride = (pos.offset - bounds.first).div_ceil(pos.index);
    let count = req.item_limit().saturating_add(1);
    let ahead = stride
        .saturating_mul(count)
        .min(bounds.end)
        .next_multiple_of(4096);
    (pos.offset + ahead).min(bounds.end)
}

/// A validated array can be scanned from a server-issued row boundary.
/// The closing bracket and any sibling keys are outside the read window.
pub(super) fn collect(
    input: &mut Input,
    req: &Request,
    page: &Page,
    span: Span,
    bounds: Bounds,
) -> Result<Payload> {
    let pos = page.resume.ok_or_else(Fault::stale)?;
    if !(bounds.first..bounds.end).contains(&pos.offset) || bounds.end > input.len.unwrap_or(0) {
        return Err(Fault::stale());
    }
    let mut records = Records::new(input, "jsonl", req)?;
    input.seek(pos.offset)?;
    let mut row = pos.index;
    let ahead = prefetch_end(req, pos, bounds);
    let window_end = |start: u64, need: usize| {
        if ahead.saturating_sub(start) >= need as u64 {
            ahead
        } else {
            bounds.end
        }
    };
    page.collect(|| {
        while row < span.end && input.position() < bounds.end {
            let buf = input.window(1, window_end(input.position(), 1))?;
            let gap = buf
                .iter()
                .take_while(|b| matches!(b, b' ' | b'\n' | b'\r' | b'\t' | b','))
                .count();
            if gap != 0 {
                input.advance(gap);
                continue;
            }
            let start = input.position();
            row += 1;
            let mut need = 1;
            loop {
                let bytes = input.window(need, window_end(start, need))?;
                let decision = if bounds.eligible {
                    probe(bytes, &mut records)
                } else {
                    None
                };
                let len = if let Some((_, len)) = &decision {
                    *len
                } else {
                    let mut stream =
                        serde_json::Deserializer::from_slice(bytes).into_iter::<IgnoredAny>();
                    match stream.next() {
                        Some(Ok(_)) => stream.byte_offset(),
                        Some(Err(e)) if e.is_eof() && start + (bytes.len() as u64) < bounds.end => {
                            if bytes.len() >= MAX_RECORD {
                                return Err(source::record_limit(start));
                            }
                            need = (bytes.len() * 2).clamp(BLOCK, MAX_RECORD);
                            continue;
                        }
                        _ => return Err(Fault::conflict()),
                    }
                };
                if len > MAX_RECORD {
                    return Err(source::record_limit(start));
                }
                let text = source::text(&bytes[..len], start)?;
                let value = matched(&mut records, text, decision.map(|(passed, _)| passed))?;
                input.advance(len);
                if let Some(value) = value {
                    return Ok(Some(item(req, row, start, input.position(), value)));
                }
                break;
            }
        }
        Ok(None)
    })
}
