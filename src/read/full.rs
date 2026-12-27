//! Read the source itself. Never interpret records or buffer a whole line.
use crate::{
    budget::{Budget, Payload},
    contract::Request,
    encoding::Encoding,
    error::{Fault, Result},
    page::{Page, Pos},
    source::Input,
};

pub(super) fn read(req: &Request, input: &mut Input, budget: Budget) -> Result<Payload> {
    let page = Page::new(req, budget, "full", input.version.as_deref(), None)?;
    // Keep the initial interpretation in the version-bound cursor. A later
    // page must neither probe the beginning again nor sniff a mid-file BOM.
    let (pos, encoding) = if let Some(pos) = page.resume {
        if pos.offset == 0
            || pos.offset >= input.len.ok_or_else(Fault::stale)?
            || pos.fragment != 0
            || pos.other != 0
        {
            return Err(Fault::stale());
        }
        let enc = match pos.index {
            0 => None,
            1 => Some(Encoding::Utf8),
            2 if pos.offset % 2 == 0 => Some(Encoding::Utf16Le),
            3 if pos.offset % 2 == 0 => Some(Encoding::Utf16Be),
            4 => Some(Encoding::Gbk),
            5 => Some(Encoding::Gb18030),
            6 => Some(Encoding::Windows1252),
            _ => return Err(Fault::stale()),
        };
        input.seek(pos.offset)?;
        (pos, enc)
    } else {
        let enc = if input.format(req.logical_name(), req)? == "binary" {
            None
        } else {
            Some(input.encoding()?)
        };
        let index = match enc {
            None => 0,
            Some(Encoding::Utf8) => 1,
            Some(Encoding::Utf16Le) => 2,
            Some(Encoding::Utf16Be) => 3,
            Some(Encoding::Gbk) => 4,
            Some(Encoding::Gb18030) => 5,
            Some(Encoding::Windows1252) => 6,
        };
        (
            Pos {
                index,
                ..Pos::default()
            },
            enc,
        )
    };
    // Even all-ASCII UTF-16 can shrink at most 2:1. Stop at a bounded
    // window, independent of file size, line length and record boundaries.
    let window = match encoding {
        None => budget.base64_input_limit(),
        Some(Encoding::Utf8 | Encoding::Windows1252 | Encoding::Gbk) => budget.encoded_limit(),
        Some(_) => budget.encoded_limit() * 2,
    };
    let cap = req.num("max_scan_bytes").unwrap_or(u64::MAX);
    let mut bytes = input.bytes(cap.min(window as u64) as usize)?;
    let eof = input.finished();
    let limited = bytes.len() as u64 == cap;
    let block = page.full(pos, input.len, eof, limited);
    let Some(enc) = encoding else {
        return block.binary(&bytes);
    };
    let file_start = pos.offset == 0 && !input.starts_in_data;
    let marker = if file_start {
        Encoding::marker_len(&bytes)
    } else {
        0
    };
    if !eof && enc.legacy().is_some() {
        bytes.truncate(enc.complete_prefix(&bytes));
    }
    if enc.is_wide() && !eof {
        // Never emit half a code unit or leave a high surrogate by itself.
        bytes.truncate(bytes.len() & !1);
        if let [.., a, b] = bytes.as_slice() {
            let unit = if enc == Encoding::Utf16Le {
                u16::from_le_bytes([*a, *b])
            } else {
                u16::from_be_bytes([*a, *b])
            };
            if (0xd800..=0xdbff).contains(&unit) {
                bytes.truncate(bytes.len() - 2);
            }
        }
    }
    let source_bytes = bytes.len() - marker;
    enc.decode_at(&mut bytes, pos.offset, file_start)?;
    let text = match std::str::from_utf8(&bytes) {
        Ok(text) => text,
        Err(err) if !eof && err.error_len().is_none() => {
            std::str::from_utf8(&bytes[..err.valid_up_to()]).expect("valid UTF-8 prefix")
        }
        Err(err) => {
            return Err(Fault::data(format!(
                "Invalid UTF-8 at byte {}. Restart with --full --as binary for the original bytes.",
                pos.offset + marker as u64 + err.valid_up_to() as u64
            )))
        }
    };
    // A trailing incomplete UTF-8 character was excluded above. All other
    // encodings already had their incomplete tails dropped before decoding.
    let raw = if enc == Encoding::Utf8 {
        text.len()
    } else {
        source_bytes
    };
    block.text(text, enc, marker, raw)
}
