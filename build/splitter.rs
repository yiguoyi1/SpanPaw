use regex_automata::{
    dfa::{dense, Automaton, StartKind},
    Anchored, Input,
};
use std::{collections::HashMap, fs, path::Path};

pub fn write(out: &Path) {
    let (rows, blocks, eoi) = compile();
    for (name, words) in [("rows.bin", rows), ("blocks.bin", blocks)] {
        let bytes: Vec<_> = words.into_iter().flat_map(u16::to_le_bytes).collect();
        fs::write(out.join(name), bytes).unwrap();
    }
    fs::write(out.join("eoi.bin"), eoi).unwrap();
}

// Each row uses sixteen shared blocks of sixteen byte transitions. State 0
// is dead, state 1 starts an anchored match. The top two bits signal a match
// of the main pattern or the final whitespace alternative.
fn compile() -> (Vec<u16>, Vec<u16>, Vec<u8>) {
    let head = tiktoken_rs::O200K_BASE_PAT_STR
        .strip_suffix(r"|\s+(?!\S)|\s+")
        .expect("recheck the o200k_base whitespace rule when updating tiktoken");
    let dfa = dense::Builder::new()
        .configure(
            dense::Config::new()
                .start_kind(StartKind::Anchored)
                .minimize(true),
        )
        .build_many(&[head, r"\s+"])
        .unwrap();
    let start = dfa
        .start_state_forward(&Input::new("").anchored(Anchored::Yes))
        .unwrap();
    let accept = |id| {
        if dfa.is_match_state(id) {
            dfa.match_pattern(id, 0).as_usize() as u16 + 1
        } else {
            0
        }
    };
    let mut states = vec![start];
    let mut seen = HashMap::from([(start, 1u16)]);
    let mut rows = vec![0u16; 16];
    let mut blocks = Vec::new();
    let mut unique = HashMap::new();
    let mut eoi = vec![0u8];
    let mut i = 0;
    while i < states.len() {
        let state = states[i];
        eoi.push(accept(dfa.next_eoi_state(state)) as u8);
        for hi in 0..16 {
            let mut chunk = [0u16; 16];
            for (lo, slot) in chunk.iter_mut().enumerate() {
                let next = dfa.next_state(state, (hi * 16 + lo) as u8);
                if dfa.is_dead_state(next) {
                    continue;
                }
                assert!(!dfa.is_quit_state(next));
                let idx = *seen.entry(next).or_insert_with(|| {
                    states.push(next);
                    assert!(states.len() < 1 << 14);
                    states.len() as u16
                });
                *slot = idx | (accept(next) << 14);
            }
            let id = *unique.entry(chunk).or_insert_with(|| {
                let id = u16::try_from(blocks.len() / 16).unwrap();
                blocks.extend(chunk);
                id
            });
            rows.push(id);
        }
        i += 1;
    }
    (rows, blocks, eoi)
}
