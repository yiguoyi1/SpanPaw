//! Write real PDF text and verify the new content through the reader before
//! publishing. This is an editor, not a redaction or layout engine.
use super::{load_pdf, pdf, Pdf};
use crate::{
    error::{Fault, Result},
    source::{MAX_DOCUMENT, MAX_RECORD},
    transfer::structured::{self, Change, Job, Report, Step},
};
use lopdf::{Dictionary, Document, Object, ObjectId, Stream};
use serde_json::json;
use std::{
    collections::HashSet,
    io::{self, Write},
};

mod create;
mod replace;
fn bad() -> Fault {
    Fault::data("Invalid PDF structure. Use an intact PDF with a readable text layer.")
}
fn into_pdf(_: lopdf::Error) -> Fault {
    bad()
}
fn unsupported() -> Fault {
    Fault::unsupported("Cannot map this PDF edit to existing text and glyphs. Use a supported font and a single text run, or edit the source document.")
}
fn check(doc: &Document, pages: &[ObjectId]) -> Result<()> {
    if doc.objects.len() > 100_000 || doc.max_id > 1_000_000 {
        return Err(Fault::limit("PDF has too many objects to edit."));
    }
    if pages.iter().collect::<HashSet<_>>().len() != pages.len() {
        return Err(bad());
    }
    if doc.was_encrypted() || doc.is_encrypted() || doc.trailer.has(b"Encrypt") {
        return Err(Fault::unsupported("Cannot edit an encrypted PDF."));
    }
    for obj in doc.objects.values() {
        if let Ok(d) = obj.as_dict() {
            if d.has(b"Perms")
                || d.has(b"ByteRange")
                || d.has(b"DocMDP")
                || d.has(b"Linearized")
                || d.has_type(b"Sig")
                || d.get_deref(b"FT", doc)
                    .and_then(Object::as_name)
                    .is_ok_and(|v| v == b"Sig")
            {
                return Err(Fault::unsupported(
                    "Cannot rewrite a signed, signature-enabled or linearized PDF.",
                ));
            }
        }
    }
    Ok(())
}

struct Bounded(Vec<u8>);
impl Write for Bounded {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if self.0.len().saturating_add(data.len()) > MAX_DOCUMENT {
            return Err(io::Error::other("PDF too large"));
        }
        self.0.extend_from_slice(data);
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn edit(pdf: &mut Pdf, steps: &[Step], report: &mut Report) -> Result<Vec<(usize, String)>> {
    for step in steps {
        step.check(pdf.pages.len())?;
    }
    let mut updated = Vec::new();
    let mut size = 0;
    let mut any_text = false;
    for (i, &id) in pdf.pages.iter().enumerate() {
        let page = i + 1;
        if !steps.iter().any(|s| s.includes(page)) {
            continue;
        }
        let original = pdf::text(&pdf.doc, id, page)?;
        size += original.len();
        if size > MAX_DOCUMENT {
            return Err(Fault::limit(
                "Limit the PDF page selection to 32 MiB of text.",
            ));
        }
        any_text |= !original.trim().is_empty();
        let mut hits = Vec::new();
        for (index, s) in steps.iter().enumerate().filter(|(_, s)| s.includes(page)) {
            let Change::Literal { old, new, .. } = s.change else {
                return Err(unsupported());
            };
            if old.contains(['\n', '\r']) || new.chars().any(char::is_control) {
                return Err(unsupported());
            }
            for r in structured::matches(&original, old)? {
                report.literal(index, s, json!({"page":page,"text_byte":r.start}))?;
                hits.push((r, new));
            }
        }
        if hits.is_empty() {
            continue;
        }
        hits.sort_by_key(|h| h.0.start);
        let mut at = 0;
        let mut expected = String::new();
        for (range, new) in &hits {
            if range.start < at {
                return Err(structured::overlap());
            }
            expected.push_str(&original[at..range.start]);
            expected.push_str(new);
            at = range.end;
        }
        expected.push_str(&original[at..]);
        if expected == original {
            continue;
        }
        if expected.len() > MAX_RECORD {
            return Err(Fault::limit("Page text exceeds 8 MiB."));
        }
        let stream = replace::page(&pdf.doc, id, &original, &hits)?;
        let new_id = pdf.doc.add_object(Stream::new(Dictionary::new(), stream));
        pdf.doc
            .get_dictionary_mut(id)
            .map_err(into_pdf)?
            .set("Contents", new_id);
        if pdf::text(&pdf.doc, id, page)? != expected {
            return Err(unsupported());
        }
        updated.push((i, expected));
    }
    if !any_text {
        return Err(Fault::unsupported("Selected PDF pages have no usable text layer. Scanned images cannot be edited as text."));
    }
    report.check(steps)?;
    Ok(updated)
}

pub(crate) fn run(raw: Option<&[u8]>, job: Job, report: &mut Report) -> Result<Vec<u8>> {
    let mut pdf = if let Some(bytes) = raw {
        let pdf = load_pdf(bytes)?;
        check(&pdf.doc, &pdf.pages)?;
        pdf
    } else {
        Pdf {
            doc: Document::with_version("1.5"),
            pages: Vec::new(),
        }
    };
    let changed = match job {
        Job::Edit(steps) => edit(&mut pdf, steps, report)?,
        Job::Make { body, .. } => {
            let created = create::add(&mut pdf.doc, pdf.pages.len(), body)?;
            let mut changed = Vec::new();
            for (id, text) in created {
                changed.push((pdf.pages.len(), text));
                pdf.pages.push(id);
            }
            changed
        }
    };
    report
        .info
        .insert("page_count".into(), pdf.pages.len().into());
    if changed.is_empty() {
        return raw.map(<[u8]>::to_vec).ok_or_else(bad);
    }
    // Write a standalone file. Incremental offsets refer to the old input.
    pdf.doc.trailer.remove(b"Prev");
    pdf.doc.trailer.remove(b"XRefStm");
    pdf.doc.prune_objects();
    let mut sink = Bounded(Vec::new());
    pdf.doc
        .save_to(&mut sink)
        .map_err(|_| Fault::limit("Cannot serialize PDF within 32 MiB."))?;
    let result = load_pdf(&sink.0)?;
    if result.pages != pdf.pages {
        return Err(bad());
    }
    for (i, expected) in changed {
        if pdf::text(&result.doc, result.pages[i], i + 1)? != expected {
            return Err(unsupported());
        }
    }
    Ok(sink.0)
}
