//! Return one incident with adjacent lines in source order. On a fragmented
//! response the cursor records the first line of this window in scan order,
//! avoiding a new scan of the file prefix (or suffix for reverse searches).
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
    mut edge: u64,
    mut read: impl FnMut(&mut Vec<u8>) -> Result<Option<u64>>,
) -> Result<Payload> {
    let count = req.num("context").expect("validated context") as usize;
    let reverse = req.args.contains_key("reverse");
    let needle = Finder::new(req.s("contains").expect("validated search").as_bytes());
    let mut index = page.resume.map_or(0, |pos| pos.index);
    let mut buf = Vec::new();
    let mut previous = VecDeque::<(Pos, String)>::with_capacity(count);
    let mut bytes = 0usize;
    let mut needed = 0;
    page.collect(|| loop {
        let pos = Pos {
            index,
            offset: edge,
            ..Default::default()
        };
        let Some(boundary) = read(&mut buf)? else {
            return Ok(None);
        };
        let (start, end) = (edge.min(boundary), edge.max(boundary));
        edge = boundary;
        index += 1;
        let line = source::strip_eol(&buf);
        let Some(found) = needle.find(line) else {
            let text = source::text(line, index)?;
            // Do not retain arbitrarily large neighbors. If an evicted
            // line still belongs to a future match, fail explicitly.
            needed = (needed + 1).min(count);
            while previous.len() >= count || bytes + line.len() > MAX_RECORD {
                let (_, old) = previous.pop_front().ok_or_else(limit)?;
                bytes -= old.len();
            }
            bytes += line.len();
            previous.push_back((pos, text.to_owned()));
            continue;
        };
        if previous.len() != needed {
            return Err(limit());
        }
        let at = if reverse {
            At::ReverseLine {
                from_end: index,
                start,
                end,
            }
        } else {
            At::LineRange {
                line: index,
                start,
                end,
            }
        };
        let radius = req
            .num("snippet")
            .unwrap_or(u64::MAX)
            .min(line.len() as u64) as usize;
        let Item::Other(mut item) = snippet(
            &buf,
            found..found + needle.needle().len(),
            radius,
            enc,
            index,
            at,
            end,
        )?
        else {
            unreachable!()
        };
        bytes += item["value"].as_str().map_or(0, str::len);
        if bytes > MAX_RECORD {
            return Err(limit());
        }
        let resume = previous.front().map_or(pos, |(p, _)| *p);
        let mut before = previous
            .drain(..)
            .map(|(_, s)| Value::String(s))
            .collect::<Vec<_>>();
        let mut after = Vec::with_capacity(count);
        for n in 1..=count {
            let Some(boundary) = read(&mut buf)? else {
                break;
            };
            edge = boundary;
            let text = source::text(source::strip_eol(&buf), index + n as u64)?;
            bytes += text.len();
            if bytes > MAX_RECORD {
                return Err(limit());
            }
            after.push(Value::String(text.to_owned()));
        }
        if reverse {
            before.reverse();
            after.reverse();
            std::mem::swap(&mut before, &mut after);
        }
        let mut block = json!({"start":resume.offset.min(edge),"end":resume.offset.max(edge)});
        block["before"] = Value::Array(before);
        block["after"] = Value::Array(after);
        item["context"] = block;
        return Ok(Some((resume, Item::Other(item))));
    })
}
