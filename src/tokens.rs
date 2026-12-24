//! Exact ordinary o200k_base counting for serialized responses.
//! All heavy vocabulary preparation happens in build.rs.
mod splitter;
mod table;

use std::{cmp::Reverse, collections::BinaryHeap};
use table::bucket;
pub use table::MAX_PIECE;

static OFFSETS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/offsets.bin"));
static ENTRIES: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/entries.bin"));
static PAIRS: &[u8; 4 * table::PAIRS] = include_bytes!(concat!(env!("OUT_DIR"), "/pairs.bin"));

fn word(bytes: &[u8]) -> u32 {
    u32::from_le_bytes(bytes[..4].try_into().unwrap())
}

fn rank(bytes: &[u8]) -> Option<u32> {
    if let Some(index) = table::ascii_pair(bytes) {
        let id = word(&PAIRS[index * 4..]);
        return (id != u32::MAX).then_some(id);
    }
    if bytes.len() > MAX_PIECE {
        return None;
    }
    let slot = &OFFSETS[4 * bucket(bytes)..];
    let mut entries = &ENTRIES[word(slot) as usize..word(&slot[4..]) as usize];
    while !entries.is_empty() {
        let header = word(entries);
        let len = (header >> 24) as usize;
        if &entries[4..4 + len] == bytes {
            return Some(header & 0x00ff_ffff);
        }
        entries = &entries[4 + len..];
    }
    None
}

/// One live node per token, addressed by its original byte offset. An empty
/// interval marks a deleted node. Response bytes are capped at 16 MiB.
struct Node {
    prev: u32,
    end: u32,
}

#[derive(Default)]
struct Counter {
    nodes: Vec<Node>,
    // Lowest rank first, breaking ties at the leftmost occurrence.
    pairs: BinaryHeap<Reverse<(u32, u32, u32)>>,
}

impl Counter {
    fn offer(&mut self, bytes: &[u8], left: u32) {
        let right = self.nodes[left as usize].end as usize;
        if right < bytes.len() {
            let end = self.nodes[right].end;
            if let Some(id) = rank(&bytes[left as usize..end as usize]) {
                self.pairs.push(Reverse((id, left, end)));
            }
        }
    }

    fn count(&mut self, bytes: &[u8]) -> usize {
        if bytes.len() == 1 || rank(bytes).is_some() {
            return 1;
        }
        if bytes.len() == 2 {
            return 2;
        }
        if bytes.len() == 3 {
            // The full piece is absent, so at most one pair can merge.
            return if rank(&bytes[..2]).is_some() || rank(&bytes[1..]).is_some() {
                2
            } else {
                3
            };
        }
        if bytes.len() >= 64 && bytes[1..] == bytes[..bytes.len() - 1] {
            if let Some(n) = repeated(bytes) {
                return n;
            }
        }
        self.merge(bytes)
    }

    fn merge(&mut self, bytes: &[u8]) -> usize {
        self.nodes.clear();
        self.nodes.extend((0..bytes.len() as u32).map(|i| Node {
            prev: i.saturating_sub(1),
            end: i + 1,
        }));
        for i in 0..bytes.len() as u32 - 1 {
            self.offer(bytes, i);
        }
        let mut count = bytes.len();
        while let Some(Reverse((_, left, end))) = self.pairs.pop() {
            let right = self.nodes[left as usize].end;
            // A neighboring merge may have consumed either token since offer().
            if right == left || right >= end || self.nodes[right as usize].end != end {
                continue;
            }
            self.nodes[right as usize].end = right;
            self.nodes[left as usize].end = end;
            if let Some(next) = self.nodes.get_mut(end as usize) {
                next.prev = left;
            }
            count -= 1;
            if left != 0 {
                self.offer(bytes, self.nodes[left as usize].prev);
            }
            self.offer(bytes, left);
        }
        count
    }
}

/// A uniform piece consists of a run of equal-width tokens and a short tail.
/// Each doubling can leave at most one additional token in the tail.
fn repeated(bytes: &[u8]) -> Option<usize> {
    let priority = |len| bytes.get(..len).and_then(rank).unwrap_or(u32::MAX);
    let (mut count, mut width) = (bytes.len(), 1);
    let mut tail = Vec::<usize>::new();
    loop {
        let mut best = (u32::MAX, 0);
        if count > 1 {
            best = (priority(width * 2), 0);
        }
        if count > 0 && !tail.is_empty() {
            best = best.min((priority(width + tail[0]), 1));
        }
        for (i, pair) in tail.windows(2).enumerate() {
            best = best.min((priority(pair[0] + pair[1]), i + 2));
        }
        match best {
            (u32::MAX, _) => return Some(count + tail.len()),
            (id, 0) => {
                // A left-to-right pass creates only 2w+w and 2w+2w
                // neighbors until it reaches the tail. If either could win
                // before the next pair, fall back to the general merger.
                if priority(3 * width) < id || priority(4 * width) < id {
                    return None;
                }
                if count % 2 == 1 {
                    tail.insert(0, width);
                }
                count /= 2;
                width *= 2;
            }
            (_, 1) => {
                count -= 1;
                tail[0] += width;
            }
            (_, index) => {
                let right = tail.remove(index - 1);
                tail[index - 2] += right;
            }
        }
    }
}

/// Reuse verified prefixes only during the probes for a single response.
/// Record DFA lookahead as well as piece ends. Equal text up to a piece end
/// alone cannot prove the same split if the following characters changed.
#[derive(Default, Clone, Copy)]
struct Point {
    end: usize,
    examined: usize,
    used: usize,
}

#[derive(Default)]
pub struct Prefix {
    bytes: Vec<u8>,
    points: Vec<Point>,
    start: usize,
}

const STRIDE: usize = 256;
const CACHE_MAX: usize = 512 * 1024;

impl Prefix {
    /// A varying header may precede the shared text. Start comparing only
    /// at an actual splitter boundary at or beyond the suggested byte offset.
    pub fn start_at(&mut self, byte: usize) {
        self.start = byte;
    }

    fn restore(&mut self, bytes: &[u8]) -> Point {
        if bytes.starts_with(&self.bytes) {
            return self.points.last().copied().unwrap_or_default();
        }
        // A conservative lower bound on the shared prefix is sufficient.
        let shared = self
            .bytes
            .chunks_exact(STRIDE)
            .zip(bytes.chunks_exact(STRIDE))
            .take_while(|(a, b)| a == b)
            .count()
            * STRIDE;
        let n = self.points.partition_point(|p| p.examined <= shared);
        self.points.truncate(n);
        let mark = self.points.last().copied().unwrap_or_default();
        self.bytes.truncate(mark.examined);
        mark
    }

    pub fn fits(&mut self, text: &str, mut limit: usize) -> bool {
        let mut offset = 0;
        let mut counter = Counter::default();
        while offset < self.start.min(text.len()) {
            let Some((width, _)) = splitter::piece(&text[offset..]) else {
                return false;
            };
            let bytes = &text.as_bytes()[offset..offset + width];
            let Some(left) = limit.checked_sub(counter.count(bytes)) else {
                return false;
            };
            limit = left;
            offset += width;
        }
        check(&text[offset..], limit, Some(self))
    }
}

/// Compute an exact token cost for distributing a shared batch allowance.
/// The final envelope still passes through the normal budget checks.
pub fn measure(mut text: &str) -> usize {
    let mut counter = Counter::default();
    let mut used = 0;
    while !text.is_empty() {
        let Some((width, _)) = splitter::piece(text) else {
            return used + text.len();
        };
        used += counter.count(&text.as_bytes()[..width]);
        text = &text[width..];
    }
    used
}

/// Bound a JSON reply whose last bytes (e.g. the new version tag) will only
/// be known after writing. Count pieces decided entirely by the stable prefix.
/// Beyond the last proven boundary, every byte may cost one token.
pub(crate) fn with_variable_suffix(prefix: &str, suffix_bytes: usize) -> usize {
    let mut text = prefix;
    let mut used = suffix_bytes;
    let mut counter = Counter::default();
    while let Some((width, seen)) = splitter::piece(text) {
        if seen > text.len() {
            break;
        }
        used += counter.count(&text.as_bytes()[..width]);
        text = &text[width..];
    }
    used + text.len()
}

/// An exact accept/reject decision. Never accept a partial tokenization.
pub fn fits(text: &str, limit: usize) -> bool {
    check(text, limit, None)
}

fn check(text: &str, limit: usize, mut prefix: Option<&mut Prefix>) -> bool {
    if text.len().div_ceil(MAX_PIECE) > limit {
        return false;
    }
    let mut counter = Counter::default();
    let mut pos = prefix
        .as_deref_mut()
        .map(|p| p.restore(text.as_bytes()))
        .unwrap_or_default();
    if pos.used > limit {
        return false;
    }
    let mut next = if prefix.is_some() {
        pos.end + STRIDE
    } else {
        usize::MAX
    };
    while pos.end < text.len() {
        let Some((width, seen)) = splitter::piece(&text[pos.end..]) else {
            return false;
        };
        if width.div_ceil(MAX_PIECE) > limit - pos.used {
            return false;
        }
        pos.used += counter.count(&text.as_bytes()[pos.end..pos.end + width]);
        if pos.used > limit {
            return false;
        }
        pos.examined = pos.examined.max(pos.end + seen);
        pos.end += width;
        // Every byte has a rank, so even zero further merges would fit.
        if text.len() - pos.end <= limit - pos.used {
            return true;
        }
        if pos.end >= next {
            if pos.examined > CACHE_MAX || pos.examined > text.len() {
                next = usize::MAX;
            } else if let Some(p) = prefix.as_deref_mut() {
                p.bytes
                    .extend_from_slice(&text.as_bytes()[p.bytes.len()..pos.examined]);
                p.points.push(pos);
                next = pos.end + STRIDE;
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_variable_tail_never_exceeds_the_reserved_count() {
        let oracle = tiktoken_rs::o200k_base_singleton();
        for prefix in ["", "two  spaces ", "中英😃 ", "a.123", "log\",\"v\":1,"] {
            for tail in [
                "9",
                "-an_id",
                "🐾",
                "'t",
                "\t\n",
                "123.4",
                "\"version\":\"_abc-09\"}\n",
            ] {
                let text = format!("{prefix}{tail}");
                assert!(oracle.count_ordinary(&text) <= with_variable_suffix(prefix, tail.len()));
            }
        }
    }

    #[test]
    fn prefix_reuse_respects_lookahead_and_changing_suffixes() {
        let mut prefix = Prefix::default();
        let head = "hello 123a _中文 ABCxyz 🎶\n".repeat(59);
        let source = "won't  \tABC 你 data7/xa8211".repeat(78);
        let reference = tiktoken_rs::o200k_base_singleton();
        for i in (0..2048).step_by(31).chain((0..2048).rev().step_by(19)) {
            let mid: String = source.chars().take(i).collect();
            let tail = ["", " \n", "   A", "VE", "'re", "🚀", "000", "A类"][i % 8];
            let s = format!("{head}{mid}{tail}");
            let n = reference.count_ordinary(&s);
            assert!(prefix.fits(&s, n));
            assert!(!prefix.fits(&s, n - 1));
            assert!(prefix.fits(&s, n + 2));
        }
        assert!(!prefix.points.is_empty());
        for number in [0, 100000, 8, 109, 45, 7890, 9999999] {
            let s = format!(r#"{{"end":{number},"data_b64":"{head}"}}"#);
            let n = reference.count_ordinary(&s);
            prefix.start_at(s.find("data_b64").unwrap());
            assert!(prefix.fits(&s, n));
            assert!(!prefix.fits(&s, n - 1));
        }
        prefix.start_at(0);
        for s in ["other", "", "ab", " 'll ", &head] {
            let n = reference.count_ordinary(s);
            assert!(prefix.fits(s, n));
            if n != 0 {
                assert!(!prefix.fits(s, n - 1));
            }
        }
    }

    #[test]
    fn repeated_runs_match_the_general_pair_merger() {
        let mut counter = Counter::default();
        for b in 0..=255 {
            let bytes = vec![b; 4099];
            for len in [
                64, 65, 99, 100, 126, 127, 128, 129, 133, 159, 190, 223, 255, 256, 257, 311, 383,
                479, 512, 535, 997, 1024, 4099,
            ] {
                let sample = &bytes[..len];
                let expected = if rank(sample).is_some() {
                    1
                } else {
                    counter.merge(sample)
                };
                assert_eq!(counter.count(sample), expected, "byte {b} at length {len}");
            }
        }
        for s in ["a", " ", "=", "_", "-", "0", "Z", "."] {
            for len in [257, 8191, 8192, 8193, 65536, 65539] {
                check(&s.repeat(len));
            }
        }
    }

    #[test]
    fn generated_splitter_matches_reference_boundaries() {
        let reference = fancy_regex::Regex::new(tiktoken_rs::O200K_BASE_PAT_STR).unwrap();
        let check = |s: &str| {
            let mut pos = 0;
            for found in reference.find_iter(s) {
                let found = found.unwrap();
                assert_eq!(found.start(), pos);
                let (width, _) = splitter::piece(&s[pos..]).unwrap();
                assert_eq!(
                    pos + width,
                    found.end(),
                    "around {:?}",
                    s[pos..].chars().take(25).collect::<String>()
                );
                pos += width;
            }
            assert_eq!(pos, s.len());
        };
        let atoms = [
            "a",
            "A",
            "Ⅰ",
            "ẞ",
            "ǅ",
            "中文",
            "った",
            "1",
            "٣",
            "?",
            "/",
            " ",
            "'",
            "'re",
            "'VE",
            "'ſ",
            "'ll",
            "\r",
            "\n",
            "\t",
            "\u{2003}",
            "\u{3000}",
            "\u{301}",
            "👩‍🚀",
        ];
        for a in atoms {
            for b in atoms {
                for c in atoms {
                    check(&format!("{a}{b}{c}"));
                }
            }
        }
        // Exercise every Unicode scalar, separated into manageable runs so
        // even a character class change outside common languages is visible.
        let mut sample = String::new();
        for i in 0..=0x10ffff {
            if let Some(ch) = char::from_u32(i) {
                sample.push(ch);
            }
            if i % 4096 == 4095 {
                check(&sample);
                sample.clear();
            }
        }
    }

    fn check(text: &str) {
        let expected = tiktoken_rs::o200k_base_singleton().count_ordinary(text);
        assert!(
            fits(text, expected),
            "underfilled {expected} tokens: {:.80?}",
            text
        );
        if expected != 0 {
            assert!(
                !fits(text, expected - 1),
                "overflow at {expected}: {:.80?}",
                text
            );
        }
    }

    #[test]
    fn exact_ordinary_counts_match_reference() {
        for sample in [
            "",
            " ",
            "\r\n\n   x   \n",
            "  A1a日本語⛄️🇨🇳️",
            "y'all DON'T I'll you're WE'VE he'd",
            "<|endoftext|><|endofprompt|>",
            "العربية 中文 ไทย 한국어 বাংলা भारत",
            "é e\u{301}",
            "01 123456.78911 ١٢٣١ ++++///\nK_99ABC",
            "ﬃ∞\t😀\u{200d}🛠\u{fe0f}\r\n",
            "{\"code\":\"BUDGET_TOO_SMALL\",\"v\":1}\n",
        ] {
            check(sample);
        }
        for s in ["a", "abc", " ", "1a9lSQVX/Yza", "##???", "目标", "👩‍🚀"] {
            for n in [2, 63, 99, 100, 127, 128, 129, 257, 1024] {
                check(&s.repeat(n));
            }
        }
        // Also exercise boundaries between independently chosen character classes.
        let chars: Vec<_> = "àéçß🧪🍎我北京αβΑΣい月金ربस٣ज漢ABCDxyzls'09. \t-+!\\\n\r\u{301}"
            .chars()
            .collect();
        let mut seed = 47_u32;
        for size in 1..=256 {
            let sample: String = (0..size)
                .map(|_| {
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    chars[seed as usize % chars.len()]
                })
                .collect();
            check(&sample);
        }
    }

    #[test]
    fn every_ordinary_entry_round_trips() {
        let reference = tiktoken_rs::o200k_base_singleton();
        for id in 0..199_998 {
            let bytes = reference.decode_bytes(&[id]).unwrap();
            assert_eq!(rank(&bytes), Some(id));
        }
        assert_eq!(rank(b""), None);
        assert_eq!(rank(b"<|endoftext|>"), None);
    }
}
