//! Locate XML elements without normalizing unrelated text or attributes.
use super::bad;
use crate::error::{Fault, Result};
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
    raw: BytesStart<'a>,
    ns: &'static str,
    pub start: usize,
    pub body: usize,
    pub empty: bool,
    scoped: bool,
}
impl Tag<'_> {
    pub fn is(&self, ns: &str, local: &str) -> bool {
        self.ns == ns && self.raw.local_name().as_ref() == local.as_bytes()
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
    let mut stack = Vec::new();
    let mut seen = false;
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
                let tag = Tag {
                    raw,
                    ns,
                    start,
                    body: end,
                    empty,
                    scoped,
                };
                if empty {
                    f(&stack, &tag, end, end)?;
                    if scoped {
                        resolver.pop();
                    }
                } else {
                    stack.push(tag);
                }
            }
            Event::End(_) => {
                let tag = stack.pop().ok_or_else(bad)?;
                f(&stack, &tag, start, end)?;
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
