use super::{
    bad,
    package::{Kind, Package},
    xml::{walk, Node, Ns},
};
use crate::{
    contract::{Request, Span},
    document::{
        math::{Action, Math},
        sections::Details,
        DocumentReply,
    },
    error::{Fault, Result},
    page::Page,
    source::MAX_RECORD,
};

pub(super) fn order(pkg: &mut Package) -> Result<Vec<String>> {
    let mut links = pkg.links(Kind::Slides)?;
    let mut names = Vec::new();
    let mut in_list = false;
    walk(
        &pkg.part("ppt/presentation.xml")?,
        Ns::Presentation,
        b"presentation",
        |depth, node| {
            match node {
                Node::Start(tag) if tag.ns == Ns::Presentation => match (depth, tag.name) {
                    (2, b"sldIdLst") => in_list = true,
                    (3, b"sldId") if in_list => names.push(links.take(&tag.rel_id()?)?.path),
                    _ => {}
                },
                Node::End if depth == 2 => in_list = false,
                _ => {}
            }
            Ok(())
        },
    )?;
    Ok(names)
}
pub(super) fn slide(xml: &[u8]) -> Result<(String, Details)> {
    let mut details = Details::default();
    let mut math = Math::default();
    let mut alternatives = Vec::new();
    let (mut shapes, mut paragraph, mut text, mut skip) = (0, 0, 0, 0);
    let (mut row, mut cell) = (0, 0);
    let (mut first_cell, mut first_paragraph) = (true, true);
    let mut value = String::new();
    let mut seen = false;
    walk(xml, Ns::Presentation, b"sld", |depth, evt| {
        if skip != 0 {
            if depth == skip && matches!(evt, Node::End) {
                skip = 0;
            }
            return Ok(());
        }
        match evt {
            Node::Start(t) => match (t.ns, t.name) {
                (Ns::Presentation, b"sld") if depth == 1 => {
                    details.hidden =
                        matches!(t.attr(b"show")?.as_deref(), Some("0" | "false" | "off"));
                }
                (Ns::Presentation, b"spTree") if depth == 3 => {
                    shapes = depth;
                    seen = true;
                }
                (Ns::Presentation | Ns::Drawing, b"extLst") => skip = depth,
                (Ns::Compatibility, b"AlternateContent") => alternatives.push((depth, false)),
                (Ns::Compatibility, b"Choice" | b"Fallback") => {
                    if let Some((level, selected)) = alternatives.last_mut() {
                        if depth != *level + 1 {
                            return Err(bad());
                        }
                        if *selected {
                            skip = depth;
                        } else {
                            *selected = true;
                        }
                    }
                }
                (Ns::Math, key) if paragraph != 0 && (math.active() || key == b"oMath") => {
                    match math.open(t.start, depth, &mut value) {
                        Action::Skip => skip = depth,
                        Action::Text => text = depth,
                        Action::Continue => {}
                    }
                }
                // Keep the grid legible in plain text, including empty cells.
                // A line break inside a cell must not start another table row.
                (Ns::Drawing, b"tr") if shapes != 0 => {
                    if row != 0 {
                        return Err(bad());
                    }
                    row = depth;
                    first_cell = true;
                    if !value.is_empty() {
                        value.push('\n');
                    }
                }
                (Ns::Drawing, b"tc") if row != 0 && depth == row + 1 => {
                    if !first_cell {
                        value.push('\t');
                    }
                    first_cell = false;
                    first_paragraph = true;
                    cell = depth;
                }
                (Ns::Drawing, b"p") if shapes != 0 => {
                    if paragraph != 0 {
                        return Err(bad());
                    }
                    paragraph = depth;
                    if cell != 0 {
                        if !first_paragraph {
                            value.push('\u{2028}');
                        }
                        first_paragraph = false;
                    } else if !value.is_empty() {
                        value.push('\n');
                    }
                }
                (Ns::Drawing, b"br") if paragraph != 0 => {
                    value.push(if cell != 0 { '\u{2028}' } else { '\n' })
                }
                (Ns::Drawing, b"t") if paragraph != 0 => text = depth,
                _ => {}
            },
            Node::Text(s) if depth == text && text != 0 => value.push_str(s),
            Node::End => {
                if alternatives
                    .last()
                    .is_some_and(|(level, _)| *level == depth)
                {
                    alternatives.pop();
                }
                if math.active() {
                    details.math_omitted |= math.close(depth, &mut value);
                }
                if depth == text {
                    text = 0;
                }
                if depth == paragraph {
                    paragraph = 0;
                }
                if depth == cell {
                    cell = 0;
                }
                if depth == row {
                    row = 0;
                }
                if depth == shapes {
                    shapes = 0;
                }
            }
            _ => {}
        }
        if value.len() > MAX_RECORD {
            return Err(Fault::limit("Slide text exceeds 8 MiB."));
        }
        Ok(())
    })?;
    if !seen {
        return Err(bad());
    }
    Ok((value, details))
}
struct Presentation<'a> {
    pkg: Package<'a>,
    paths: Vec<String>,
}
impl crate::document::sections::Sections for Presentation<'_> {
    const KIND: &'static str = "slide";
    fn len(&self) -> usize {
        self.paths.len()
    }
    fn text_at(&mut self, index: usize) -> Result<(String, Details)> {
        slide(&self.pkg.part(&self.paths[index])?)
    }
}
pub(super) fn read(
    cache: &crate::extraction::Cache,
    data: &[u8],
    req: &Request,
    page: Page,
    span: Span,
) -> Result<DocumentReply> {
    crate::document::sections::read(cache, data, page, req, span, || {
        let mut pkg = Package::new(data)?;
        let paths = order(&mut pkg)?;
        Ok(Presentation { pkg, paths })
    })
}
