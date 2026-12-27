//! Small, namespace-aware OOXML reader. Only explicit, internal package
//! relationships are followed. No entity, disk or network resolution.
use super::bad;
use crate::error::{Fault, Result};
use quick_xml::{
    events::{BytesStart, Event},
    name::{NamespaceResolver, ResolveResult},
    Reader, XmlVersion,
};
use std::borrow::Cow;

pub(crate) const MC: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";

// Text extraction and editing expose one representation, never the
// concatenation of mutually exclusive choices. This is a deterministic
// first-branch view, independent of the installed Office version.
#[derive(Default)]
pub(crate) struct Alternatives(Vec<(usize, bool)>);
impl Alternatives {
    pub(crate) fn include(&mut self, depth: usize, name: &[u8]) -> Result<bool> {
        match name {
            b"AlternateContent" => self.0.push((depth, false)),
            b"Choice" | b"Fallback" => {
                let Some((_, selected)) =
                    self.0.last_mut().filter(|(parent, _)| *parent + 1 == depth)
                else {
                    return Err(Fault::data(
                        "Expected a compatibility branch directly inside AlternateContent.",
                    ));
                };
                if *selected {
                    return Ok(false);
                }
                *selected = true;
            }
            _ => {}
        }
        Ok(true)
    }

    pub(crate) fn close(&mut self, depth: usize) {
        if self.0.last().is_some_and(|&(level, _)| level == depth) {
            self.0.pop();
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Ns {
    Sheet,
    Presentation,
    Drawing,
    Math,
    Compatibility,
    Package,
    Other,
}
fn ns_of(ns: ResolveResult<'_>) -> Ns {
    if crate::document::math::is_math(&ns) {
        return Ns::Math;
    }
    let ResolveResult::Bound(name) = ns else {
        return Ns::Other;
    };
    match name.0 {
        b"http://schemas.openxmlformats.org/spreadsheetml/2006/main"
        | b"http://purl.oclc.org/ooxml/spreadsheetml/main" => Ns::Sheet,
        b"http://schemas.openxmlformats.org/presentationml/2006/main"
        | b"http://purl.oclc.org/ooxml/presentationml/main" => Ns::Presentation,
        b"http://schemas.openxmlformats.org/drawingml/2006/main"
        | b"http://purl.oclc.org/ooxml/drawingml/main" => Ns::Drawing,
        b"http://schemas.openxmlformats.org/package/2006/relationships"
        | b"http://purl.oclc.org/ooxml/package/relationships" => Ns::Package,
        name if name == MC.as_bytes() => Ns::Compatibility,
        _ => Ns::Other,
    }
}

pub(super) struct Tag<'a> {
    pub ns: Ns,
    pub name: &'a [u8],
    pub(super) start: &'a BytesStart<'a>,
    resolver: &'a NamespaceResolver,
}
impl<'a> Tag<'a> {
    pub fn attr(&self, key: &[u8]) -> Result<Option<Cow<'a, str>>> {
        for a in self.start.attributes() {
            let a = a.map_err(|_| bad())?;
            if a.key.as_ref() == key {
                return a
                    .normalized_value(XmlVersion::Implicit1_0)
                    .map(Some)
                    .map_err(|_| bad());
            }
        }
        Ok(None)
    }
    pub fn required(&self, key: &[u8]) -> Result<String> {
        self.attr(key)?
            .filter(|s| !s.is_empty())
            .map(Cow::into_owned)
            .ok_or_else(bad)
    }
    pub fn rel_id(&self) -> Result<String> {
        rel_id(self.start, self.resolver)
    }
}
pub(super) fn rel_id(start: &BytesStart<'_>, resolver: &NamespaceResolver) -> Result<String> {
    for a in start.attributes() {
        let a = a.map_err(|_| bad())?;
        if a.key.local_name().as_ref() != b"id" {
            continue;
        }
        if let ResolveResult::Bound(ns) = resolver.resolve_attribute(a.key).0 {
            if matches!(
                ns.0,
                b"http://schemas.openxmlformats.org/officeDocument/2006/relationships"
                    | b"http://purl.oclc.org/ooxml/officeDocument/relationships"
            ) {
                return a
                    .normalized_value(XmlVersion::Implicit1_0)
                    .map(Cow::into_owned)
                    .map_err(|_| bad());
            }
        }
    }
    Err(bad())
}

pub(super) enum Node<'a> {
    Start(Tag<'a>),
    Text(&'a str),
    End,
}

pub(super) fn walk(
    xml: &[u8],
    expected: Ns,
    root: &[u8],
    mut accept: impl FnMut(usize, Node<'_>) -> Result<()>,
) -> Result<()> {
    walk_until(xml, expected, root, |d, evt| {
        accept(d, evt)?;
        Ok(false)
    })
}

/// Namespace bindings can only change on an element with an xmlns
/// attribute. A false positive just asks the resolver to parse that tag.
pub(super) fn binds_namespaces(start: &BytesStart<'_>) -> bool {
    let attrs = start.attributes_raw();
    attrs.len() >= 5 && memchr::memmem::find(attrs, b"xmlns").is_some()
}

/// A worksheet selection can stop after the requested range or first match.
/// All other readers validate the complete XML part through `walk`.
pub(super) fn walk_until(
    xml: &[u8],
    expected: Ns,
    root: &[u8],
    mut stop_at: impl FnMut(usize, Node<'_>) -> Result<bool>,
) -> Result<()> {
    let mut reader = Reader::from_reader(xml);
    reader.config_mut().expand_empty_elements = true;
    let mut resolver = NamespaceResolver::default();
    let mut scopes = Vec::new();
    let (mut depth, mut closed) = (0usize, false);
    loop {
        let done = match reader.read_event().map_err(|_| bad())? {
            Event::Start(start) => {
                depth += 1;
                if depth > 256 {
                    return Err(Fault::limit("Office XML exceeds 256 levels."));
                }
                if depth == 1 || binds_namespaces(&start) {
                    resolver.push(&start).map_err(|_| bad())?;
                    scopes.push(depth);
                }
                let ns = ns_of(resolver.resolve_element(start.name()).0);
                let name = start.local_name();
                if depth == 1 && (closed || ns != expected || name.as_ref() != root) {
                    return Err(bad());
                }
                stop_at(
                    depth,
                    Node::Start(Tag {
                        ns,
                        name: name.as_ref(),
                        start: &start,
                        resolver: &resolver,
                    }),
                )?
            }
            Event::End(_) => {
                let done = stop_at(depth, Node::End)?;
                if scopes.last() == Some(&depth) {
                    scopes.pop();
                    resolver.pop();
                }
                depth = depth.checked_sub(1).ok_or_else(bad)?;
                closed |= depth == 0;
                done
            }
            Event::Text(e) => {
                // Normalize XML line endings before resolving SpreadsheetML escapes.
                let s = e.xml10_content().map_err(|_| bad())?;
                if depth == 0 && !s.trim().is_empty() {
                    return Err(bad());
                }
                stop_at(depth, Node::Text(&s))?
            }
            Event::CData(e) if depth > 0 => {
                stop_at(depth, Node::Text(&e.xml10_content().map_err(|_| bad())?))?
            }
            Event::GeneralRef(e) if depth > 0 => {
                if let Some(ch) = e.resolve_char_ref().map_err(|_| bad())? {
                    stop_at(depth, Node::Text(ch.encode_utf8(&mut [0; 4])))?
                } else {
                    let name = e.decode().map_err(|_| bad())?;
                    stop_at(
                        depth,
                        Node::Text(
                            quick_xml::escape::resolve_predefined_entity(&name).ok_or_else(bad)?,
                        ),
                    )?
                }
            }
            Event::DocType(_) | Event::CData(_) | Event::GeneralRef(_) => return Err(bad()),
            Event::Eof => break,
            _ => false,
        };
        if done {
            return Ok(());
        }
    }
    if !closed || depth != 0 {
        return Err(bad());
    }
    Ok(())
}
