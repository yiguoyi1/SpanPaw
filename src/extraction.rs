//! Bounded reuse across local files within one MCP session. Reached only
//! *after* a fresh checked open and scan-capped full read. Compare bytes
//! exactly so same-size edits with a restored timestamp cannot serve stale data.
use crate::error::Result;
use std::{any::Any, cell::RefCell};

const MAX_ENTRIES: usize = 8;
const MAX_SOURCE: usize = 4 << 20;
pub const MAX_PARSED: usize = 8 << 20;

pub(crate) trait Retained {
    /// Estimated bytes kept beyond this request. Zero means nothing to reuse.
    fn retained(&self) -> usize;
}
impl<T: Retained> Retained for Option<T> {
    fn retained(&self) -> usize {
        self.as_ref().map_or(0, Retained::retained)
    }
}

struct Entry {
    source: Box<[u8]>,
    extracted: Box<dyn Any + Send>,
    parsed: usize,
}

/// Oldest entry first. A short vector avoids hashing every document and
/// keeps both byte caps shared across the entire session, not per file.
pub struct Cache(Option<RefCell<Vec<Entry>>>);
impl Cache {
    pub fn new(enabled: bool) -> Self {
        Self(enabled.then(RefCell::default))
    }
    pub fn with<T: Default + Retained + Send + 'static, R>(
        &self,
        source: &[u8],
        compute: impl FnOnce(Option<&mut T>) -> Result<R>,
    ) -> Result<R> {
        let Some(slot) = self.0.as_ref().filter(|_| source.len() <= MAX_SOURCE) else {
            return compute(None);
        };
        // Take only this entry out. An error or unwind cannot leak partially
        // populated text, and does not invalidate unrelated documents.
        let mut entry = {
            let mut entries = slot.borrow_mut();
            let hit = entries
                .iter()
                .rposition(|e| e.extracted.is::<T>() && e.source.as_ref() == source);
            hit.map(|i| entries.remove(i)).unwrap_or_else(|| Entry {
                source: source.into(),
                extracted: Box::<T>::default(),
                parsed: 0,
            })
        };
        let state = entry
            .extracted
            .downcast_mut::<T>()
            .expect("matching cache type");
        let result = compute(Some(state))?;
        entry.parsed = state.retained();
        if !(1..=MAX_PARSED).contains(&entry.parsed) {
            return Ok(result);
        }
        let mut entries = slot.borrow_mut();
        let (mut input, mut parsed) = (source.len(), entry.parsed);
        let keep = entries
            .iter()
            .rev()
            .take(MAX_ENTRIES - 1)
            .take_while(|e| {
                input += e.source.len();
                parsed += e.parsed;
                input <= MAX_SOURCE && parsed <= MAX_PARSED
            })
            .count();
        let discard = entries.len() - keep;
        entries.drain(..discard);
        entries.push(entry);
        Ok(result)
    }
}

#[cfg(test)]
impl Retained for String {
    fn retained(&self) -> usize {
        self.capacity()
    }
}
#[cfg(test)]
impl Retained for usize {
    fn retained(&self) -> usize {
        std::mem::size_of::<Self>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_is_opt_in_scoped_by_content_and_type_and_drops_failed_loads() {
        let off = Cache::new(false);
        off.with::<String, _>(b"a", |s| {
            assert!(s.is_none());
            Ok(())
        })
        .unwrap();
        let on = Cache::new(true);
        on.with::<String, _>(b"aaa", |s| {
            s.unwrap().push_str("hit");
            Ok(())
        })
        .unwrap();
        on.with::<String, _>(b"aaa", |s| {
            assert_eq!(s.unwrap(), "hit");
            Ok(())
        })
        .unwrap();
        on.with::<String, _>(b"aab", |s| {
            assert!(s.unwrap().is_empty());
            Ok(())
        })
        .unwrap();
        on.with::<usize, _>(b"aab", |s| {
            assert_eq!(*s.unwrap(), 0);
            Ok(())
        })
        .unwrap();
        let failed: Result<()> = on.with::<usize, _>(b"aab", |s| {
            *s.unwrap() = 4;
            Err(crate::error::Fault::scan())
        });
        assert!(failed.is_err());
        on.with::<usize, _>(b"aab", |s| {
            assert_eq!(*s.unwrap(), 0);
            Ok(())
        })
        .unwrap();
        on.with::<String, _>(&vec![1; MAX_SOURCE + 1], |s| {
            assert!(s.is_none());
            Ok(())
        })
        .unwrap();
    }
}

#[cfg(test)]
mod mixed_sources {
    use super::*;

    #[test]
    fn alternating_sources_reuse_text_but_an_error_discards_only_the_failing_one() {
        let cache = Cache::new(true);
        for source in [b"pdf", b"doc", b"ppt", b"xls"] {
            cache
                .with::<String, _>(source, |v| {
                    *v.unwrap() = String::from_utf8(source.to_vec()).unwrap();
                    Ok(())
                })
                .unwrap();
        }
        for source in [b"pdf", b"doc", b"ppt", b"xls"] {
            cache
                .with::<String, _>(source, |v| {
                    assert_eq!(v.unwrap().as_bytes(), source);
                    Ok(())
                })
                .unwrap();
        }
        let err: Result<()> = cache.with::<String, _>(b"pdf", |_| Err(crate::error::Fault::scan()));
        assert!(err.is_err());
        cache
            .with::<String, _>(b"doc", |v| {
                assert_eq!(v.unwrap(), "doc");
                Ok(())
            })
            .unwrap();
        cache
            .with::<String, _>(b"pdf", |v| {
                assert!(v.unwrap().is_empty());
                Ok(())
            })
            .unwrap();
    }

    #[test]
    fn source_and_extracted_byte_caps_consider_the_entire_window() {
        let cache = Cache::new(true);
        let small = vec![1; MAX_SOURCE / 2];
        let medium = vec![2; MAX_SOURCE / 2];
        let extra = vec![3; MAX_SOURCE / 2];
        for source in [&small, &medium, &small, &extra] {
            cache
                .with::<String, _>(source, |v| {
                    v.unwrap().push('x');
                    Ok(())
                })
                .unwrap();
        }
        cache
            .with::<String, _>(&small, |v| {
                assert_eq!(v.unwrap(), "xx");
                Ok(())
            })
            .unwrap();
        cache
            .with::<String, _>(&medium, |v| {
                assert!(v.unwrap().is_empty());
                Ok(())
            })
            .unwrap();
        for source in [b"first", b"other"] {
            cache
                .with::<String, _>(source, |slot| {
                    *slot.unwrap() = "x".repeat(MAX_PARSED / 2 + 1);
                    Ok(())
                })
                .unwrap();
        }
        cache
            .with::<String, _>(b"first", |slot| {
                assert!(slot.unwrap().is_empty());
                Ok(())
            })
            .unwrap();
    }
}
