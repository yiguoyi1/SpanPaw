//! Map reader offsets to specific operators on the chosen page. A shared
//! stream is never changed in place. Form XObjects remain untouched.
use super::{bad, create::gb_bytes, into_pdf, pdf, unsupported};
use crate::{
    error::{Fault, Result},
    source::MAX_DOCUMENT,
};
use lopdf::{content::Content, Dictionary, Document, Encoding, Object, ObjectId};
use std::{collections::BTreeMap, ops::Range};

fn standard(base: &[u8]) -> bool {
    matches!(
        base,
        b"Helvetica"
            | b"Helvetica-Bold"
            | b"Helvetica-Oblique"
            | b"Helvetica-BoldOblique"
            | b"Times-Roman"
            | b"Times-Bold"
            | b"Times-Italic"
            | b"Times-BoldItalic"
            | b"Courier"
            | b"Courier-Bold"
            | b"Courier-Oblique"
            | b"Courier-BoldOblique"
    )
}

fn encode(
    doc: &Document,
    font: &Dictionary,
    before: &str,
    raw: &[u8],
    after: &str,
) -> Result<Vec<u8>> {
    let name = |key: &[u8]| {
        font.get_deref(key, doc)
            .and_then(Object::as_name)
            .map_err(|_| unsupported())
    };
    let encoding = pdf::encoding(font, doc).ok_or_else(unsupported)?;
    let kind = name(b"Subtype")?;
    let base = name(b"BaseFont")?;
    let id = name(b"Encoding").ok();
    let convert = |text: &str| -> Result<Vec<u8>> {
        match (&encoding, kind, id) {
            (_, b"Type0", Some(b"UniGB-UCS2-H")) if base == b"STSong-Light" => {
                gb_bytes(text).ok_or_else(unsupported)
            }
            (
                Encoding::OneByteEncoding(_),
                b"Type1",
                None | Some(b"WinAnsiEncoding" | b"MacRomanEncoding" | b"StandardEncoding"),
            ) if standard(base) && !font.has(b"ToUnicode") && !font.has(b"FontDescriptor") => {
                Ok(Document::encode_text(&encoding, text))
            }
            (Encoding::UnicodeMapEncoding(_), b"Type0", Some(b"Identity-H"))
                if font.has(b"ToUnicode") && text.len() <= 4096 =>
            {
                // Subset fonts are only usable when the complete operand
                // has an unambiguous round trip through its existing CMap.
                Ok(Document::encode_text(&encoding, text))
            }
            (Encoding::OneByteEncoding(_), b"TrueType" | b"Type1", Some(b"WinAnsiEncoding"))
                if !font.has(b"ToUnicode") =>
            {
                // For an embedded subset, only reuse codes already present.
                let data = Document::encode_text(&encoding, text);
                let mut known = [false; 256];
                for &b in raw {
                    known[b as usize] = true;
                }
                if data.iter().any(|&b| !known[b as usize]) {
                    return Err(unsupported());
                }
                Ok(data)
            }
            _ => Err(unsupported()),
        }
    };
    if before.contains('\u{fffd}') || after.contains('\u{fffd}') || convert(before)? != raw {
        return Err(unsupported());
    }
    let bytes = convert(after)?;
    if Document::decode_text(&encoding, &bytes).map_err(|_| unsupported())? != after {
        return Err(unsupported());
    }
    Ok(bytes)
}

pub(super) fn page(
    doc: &Document,
    id: ObjectId,
    text: &str,
    hits: &[(Range<usize>, &str)],
) -> Result<Vec<u8>> {
    let bytes = doc.get_page_content(id).map_err(into_pdf)?;
    if bytes.len() > MAX_DOCUMENT {
        return Err(Fault::limit("Page content exceeds 32 MiB."));
    }
    let mut program = Content::decode_strict(&bytes).map_err(into_pdf)?;
    if program
        .operations
        .iter()
        .any(|op| matches!(op.operator.as_str(), "BI" | "ID" | "EI"))
    {
        return Err(Fault::unsupported(
            "Cannot rewrite a page containing inline images.",
        ));
    }
    let (source, runs) = pdf::edit_runs(doc, id, &program)?;
    if source != text {
        return Err(bad());
    }
    let mut modified = BTreeMap::new();
    for (range, replacement) in hits.iter().rev() {
        let start = runs.partition_point(|r| r.span.end <= range.start);
        let first = runs.get(start).ok_or_else(unsupported)?;
        let mut at = range.start;
        let mut remaining = *replacement;
        let mut prev = first.op;
        for (i, r) in runs.iter().enumerate().skip(start) {
            if at == range.end {
                break;
            }
            if r.span.start > at || !std::ptr::eq(r.font, first.font) || r.op > prev + 1 {
                return Err(unsupported());
            }
            let end = range.end.min(r.span.end);
            let count = text[at..end].chars().count();
            let take = if end == range.end {
                remaining.len()
            } else {
                remaining
                    .char_indices()
                    .nth(count)
                    .map_or(remaining.len(), |(i, _)| i)
            };
            let value = modified
                .entry(i)
                .or_insert_with(|| text[r.span.clone()].to_owned());
            value.replace_range(
                (at - r.span.start)..(end - r.span.start),
                &remaining[..take],
            );
            remaining = &remaining[take..];
            at = end;
            prev = r.op;
        }
        if at != range.end || !remaining.is_empty() {
            return Err(unsupported());
        }
    }
    for (i, after) in modified {
        let run = &runs[i];
        let mut target = program.operations[run.op]
            .operands
            .last_mut()
            .ok_or_else(bad)?;
        if let Some(index) = run.item {
            target = target
                .as_array_mut()
                .map_err(into_pdf)?
                .get_mut(index)
                .ok_or_else(bad)?;
        }
        let before = &text[run.span.clone()];
        if before != after {
            let bytes = encode(
                doc,
                run.font,
                before,
                target.as_str().map_err(into_pdf)?,
                &after,
            )?;
            *target = Object::String(bytes, lopdf::StringFormat::Hexadecimal);
        }
    }
    let out = program.encode().map_err(into_pdf)?;
    if out.len() > MAX_DOCUMENT {
        return Err(Fault::limit("Updated PDF content exceeds 32 MiB."));
    }
    Ok(out)
}
