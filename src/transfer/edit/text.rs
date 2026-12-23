//! Locate JSON values on UTF-8 boundaries, sort once, then map monotonically back
//! to original bytes. Unchanged bytes never pass through an encoder.
use super::{Action, Patches};
use crate::{
    contract::Span,
    encoding::Encoding,
    error::{Fault, Result},
    query,
    source::{self, MAX_DOCUMENT},
};
use serde_json::{json, Value};
use std::io::Read;

pub(super) fn preview(before: &str, after: &str) -> Value {
    let mut v = json!({"before":before.chars().take(96).collect::<String>(),"after":after.chars().take(96).collect::<String>()});
    if before.chars().nth(96).is_some() || after.chars().nth(96).is_some() {
        v["truncated"] = true.into();
    }
    v
}
fn range(text: &str, selected: &str) -> Span {
    let start = (selected.as_ptr() as usize - text.as_ptr() as usize) as u64;
    Span {
        start,
        end: start + selected.len() as u64,
    }
}

pub(super) fn locate(
    file: &mut impl Read,
    len: u64,
    hint: Option<Encoding>,
    actions: &[Action],
    patches: &mut Patches,
) -> Result<Encoding> {
    if len > MAX_DOCUMENT as u64 {
        return Err(Fault::limit("JSON document editing supports up to 32 MiB. Use original byte ranges for larger files."));
    }
    let mut buf = Vec::with_capacity(len as usize);
    if file.take(len).read_to_end(&mut buf)? as u64 != len {
        return Err(Fault::conflict());
    }
    let enc = Encoding::detect(&buf, hint)?;
    let bom = Encoding::marker_len(&buf);
    enc.decode(&mut buf, 0)?;
    let text = source::text(&buf, 0)?;
    query::json_value(text.as_bytes(), "source")?;
    for action in actions {
        let Action::Json(path, new) = action else {
            unreachable!()
        };
        let selected = query::document::select_text(text, path, true)?;
        let desc = patches.show.then(|| preview(selected, new));
        patches.push(range(text, selected), enc.encode(new)?.into(), desc)?;
    }
    patches.sort(text.len() as u64)?;
    let mut last = 0;
    let mut byte = bom as u64;
    for p in &mut patches.items {
        for bound in [&mut p.range.start, &mut p.range.end] {
            let next = *bound as usize;
            byte += enc.source_len(&text[last..next]) as u64;
            last = next;
            *bound = byte;
        }
    }
    if byte > len {
        return Err(Fault::conflict());
    }
    Ok(enc)
}
