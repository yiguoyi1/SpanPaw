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
use aho_corasick::packed::Searcher;
use memchr::memmem::Finder;
use std::{
    io::{Read, Seek, SeekFrom},
    ops::Range,
    rc::Rc,
};

// Use the last eight bytes of a short needle to avoid common indentation
// and field prefixes. Bound the displacement for long needles. A probe can
// start inside a UTF-8 character because the filter only sees bytes.
const MAX_SKIP: usize = 248;
fn probe(needle: &[u8]) -> &[u8] {
    let skip = needle.len().saturating_sub(8).min(MAX_SKIP);
    &needle[skip..needle.len().min(skip + 8)]
}

/// Only a filter for *possible starts*. The exact finders still check every
/// needle, including duplicates, same-start prefixes and overlapping hits.
/// Scanning a few KiB around each candidate amortizes the per-finder cost.
/// A dense block falls back to one uninterrupted pass per needle.
fn candidate_starts(buf: &[u8], filter: Option<&Searcher>, ranges: &mut Vec<Range<usize>>) {
    ranges.clear();
    if let Some(filter) = filter {
        let mut pos = 0;
        while pos < buf.len() {
            let Some(hit) = filter.find(&buf[pos..]) else {
                break;
            };
            // No needle starting at or beyond pos can precede the
            // earliest probe by more than MAX_SKIP bytes.
            let start = pos + hit.start().saturating_sub(MAX_SKIP);
            pos = (start + 4096).min(buf.len());
            ranges.push(start..pos);
            if ranges.len() == 8 {
                ranges.clear();
                ranges.push(0..buf.len());
                break;
            }
        }
    } else {
        ranges.push(0..buf.len());
    }
}

/// Physical line boundaries in the *decoded* sliding window. Keep only
/// offsets for the current block and its overlap, never a whole-file index.
/// Like a raw line copy the range includes the selected terminators.
#[derive(Default)]
struct LineWindow {
    first: u64,
    ends: Vec<usize>,
}
impl LineWindow {
    fn index(&mut self, text: &str) {
        self.ends.clear();
        self.ends
            .extend(memchr::memchr_iter(b'\n', text.as_bytes()).map(|p| p + 1));
    }
    fn offset(&self, line: u64, len: usize) -> usize {
        if line <= self.first {
            return 0;
        }
        usize::try_from(line - self.first - 1)
            .ok()
            .and_then(|n| self.ends.get(n))
            .copied()
            .unwrap_or(len)
    }
    fn advance(&mut self, bytes: usize) {
        self.first += self.ends.partition_point(|&p| p <= bytes) as u64;
    }
    fn total(&self, len: usize) -> u64 {
        self.first
            + self.ends.len() as u64
            + u64::from(len != self.ends.last().copied().unwrap_or(0))
    }
}

struct LiteralWindow<'a> {
    text: &'a str,
    base: u64,
    shared: usize,
    lines: Option<&'a LineWindow>,
}

struct Literal<'a> {
    index: Option<usize>,
    lines: Option<Span>,
    pattern: Finder<'a>,
    old: &'a str,
    new: &'a str,
    bytes: Rc<[u8]>,
    expect: Option<usize>,
    found: usize,
    last_end: u64,
}
impl Literal<'_> {
    fn mismatch(&self) -> Fault {
        let message = if let Some(expected) = self.expect {
            let actual = if self.found > expected {
                format!("more than {expected}")
            } else {
                self.found.to_string()
            };
            let unit = if expected == 1 { "match" } else { "matches" };
            format!("Expected {expected} {unit}, found {actual}. Check the literal and lines. Use old/new with expect_matches for a known count.")
        } else {
            "Expected at least one match for every literal. No changes made.".to_owned()
        };
        let e = Fault::new("MATCH_COUNT", message, 4);
        match self.index {
            Some(i) => e.at_edit(i),
            None => e,
        }
    }
    fn scan(
        &mut self,
        block: &LiteralWindow<'_>,
        starts: &[Range<usize>],
        enc: Encoding,
        patches: &mut Patches,
    ) -> Result<()> {
        // Count only matches ending in the new block. Advance one byte at a
        // time after a hit so overlapping starts cannot masquerade as unique.
        let window = block.text;
        let mut bounds = 0..window.len();
        if let (Some(span), Some(index)) = (self.lines, block.lines) {
            bounds = index.offset(span.start, window.len())..index.offset(span.end, window.len());
        }
        bounds.start = bounds
            .start
            .max((block.shared + 1).saturating_sub(self.old.len()));
        if bounds.len() < self.old.len() {
            return Ok(());
        }
        let mut last = 0;
        let mut byte = block.base;
        for span in starts {
            if span.start >= bounds.end {
                break;
            }
            let mut cursor = bounds.start.max(span.start);
            // A candidate in the last byte must see the rest of its needle.
            let end = (span.end + self.old.len() - 1).min(bounds.end);
            while cursor < span.end && cursor < end {
                let Some(index) = self.pattern.find(&window.as_bytes()[cursor..end]) else {
                    break;
                };
                let at = cursor + index;
                self.found += 1;
                if self.expect.is_some_and(|n| self.found > n) {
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
                    patches.show.then(|| {
                        let mut info = preview(self.old, self.new);
                        // Count LF ends at or before the first byte of the match.
                        // Edits later in this plan never shift original positions.
                        let index = block.lines.expect("preview line index");
                        let line =
                            index.first + index.ends.partition_point(|&p| p <= at) as u64 + 1;
                        info["line"] = line.into();
                        info
                    }),
                )?;
                last = at;
                cursor = at + 1;
            }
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

// Sort whole-line anchors in consumption order (pop from the end). Literal
// selectors only use lines to scope a search, so their hits need file bytes.
pub(super) fn line_selections<'a>(actions: &[Action<'a>]) -> Result<Vec<(Span, LineChange<'a>)>> {
    let mut lines: Vec<_> = actions
        .iter()
        .filter_map(|action| match action {
            Action::Lines(span, body) => Some((*span, *body)),
            _ => None,
        })
        .collect();
    lines.sort_unstable_by_key(|(span, _)| std::cmp::Reverse(span.start));
    for pair in lines.windows(2) {
        let (right, next) = pair[0];
        let (left, prev) = pair[1];
        // Inserting after the left range and editing at the beginning of
        // the next one would give both byte patches the same start.
        if left.end > right.start
            || left.end == right.start
                && matches!(prev, LineChange::After(_))
                && !matches!(next, LineChange::After(_))
        {
            return Err(overlap_error());
        }
    }
    Ok(lines)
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

// Deleting a prefix can expose a marker. Separate edits can also form one
// across a splice. Only inspect the first three result bytes, never the body.
fn literal_prefix(file: &mut (impl Read + Seek), len: u64, patches: &Patches) -> Result<bool> {
    if patches.items.first().is_none_or(|p| p.range.start >= 3) {
        return Ok(false);
    }
    let mut head = [0; 3];
    let mut used = 0;
    let mut at = 0;
    let spans = patches
        .items
        .iter()
        .map(|p| (p.range.start, p.range.end, p.data.as_ref()));
    for (start, end, data) in spans.chain(std::iter::once((len, len, &[][..]))) {
        let keep = (start - at).min((head.len() - used) as u64) as usize;
        if keep != 0 {
            file.seek(SeekFrom::Start(at))?;
            file.read_exact(&mut head[used..used + keep])?;
            used += keep;
        }
        let n = data.len().min(head.len() - used);
        head[used..used + n].copy_from_slice(&data[..n]);
        used += n;
        if used == head.len() {
            break;
        }
        at = end;
    }
    Ok(Encoding::marker(&head[..used]).is_some())
}

pub(super) fn locate(
    file: &mut (impl Read + Seek),
    len: u64,
    hint: Option<Encoding>,
    actions: &[Action],
    patches: &mut Patches,
) -> Result<(Encoding, bool)> {
    let mut header = [0u8; 3];
    let prefix = &mut header[..len.min(3) as usize];
    file.read_exact(prefix)?;
    let enc = Encoding::detect(prefix, hint)?;
    let marker = Encoding::marker_len(prefix);
    let mut pos = marker as u64;
    let mut lines = Lines {
        selections: line_selections(actions)?,
        index: 0,
        start: None,
        eol: "\n",
        first_eol: "\n",
        split_cr: false,
        sample: String::new(),
    };
    let mut literals = Vec::new();
    let mut overlap = 0;
    for (i, action) in actions.iter().enumerate() {
        match action {
            Action::Lines(..) => continue,
            Action::Literal {
                old,
                new,
                count,
                lines,
            } => {
                overlap = overlap.max(old.len() - 1);
                literals.push(Literal {
                    index: (actions.len() > 1).then_some(i + 1),
                    lines: *lines,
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
    // Amortize setup over many needles and a large file. The packed
    // implementation returns None on unsupported CPUs.
    let mut filter = if len >= 512 * 1024 && literals.len() >= 32 {
        let mut keys: Vec<_> = literals
            .iter()
            .map(|lit| probe(lit.old.as_bytes()))
            .collect();
        keys.sort_unstable();
        keys.dedup();
        Searcher::new(keys)
    } else {
        None
    };
    let mut scopes =
        (patches.show || literals.iter().any(|lit| lit.lines.is_some())).then(LineWindow::default);
    let mut total_lines = 0;
    let mut starts = Vec::new();
    let window = (4 * source::BLOCK).max(2 * overlap);
    let mut buf = Vec::new();
    // Feed the probe into the first window. This avoids a rewind and
    // leaves the three-byte scan allowance for a possible splice check.
    let mut pending = prefix[marker..].to_vec();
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
            if let Some(index) = &mut scopes {
                index.index(slice);
                if end {
                    total_lines = index.total(slice.len());
                }
            }
            candidate_starts(slice.as_bytes(), filter.as_ref(), &mut starts);
            if filter.is_some() && starts.len() == 1 && starts[0] == (0..slice.len()) {
                // Stop paying for a filter that admits the entire block.
                filter = None;
            }
            if !starts.is_empty() {
                let block = LiteralWindow {
                    text: slice,
                    base,
                    shared,
                    lines: scopes.as_ref(),
                };
                for lit in &mut literals {
                    lit.scan(&block, &starts, enc, patches)?;
                }
            }
            if !end {
                let mut i = slice.len().saturating_sub(overlap);
                while !slice.is_char_boundary(i) {
                    i -= 1;
                }
                if let Some(index) = &mut scopes {
                    index.advance(i);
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
        if lit.lines.is_some_and(|span| span.end > total_lines) {
            let e = Fault::arg("The complete line range must exist in the original file.");
            return Err(match lit.index {
                Some(i) => e.at_edit(i),
                None => e,
            });
        }
        if lit.expect.map_or(lit.found == 0, |n| n != lit.found) {
            return Err(lit.mismatch());
        }
    }
    patches.sort(len)?;
    let literal = marker == 0 && literal_prefix(file, len, patches)?;
    Ok((enc, literal))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn candidate_starts_keep_matches_across_probe_and_chunk_boundaries() {
        let mut buf = vec![0; 600_000];
        let keys: Vec<_> = (1..=64)
            .map(|n| format!("{}🌐{n:02}尾", "x".repeat(n * 5)))
            .collect();
        let filter = Searcher::new(keys.iter().map(|s| probe(s.as_bytes())));
        let mut wanted = Vec::new();
        for (i, s) in keys.iter().enumerate() {
            let at = (i + 1) * 4096 - (i % 7);
            buf[at..at + s.len()].copy_from_slice(s.as_bytes());
            wanted.push(at);
        }
        let mut ranges = Vec::new();
        for start in (0..buf.len()).step_by(16384) {
            let end = (start + 16384 + 360).min(buf.len());
            candidate_starts(&buf[start..end], filter.as_ref(), &mut ranges);
            for &at in wanted.iter().filter(|&&at| at >= start && at + 350 <= end) {
                assert_eq!(
                    ranges.iter().filter(|r| r.contains(&(at - start))).count(),
                    1
                );
            }
        }
    }

    #[test]
    fn candidate_starts_cover_overlaps_and_skip_empty_blocks_when_supported() {
        let keys = [
            "prefix",
            "prefix-long",
            "fix-long",
            "x-long",
            "中文🌐",
            "文🌐",
        ];
        let filter = Searcher::new(keys.iter().map(|k| probe(k.as_bytes())));
        let mut ranges = Vec::new();
        let mut bytes = vec![b'.'; 256 * 1024];
        candidate_starts(&bytes, filter.as_ref(), &mut ranges);
        if filter.is_some() {
            assert!(ranges.is_empty());
        } else {
            assert_eq!(ranges.len(), 1);
            assert_eq!(ranges[0], 0..bytes.len());
        }
        for (i, word) in [
            (0, "prefix-long"),
            (4095, "中文🌐"),
            (8191, "prefix-long"),
            (15000, "prefix-long"),
            (256 * 1024 - 6, "prefix"),
        ] {
            bytes[i..i + word.len()].copy_from_slice(word.as_bytes());
        }
        for matcher in [filter.as_ref(), None] {
            candidate_starts(&bytes, matcher, &mut ranges);
            for pat in keys {
                for at in memchr::memmem::find_iter(&bytes, pat.as_bytes()) {
                    assert_eq!(ranges.iter().filter(|r| r.contains(&at)).count(), 1);
                }
            }
        }
        candidate_starts(
            &"prefix".repeat(12000).into_bytes(),
            filter.as_ref(),
            &mut ranges,
        );
        assert!(ranges.windows(2).all(|p| p[0].end <= p[1].start));
        assert_eq!(ranges.last().unwrap().end, 72000);
    }
}
