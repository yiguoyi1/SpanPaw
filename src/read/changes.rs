//! A normal byte diff is a contiguous half-open range. In packed mode
//! collect disjoint changes in the same source block, keeping only differing
//! bytes. The two byte strings are indexed by the same absolute offsets.
use crate::page::{ByteOffsets, ByteRange, Item};
use base64::{engine::general_purpose::STANDARD, Engine};

pub(super) const MAX_CHANGES: usize = 256;

pub(super) fn changed(index: u64, a: &[u8], b: &[u8], packed: bool) -> (usize, Item) {
    let count = a.len().max(b.len());
    let limit = count.min(MAX_CHANGES);
    let run = (1..limit).find(|&i| a.get(i) == b.get(i)).unwrap_or(limit);
    // The comparison reader aligns blocks until one source ends. Missing
    // bytes at EOF always use a normal range with one empty payload.
    if packed && run < limit {
        let mut later = (run + 1..count)
            .filter(|&i| a[i] != b[i])
            .take(MAX_CHANGES - run)
            .peekable();
        if later.peek().is_some() {
            let mut offsets = Vec::with_capacity(limit);
            let mut left = Vec::with_capacity(limit);
            let mut right = Vec::with_capacity(limit);
            let mut end = 0;
            for i in (0..run).chain(later) {
                offsets.push(index + i as u64);
                left.push(a[i]);
                right.push(b[i]);
                end = i + 1;
            }
            return (
                end,
                Item::SparseDiff {
                    at: ByteOffsets { offsets },
                    left_b64: STANDARD.encode(left),
                    right_b64: STANDARD.encode(right),
                },
            );
        }
    }
    (
        run,
        Item::ByteDiff {
            at: ByteRange {
                start: index,
                end: index + run as u64,
            },
            left_b64: STANDARD.encode(&a[..a.len().min(run)]),
            right_b64: STANDARD.encode(&b[..b.len().min(run)]),
        },
    )
}
