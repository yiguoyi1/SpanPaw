//! One pagination and search contract for logical PDF pages and PPTX
//! slides. Retain only text already requested, never a PDF object graph.
use crate::{
    budget::Payload,
    contract::{Request, Span},
    error::{Fault, Result},
    extraction::{Cache, MAX_PARSED},
    page::{Page, Pos},
    source::MAX_RECORD,
};
use serde_json::{json, Value};
use std::{collections::HashMap, sync::Arc};

pub(crate) trait Sections {
    const KIND: &'static str;
    fn len(&self) -> usize;
    /// Extracted text and hidden flag. Neither implies a byte range.
    fn text_at(&mut self, index: usize) -> Result<(String, bool)>;
}

#[derive(Default)]
struct Stored {
    kind: &'static str,
    count: usize,
    size: usize,
    texts: HashMap<usize, (Arc<str>, bool)>,
}

impl crate::extraction::Retained for Stored {
    fn retained(&self) -> usize {
        self.size + 128
    }
}

pub(crate) fn read<S: Sections>(
    cache: &Cache,
    data: &[u8],
    mut page: Page,
    req: &Request,
    span: Span,
    load: impl Fn() -> Result<S>,
) -> Result<Payload> {
    let kind = S::KIND;
    let pages = kind == "page";
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        cache.with::<Stored, _>(data, |mut saved| {
            let mut doc = None;
            let count = if let Some(s) = saved.as_deref().filter(|s| s.kind == kind) {
                s.count
            } else {
                let source = load()?;
                let n = source.len();
                doc = Some(source);
                if let Some(s) = saved.as_deref_mut() {
                    *s = Stored {
                        kind,
                        count: n,
                        ..Default::default()
                    };
                }
                n
            };
            super::validate_resume(&page, span, count)?;
            if pages {
                page.document("pages", count);
            } else {
                page.annotate(json!({"slide_count":count,"text_only":true}));
            }
            let end = span.end.min(count as u64);
            let mut index = page.resume.map_or(span.start, |p| p.index);
            let needle = req.s("contains");
            let counting = req.args.contains_key("count");
            let mut blanks = 0u64;
            let mut next = || -> Result<Option<(Pos, Value)>> {
                while index < end {
                    let i = index as usize;
                    let pos = Pos {
                        index,
                        ..Default::default()
                    };
                    index += 1;
                    let extracted;
                    let (text, hidden) = if let Some((text, hidden)) =
                        saved.as_deref().and_then(|s| s.texts.get(&i))
                    {
                        (text.as_ref(), *hidden)
                    } else {
                        if doc.is_none() {
                            doc = Some(load()?);
                        }
                        let (text, hidden) = doc.as_mut().unwrap().text_at(i)?;
                        if text.len() > MAX_RECORD {
                            return Err(Fault::limit("Page or slide text exceeds 8 MiB."));
                        }
                        extracted = text;
                        let text = if pages {
                            extracted.trim_matches(['\r', '\n'])
                        } else {
                            &extracted
                        };
                        if let Some(s) = saved.as_deref_mut() {
                            let cost = text.len() + 128;
                            if s.size + cost <= MAX_PARSED {
                                s.size += cost;
                                s.texts.insert(i, (Arc::from(text), hidden));
                            }
                        }
                        (text, hidden)
                    };
                    let blank = text.trim().is_empty();
                    blanks += u64::from(blank);
                    if needle.is_some_and(|s| !text.contains(s)) {
                        continue;
                    }
                    if counting {
                        return Ok(Some((pos, Value::Null)));
                    }
                    let mut item = json!({"at":{(kind):index}});
                    if !req.metadata_only() {
                        if blank {
                            item["no_text"] = true.into();
                        }
                        if hidden {
                            item["hidden"] = true.into();
                        }
                        item["value"] = text.into();
                    }
                    return Ok(Some((pos, item)));
                }
                Ok(None)
            };
            let coverage = if pages {
                "pages_without_text"
            } else {
                "slides_without_text"
            };
            if counting {
                let mut hits = 0;
                while next()?.is_some() {
                    hits += 1;
                }
                page.annotate(json!({(coverage):blanks}));
                return page.count_result(hits, true);
            }
            // A search across blank pages must not imply an OCR result.
            let Some(first) = next()? else {
                if needle.is_some() {
                    page.annotate(json!({(coverage):blanks}));
                }
                return page.collect(|| Ok(None::<(Pos, Value)>));
            };
            let mut pending = Some(first);
            page.collect(|| match pending.take() {
                Some(v) => Ok(Some(v)),
                None => next(),
            })
        })
    }))
    .map_err(|_| Fault::data("Cannot decode PDF or slide text."))?
}
