//! Generate a read-only o200k_base index using the pinned offline
//! tokenizer. No network, source-tree writes or machine-native layout.
#[path = "build/splitter.rs"]
mod splitter;
#[path = "src/tokens/table.rs"]
mod table;

use std::{env, fs, path::PathBuf};
use table::{bucket, BUCKETS, MAX_PIECE};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=build/splitter.rs");
    println!("cargo:rerun-if-changed=src/tokens/table.rs");
    // The Windows GNU linker otherwise records the current time in PE/COFF
    // and changes the checksum on every link, even for identical sources.
    if env::var("TARGET").as_deref() == Ok("x86_64-pc-windows-gnu") {
        println!("cargo:rustc-link-arg-bin=spanpaw=-Wl,--no-insert-timestamp");
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let reference = tiktoken_rs::o200k_base_singleton();
    let mut buckets = vec![Vec::new(); BUCKETS];
    let mut pairs = vec![u32::MAX.to_le_bytes(); table::PAIRS];
    // Exactly the contiguous ordinary ranks. Special strings are ordinary text
    // in a SpanPaw payload, so special IDs never enter this table.
    for id in 0..199_998u32 {
        let bytes = reference.decode_bytes(&[id]).unwrap();
        assert!((1..=MAX_PIECE).contains(&bytes.len()));
        if let Some(index) = table::ascii_pair(&bytes) {
            pairs[index] = id.to_le_bytes();
            continue;
        }
        let entry = &mut buckets[bucket(&bytes)];
        let header = id | ((bytes.len() as u32) << 24);
        entry.extend_from_slice(&header.to_le_bytes());
        entry.extend_from_slice(&bytes);
    }
    assert!(reference.decode_bytes(&[199_998]).is_err());

    let mut offsets = Vec::with_capacity(4 * (BUCKETS + 1));
    let mut entries = Vec::new();
    offsets.extend_from_slice(&0u32.to_le_bytes());
    for bucket in buckets {
        entries.extend_from_slice(&bucket);
        offsets.extend_from_slice(&u32::try_from(entries.len()).unwrap().to_le_bytes());
    }
    fs::write(out.join("offsets.bin"), offsets).unwrap();
    fs::write(out.join("entries.bin"), entries).unwrap();
    fs::write(out.join("pairs.bin"), pairs.concat()).unwrap();
    splitter::write(&out);
}
