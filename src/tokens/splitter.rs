//! Anchored, leftmost-first pre-tokenization using the tables from build/splitter.rs.
static ROWS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/rows.bin"));
static BLOCKS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/blocks.bin"));
static EOI: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/eoi.bin"));

fn lookup(table: &[u8], row: usize, column: usize) -> usize {
    let i = (row * 16 + column) * 2;
    u16::from_le_bytes([table[i], table[i + 1]]) as usize
}

/// Return the piece width and how many input bytes determined that choice.
/// A decision that depended on EOF cannot be reused for longer input.
pub(super) fn piece(text: &str) -> Option<(usize, usize)> {
    let mut state = 1;
    let mut end = 0;
    let mut space = false;
    let mut examined = text.len() + 1;
    for (i, &byte) in text.as_bytes().iter().enumerate() {
        let block = lookup(ROWS, state, (byte >> 4) as usize);
        let edge = lookup(BLOCKS, block, (byte & 15) as usize);
        state = edge & 0x3fff;
        if state == 0 {
            examined = i + 1;
            break;
        }
        // regex-automata reports a match after consuming one extra byte.
        if edge >> 14 != 0 {
            end = i;
            space = edge >> 14 == 2;
        }
    }
    if EOI[state] != 0 {
        return Some((text.len(), examined));
    }
    // The final alternatives are \s+(?!\S)|\s+. In front of a non-space,
    // leave one complete whitespace character for the next piece whenever
    // the run contains two or more. At EOF the entire run was accepted above.
    if space {
        let last = text.get(..end)?.chars().next_back()?.len_utf8();
        if last < end {
            end -= last;
        }
    }
    (end != 0 && text.is_char_boundary(end)).then_some((end, examined))
}
