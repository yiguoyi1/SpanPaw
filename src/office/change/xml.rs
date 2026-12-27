//! Locate XML elements without normalizing unrelated text or attributes.
use super::bad;
use crate::document::word::TablePart;
use crate::error::{Fault, Result};
use crate::office::{Alternatives, MC};
use crate::source::MAX_DOCUMENT;
use quick_xml::{
    events::{BytesStart, Event},
    name::{NamespaceResolver, ResolveResult},
    Reader, XmlVersion,
};
use std::ops::Range;

pub(in crate::office) const W: &str =
    "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
pub(in crate::office) const X: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
pub(in crate::office) const P: &str = "http://schemas.openxmlformats.org/presentationml/2006/main";
pub(in crate::office) const A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
pub(in crate::office) const R: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
pub(in crate::office) const REL: &str =
    "http://schemas.openxmlformats.org/package/2006/relationships";
pub(in crate::office) const HEAD: &str =
    r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#;

pub(in crate::office) fn validate(value: &str) -> Result<()> {
    if value.chars().any(|c| {
        matches!(c, '\u{fffe}' | '\u{ffff}') || c < ' ' && !matches!(c, '\n' | '\r' | '\t')
    }) {
        return Err(Fault::data("Character not representable in XML 1.0."));
    }
    Ok(())
}
pub(in crate::office) fn esc(value: &str) -> Result<String> {
    validate(value)?;
    Ok(quick_xml::escape::escape(value).into_owned())
}
pub(in crate::office) struct Tag<'a> {
    pub(in crate::office) raw: BytesStart<'a>,
    ns: &'static str,
    pub start: usize,
    pub body: usize,
    pub empty: bool,
    scoped: bool,
    pub(super) table: TablePart,
}
impl Tag<'_> {
    pub fn is(&self, ns: &str, local: &str) -> bool {
        self.ns == ns && self.raw.local_name().as_ref() == local.as_bytes()
    }
    // On/off elements default to on when val is missing. Only one explicit
    // value in the element's own namespace can authorize an edit.
    pub fn explicitly_off(&self, resolver: &NamespaceResolver) -> Result<bool> {
        let ns = resolver.resolve_element(self.raw.name()).0;
        let mut off = false;
        for attr in self.raw.attributes() {
            let attr = attr.map_err(|_| bad())?;
            let (binding, local) = resolver.resolve_attribute(attr.key);
            if local.as_ref() == b"val" {
                if off || binding != ns {
                    return Ok(false);
                }
                let value = attr
                    .normalized_value(XmlVersion::Implicit1_0)
                    .map_err(|_| bad())?;
                if !matches!(value.as_ref(), "0" | "off" | "false") {
                    return Ok(false);
                }
                off = true;
            }
        }
        Ok(off)
    }
    pub fn word_prefix(&self) -> Result<&str> {
        if self.ns != W {
            return Err(Fault::unsupported(
                "A new Word paragraph needs a Word parent element.",
            ));
        }
        self.prefix()
    }
    pub fn local(&self) -> &[u8] {
        let name = &self.raw[..self.raw.name().as_ref().len()];
        name.split(|&c| c == b':').next_back().unwrap_or_default()
    }
    pub fn attr(&self, key: &str) -> Result<Option<String>> {
        Ok(self.attr_view(key)?.map(std::borrow::Cow::into_owned))
    }
    pub fn attr_view(&self, key: &str) -> Result<Option<std::borrow::Cow<'_, str>>> {
        for attr in self.raw.attributes() {
            let a = attr.map_err(|_| bad())?;
            if a.key.as_ref() == key.as_bytes() {
                return a
                    .normalized_value(XmlVersion::Implicit1_0)
                    .map(Some)
                    .map_err(|_| bad());
            }
        }
        Ok(None)
    }
    pub fn name(&self) -> Result<&str> {
        std::str::from_utf8(&self.raw[..self.raw.name().as_ref().len()]).map_err(|_| bad())
    }
    pub fn prefix(&self) -> Result<&str> {
        let name = self.name()?;
        Ok(&name[..name.len() - self.local().len()])
    }
    pub fn opening(&self, changes: &[(&str, Option<&str>)]) -> Result<String> {
        let mut out = format!("<{}", self.name()?);
        for a in self.raw.attributes() {
            let a = a.map_err(|_| bad())?;
            let key = std::str::from_utf8(a.key.as_ref()).map_err(|_| bad())?;
            if !changes.iter().any(|(k, _)| *k == key) {
                let v = a
                    .normalized_value(XmlVersion::Implicit1_0)
                    .map_err(|_| bad())?;
                out.push_str(&format!(" {key}=\"{}\"", esc(&v)?));
            }
        }
        for &(k, v) in changes {
            if let Some(s) = v {
                out.push_str(&format!(" {k}=\"{}\"", esc(s)?));
            }
        }
        out.push('>');
        Ok(out)
    }
}
fn kind(ns: ResolveResult<'_>) -> Result<&'static str> {
    let uri = match ns {
        ResolveResult::Bound(uri) => std::str::from_utf8(uri.0).map_err(|_| bad())?,
        ResolveResult::Unbound => return Ok(""),
        ResolveResult::Unknown(_) => return Err(bad()),
    };
    Ok(match uri {
        MC => MC,
        W | "http://purl.oclc.org/ooxml/wordprocessingml/main" => W,
        X | "http://purl.oclc.org/ooxml/spreadsheetml/main" => X,
        P | "http://purl.oclc.org/ooxml/presentationml/main" => P,
        A | "http://purl.oclc.org/ooxml/drawingml/main" => A,
        REL | "http://purl.oclc.org/ooxml/package/relationships" => REL,
        _ => "",
    })
}
/// Calls the visitor on closing (including self-closing) tags in source order.
/// The two offsets delimit the closing tag. Parents exclude the element.
pub(in crate::office) fn visit(
    xml: &[u8],
    mut f: impl FnMut(&[Tag], &Tag, usize, usize) -> Result<()>,
) -> Result<()> {
    visit_parts(xml, false, |parents, tag, close, end, _| {
        f(parents, tag, close, end)
    })
}

pub(in crate::office) fn visit_parts(
    xml: &[u8],
    select_text: bool,
    mut f: impl FnMut(&[Tag], &Tag, usize, usize, &NamespaceResolver) -> Result<()>,
) -> Result<()> {
    let text = std::str::from_utf8(xml)
        .map_err(|_| Fault::unsupported("Editing requires UTF-8 Office XML."))?;
    validate(text)?;
    let offset = if xml.starts_with(b"\xef\xbb\xbf") {
        3
    } else {
        0
    };
    let mut reader = Reader::from_reader(&xml[offset..]);
    let mut resolver = NamespaceResolver::default();
    let mut stack: Vec<Tag<'_>> = Vec::new();
    let mut seen = false;
    let mut alternatives = Alternatives::default();
    let mut skip = 0;
    loop {
        let start = offset + reader.buffer_position() as usize;
        let ev = reader.read_event().map_err(|_| bad())?;
        let end = offset + reader.buffer_position() as usize;
        let empty = matches!(ev, Event::Empty(_));
        match ev {
            Event::Start(raw) | Event::Empty(raw) => {
                if stack.len() >= 256 || stack.is_empty() && seen {
                    return Err(bad());
                }
                seen = true;
                let scoped = stack.is_empty() || super::super::xml::binds_namespaces(&raw);
                if scoped {
                    resolver.push(&raw).map_err(|_| bad())?;
                }
                let ns = kind(resolver.resolve_element(raw.name()).0)?;
                let depth = stack.len() + 1;
                let mut table = TablePart::Other;
                if select_text && skip == 0 {
                    let parent = stack.last().map_or(TablePart::Other, |t| t.table);
                    let local = raw.local_name();
                    let key = local.as_ref();
                    if ns == W {
                        table = parent.child(depth, key);
                        match table {
                            TablePart::Deleted(owner) => skip = owner,
                            TablePart::Guarded(owner) => stack[owner - 1].table = table,
                            _ => {}
                        }
                    } else if ns == MC
                        && matches!(key, b"AlternateContent" | b"Choice" | b"Fallback")
                    {
                        // Even an empty Choice consumes the first branch.
                        if alternatives.include(depth, key)? {
                            table = parent;
                        } else if !empty {
                            skip = depth;
                        }
                    }
                }
                let tag = Tag {
                    table,
                    raw,
                    ns,
                    start,
                    body: end,
                    empty,
                    scoped,
                };
                if empty {
                    if skip == 0 {
                        f(&stack, &tag, end, end, &resolver)?;
                    }
                    if ns == MC {
                        alternatives.close(depth);
                    }
                    if scoped {
                        resolver.pop();
                    }
                } else {
                    stack.push(tag);
                }
            }
            Event::End(_) => {
                let tag = stack.pop().ok_or_else(bad)?;
                let depth = stack.len() + 1;
                if skip == 0 {
                    f(&stack, &tag, start, end, &resolver)?;
                } else if skip == depth {
                    skip = 0;
                }
                if tag.ns == MC {
                    alternatives.close(depth);
                }
                if tag.scoped {
                    resolver.pop();
                }
            }
            Event::DocType(_) => {
                return Err(Fault::unsupported(
                    "Cannot edit XML containing a document type.",
                ))
            }
            Event::Text(t) if stack.is_empty() && !t.iter().all(u8::is_ascii_whitespace) => {
                return Err(bad())
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if !seen || !stack.is_empty() {
        return Err(bad());
    }
    Ok(())
}

pub(in crate::office) type Patch = (Range<usize>, String);
pub(in crate::office) fn splice(xml: &[u8], mut patches: Vec<Patch>) -> Result<Vec<u8>> {
    patches.sort_by_key(|(r, _)| (r.start, r.end));
    let mut size = xml.len();
    let mut at = 0;
    for (r, t) in &patches {
        if r.start < at || r.start > r.end || r.end > xml.len() {
            return Err(crate::transfer::structured::overlap());
        }
        size = size
            .checked_sub(r.len())
            .and_then(|n| n.checked_add(t.len()))
            .ok_or_else(bad)?;
        at = r.end;
    }
    if size > MAX_DOCUMENT {
        return Err(Fault::limit("Resulting XML part exceeds 32 MiB."));
    }
    let mut result = Vec::with_capacity(size);
    at = 0;
    for (r, t) in patches {
        result.extend_from_slice(&xml[at..r.start]);
        result.extend_from_slice(t.as_bytes());
        at = r.end;
    }
    result.extend_from_slice(&xml[at..]);
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_namespace_changes_expire_and_plain_coordinates_stay_borrowed() {
        let xml = format!(
            r#"<sheet xmlns="{X}" xmlns:w="{W}"><c r="A1"/><section xmlns="foreign"><c r="B2"/></section><w:p xmlns:w="other"/><w:p/><c r="A&#49;"/></sheet>"#
        );
        let mut found = vec![];
        visit(xml.as_bytes(), |_, tag, _, _| {
            if tag.is(X, "c") {
                let value = tag.attr_view("r")?.unwrap();
                found.push((
                    value.to_string(),
                    matches!(value, std::borrow::Cow::Borrowed(_)),
                ));
            }
            if tag.is(W, "p") {
                found.push(("word".into(), false));
            }
            Ok(())
        })
        .unwrap();
        assert_eq!(
            found,
            [
                ("A1".into(), true),
                ("word".into(), false),
                ("A1".into(), false)
            ]
        );
        assert!(visit(b"<root><x:c/></root>", |_, _, _, _| Ok(())).is_err());
        assert!(visit(b"<!DOCTYPE root><root/>", |_, _, _, _| Ok(())).is_err());
    }
}
