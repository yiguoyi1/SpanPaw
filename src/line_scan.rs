//! Skip complete lines in the original encoding. The ordinary reader still
//! handles every candidate, split record, invalid line and final unterminated line.
mod parallel;
use crate::{
    checkpoints::Checkpoints, contract::Span, encoding::Encoding, error::Result, scope::Scope,
    source::Input,
};
use memchr::{memchr_iter, memmem::Finder, memrchr};

type Visit<'a> = dyn FnMut(u64, &[u8], u64, u64) -> Result<()> + 'a;
enum Collect<'a> {
    Count(&'a mut u64),
    Counts(&'a [Finder<'a>], &'a mut [u64]),
    Ranges(&'a mut Visit<'a>),
}

/// Share validation and physical reads across independent line counts.
/// Repeated literals share a finder too. Preserve normal decoder handling
/// for legacy encodings and literals which can cross a physical terminator.
pub(crate) fn counts(input: &mut Input, terms: &[&str]) -> Result<Option<Vec<u64>>> {
    if terms.is_empty()
        || terms
            .iter()
            .any(|s| s.is_empty() || s.contains(['\r', '\n']))
        || input.encoding()? != Encoding::Utf8
    {
        return Ok(None);
    }
    let mut unique: Vec<Finder<'_>> = Vec::new();
    let mut order = Vec::with_capacity(terms.len());
    for term in terms {
        let raw = term.as_bytes();
        let index = unique
            .iter()
            .position(|f| f.needle() == raw)
            .unwrap_or_else(|| {
                unique.push(Finder::new(raw));
                unique.len() - 1
            });
        order.push(index);
    }
    let mut totals = vec![0; unique.len()];
    let mut reader = LineScan::new(Encoding::Utf8, Some(terms[0]), None);
    reader.collect(input, None, Collect::Counts(&unique, &mut totals))?;
    Ok(Some(order.into_iter().map(|i| totals[i]).collect()))
}

pub struct LineScan<'a> {
    encoding: Encoding,
    pattern: Option<Finder<'a>>,
    parallel: Option<&'a Scope>,
}

impl<'a> LineScan<'a> {
    pub fn new(encoding: Encoding, text: Option<&'a str>, parallel: Option<&'a Scope>) -> Self {
        // A raw byte hit may straddle a legacy multi-byte scalar. Decode
        // the candidate lines instead of evading validation on a miss.
        let pattern = text.filter(|_| encoding.legacy().is_none()).map(|s| {
            if encoding == Encoding::Utf8 {
                return Finder::new(s.as_bytes());
            }
            let bytes: Vec<u8> = s
                .encode_utf16()
                .flat_map(|c| {
                    if encoding == Encoding::Utf16Le {
                        c.to_le_bytes()
                    } else {
                        c.to_be_bytes()
                    }
                })
                .collect();
            Finder::new(&bytes).into_owned()
        });
        Self {
            encoding,
            pattern,
            parallel,
        }
    }

    /// An unbounded scan can validate complete UTF-8 blocks once. Pass raw
    /// adjacent hits together, preserving line numbers and the original BOM.
    /// Other encodings and patterns that can see a physical terminator use
    /// the ordinary decoder. Return the line at which it should resume.
    pub fn matching_prefix(
        &mut self,
        input: &mut Input,
        points: Option<&mut Checkpoints>,
        mut emit: impl FnMut(u64, &[u8], u64, u64) -> Result<()>,
    ) -> Result<u64> {
        self.collect(input, points, Collect::Ranges(&mut emit))
    }

    pub fn count_prefix(
        &mut self,
        input: &mut Input,
        points: Option<&mut Checkpoints>,
        total: &mut u64,
    ) -> Result<u64> {
        self.collect(input, points, Collect::Count(total))
    }

    fn collect(
        &mut self,
        input: &mut Input,
        mut points: Option<&mut Checkpoints>,
        mut output: Collect<'_>,
    ) -> Result<u64> {
        let Some(needle) = &self.pattern else {
            return Ok(0);
        };
        if self.encoding != Encoding::Utf8
            || input.position() != 0
            || needle.needle().is_empty()
            || memchr::memchr2(b'\r', b'\n', needle.needle()).is_some()
        {
            return Ok(0);
        }
        let allow_nul = input.allows_nul();
        let mut index = 0;
        let mut split = Vec::new();
        loop {
            if input.position() >= 1024 * 1024 {
                if let Some(scope) = self.parallel.take() {
                    index = parallel::advance(
                        scope,
                        input,
                        self.encoding,
                        Some(needle),
                        index,
                        u64::MAX,
                        points.as_deref_mut(),
                    )?;
                }
            }
            let base = input.position();
            let file_start = base == 0 && !input.starts_in_data;
            let data = input.scan_block()?;
            if data.is_empty() {
                break;
            }
            let data = &data[..data.len().min(crate::source::SCAN_BLOCK)];
            // Input::encoding has already assembled any split UTF-8 marker.
            // Skip it for matching only. Ranges still own the original bytes.
            let marker = if file_start {
                Encoding::marker_len(data)
            } else {
                0
            };
            let (used, rows) = checked_prefix(data, u64::MAX, true, allow_nul);
            if used > 0 {
                let hits = match &mut output {
                    Collect::Count(total) => {
                        let n = matched_lines(&data[marker..used], needle);
                        **total += n;
                        n
                    }
                    Collect::Counts(terms, totals) => {
                        for (finder, n) in terms.iter().zip(totals.iter_mut()) {
                            *n += matched_lines(&data[marker..used], finder);
                        }
                        0
                    }
                    Collect::Ranges(emit) => {
                        matching_runs(&data[..used], marker, base, index, needle, emit)?
                    }
                };
                // Many hits in the first block rule out a long empty prefix.
                if hits > 1 {
                    self.parallel = None;
                }
                input.advance(used);
                index += rows;
            } else {
                // Split line, invalid input or the last line without LF.
                // Retain the slow reader's size, NUL and UTF-8 diagnostics.
                if !input.raw_line(&mut split)? {
                    break;
                }
                index += 1;
                input.check_nul(&split)?;
                let line = crate::source::strip_eol(&split[marker..]);
                crate::source::text(line, index)?;
                match &mut output {
                    Collect::Counts(terms, totals) => {
                        for (finder, n) in terms.iter().zip(totals.iter_mut()) {
                            *n += u64::from(finder.find(line).is_some());
                        }
                    }
                    Collect::Count(total) if needle.find(line).is_some() => **total += 1,
                    Collect::Ranges(emit) if needle.find(line).is_some() => {
                        emit(base, &split, index, 1)?
                    }
                    _ => {}
                }
            }
            if let Some(hints) = points.as_deref_mut() {
                hints.record(index, input.position());
            }
        }
        Ok(index)
    }

    pub fn skip(
        &mut self,
        input: &mut Input,
        mut index: u64,
        span: Span,
        mut points: Option<&mut Checkpoints>,
    ) -> Result<u64> {
        while index < span.end {
            let before = index < span.start;
            if !before && self.pattern.is_none() {
                break;
            }
            // Probe the head normally so early matches never pay for workers.
            if input.position() >= 1024 * 1024 {
                if let Some(scope) = self.parallel.take() {
                    let limit = if before { span.start } else { span.end };
                    let needle = if before { None } else { self.pattern.as_ref() };
                    index = parallel::advance(
                        scope,
                        input,
                        self.encoding,
                        needle,
                        index,
                        limit,
                        points.as_deref_mut(),
                    )?;
                }
            }
            let block = input.scan_block()?;
            // Even an unaligned UTF-16 hit merely sends one extra candidate to
            // the decoded reader. A miss may discard only whole validated lines.
            let stop = if before {
                block.len()
            } else {
                self.pattern
                    .as_ref()
                    .and_then(|p| p.find(block))
                    .unwrap_or(block.len())
            };
            let block_len = block.len();
            let (consumed, lines) = prefix(&block[..stop], self.encoding, index, span);
            if consumed == 0 {
                break;
            }
            input.advance(consumed);
            index += lines;
            if let Some(points) = points.as_deref_mut() {
                points.record(index, input.position());
            }
            if consumed < block_len {
                break;
            }
        }
        Ok(index)
    }
}

/// Counting only needs the end of a matching line. No search for its
/// start, gap row numbers, range collection or callbacks per hit.
fn matched_lines(mut rest: &[u8], needle: &Finder<'_>) -> u64 {
    let mut hits = 0;
    while let Some(at) = needle.find(rest) {
        let tail = &rest[at + needle.needle().len()..];
        rest = &tail[memchr::memchr(b'\n', tail).expect("terminated line") + 1..];
        hits += 1;
    }
    hits
}

/// The input ends at a validated LF. Jump past the whole matching line
/// before looking for another occurrence. A needle cannot cross a newline.
fn matching_runs(
    data: &[u8],
    mut from: usize,
    base: u64,
    index: u64,
    needle: &Finder<'_>,
    emit: &mut impl FnMut(u64, &[u8], u64, u64) -> Result<()>,
) -> Result<u64> {
    let (mut at, mut first, mut hits) = (0, 0, 0);
    let mut row = index + 1;
    let mut first_row = row;
    while let Some(offset) = needle.find(&data[from..]) {
        let found = from + offset;
        if let Some(lf) = memrchr(b'\n', &data[at..found]) {
            if at != first {
                emit(
                    base + first as u64,
                    &data[first..at],
                    first_row,
                    row - first_row,
                )?;
            }
            first = at + lf + 1;
            row += memchr_iter(b'\n', &data[at..first]).count() as u64;
            first_row = row;
        }
        let end = found + needle.needle().len();
        at = end + memchr::memchr(b'\n', &data[end..]).expect("terminated line") + 1;
        from = at;
        row += 1;
        hits += 1;
    }
    if at != first {
        emit(
            base + first as u64,
            &data[first..at],
            first_row,
            row - first_row,
        )?;
    }
    Ok(hits)
}

/// Skip only complete, equal, validated lines. The next candidate (including
/// CRLF vs LF and a split last line) still goes through both text decoders.
pub fn skip_equal(
    left: &mut Input,
    right: &mut Input,
    encoding: Encoding,
    mut index: u64,
    span: Span,
) -> Result<u64> {
    if encoding.legacy().is_some() {
        return Ok(index);
    }
    while index < span.end {
        let a = left.scan_block()?;
        let b = right.scan_block()?;
        let len = a.len().min(b.len());
        let (a, b) = (&a[..len], &b[..len]);
        let same = if a == b {
            len
        } else {
            a.iter().zip(b).take_while(|(x, y)| x == y).count()
        };
        let (consumed, lines) = prefix(&a[..same], encoding, index, span);
        if consumed == 0 {
            break;
        }
        left.advance(consumed);
        right.advance(consumed);
        index += lines;
        if consumed < len {
            break;
        }
    }
    Ok(index)
}

fn prefix(bytes: &[u8], encoding: Encoding, index: u64, span: Span) -> (usize, u64) {
    let before = index < span.start;
    let limit = if before { span.start } else { span.end } - index;
    if !before && encoding == Encoding::Utf8 {
        return utf8_prefix(bytes, limit, true);
    }
    raw_prefix(bytes, encoding, limit)
}

/// Locate complete physical lines without transforming the bytes. Any
/// unusual UTF-16 sequence remains available to the ordinary raw reader.
pub fn raw_prefix(bytes: &[u8], encoding: Encoding, limit: u64) -> (usize, u64) {
    match encoding {
        Encoding::Utf8 | Encoding::Gbk | Encoding::Gb18030 | Encoding::Windows1252 => {
            utf8_prefix(bytes, limit, false)
        }
        Encoding::Utf16Le => wide_prefix::<true>(bytes, limit),
        Encoding::Utf16Be => wide_prefix::<false>(bytes, limit),
    }
}

fn utf8_prefix(bytes: &[u8], limit: u64, validate: bool) -> (usize, u64) {
    checked_prefix(bytes, limit, validate, false)
}

fn checked_prefix(bytes: &[u8], limit: u64, validate: bool, allow_nul: bool) -> (usize, u64) {
    let Some(last) = memrchr(b'\n', bytes) else {
        return (0, 0);
    };
    let mut prefix = &bytes[..=last];
    let mut count = memchr_iter(b'\n', prefix).count() as u64;
    if count > limit {
        let end = memchr_iter(b'\n', prefix).nth(limit as usize - 1).unwrap();
        prefix = &prefix[..=end];
        count = limit;
    }
    // The original UTF-8 reader checks only lines in the requested range.
    if validate {
        // Keep a NUL-bearing line for the decoder. Unmarked UTF-16 often
        // passes UTF-8 validation, including in parallel and pipe scans.
        let checked = if allow_nul {
            prefix
        } else {
            &prefix[..memchr::memchr(0, prefix).unwrap_or(prefix.len())]
        };
        let valid = match simdutf8::compat::from_utf8(checked) {
            Ok(_) => checked,
            Err(bad) => &checked[..bad.valid_up_to()],
        };
        if valid.len() != prefix.len() {
            let len = memrchr(b'\n', valid).map_or(0, |i| i + 1);
            return (len, memchr_iter(b'\n', valid).count() as u64);
        }
    }
    (prefix.len(), count)
}

fn wide_prefix<const LE: bool>(bytes: &[u8], limit: u64) -> (usize, u64) {
    let (start, mut consumed, mut count) = wide_blocks::<LE>(bytes, limit);
    let mut expect_low = false;
    for (i, pair) in bytes[start..].chunks_exact(2).enumerate() {
        let pair = [pair[0], pair[1]];
        let unit = if LE {
            u16::from_le_bytes(pair)
        } else {
            u16::from_be_bytes(pair)
        };
        // Every high surrogate needs exactly one low surrogate. A broken
        // pair leaves the entire line untouched for the usual byte diagnostic.
        if (0xdc00..=0xdfff).contains(&unit) != expect_low {
            break;
        }
        expect_low = (0xd800..=0xdbff).contains(&unit);
        if unit == 10 {
            consumed = start + (i + 1) * 2;
            count += 1;
            if count == limit {
                break;
            }
        }
    }
    (consumed, count)
}

/// (validated bytes, last complete line end, number of completed lines).
/// The scalar loop handles the final block, range boundary and malformed input.
fn wide_blocks<const LE: bool>(bytes: &[u8], limit: u64) -> (usize, usize, u64) {
    #[cfg(target_arch = "x86_64")]
    if bytes.len() >= 256 && is_x86_feature_detected!("avx2") && is_x86_feature_detected!("popcnt")
    {
        // SAFETY: both features are checked before entering the vectorized code.
        return unsafe { wide_avx2::<LE>(bytes, limit) };
    }
    let _ = (bytes, limit);
    (0, 0, 0)
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,popcnt")]
unsafe fn wide_avx2<const LE: bool>(bytes: &[u8], limit: u64) -> (usize, usize, u64) {
    use std::arch::x86_64::*;
    let unit = |x: u16| if LE { x as i16 } else { x.swap_bytes() as i16 };
    let mask = _mm256_set1_epi16(unit(0xfc00));
    let high = _mm256_set1_epi16(unit(0xd800));
    let low = _mm256_set1_epi16(unit(0xdc00));
    let lf = _mm256_set1_epi16(unit(10));
    let (mut start, mut end, mut count) = (0, 0, 0);
    let mut carry = 0;
    for chunk in bytes.chunks_exact(32) {
        // SAFETY: the iterator guarantees 32 readable bytes, no alignment needed.
        let v = unsafe { _mm256_loadu_si256(chunk.as_ptr().cast()) };
        let tag = _mm256_and_si256(v, mask);
        // Each equal 16-bit lane sets two adjacent bits. Low surrogates
        // must coincide exactly with high surrogates shifted by one lane.
        let hi = _mm256_movemask_epi8(_mm256_cmpeq_epi16(tag, high)) as u32;
        let lo = _mm256_movemask_epi8(_mm256_cmpeq_epi16(tag, low)) as u32;
        let endings = _mm256_movemask_epi8(_mm256_cmpeq_epi16(v, lf)) as u32;
        let next = count + (endings.count_ones() / 2) as u64;
        if (hi << 2 | carry) != lo || next >= limit {
            break;
        }
        carry = hi >> 30;
        start += 32;
        if endings != 0 {
            end = start - endings.leading_zeros() as usize;
        }
        count = next;
    }
    // Revisit a pending high surrogate together with the remaining bytes.
    (if carry != 0 { start - 2 } else { start }, end, count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matched_runs_preserve_raw_boundaries_across_refills_and_count_each_line_once() {
        use crate::source::{Input, Scan, BLOCK};
        let tmp = tempfile::tempdir_in(
            std::env::var_os("TEST_TMPDIR")
                .map(std::path::PathBuf::from)
                .unwrap_or_else(std::env::temp_dir),
        )
        .unwrap();
        let scope = Scope::open(tmp.path(), false, None).unwrap();
        let mut data = b"\xef\xbb\xbfmatch match\r\nmatch\nskip\n".to_vec();
        data.resize(BLOCK - 2, b'.');
        data.extend_from_slice(b"match\nmatch\r\nskipped\nlast match");
        std::fs::write(tmp.path().join("input"), &data).unwrap();
        let mut input = Input::open(&scope, "input", Scan::new(None), None).unwrap();
        let mut lines = LineScan::new(input.encoding().unwrap(), Some("match"), None);
        let mut hits = vec![];
        let mut rows = 0;
        let scanned = lines
            .matching_prefix(&mut input, None, |start, raw, row, count| {
                assert_eq!(raw, &data[start as usize..start as usize + raw.len()]);
                assert_eq!(
                    row,
                    1 + data[..start as usize]
                        .iter()
                        .filter(|&&x| x == b'\n')
                        .count() as u64
                );
                hits.push((row, count));
                rows += count;
                Ok(())
            })
            .unwrap();
        assert_eq!(hits[0], (1, 2));
        assert_eq!(rows, 5);
        assert_eq!(scanned, 7);
        assert!(input.finished());

        // The same bytes can be a whole file or the interior of an export.
        for (starts_in_data, markers) in [(false, 0), (true, 1)] {
            let mut input = Input::open(&scope, "input", Scan::new(None), None).unwrap();
            input.starts_in_data = starts_in_data;
            let totals = counts(&mut input, &["\u{feff}", "match"]).unwrap();
            assert_eq!(totals, Some(vec![markers, 5]));
            assert!(input.finished());
        }
    }

    #[test]
    fn line_totals_do_not_depend_on_boundaries_of_adjacent_hits() {
        // Include a BOM at offset zero, a second one inside a line and
        // multiple overlapping occurrences of a pattern on the same line.
        let raw = "\u{feff}aaba\nabaaba\r\nababa\n\nother\u{feff}x\n".repeat(70);
        for key in ["a", "b", "aba", "aa", "ababa", "other", "X", "\u{feff}"] {
            let needle = Finder::new(key.as_bytes());
            for text in [raw.trim_start_matches('\u{feff}'), raw.as_str()] {
                let got = matched_lines(text.as_bytes(), &needle);
                let want = text.lines().filter(|line| line.contains(key)).count();
                assert_eq!(got, want as u64);
            }
        }
    }

    #[test]
    fn wide_steps_agree_with_decoding_lines_at_every_alignment() {
        // Move valid and broken pairs through the last lane, split the final
        // code unit, and include other units containing 0x0a in each position.
        for shift in 0..32 {
            let mut units = vec![0x41u16; shift];
            units.extend("Ǌ上扬\n🚀\u{0a33}漢\u{010a}\r\n".repeat(42).encode_utf16());
            for change in [None, Some(0xd800), Some(0xdc01), Some(10)] {
                let mut test = units.clone();
                if let Some(v) = change {
                    test[shift + 193] = v;
                }
                for (encoding, bytes) in [
                    (
                        Encoding::Utf16Le,
                        test.iter()
                            .flat_map(|c| c.to_le_bytes())
                            .collect::<Vec<_>>(),
                    ),
                    (
                        Encoding::Utf16Be,
                        test.iter()
                            .flat_map(|c| c.to_be_bytes())
                            .collect::<Vec<_>>(),
                    ),
                ] {
                    for cut in [0, 1, 2, 7, 25, 32, 99] {
                        let size = bytes.len() - cut;
                        for end in [1, 31, 36, 63, 100] {
                            let mut want = (0, 0);
                            for row in test[..size / 2].split_inclusive(|&c| c == 10) {
                                if row.last() != Some(&10)
                                    || char::decode_utf16(row.iter().copied()).any(|c| c.is_err())
                                {
                                    break;
                                }
                                want.0 += row.len() * 2;
                                want.1 += 1;
                                if want.1 == end {
                                    break;
                                }
                            }
                            let got = prefix(&bytes[..size], encoding, 0, Span { start: 0, end });
                            assert_eq!(
                                got, want,
                                "{encoding:?} shift={shift} change={change:?} cut={cut} end={end}"
                            );
                        }
                    }
                }
            }
        }
    }
}
