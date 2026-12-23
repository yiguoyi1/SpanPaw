//! Skip complete lines in the original encoding. The ordinary reader still
//! handles every candidate, split record, invalid line and final unterminated line.
mod parallel;
use crate::{
    checkpoints::Checkpoints, contract::Span, encoding::Encoding, error::Result, scope::Scope,
    source::Input,
};
use memchr::{memchr_iter, memmem::Finder, memrchr};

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
        let checked = &prefix[..memchr::memchr(0, prefix).unwrap_or(prefix.len())];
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
