//! Only the main Word story is read. Relationships, external entities,
//! macros, field instructions and deleted text are never evaluated.
use super::math::{is_math, Action, Math};
use super::symbol::word_char;
use crate::{
    error::{Fault, Result},
    office::{Alternatives, MC},
    source::{MAX_DOCUMENT, MAX_RECORD},
};
use quick_xml::{
    events::Event,
    name::{NamespaceResolver, ResolveResult},
    Reader, XmlVersion,
};
use std::io::Read;

fn bad() -> Fault {
    Fault::data("Invalid DOCX main document. Use an unencrypted .docx with word/document.xml.")
}

fn is_word(ns: &ResolveResult<'_>) -> bool {
    matches!(ns, ResolveResult::Bound(name) if matches!(name.0,
        b"http://schemas.openxmlformats.org/wordprocessingml/2006/main" |
        b"http://purl.oclc.org/ooxml/wordprocessingml/main"))
}

// A revision in the row or cell properties applies to the whole owner.
// Remember its depth through selected compatibility branches. Only direct
// Word children count, so trPrChange/tcPrChange history has no effect.
#[derive(Clone, Copy)]
pub(crate) enum TablePart {
    Other,
    Row(usize),
    Cell(usize),
    RowProps(usize),
    CellProps(usize),
    Deleted(usize),
    Guarded(usize),
}

impl TablePart {
    pub(crate) fn child(self, depth: usize, key: &[u8]) -> Self {
        use TablePart::*;
        match (self, key) {
            (_, b"tr") => Row(depth),
            (_, b"tc") => Cell(depth),
            (Row(d), b"trPr") => RowProps(d),
            (Cell(d), b"tcPr") => CellProps(d),
            (RowProps(d), b"del") | (CellProps(d), b"cellDel") => Deleted(d),
            (RowProps(d), b"ins") | (CellProps(d), b"cellIns" | b"cellMerge") => Guarded(d),
            _ => Other,
        }
    }
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Omissions {
    pub math: bool,
    pub symbol: bool,
}

// The prefix of a Word attribute is independent of its element's.
// Resolve both against the declarations in force on the element itself.
pub(crate) fn control_attr(
    e: &quick_xml::events::BytesStart<'_>,
    resolver: &NamespaceResolver,
    name: &[u8],
) -> Result<Option<String>> {
    let mut value = None;
    for attr in e.attributes() {
        let attr = attr.map_err(|_| bad())?;
        let (ns, key) = resolver.resolve_attribute(attr.key);
        // Some producers omit the attribute prefix. Preserve their page
        // breaks and field boundaries too, but ignore unrelated extensions.
        if key.as_ref() == name && (is_word(&ns) || matches!(ns, ResolveResult::Unbound)) {
            if value.is_some() {
                return Err(bad());
            }
            value = Some(
                attr.normalized_value(XmlVersion::Implicit1_0)
                    .map_err(|_| bad())?
                    .into_owned(),
            );
        }
    }
    Ok(value)
}

pub(crate) fn symbol(
    e: &quick_xml::events::BytesStart<'_>,
    resolver: &NamespaceResolver,
) -> Result<Option<char>> {
    let (mut font, mut code) = (None, None);
    for attr in e.attributes() {
        let attr = attr.map_err(|_| bad())?;
        let (ns, key) = resolver.resolve_attribute(attr.key);
        if !is_word(&ns) {
            continue;
        }
        let slot = match key.as_ref() {
            b"font" => &mut font,
            b"char" => &mut code,
            _ => continue,
        };
        *slot = Some(
            attr.normalized_value(XmlVersion::Implicit1_0)
                .map_err(|_| bad())?,
        );
    }
    Ok(match (font, code) {
        (Some(font), Some(code)) => word_char(&font, &code),
        _ => None,
    })
}

pub fn scan(data: &[u8], visit: impl FnMut(usize, &str, Omissions)) -> Result<usize> {
    let mut zip = crate::archive::open_zip(data)?;
    let main = zip.by_name("word/document.xml").map_err(|_| bad())?;
    if !main.is_file() {
        return Err(bad());
    }
    let expected = main.size();
    if expected > MAX_DOCUMENT as u64 {
        return Err(Fault::limit("DOCX main XML exceeds 32 MiB."));
    }
    // Also cap actual decompression. An archive's size claims are untrusted.
    let mut xml = Vec::new();
    main.take(MAX_DOCUMENT as u64 + 1)
        .read_to_end(&mut xml)
        .map_err(|_| bad())?;
    if xml.len() > MAX_DOCUMENT {
        return Err(Fault::limit("DOCX main XML exceeds 32 MiB."));
    }
    if xml.len() as u64 != expected {
        return Err(bad());
    }
    parse(&xml, visit)
}

pub(crate) fn parse(xml: &[u8], mut visit: impl FnMut(usize, &str, Omissions)) -> Result<usize> {
    let mut reader = Reader::from_reader(xml);
    let mut namespaces = NamespaceResolver::default();
    let mut scopes = Vec::new();
    reader.config_mut().expand_empty_elements = true;
    let mut count = 0;
    let mut text = String::new();
    let mut math = Math::default();
    let mut omissions = Omissions::default();
    let (mut depth, mut skip) = (0usize, 0usize);
    // Record the opening depth. The reader checks matched end tags, so
    // closing a run never needs a second namespace lookup.
    let (mut body, mut seen, mut closed) = (false, false, false);
    let (mut paragraph, mut inside) = (0usize, 0usize);
    let mut alternatives = Alternatives::default();
    const MAX_DEPTH: usize = 256;
    let mut table = [TablePart::Other; MAX_DEPTH + 1];
    let mut runs = Vec::new();
    loop {
        let event = reader.read_event().map_err(|_| bad())?;
        match event {
            Event::Start(e) => {
                depth += 1;
                if depth > MAX_DEPTH {
                    return Err(Fault::limit("DOCX markup nested too deeply."));
                }
                table[depth] = TablePart::Other;
                // Most documents declare every prefix on the root. Avoid
                // reparsing ordinary run attributes as namespace declarations.
                if depth == 1 || memchr::memmem::find(e.attributes_raw(), b"xmlns").is_some() {
                    namespaces.push(&e).map_err(|_| bad())?;
                    scopes.push(depth);
                }
                let name = e.local_name();
                let key = name.as_ref();
                if skip != 0 {
                    continue;
                }
                if depth == 1 {
                    if closed
                        || key != b"document"
                        || !is_word(&namespaces.resolve_element(e.name()).0)
                    {
                        return Err(bad());
                    }
                    continue;
                }
                if matches!(key, b"AlternateContent" | b"Choice" | b"Fallback")
                    && matches!(namespaces.resolve_element(e.name()).0,
                        ResolveResult::Bound(ns) if ns.0 == MC.as_bytes())
                {
                    if alternatives.include(depth, key)? {
                        table[depth] = table[depth - 1];
                    } else {
                        skip = depth;
                    }
                    continue;
                }
                if paragraph != 0
                    && (math.active() || key == b"oMath")
                    && is_math(&namespaces.resolve_element(e.name()).0)
                {
                    match math.open(&e, depth, &mut text) {
                        Action::Text => inside = depth,
                        Action::Skip => skip = depth,
                        Action::Continue => {}
                    }
                    continue;
                }
                if !matches!(
                    key,
                    b"body"
                        | b"tr"
                        | b"trPr"
                        | b"tc"
                        | b"tcPr"
                        | b"cellDel"
                        | b"del"
                        | b"moveFrom"
                        | b"txbxContent"
                        | b"p"
                        | b"r"
                        | b"t"
                        | b"tab"
                        | b"ptab"
                        | b"br"
                        | b"cr"
                        | b"noBreakHyphen"
                        | b"softHyphen"
                        | b"rt"
                        | b"sym"
                ) || !is_word(&namespaces.resolve_element(e.name()).0)
                {
                    continue;
                }
                table[depth] = table[depth - 1].child(depth, key);
                if let TablePart::Deleted(owner) = table[depth] {
                    skip = owner;
                    continue;
                }
                match key {
                    b"body" if depth == 2 && !seen => {
                        body = true;
                        seen = true;
                    }
                    b"body" => return Err(bad()),
                    b"del" | b"moveFrom" | b"txbxContent" | b"rt" => skip = depth,
                    b"p" if body => {
                        if paragraph != 0 {
                            return Err(bad());
                        }
                        paragraph = depth;
                    }
                    b"r" if paragraph != 0 => runs.push(depth),
                    b"sym" if runs.last() == Some(&(depth - 1)) => {
                        if let Some(ch) = symbol(&e, &namespaces)? {
                            text.push(ch);
                        } else {
                            omissions.symbol = true;
                            text.push('\u{fffc}');
                        }
                    }
                    b"t" if paragraph != 0 => inside = depth,
                    // w:tabs/w:tab declares a tab stop. Only a run's child emits text.
                    b"tab" | b"ptab" if runs.last() == Some(&(depth - 1)) => text.push('\t'),
                    b"br" | b"cr" if paragraph != 0 => text.push('\n'),
                    b"noBreakHyphen" if paragraph != 0 => text.push('\u{2011}'),
                    b"softHyphen" if paragraph != 0 => text.push('\u{ad}'),
                    _ => {}
                }
            }
            Event::End(_) => {
                alternatives.close(depth);
                if math.active() {
                    omissions.math |= math.close(depth, &mut text);
                }
                if scopes.last() == Some(&depth) {
                    scopes.pop();
                    namespaces.pop();
                }
                if skip == depth {
                    skip = 0;
                }
                if runs.last() == Some(&depth) {
                    runs.pop();
                }
                if inside == depth {
                    inside = 0;
                }
                if paragraph == depth {
                    if count >= 200_000 {
                        return Err(Fault::limit("DOCX exceeds 200000 paragraphs."));
                    }
                    visit(count, &text, omissions);
                    omissions = Omissions::default();
                    count += 1;
                    text.clear();
                    paragraph = 0;
                }
                if depth == 2 {
                    body = false;
                }
                if depth == 1 {
                    closed = true;
                }
                depth = depth.checked_sub(1).ok_or_else(bad)?;
            }
            Event::Text(e) if inside != 0 && skip == 0 => {
                text.push_str(&e.xml10_content().map_err(|_| bad())?)
            }
            Event::CData(e) if inside != 0 && skip == 0 => {
                text.push_str(&e.xml10_content().map_err(|_| bad())?)
            }
            Event::GeneralRef(e) if inside != 0 && skip == 0 => {
                if let Some(ch) = e.resolve_char_ref().map_err(|_| bad())? {
                    text.push(ch);
                } else {
                    let name = e.decode().map_err(|_| bad())?;
                    text.push_str(
                        quick_xml::escape::resolve_predefined_entity(&name).ok_or_else(bad)?,
                    );
                }
            }
            Event::DocType(_) => return Err(bad()),
            Event::Eof => break,
            _ => {}
        }
        if text.len() > MAX_RECORD {
            return Err(Fault::limit("DOCX paragraph exceeds 8 MiB."));
        }
    }
    if !closed || !seen || depth != 0 || body || paragraph != 0 {
        return Err(bad());
    }
    Ok(count)
}
