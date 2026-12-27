//! Word and DrawingML can split a word across differently formatted runs.
//! Match the decoded paragraph, then change just the affected text nodes.
use super::{
    bad, base,
    xml::{self, esc, Patch, Tag, A, HEAD, P, W},
    Package, Parts,
};
use crate::{
    document::word,
    error::{Fault, Result},
    source::MAX_RECORD,
    transfer::structured::{self, Change, Format, Job, Report, Step},
};
use quick_xml::name::NamespaceResolver;
use serde_json::json;
use std::ops::Range;

fn unsupported() -> Fault {
    Fault::unsupported("The selected paragraph contains fields, protected runs, revisions or unsupported markup. Choose an ordinary text run.")
}
fn normalized(s: &str) -> String {
    s.replace("\r\n", "\n").replace('\r', "\n")
}
// Only controls in newly supplied text become Word layout elements.
// The original text around each edit is already quoted as character data.
fn word_xml(value: &str, prefix: &str) -> Result<String> {
    if value
        .bytes()
        .filter(|&b| matches!(b, b'\t' | b'\r' | b'\n'))
        .count()
        > 100_000
        || prefix.len() > 128
    {
        return Err(Fault::limit(
            "Too many Word control characters or too long a namespace prefix.",
        ));
    }
    let text = value
        .replace(
            '\t',
            &format!("</{prefix}t><{prefix}tab/><{prefix}t xml:space=\"preserve\">"),
        )
        .replace(
            '\n',
            &format!("</{prefix}t><{prefix}br/><{prefix}t xml:space=\"preserve\">"),
        );
    Ok(format!(
        "<{prefix}t xml:space=\"preserve\">{text}</{prefix}t>"
    ))
}
fn paragraphs(text: &str, prefix: &str) -> Result<(String, usize)> {
    let text = normalized(text);
    let mut result = String::new();
    let mut count = 0;
    for line in text.split('\n') {
        count += 1;
        if count > 200_000 || line.len() > MAX_RECORD {
            return Err(Fault::limit("Word paragraph count or size exceeded."));
        }
        let t = word_xml(&esc(line)?, prefix)?;
        result.push_str(&format!(
            "<{prefix}p><{prefix}r>{t}</{prefix}r></{prefix}p>"
        ));
        if result.len() > crate::source::MAX_DOCUMENT {
            return Err(Fault::limit("Word XML exceeds 32 MiB."));
        }
    }
    Ok((result, count))
}

struct Run {
    chars: Range<usize>,
    xml: Range<usize>,
    name: String,
    opening: String,
    edits: Vec<Patch>,
    // When the original tag had a local namespace, its prefix may not
    // survive replacing it with several siblings. Use the enclosing run.
    run_prefix: Option<String>,
}
#[derive(Default)]
struct Line {
    value: String,
    runs: Vec<Run>,
    guarded: bool,
}
impl Line {
    fn collect(
        &mut self,
        xml: &[u8],
        ns: &str,
        parents: &[Tag],
        t: &Tag,
        closing: Range<usize>,
        namespaces: &NamespaceResolver,
    ) -> Result<()> {
        let Range { start: close, end } = closing;
        if ns == W && parents.iter().any(|p| p.is(W, "rt")) {
            return Ok(());
        }
        if t.is(W, "sym") {
            // Protected glyphs occupy text. Do not let matches bridge them.
            self.value
                .push(word::symbol(&t.raw, namespaces)?.unwrap_or('\u{fffc}'));
        } else if t.is(ns, "t") {
            if !parents.last().is_some_and(|p| p.is(ns, "r")) {
                self.guarded = true;
            }
            let raw = std::str::from_utf8(&xml[t.body..close]).map_err(|_| bad())?;
            if raw.contains('<') {
                self.guarded = true;
                return Ok(());
            }
            // XML folds physical line endings before expanding character references.
            let text = quick_xml::events::BytesText::from_escaped(raw);
            let raw = text.xml10_content().map_err(|_| bad())?;
            let value = quick_xml::escape::unescape(&raw).map_err(|_| bad())?;
            let start = self.value.len();
            self.value.push_str(&value);
            // Replacing the base without updating its pronunciation would
            // corrupt the annotation. Adjacent ordinary runs remain editable.
            if ns == W && parents.iter().any(|p| p.is(W, "rubyBase")) {
                if self.value.len() > MAX_RECORD {
                    return Err(Fault::limit("Paragraph too large."));
                }
                return Ok(());
            }
            self.runs.push(Run {
                chars: start..self.value.len(),
                xml: t.start..end,
                name: t.name()?.to_owned(),
                opening: if ns == W {
                    t.opening(&[("xml:space", Some("preserve"))])?
                } else {
                    t.opening(&[])?
                },
                run_prefix: if ns == W {
                    let prefix = parents.last().ok_or_else(bad)?.prefix()?;
                    (prefix != t.prefix()?).then(|| prefix.to_owned())
                } else {
                    None
                },
                edits: Vec::new(),
            });
        } else if t.is(A, "br") {
            self.value.push('\n');
        } else if parents.last().is_some_and(|p| p.is(W, "r"))
            && (t.is(W, "tab")
                || t.is(W, "ptab")
                || t.is(W, "br")
                || t.is(W, "cr")
                || t.is(W, "noBreakHyphen")
                || t.is(W, "softHyphen"))
        {
            let ch = match t.local() {
                b"tab" | b"ptab" => '\t',
                b"noBreakHyphen" => '\u{2011}',
                b"softHyphen" => '\u{ad}',
                _ => '\n',
            };
            let start = self.value.len();
            self.value.push(ch);
            if t.is(W, "br")
                && word::control_attr(&t.raw, namespaces, b"type")?
                    .is_some_and(|s| s != "textWrapping")
            {
                // Page and column breaks are layout, not text.
                return Ok(());
            }
            self.runs.push(Run {
                chars: start..self.value.len(),
                xml: t.start..end,
                name: String::new(),
                opening: String::new(),
                run_prefix: Some(parents.last().ok_or_else(bad)?.prefix()?.to_owned()),
                edits: Vec::new(),
            });
        } else if t.is(W, "instrText")
            || t.is(W, "fldChar")
            || t.is(W, "fldSimple")
            || t.is(W, "sdt")
            || t.is(W, "ins")
            || t.is(W, "del")
            || t.is(W, "moveFrom")
            || t.is(W, "moveTo")
            || t.is(A, "fld")
            || t.local() == b"oMath"
        {
            self.guarded = true;
        }
        if self.value.len() > MAX_RECORD || self.runs.len() > 200_000 {
            return Err(Fault::limit("Paragraph too large."));
        }
        Ok(())
    }
    fn replace(&mut self, range: Range<usize>, replacement: &str) -> Result<()> {
        if self.guarded {
            return Err(unsupported());
        }
        // Distribute logical line breaks, never the two halves of a CRLF.
        let folded = replacement.contains('\r').then(|| normalized(replacement));
        let mut remaining = folded.as_deref().unwrap_or(replacement);
        let i = self.runs.partition_point(|r| r.chars.end <= range.start);
        let mut at = range.start;
        for run in &mut self.runs[i..] {
            if run.chars.start > at || at >= range.end {
                break;
            }
            let end = range.end.min(run.chars.end);
            let count = self.value[at..end].chars().count();
            let take = if end == range.end {
                remaining.len()
            } else {
                remaining
                    .char_indices()
                    .nth(count)
                    .map_or(remaining.len(), |(i, _)| i)
            };
            if self.value[at..end] != remaining[..take] {
                run.edits.push((at..end, esc(&remaining[..take])?));
            }
            remaining = &remaining[take..];
            at = end;
        }
        if at != range.end || !remaining.is_empty() {
            return Err(unsupported());
        }
        Ok(())
    }
    fn emit(&self, ns: &str, patches: &mut Vec<Patch>) -> Result<()> {
        for r in &self.runs {
            if r.edits.is_empty() {
                continue;
            }
            let mut content = String::new();
            let keep = |out: &mut String, span: Range<usize>| -> Result<()> {
                let text = esc(&self.value[span])?;
                if ns == W && text.contains(['\r', '\n', '\t']) {
                    out.push_str(
                        &text
                            .replace('\r', "&#13;")
                            .replace('\n', "&#10;")
                            .replace('\t', "&#9;"),
                    );
                } else {
                    out.push_str(&text);
                }
                Ok(())
            };
            let mut at = r.chars.start;
            for (range, replacement) in r.edits.iter().rev() {
                keep(&mut content, at..range.start)?;
                content.push_str(replacement);
                at = range.end;
            }
            keep(&mut content, at..r.chars.end)?;
            let out = if r.name.is_empty() && content.is_empty() {
                String::new()
            } else if ns == W && (r.name.is_empty() || content.contains(['\t', '\r', '\n'])) {
                let prefix = r
                    .run_prefix
                    .as_deref()
                    .or_else(|| r.name.strip_suffix('t'))
                    .ok_or_else(bad)?;
                word_xml(&content, prefix)?
            } else {
                if ns == A && content.contains(['\r', '\n']) {
                    return Err(Fault::arg("Slide replacements must stay on one line."));
                }
                format!("{}{content}</{}>", r.opening, r.name)
            };
            patches.push((r.xml.clone(), out));
        }
        Ok(())
    }
}

struct Session<'a> {
    ns: &'static str,
    slide: Option<usize>,
    steps: &'a [Step<'a>],
    report: &'a mut Report,
    patches: Vec<Patch>,
    paragraph: usize,
    line: Line,
}
impl Session<'_> {
    fn paragraph(&mut self, parent: Option<&Tag>, t: &Tag, close: usize, end: usize) -> Result<()> {
        self.paragraph += 1;
        let mut line = std::mem::take(&mut self.line);
        let mut hits = Vec::new();
        let pos = self.slide.unwrap_or(self.paragraph);
        let mut at = json!({"paragraph":self.paragraph});
        if let Some(slide) = self.slide {
            at["slide"] = slide.into();
        }
        let mut full = false;
        for (index, s) in self
            .steps
            .iter()
            .enumerate()
            .filter(|(_, s)| s.includes(pos))
        {
            match s.change {
                Change::Literal { old, new, .. } => {
                    for range in structured::matches(&line.value, old)? {
                        if full {
                            return Err(structured::overlap());
                        }
                        let mut location = at.clone();
                        location["text_byte"] = range.start.into();
                        self.report.literal(index, s, location)?;
                        hits.push((range, new));
                    }
                }
                Change::Text { value, insert } if self.ns == W => {
                    if full || !hits.is_empty() {
                        return Err(structured::overlap());
                    }
                    full = true;
                    if line.guarded {
                        return Err(unsupported());
                    }
                    let prefix = t.prefix()?;
                    let mut location = at.clone();
                    if let Some(direction) = insert {
                        let anchor = if direction == "before" { t.start } else { end };
                        let (body, _) = paragraphs(value, parent.ok_or_else(bad)?.word_prefix()?)?;
                        location["insert"] = direction.into();
                        self.report.record(
                            index,
                            value.len(),
                            location,
                            &json!(""),
                            &json!(value),
                        )?;
                        self.patches.push((anchor..anchor, body));
                    } else {
                        self.report.record(
                            index,
                            value.len(),
                            location,
                            &json!(line.value),
                            &json!(value),
                        )?;
                        if line.value == value {
                            continue;
                        }
                        if line.value.is_empty() {
                            let body = format!(
                                "<{prefix}r>{}</{prefix}r>",
                                word_xml(&esc(&normalized(value))?, prefix)?
                            );
                            if t.empty {
                                self.patches.push((
                                    t.start..end,
                                    format!("{}{body}</{}>", t.opening(&[])?, t.name()?),
                                ));
                            } else {
                                self.patches.push((close..close, body));
                            }
                        } else {
                            hits.push((0..line.value.len(), value));
                        }
                    }
                }
                _ => return Err(unsupported()),
            }
        }
        hits.sort_by_key(|h| h.0.start);
        let mut last = line.value.len();
        for (r, s) in hits.into_iter().rev() {
            if r.end > last {
                return Err(structured::overlap());
            }
            last = r.start;
            line.replace(r, s)?;
        }
        line.emit(self.ns, &mut self.patches)
    }
}

pub(super) fn edit_text(
    xml: &[u8],
    slide: Option<usize>,
    steps: &[Step],
    report: &mut Report,
) -> Result<Vec<u8>> {
    let ns = if slide.is_some() { A } else { W };
    let mut s = Session {
        ns,
        slide,
        steps,
        report,
        patches: Vec::new(),
        paragraph: 0,
        line: Line::default(),
    };
    let mut field_depth = 0usize;
    xml::visit_parts(xml, true, |parents, t, close, end, namespaces| {
        if ns == W {
            if !parents.iter().any(|p| p.is(W, "body"))
                || parents
                    .iter()
                    .any(|p| p.is(W, "del") || p.is(W, "moveFrom") || p.is(W, "txbxContent"))
            {
                return Ok(());
            }
            if t.is(W, "fldChar") {
                match word::control_attr(&t.raw, namespaces, b"fldCharType")?.as_deref() {
                    Some("begin") => field_depth += 1,
                    Some("end") => field_depth = field_depth.checked_sub(1).ok_or_else(bad)?,
                    Some("separate") => {}
                    _ => return Err(unsupported()),
                }
            }
        } else if !parents.iter().any(|p| p.is(P, "spTree"))
            || parents
                .iter()
                .any(|p| p.is(A, "extLst") || p.is(P, "extLst"))
        {
            return Ok(());
        }
        if t.is(ns, "p") {
            if field_depth > 0
                || parents.iter().any(|p| {
                    matches!(p.table, word::TablePart::Guarded(_))
                        || p.is(W, "sdt")
                        || p.is(W, "ins")
                        || p.is(W, "moveTo")
                        || p.is(W, "fldSimple")
                })
            {
                s.line.guarded = true;
            }
            return s.paragraph(parents.last(), t, close, end);
        }
        if parents.iter().any(|p| p.is(ns, "p")) {
            s.line
                .collect(xml, ns, parents, t, close..end, namespaces)?;
        }
        Ok(())
    })?;
    if ns == W {
        if field_depth > 0 || word::parse(xml, |_, _, _| {})? != s.paragraph {
            return Err(bad());
        }
        for step in steps {
            step.check(s.paragraph)?;
        }
    }
    xml::splice(xml, s.patches)
}

fn append(xml: &[u8], body: &str) -> Result<Vec<u8>> {
    let mut section = None;
    let mut patch = None;
    xml::visit(xml, |parents, t, close, end| {
        if parents.last().is_some_and(|p| p.is(W, "body"))
            && t.is(W, "sectPr")
            && section.replace(t.start).is_some()
        {
            return Err(bad());
        }
        if t.is(W, "body") {
            if patch.is_some() {
                return Err(bad());
            }
            let (add, _) = paragraphs(body, t.prefix()?)?;
            let pos = section.unwrap_or(close);
            patch = Some(if t.empty {
                (
                    t.start..end,
                    format!("{}{add}</{}>", t.opening(&[])?, t.name()?),
                )
            } else {
                (pos..pos, add)
            });
        }
        Ok(())
    })?;
    xml::splice(xml, vec![patch.ok_or_else(bad)?])
}

pub(super) fn word(pkg: Option<&mut Package>, job: Job, report: &mut Report) -> Result<Parts> {
    const PATH: &str = "word/document.xml";
    let original = pkg.map(|p| p.part(PATH)).transpose()?;
    let mut parts = Parts::new();
    let out = match (job, original.as_deref()) {
        (Job::Make { body, .. }, None) => {
            parts = base(Format::Word, "");
            let (lines, _) = paragraphs(body, "w:")?;
            format!(r#"{HEAD}<w:document xmlns:w="{W}"><w:body>{lines}<w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="720" w:footer="720" w:gutter="0"/></w:sectPr></w:body></w:document>"#).into_bytes()
        }
        (Job::Make { body, .. }, Some(xml)) => append(xml, body)?,
        (Job::Edit(steps), Some(xml)) => edit_text(xml, None, steps, report)?,
        _ => return Err(bad()),
    };
    let count = word::parse(&out, |_, _, _| {})?;
    report.info.insert("paragraph_count".into(), count.into());
    if original.as_ref() != Some(&out) {
        parts.insert(PATH.into(), out);
    }
    Ok(parts)
}
