//! Format shared between the build host and target, including cross builds.
pub const BUCKETS: usize = 1 << 17;
pub const MAX_PIECE: usize = 128;
pub const PAIRS: usize = 128 * 128;

pub fn ascii_pair(bytes: &[u8]) -> Option<usize> {
    match bytes {
        [a, b] if (a | b) < 128 => Some(128 * *a as usize + *b as usize),
        _ => None,
    }
}

/// Choose a small bucket. Lookup always compares the full token bytes.
pub fn bucket(bytes: &[u8]) -> usize {
    let hash = bytes.iter().fold(2_166_136_261_u32, |h, &b| {
        (h ^ u32::from(b)).wrapping_mul(16_777_619)
    });
    (hash as usize) & (BUCKETS - 1)
}
