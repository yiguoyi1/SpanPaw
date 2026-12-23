//! Local OCR runs only on an explicit read. Input bytes come from the same
//! checked handle as every other view. No file path is handed to the engine.
mod external;
#[cfg(windows)]
mod native;
use crate::{
    budget::{Budget, Payload},
    contract::{Request, Span},
    error::{Fault, Result},
    page::{Page, Pos},
    source::{Input, MAX_DOCUMENT, MAX_RECORD},
};
use serde_json::json;
use std::env;

const MAX_PAGES: usize = 8;
pub(super) const PDF_EDGE: u32 = 2400;
#[derive(Clone)]
pub(super) struct Text {
    pub engine: &'static str,
    pub language: String,
    pub pages: Vec<String>,
}

struct Window {
    key: String,
    start: usize,
    result: Text,
}
impl crate::extraction::Retained for Window {
    fn retained(&self) -> usize {
        self.key.capacity()
            + self.result.language.capacity()
            + 256
            + self
                .result
                .pages
                .iter()
                .map(|p| p.capacity() + 64)
                .sum::<usize>()
    }
}
fn recognize_window(
    cache: &crate::extraction::Cache,
    bytes: &[u8],
    key: &str,
    selected: std::ops::Range<usize>,
    resuming: bool,
    run: impl FnOnce() -> Result<Text>,
) -> Result<Text> {
    cache.with::<Option<Window>, _>(bytes, |slot| {
        if let Some(Some(w)) = slot.as_deref() {
            if w.key == key
                && w.start <= selected.start
                && selected.start < w.start + w.result.pages.len()
                && (resuming || selected.end <= w.start + w.result.pages.len())
            {
                return Ok(Text {
                    engine: w.result.engine,
                    language: w.result.language.clone(),
                    pages: w.result.pages[selected.start - w.start
                        ..(selected.end - w.start).min(w.result.pages.len())]
                        .to_vec(),
                });
            }
        }
        let output = run()?;
        if output.pages.len() != selected.len() {
            return Err(Fault::data("OCR returned an incomplete result."));
        }
        if output.pages.iter().any(|p| p.len() > MAX_RECORD) {
            return Err(Fault::limit("OCR page text exceeds 8 MiB."));
        }
        if let Some(slot) = slot {
            if output.pages.iter().map(|p| p.len() + 64).sum::<usize>()
                <= crate::extraction::MAX_PARSED
            {
                *slot = Some(Window {
                    key: key.to_owned(),
                    start: selected.start,
                    result: output.clone(),
                });
            }
        }
        Ok(output)
    })
}

pub fn read(
    cache: &crate::extraction::Cache,
    req: &Request,
    input: &mut Input,
    span: Span,
    budget: Budget,
) -> Result<Payload> {
    let len = input
        .len
        .ok_or_else(|| Fault::arg("OCR needs a local file."))?;
    if req.num("max_scan_bytes").is_some_and(|cap| cap < len) {
        return Err(Fault::scan());
    }
    if len > MAX_DOCUMENT as u64 {
        return Err(Fault::limit("OCR input exceeds 32 MiB."));
    }
    let bytes = input.bytes(len as usize, true)?;
    let pdf = bytes.starts_with(b"%PDF-");
    let count = if pdf {
        crate::document::pdf_page_count(&bytes)?
    } else {
        if req.s("pages").is_some() || req.s("view").is_some() {
            return Err(Fault::arg("Only a PDF has selectable OCR pages."));
        }
        if !crate::image::describe(&bytes, &mut json!({})) {
            return Err(Fault::unsupported("OCR expects a supported image or PDF."));
        }
        1
    };
    let end = span.end.min(count as u64) as usize;
    if span.start >= end as u64 {
        return Err(Fault::arg("OCR page is outside the PDF."));
    }
    let first = span.start as usize;
    let lang = env::var("SPANPAW_OCR_LANG").unwrap_or_default();
    if lang.len() > 64
        || !lang
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_+".contains(&b))
    {
        return Err(Fault::arg("Invalid SPANPAW_OCR_LANG configuration."));
    }
    let external = env::var_os("SPANPAW_TESSERACT").is_some() || !cfg!(windows);
    // Environment settings select the engine, so they must bind a cursor too.
    let mut binding = req.clone();
    let key = crate::scope::tag(
        json!([
            external,
            lang,
            env::var("SPANPAW_TESSERACT").ok(),
            env::var("SPANPAW_PDFTOPPM").ok(),
            env::var("TESSDATA_PREFIX").ok()
        ])
        .to_string(),
    );
    binding.args.insert("_ocr_backend".into(), json!(key));
    let mut page = Page::new(&binding, budget, "ocr", input.version.as_deref(), None)?;
    let start = page.resume.map_or(first as u64, |p| p.index);
    if start < first as u64
        || start >= end as u64
        || page.resume.is_some_and(|p| p.offset != 0 || p.other != 0)
    {
        return Err(Fault::stale());
    }
    let start = start as usize;
    // The cap is per call, not per PDF. Follow next until the selected
    // span is complete, without running OCR just to obtain a lookahead.
    let count_now = req
        .num("limit")
        .unwrap_or(MAX_PAGES as u64)
        .min(MAX_PAGES as u64);
    let stop = end.min(start + count_now as usize);
    let selected = start..stop;
    let output = recognize_window(
        cache,
        &bytes,
        &key,
        selected.clone(),
        page.resume.is_some(),
        || {
            if external {
                return external::recognize(&bytes, pdf, selected, &lang);
            }
            #[cfg(windows)]
            {
                native::recognize(&bytes, pdf, selected, &lang)
            }
            #[cfg(not(windows))]
            unreachable!()
        },
    )?;
    page.annotate(json!({"text_only":true,"ocr":true,"engine":output.engine,"language":output.language,"page_count":count}));
    page.cap_items(output.pages.len());
    let mut paragraphs = output.pages.into_iter();
    let mut i = start;
    page.collect(|| {
        if i >= end {
            return Ok(None);
        }
        let pos = Pos {
            index: i as u64,
            ..Pos::default()
        };
        i += 1;
        // Page::collect needs only the position of the first item beyond
        // --limit. Never launch another recognition just for that lookahead.
        let Some(value) = paragraphs.next() else {
            return Ok(Some((pos, serde_json::Value::Null)));
        };
        let mut item = json!({"at":{"page":i},"value":value});
        if value.trim().is_empty() {
            item["no_text"] = true.into();
        }
        Ok(Some((pos, item)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn revisiting_a_fragment_or_page_subset_does_not_repeat_recognition() {
        let cache = crate::extraction::Cache::new(true);
        let first = recognize_window(&cache, b"scan", "key", 2..5, false, || {
            Ok(Text {
                engine: "test",
                language: "zh".into(),
                pages: vec!["A".into(), "B".into(), "C".into()],
            })
        })
        .unwrap();
        assert_eq!(first.pages.len(), 3);
        let part = recognize_window(&cache, b"scan", "key", 3..4, false, || {
            panic!("unexpected OCR")
        })
        .unwrap();
        assert_eq!(part.pages, ["B"]);
        let overlap = recognize_window(&cache, b"scan", "key", 3..7, true, || {
            panic!("must reuse the decoded prefix on resume")
        })
        .unwrap();
        assert_eq!(overlap.pages, ["B", "C"]);
        let changed = recognize_window(&cache, b"scan", "other", 2..5, false, || {
            Ok(Text {
                engine: "test",
                language: "en".into(),
                pages: vec!["1".into(), "2".into(), "3".into()],
            })
        })
        .unwrap();
        assert_eq!(changed.pages, ["1", "2", "3"]);
        let different = recognize_window(&cache, b"scam", "other", 2..3, false, || {
            Err(Fault::data("changed file"))
        });
        assert!(different.is_err());
        let missing = recognize_window(&cache, b"scan", "key", 5..6, false, || {
            Err(Fault::data("unavailable"))
        });
        assert!(missing.is_err());
    }
}
