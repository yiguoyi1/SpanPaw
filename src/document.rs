//! Logical text positions never imply byte offsets in the container.
pub(crate) mod sections;
mod symbol;
mod word;

use crate::{
    budget::{Budget, Payload},
    contract::{Op, Request, Span},
    error::{Fault, Result},
    page::{Page, Pos},
    source::{Input, MAX_DOCUMENT},
};
use serde_json::json;
use std::path::Path;

fn extension(name: &str, ext: &str) -> bool {
    Path::new(name)
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(ext))
}

pub fn is_docx(name: &str) -> bool {
    extension(name, "docx")
}

pub fn view(req: &Request, requested: Option<&str>) -> Option<&'static str> {
    match requested {
        Some("pages") => Some("pages"),
        Some("paragraphs") => Some("paragraphs"),
        None if matches!(req.op, Op::Read | Op::Search | Op::Sample) && req.s("as").is_none() => {
            if extension(req.logical_name(), "pdf") {
                Some("pages")
            } else if is_docx(req.logical_name()) {
                Some("paragraphs")
            } else {
                None
            }
        }
        _ => None,
    }
}

struct Pdf {
    doc: lopdf::Document,
    pages: Vec<lopdf::ObjectId>,
    root: lopdf::ObjectId,
}

impl Pdf {
    fn text(&mut self, index: usize) -> lopdf::Result<String> {
        let page = self.pages[index];
        self.resolve_resources(page)?;
        // lopdf builds a fresh map of *all* pages for each extract_text.
        // Give it a one-page view of our private in-memory tree.
        let root = self.doc.get_dictionary_mut(self.root)?;
        root.set("Kids", vec![lopdf::Object::Reference(page)]);
        root.set("Count", 1);
        self.doc.extract_text(&[1])
    }

    // Resolve the nearest Resources entry. lopdf sees inherited indirect
    // references, but misses inline dictionaries on a parent. Share those
    // dictionaries across pages without cloning the embedded font data.
    fn resolve_resources(&mut self, page: lopdf::ObjectId) -> lopdf::Result<()> {
        use lopdf::{Error, Object};
        let mut node = page;
        for _ in 0..=256 {
            let dict = self.doc.get_dictionary(node)?;
            if dict.has(b"Resources") {
                if node != page {
                    let id = match dict.get(b"Resources")? {
                        Object::Reference(id) => *id,
                        Object::Dictionary(_) => {
                            if self.doc.max_id == u32::MAX {
                                return Err(Error::Syntax("Invalid PDF object number".into()));
                            }
                            let resources = self
                                .doc
                                .get_dictionary_mut(node)?
                                .remove(b"Resources")
                                .ok_or_else(|| Error::Syntax("Missing resources".into()))?;
                            let id = self.doc.add_object(resources);
                            self.doc.get_dictionary_mut(node)?.set("Resources", id);
                            id
                        }
                        _ => return Err(Error::Syntax("Invalid PDF resources".into())),
                    };
                    self.doc.get_dictionary_mut(page)?.set("Resources", id);
                }
                // Text extraction no longer needs a recursive Parent walk.
                self.doc.get_dictionary_mut(page)?.remove(b"Parent");
                return Ok(());
            }
            let Ok(parent) = dict.get(b"Parent") else {
                self.doc.get_dictionary_mut(page)?.remove(b"Parent");
                return Ok(());
            };
            node = parent.as_reference()?;
        }
        Err(Error::Syntax("Invalid or deeply nested page tree".into()))
    }
}

fn load_pdf(data: &[u8]) -> Result<Pdf> {
    let doc = lopdf::Document::load_mem(data).map_err(|_| {
        Fault::data("Cannot parse PDF. Use a valid, unencrypted PDF or read bytes.")
    })?;
    if doc.is_encrypted() {
        return Err(Fault::unsupported(
            "Encrypted PDF. Provide an unencrypted file.",
        ));
    }
    let pages: Vec<_> = doc.page_iter().take(10001).collect();
    if pages.len() > 10000 {
        return Err(Fault::limit("PDF exceeds 10000 pages."));
    }
    let bad_tree = || Fault::data("No readable PDF page tree.");
    if pages.is_empty() {
        return Err(bad_tree());
    }
    let root = doc
        .catalog()
        .and_then(|cat| cat.get(b"Pages"))
        .and_then(lopdf::Object::as_reference)
        .map_err(|_| bad_tree())?;
    Ok(Pdf { doc, pages, root })
}

pub(crate) fn pdf_page_count(data: &[u8]) -> Result<usize> {
    std::panic::catch_unwind(|| load_pdf(data))
        .map_err(|_| Fault::data("Cannot decode PDF."))?
        .map(|doc| doc.pages.len())
}

fn validate_resume(page: &Page, span: Span, count: usize) -> Result<()> {
    if page.resume.is_some_and(|p| {
        p.index < span.start
            || p.index >= span.end.min(count as u64)
            || p.offset != 0
            || p.other != 0
    }) {
        return Err(Fault::stale());
    }
    Ok(())
}

#[derive(Default)]
struct Paragraphs {
    texts: Option<Vec<Box<str>>>,
    cost: usize,
}
impl crate::extraction::Retained for Paragraphs {
    fn retained(&self) -> usize {
        if self.texts.is_some() {
            self.cost + 128
        } else {
            0
        }
    }
}
fn word_page(
    mut page: Page,
    req: &Request,
    data: &[u8],
    span: Span,
    cached: Option<&mut Paragraphs>,
) -> Result<Payload> {
    let from = page.resume.map_or(span.start, |p| p.index);
    let counting = req.args.contains_key("count");
    let locations = req.args.contains_key("locations");
    let needle = req.s("contains");
    let keep = req.num("limit").unwrap_or(50) as usize + 1;
    let mut selected = Vec::new();
    let mut hits = 0;
    let mut select = |i: usize, text: &str| {
        let index = i as u64;
        if index < from
            || index >= span.end
            || (!counting && selected.len() == keep)
            || needle.is_some_and(|s| !text.contains(s))
        {
            return;
        }
        hits += 1;
        if !counting {
            selected.push((index, (!locations).then(|| text.to_owned())));
        }
    };
    let count = if let Some(texts) = cached.as_ref().and_then(|c| c.texts.as_ref()) {
        for (i, text) in texts
            .iter()
            .enumerate()
            .take(span.end.min(texts.len() as u64) as usize)
            .skip(from.min(texts.len() as u64) as usize)
        {
            select(i, text);
        }
        texts.len()
    } else {
        let mut stored = cached.as_ref().map(|_| Vec::new());
        let mut cost = 0;
        let count = word::scan(data, |i, text| {
            select(i, text);
            if stored.is_some() {
                cost += text.len() + 48;
                if cost > crate::extraction::MAX_PARSED {
                    stored = None;
                } else if let Some(v) = &mut stored {
                    v.push(text.as_str().into());
                }
            }
        })?;
        if let Some(c) = cached {
            c.texts = stored;
            c.cost = cost;
        }
        count
    };
    validate_resume(&page, span, count)?;
    page.document("paragraphs", count);
    if counting {
        return page.count_result(hits, true);
    }
    let mut items = selected.into_iter();
    page.collect(|| {
        Ok(items.next().map(|(index, text)| {
            let mut item = json!({"at":{"paragraph":index+1}});
            if let Some(text) = text {
                item["value"] = text.into();
            }
            (
                Pos {
                    index,
                    ..Pos::default()
                },
                item,
            )
        }))
    })
}

pub fn read(
    cache: &crate::extraction::Cache,
    req: &Request,
    input: &mut Input,
    budget: Budget,
    view: &str,
    span: Span,
) -> Result<Payload> {
    if !matches!(req.op, Op::Read | Op::Search | Op::Sample)
        || req.s("as").is_some()
        || req.encoding.is_some()
        || req.table_options()
        || req.args.contains_key("offsets")
        || req.args.contains_key("reverse")
        || req.num("snippet").is_some()
        || req.num("context").is_some()
    {
        return Err(Fault::arg("Use PDF pages or DOCX paragraphs without encoding, byte offsets, reverse, snippets or context. Use locations for logical positions."));
    }
    let page = Page::new(req, budget, view, input.version.as_deref(), None)?;
    let counting = req.args.contains_key("count");
    let cap = req.num("max_scan_bytes").unwrap_or(u64::MAX);
    let short_scan = || {
        if counting {
            page.count_result(0, false)
        } else {
            Err(Fault::scan())
        }
    };
    if input.len.is_some_and(|n| n > cap) {
        return short_scan();
    }
    if input.len.is_some_and(|n| n > MAX_DOCUMENT as u64) {
        return Err(Fault::limit(
            "Document exceeds 32 MiB. Use bytes or a dedicated document reader.",
        ));
    }
    let data = input.bytes(cap.min(MAX_DOCUMENT as u64 + 1) as usize, true)?;
    if data.len() > MAX_DOCUMENT {
        return Err(Fault::limit(
            "Document exceeds 32 MiB. Use bytes or a dedicated document reader.",
        ));
    }
    if !input.finished() {
        return short_scan();
    }
    if view == "paragraphs" {
        return std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            cache.with::<Paragraphs, _>(&data, |memo| word_page(page, req, &data, span, memo))
        }))
        .map_err(|_| Fault::data("Cannot decode DOCX."))?;
    }
    sections::read(cache, &data, page, req, span, || {
        let mut pdf = load_pdf(&data)?;
        symbol::install(&mut pdf.doc).map_err(|_| Fault::data("Cannot prepare PDF fonts."))?;
        Ok(pdf)
    })
}

impl sections::Sections for Pdf {
    const KIND: &'static str = "page";
    fn len(&self) -> usize {
        self.pages.len()
    }
    fn text_at(&mut self, index: usize) -> Result<(String, bool)> {
        self.text(index).map(|s| (s, false)).map_err(|_| {
            Fault::data(format!(
                "Cannot extract text on PDF page {}. Try a PDF viewer or OCR.",
                index + 1
            ))
        })
    }
}
