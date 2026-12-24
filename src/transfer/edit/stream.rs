//! Scan literal and line selectors in bounded windows. A partial code point
//! stays with the next window. Only a needle's overlap and a short optional
//! preview survive between blocks, even for a line larger than memory.
use super::{text::preview, Action, LineChange, Patches};
use crate::{
    contract::Span,
    encoding::Encoding,
    error::{Fault, Result},
    source,
};
use memchr::memmem::Finder;
use std::{
    io::{Read, Seek, SeekFrom},
    rc::Rc,
};

struct Literal<'a> {
    pattern: Finder<'a>,
    old: &'a str,
    new: &'a str,
    bytes: Rc<[u8]>,
    expect: usize,
    found: usize,
    last_end: u64,
}
impl Literal<'_> {
    fn mismatch(&self) -> Fault {
        let actual = if self.found > self.expect {
            format!("more than {}", self.expect)
        } else {
            self.found.to_string()
        };
        Fault::new(
            "MATCH_COUNT",
            format!(
                "Expected {} matches, found {actual}. Narrow the literal or supply expect_matches.",
                self.expect
            ),
            4,
        )
    }
    fn scan(
        &mut self,
        window: &str,
        overlap: usize,
        base: u64,
        enc: Encoding,
        patches: &mut Patches,
    ) -> Result<()> {
        // Count only matches ending in the new block. Advance one byte at a
        // time after a hit so overlapping starts cannot masquerade as unique.
        let mut cursor = (overlap + 1).saturating_sub(self.old.len());
        let mut last = 0;
        let mut byte = base;
        while let Some(index) = self.pattern.find(&window.as_bytes()[cursor..]) {
            let at = cursor + index;
            self.found += 1;
            if self.found > self.expect {
                return Err(self.mismatch());
            }
            byte += enc.source_len(&window[last..at]) as u64;
            if byte < self.last_end {
                return Err(overlap_error());
            }
            self.last_end = byte + enc.source_len(self.old) as u64;
            patches.push(
                Span {
                    start: byte,
                    end: self.last_end,
                },
                self.bytes.clone(),
                patches.show.then(|| preview(self.old, self.new)),
            )?;
            last = at;
            cursor = at + 1;
        }
        Ok(())
    }
}

fn overlap_error() -> Fault {
    Fault::new(
        "OVERLAP",
        "Editing ranges overlap. Use more specific selectors.",
        4,
    )
}

fn line_body(value: Option<&str>, eol: &str, ending: &str) -> String {
    let Some(value) = value else {
        return String::new();
    };
    // Line replacement owns the final separator. Accept one pasted trailing
    // newline without creating a spurious blank line.
    let value = value
        .strip_suffix("\r\n")
        .or_else(|| value.strip_suffix('\n'))
        .unwrap_or(value);
    let mut out = value.replace("\r\n", "\n");
    if eol != "\n" {
        out = out.replace('\n', eol);
    }
    out.push_str(ending);
    out
}

struct Lines<'a> {
    selections: Vec<(Span, LineChange<'a>)>,
    index: u64,
    start: Option<u64>,
    eol: &'static str,
    first_eol: &'static str,
    split_cr: bool,
    sample: String,
}
impl Lines<'_> {
    fn scan(
        &mut self,
        text: &str,
        mut byte: u64,
        final_block: bool,
        enc: Encoding,
        patches: &mut Patches,
    ) -> Result<()> {
        for piece in text.split_inclusive('\n') {
            let Some(&(span, body)) = self.selections.last() else {
                break;
            };
            if self.index == span.start && self.start.is_none() {
                self.start = Some(byte);
            }
            if patches.show && matches!(body, LineChange::Replace(_)) && self.start.is_some() {
                let available = 97usize.saturating_sub(self.sample.chars().count());
                self.sample.extend(piece.chars().take(available));
            }
            byte += enc.source_len(piece) as u64;
            let ending = if piece.ends_with("\r\n") || self.split_cr && piece == "\n" {
                "\r\n"
            } else if piece.ends_with('\n') {
                "\n"
            } else {
                ""
            };
            self.split_cr = piece.ends_with('\r');
            if !ending.is_empty() {
                self.eol = ending;
            } else if !final_block {
                continue;
            }
            if self.index == span.start {
                self.first_eol = self.eol;
            }
            self.index += 1;
            if self.index == span.end {
                let start = self.start.take().ok_or_else(overlap_error)?;
                // Insert at a line boundary without rewriting the anchor. If
                // EOF has no terminator, put the separator *before* the new
                // last line so the resulting file still has no final newline.
                let (range, value, insert) = match body {
                    LineChange::Replace(body) => (
                        Span { start, end: byte },
                        line_body(body, self.eol, ending),
                        None,
                    ),
                    LineChange::Before(s) => (
                        Span { start, end: start },
                        line_body(Some(s), self.first_eol, self.first_eol),
                        Some("before"),
                    ),
                    LineChange::After(s) => {
                        let mut value = line_body(Some(s), self.eol, ending);
                        if ending.is_empty() {
                            value.insert_str(0, self.eol);
                        }
                        (
                            Span {
                                start: byte,
                                end: byte,
                            },
                            value,
                            Some("after"),
                        )
                    }
                };
                let mut info = if patches.show {
                    preview(&self.sample, &value)
                } else {
                    serde_json::json!({})
                };
                info["first"] = (span.start + 1).into();
                info["last"] = span.end.into();
                if let Some(how) = insert {
                    info["insert"] = how.into();
                }
                patches.push(range, enc.encode(&value)?.into(), Some(info))?;
                self.selections.pop();
                self.sample.clear();
            }
        }
        Ok(())
    }
}

fn complete(block: &[u8], enc: Encoding) -> usize {
    match enc {
        Encoding::Utf16Le | Encoding::Utf16Be => {
            let n = block.len() & !1;
            let pair = [block[n - 2], block[n - 1]];
            let u = if enc == Encoding::Utf16Le {
                u16::from_le_bytes(pair)
            } else {
                u16::from_be_bytes(pair)
            };
            if (0xd800..=0xdbff).contains(&u) {
                n - 2
            } else {
                n
            }
        }
        _ => enc.complete_prefix(block),
    }
}

pub(super) fn locate(
    file: &mut (impl Read + Seek),
    len: u64,
    hint: Option<Encoding>,
    actions: &[Action],
    patches: &mut Patches,
) -> Result<Encoding> {
    let mut header = [0u8; 3];
    let prefix = &mut header[..len.min(3) as usize];
    file.read_exact(prefix)?;
    let enc = Encoding::detect(prefix, hint)?;
    let mut pos = Encoding::marker_len(prefix) as u64;
    file.seek(SeekFrom::Start(pos))?;
    let mut lines = Lines {
        selections: Vec::new(),
        index: 0,
        start: None,
        eol: "\n",
        first_eol: "\n",
        split_cr: false,
        sample: String::new(),
    };
    let mut literals = Vec::new();
    let mut overlap = 0;
    for action in actions {
        match action {
            Action::Lines(span, body) => lines.selections.push((*span, *body)),
            Action::Literal { old, new, count } => {
                overlap = overlap.max(old.len() - 1);
                literals.push(Literal {
                    pattern: Finder::new(old.as_bytes()),
                    old,
                    new,
                    bytes: enc.encode(new)?.into(),
                    expect: *count,
                    found: 0,
                    last_end: 0,
                });
            }
            _ => unreachable!(),
        }
    }
    lines
        .selections
        .sort_by_key(|(span, _)| std::cmp::Reverse(span.start));
    if lines
        .selections
        .windows(2)
        .any(|w| w[1].0.end > w[0].0.start)
    {
        return Err(overlap_error());
    }
    let window = (4 * source::BLOCK).max(2 * overlap);
    let mut buf = Vec::new();
    let mut pending = Vec::new();
    let mut tail = String::new();
    let mut first = true;
    while pos < len {
        let size = (len - pos).min(window as u64) as usize;
        let end = pos + size as u64 == len;
        buf.clear();
        buf.extend_from_slice(&pending);
        buf.resize(size, 0);
        file.read_exact(&mut buf[pending.len()..])?;
        pending.clear();
        let (text, n) = if enc == Encoding::Utf8 {
            let text = crate::transfer::utf8_window(&buf, end).ok_or_else(|| {
                if end {
                    source::invalid_utf8(pos)
                } else {
                    Fault::data("Invalid UTF-8. Check encoding or use bytes.")
                }
            })?;
            pending.extend_from_slice(&buf[text.len()..]);
            (text, text.len())
        } else {
            let n = if end { size } else { complete(&buf, enc) };
            pending.extend_from_slice(&buf[n..]);
            buf.truncate(n);
            enc.decode(&mut buf, pos)?;
            (source::text(&buf, pos)?, n)
        };
        if text.contains('\0') || first && text.starts_with("%PDF-") {
            return Err(Fault::unsupported("Use byte ranges for binary or container files. Extracted document positions are not byte offsets."));
        }
        first = false;
        if !lines.selections.is_empty() {
            lines.scan(text, pos, end, enc, patches)?;
        }
        if !literals.is_empty() {
            let shared = tail.len();
            let base = pos - enc.source_len(&tail) as u64;
            let slice = if shared == 0 {
                text
            } else {
                tail.push_str(text);
                &tail
            };
            for lit in &mut literals {
                lit.scan(slice, shared, base, enc, patches)?;
            }
            if !end {
                let mut i = slice.len().saturating_sub(overlap);
                while !slice.is_char_boundary(i) {
                    i -= 1;
                }
                if shared == 0 {
                    tail.push_str(&text[i..]);
                } else {
                    tail.drain(..i);
                }
            }
        }
        pos += n as u64;
    }
    if !lines.selections.is_empty() {
        return Err(Fault::arg(
            "The complete line range must exist in the original file.",
        ));
    }
    for lit in &literals {
        if lit.expect != lit.found {
            return Err(lit.mismatch());
        }
    }
    patches.sort(len)?;
    Ok(enc)
}
