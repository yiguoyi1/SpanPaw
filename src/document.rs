//! Logical text positions never imply byte offsets in the container.
pub(crate) mod math;
mod pdf;
pub(crate) mod pdf_write;
pub(crate) mod sections;
mod symbol;
pub(crate) mod word;

use crate::{
    budget::{Budget, Payload},
    contract::{Op, Request, Span},
    error::{Fault, Result},
    page::{Collected, Page, Pos},
    source::{Input, MAX_DOCUMENT},
};
use serde_json::json;
use std::path::Path;

fn extension(name: &str, ext: &str) -> bool {
    Path::new(name)
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(ext))
}

pub fn is_pdf(name: &str) -> bool {
    extension(name, "pdf")
}

pub fn is_docx(name: &str) -> bool {
    extension(name, "docx")
}

pub fn view(req: &Request, requested: Option<&str>) -> Option<&'static str> {
    match requested {
        Some("pages") => Some("pages"),
        Some("paragraphs") => Some("paragraphs"),
        None if matches!(req.op, Op::Read | Op::Search | Op::Sample) && req.s("as").is_none() => {
            if is_pdf(req.logical_name()) {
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
}

fn load_pdf(data: &[u8]) -> Result<Pdf> {
    let doc = lopdf::Document::load_mem(data)
        .map_err(|_| Fault::data("Cannot parse PDF. Provide a valid, unencrypted PDF."))?;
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
    Ok(Pdf { doc, pages })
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
struct Omitted {
    total: usize,
    positions: Vec<u64>,
}
impl Omitted {
    fn push(&mut self, at: u64) {
        self.total += 1;
        if self.positions.len() < 8 {
            self.positions.push(at);
        }
    }
    fn annotate(&self, page: &mut Page, key: &str, unit: &str) {
        if self.total > 0 {
            page.annotate(json!({(key):{"total":self.total,(unit):self.positions}}));
        }
    }
}

#[derive(Default)]
struct Paragraphs {
    texts: Option<Vec<(Box<str>, word::Omissions)>>,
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
/// Already encoded, bounded search hits. The batch can try another page
/// size without keeping an input handle, an archive or a parsed document.
pub(crate) struct BatchPage {
    pub page: Page,
    pub hits: Collected,
    pub entries: Option<usize>,
}

/// Standalone requests serialize once. A pipeline consumes a typed count
/// and coverage before any reply budget is applied or JSON is encoded.
pub(crate) enum DocumentReply {
    Items(Payload),
    Batch(Box<BatchPage>),
    Count { page: Page, total: u64, exact: bool },
}

impl DocumentReply {
    pub(crate) fn window(
        req: &Request,
        page: Page,
        hits: Collected,
        entries: Option<usize>,
    ) -> Result<Self> {
        if req.batch_item && req.op == Op::Search && !req.counting() {
            Ok(Self::Batch(Box::new(BatchPage {
                page,
                hits,
                entries,
            })))
        } else {
            page.finish(hits).map(Self::Items)
        }
    }

    pub(crate) fn pack(self) -> Result<Payload> {
        match self {
            Self::Items(payload) => Ok(payload),
            Self::Batch(batch) => batch.page.finish(batch.hits),
            Self::Count { page, total, exact } => page.count_result(total, exact),
        }
    }
}

fn word_page(
    mut page: Page,
    req: &Request,
    data: &[u8],
    span: Span,
    cached: Option<&mut Paragraphs>,
) -> Result<DocumentReply> {
    let from = page.resume.map_or(span.start, |p| p.index);
    let counting = req.counting();
    let locations = req.locations();
    let needle = req.s("contains");
    let keep = req.item_limit() as usize + 1;
    let mut selected = Vec::new();
    let mut hits = 0;
    let mut math = Omitted::default();
    let mut symbols = Omitted::default();
    let mut select = |i: usize, text: &str, omissions: word::Omissions| {
        let index = i as u64;
        if index < from || index >= span.end {
            return;
        }
        // Warn even if a missing expression is precisely why search found no paragraph.
        if omissions.math {
            math.push(index + 1);
        }
        if omissions.symbol {
            symbols.push(index + 1);
        }
        if (!counting && selected.len() == keep) || needle.is_some_and(|s| !text.contains(s)) {
            return;
        }
        hits += 1;
        if !counting {
            selected.push((index, (!locations).then(|| text.to_owned()), omissions));
        }
    };
    let count = if let Some(texts) = cached.as_ref().and_then(|c| c.texts.as_ref()) {
        for (i, (text, omissions)) in texts
            .iter()
            .enumerate()
            .take(span.end.min(texts.len() as u64) as usize)
            .skip(from.min(texts.len() as u64) as usize)
        {
            select(i, text, *omissions);
        }
        texts.len()
    } else {
        let mut stored = cached.as_ref().map(|_| Vec::new());
        let mut cost = 0;
        let count = word::scan(data, |i, text, omissions| {
            select(i, text, omissions);
            if stored.is_some() {
                cost += text.len() + 48;
                if cost > crate::extraction::MAX_PARSED {
                    stored = None;
                } else if let Some(v) = &mut stored {
                    v.push((text.into(), omissions));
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
    math.annotate(&mut page, "math_omissions", "paragraphs");
    symbols.annotate(&mut page, "symbol_omissions", "paragraphs");
    if counting {
        return Ok(DocumentReply::Count {
            page,
            total: hits,
            exact: math.total == 0 && symbols.total == 0,
        });
    }
    let mut items = selected.into_iter();
    let hits = page.gather(|| {
        Ok(items.next().map(|(index, text, omissions)| {
            let mut item = json!({"at":{"paragraph":index+1}});
            if let Some(text) = text {
                item["value"] = text.into();
                if omissions.math {
                    item["math_omitted"] = true.into();
                }
                if omissions.symbol {
                    item["symbol_omitted"] = true.into();
                }
            }
            (
                Pos {
                    index,
                    ..Pos::default()
                },
                item,
            )
        }))
    })?;
    DocumentReply::window(req, page, hits, None)
}

pub(crate) fn validate(req: &Request) -> Result<()> {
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
    Ok(())
}

pub fn read(
    cache: &crate::extraction::Cache,
    req: &Request,
    input: &mut Input,
    budget: Budget,
    view: &str,
    span: Span,
) -> Result<DocumentReply> {
    let page = Page::new(req, budget, view, input.version.as_deref(), None)?;
    let counting = req.counting();
    let cap = req.num("max_scan_bytes").unwrap_or(u64::MAX);
    let short_scan = |page| {
        if counting {
            Ok(DocumentReply::Count {
                page,
                total: 0,
                exact: false,
            })
        } else {
            Err(Fault::scan())
        }
    };
    if input.len.is_some_and(|n| n > cap) {
        return short_scan(page);
    }
    if input.len.is_some_and(|n| n > MAX_DOCUMENT as u64) {
        return Err(Fault::limit(
            "Document exceeds 32 MiB. Use bytes or a dedicated document reader.",
        ));
    }
    let data = input.bytes(cap.min(MAX_DOCUMENT as u64 + 1) as usize)?;
    if data.len() > MAX_DOCUMENT {
        return Err(Fault::limit(
            "Document exceeds 32 MiB. Use bytes or a dedicated document reader.",
        ));
    }
    if !input.finished() {
        return short_scan(page);
    }
    if view == "paragraphs" {
        return std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            cache.with::<Paragraphs, _>(&data, |memo| word_page(page, req, &data, span, memo))
        }))
        .map_err(|_| Fault::data("Cannot decode DOCX."))?;
    }
    sections::read(cache, &data, page, req, span, || load_pdf(&data))
}

impl sections::Sections for Pdf {
    const KIND: &'static str = "page";
    fn len(&self) -> usize {
        self.pages.len()
    }
    fn text_at(&mut self, index: usize) -> Result<(String, sections::Details)> {
        pdf::page_text(&self.doc, self.pages[index], index + 1)
    }
}
