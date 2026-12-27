//! Extract text in painting order. A Do operator may paint another text
//! stream with its own font names. Resource dictionaries are not a list of
//! visible objects: unused entries and image data must never become text.
mod layout;
mod widgets;
use super::sections::Details;
mod metrics;
use super::symbol;
use crate::{
    error::Fault,
    source::{MAX_DOCUMENT, MAX_RECORD},
};
use layout::{number, Cursor, Matrix, Pen, State};
use lopdf::{content::Content, Dictionary, Document, Encoding, Object, ObjectId};
use metrics::Metrics;
pub(super) use metrics::HELVETICA;
use std::{collections::HashMap, ptr, rc::Rc};

const MAX_FORM_DEPTH: usize = 32;
const MAX_FORM_CALLS: usize = 16_384;

enum Problem {
    Invalid,
    Limit(&'static str),
}
type Result<T> = std::result::Result<T, Problem>;

impl From<lopdf::Error> for Problem {
    fn from(_: lopdf::Error) -> Self {
        Self::Invalid
    }
}

pub(super) fn text(doc: &Document, id: ObjectId, number: usize) -> crate::error::Result<String> {
    page_text(doc, id, number).map(|(text, _)| text)
}
pub(super) fn page_text(
    doc: &Document,
    id: ObjectId,
    number: usize,
) -> crate::error::Result<(String, Details)> {
    extract(doc, id).map_err(|err| match err {
        Problem::Invalid => Fault::data(format!(
            "Cannot extract text on PDF page {number}. Check its content and referenced forms or use OCR."
        )),
        Problem::Limit(reason) => Fault::limit(format!("PDF page {number} exceeds {reason}.")),
    })
}

// A page can inherit an inline or indirect resource dictionary from an
// ancestor. Resolve only the nearest one without cloning or editing the PDF.
fn page_resources(doc: &Document, mut id: ObjectId) -> Result<Option<&Dictionary>> {
    for _ in 0..=256 {
        let dict = doc.get_dictionary(id)?;
        if dict.has(b"Resources") {
            return Ok(Some(doc.get_dict_in_dict(dict, b"Resources")?));
        }
        let Ok(parent) = dict.get(b"Parent") else {
            return Ok(None);
        };
        id = parent.as_reference()?;
    }
    Err(Problem::Invalid)
}

// ISO 32000-1 9.10.2: a font's ToUnicode CMap describes the logical
// text, even when Encoding separately maps codes to glyphs for painting.
// lopdf otherwise tries Encoding first. Use an isolated dictionary so
// reading a font never mutates it or changes other appearances.
pub(super) fn encoding<'a>(font: &'a Dictionary, doc: &'a Document) -> Option<Encoding<'a>> {
    if let Ok(map) = font.get(b"ToUnicode") {
        let mut logical = Dictionary::new();
        logical.set("Type", "Font");
        logical.set("ToUnicode", map.clone());
        return match logical.get_font_encoding(doc).ok()? {
            Encoding::UnicodeMapEncoding(table) => Some(Encoding::UnicodeMapEncoding(table)),
            // A malformed CMap must not silently fall back to ASCII.
            _ => None,
        };
    }
    font.get_font_encoding(doc).ok()
}

fn text_string(obj: &Object) -> Result<String> {
    let bytes = obj.as_str()?;
    if bytes.len() > MAX_RECORD {
        return Err(Problem::Limit("8 MiB text string"));
    }
    if bytes.starts_with(b"\xfe\xff") && bytes.len() % 2 != 0 {
        return Err(Problem::Invalid);
    }
    let text = lopdf::decode_text_string(obj)?;
    Ok(if let Some(rest) = text.strip_prefix('\u{feff}') {
        rest.to_owned()
    } else {
        text
    })
}

fn actual_text(doc: &Document, resources: &Dictionary, args: &[Object]) -> Result<Option<String>> {
    let Some(prop) = args.get(1) else {
        return Err(Problem::Invalid);
    };
    let dict = match prop {
        Object::Name(key) => {
            let Ok(properties) = doc.get_dict_in_dict(resources, b"Properties") else {
                return Ok(None);
            };
            doc.get_dict_in_dict(properties, key)?
        }
        other => doc.dereference(other)?.1.as_dict()?,
    };
    if dict.has(b"ActualText") {
        return Ok(Some(text_string(dict.get_deref(b"ActualText", doc)?)?));
    }
    Ok(None)
}

struct Actual {
    pending: Option<String>,
}

fn extract(doc: &Document, id: ObjectId) -> Result<(String, Details)> {
    let data = doc.get_page_content(id)?;
    if data.len() > MAX_DOCUMENT {
        return Err(Problem::Limit("32 MiB of page content"));
    }
    let contents = Content::decode_strict(&data)?;
    let rendered = render(doc, id, &contents, false)?;
    Ok((rendered.text, rendered.details))
}
struct Rendered<'a> {
    text: String,
    details: Details,
    runs: Vec<TextRun<'a>>,
}

pub(super) struct TextRun<'a> {
    pub font: &'a Dictionary,
    pub op: usize,
    pub item: Option<usize>,
    pub span: std::ops::Range<usize>,
}
pub(super) fn edit_runs<'a>(
    doc: &'a Document,
    id: ObjectId,
    content: &Content,
) -> crate::error::Result<(String, Vec<TextRun<'a>>)> {
    render(doc, id, content, true)
        .map(|r| (r.text, r.runs))
        .map_err(|e| match e {
            Problem::Invalid => Fault::data("Cannot locate PDF text operands."),
            Problem::Limit(reason) => Fault::limit(reason),
        })
}
fn render<'a>(
    doc: &'a Document,
    id: ObjectId,
    contents: &Content,
    record: bool,
) -> Result<Rendered<'a>> {
    static EMPTY: std::sync::OnceLock<Dictionary> = std::sync::OnceLock::new();
    let resources = page_resources(doc, id)?.unwrap_or_else(|| EMPTY.get_or_init(Dictionary::new));
    let mut page = PageText {
        doc,
        resources,
        fonts: HashMap::new(),
        forms: HashMap::new(),
        actual: None,
        last: None,
        active: Vec::new(),
        calls: 0,
        expanded: 0,
        text: String::new(),
        record,
        runs: Vec::new(),
    };
    page.paint(contents, resources, State::default())?;
    let mut details = Details::default();
    page.widgets(id, &mut details)?;
    Ok(Rendered {
        text: page.text,
        runs: page.runs,
        details,
    })
}

struct PageText<'a> {
    doc: &'a Document,
    resources: &'a Dictionary,
    // Use dictionary identity, not the font name. The borrowed document
    // remains immutable and these keys are never dereferenced.
    fonts: HashMap<*const Dictionary, (Encoding<'a>, Metrics<'a>)>,
    last: Option<Pen>,
    forms: HashMap<ObjectId, (Rc<Content>, usize)>,
    active: Vec<ObjectId>,
    calls: usize,
    actual: Option<Actual>,
    expanded: usize,
    text: String,
    record: bool,
    runs: Vec<TextRun<'a>>,
}

fn name(args: &[Object]) -> Result<&[u8]> {
    Ok(args.first().ok_or(Problem::Invalid)?.as_name()?)
}

impl<'a> PageText<'a> {
    fn newline(&mut self) {
        if !self.text.is_empty() && !self.text.ends_with('\n') {
            self.text.push('\n');
        }
    }

    fn paint(
        &mut self,
        content: &Content,
        resources: &'a Dictionary,
        mut state: State<'a>,
    ) -> Result<()> {
        let mut cursor = Cursor::default();
        let mut saved = Vec::new();
        let mut marked = Vec::new();
        for (index, op) in content.operations.iter().enumerate() {
            let args = op.operands.as_slice();
            match op.operator.as_str() {
                "BMC" | "BDC" => {
                    if marked.len() >= 256 {
                        return Err(Problem::Limit("marked content nesting limit"));
                    }
                    let replacement = if self.actual.is_none() && op.operator == "BDC" {
                        actual_text(self.doc, resources, args)?
                    } else {
                        None
                    };
                    marked.push(replacement.is_some());
                    if let Some(text) = replacement {
                        self.actual = Some(Actual {
                            pending: Some(text),
                        });
                    }
                }
                "EMC" => {
                    if marked.pop() == Some(true) {
                        if let Some(value) = self.actual.take().and_then(|a| a.pending) {
                            self.text.push_str(&value);
                        }
                    }
                }
                "q" => {
                    if saved.len() >= 2048 {
                        return Err(Problem::Limit("graphics state nesting limit"));
                    }
                    saved.push(state);
                }
                "Q" => state = saved.pop().ok_or(Problem::Invalid)?,
                "cm" => state.matrix = state.matrix.concat(Matrix::read(args)?),
                "BT" => cursor = Cursor::default(),
                "Tf" => {
                    let fonts = self.doc.get_dict_in_dict(resources, b"Font")?;
                    state.font = Some(self.doc.get_dict_in_dict(fonts, name(args)?)?);
                    state.size = number(args, 1)?;
                }
                "Tz" => state.hscale = number(args, 0)? / 100.,
                "Tc" => state.char_space = number(args, 0)?,
                "Tw" => state.word_space = number(args, 0)?,
                "TL" => state.leading = number(args, 0)?,
                "Tm" => cursor.set(Matrix::read(args)?),
                "Td" | "TD" => {
                    let dy = number(args, 1)?;
                    if op.operator == "TD" {
                        state.leading = -dy;
                    }
                    cursor.offset(number(args, 0)?, dy);
                }
                "Do" => self.paint_object(resources, name(args)?, state)?,
                "T*" | "Tj" | "TJ" | "'" | "\"" => {
                    if op.operator == "\"" {
                        state.word_space = number(args, 0)?;
                        state.char_space = number(args, 1)?;
                    }
                    if matches!(op.operator.as_str(), "T*" | "'" | "\"") {
                        cursor.offset(0., -state.leading);
                        if self.actual.is_none() {
                            self.newline();
                            self.last = None;
                        }
                    }
                    if op.operator != "T*" {
                        let value = args.last().ok_or(Problem::Invalid)?;
                        self.show(state, &mut cursor, value, index)?;
                    }
                }
                _ => {}
            }
            if self.text.len() > MAX_RECORD {
                return Err(Problem::Limit("8 MiB of extracted text"));
            }
        }
        if marked.contains(&true) {
            return Err(Problem::Invalid);
        }
        Ok(())
    }

    fn show(
        &mut self,
        state: State<'a>,
        cursor: &mut Cursor,
        value: &Object,
        op: usize,
    ) -> Result<()> {
        use std::collections::hash_map::Entry;
        let source_font = state.font.ok_or(Problem::Invalid)?;
        let key = ptr::from_ref(source_font);
        let (map, metrics) = match self.fonts.entry(key) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => entry.insert((
                encoding(symbol::effective_font(source_font), self.doc).ok_or(Problem::Invalid)?,
                Metrics::new(source_font, self.doc),
            )),
        };
        let mut emit = |data: &[u8], item: Option<usize>, cursor: &mut Cursor| -> Result<()> {
            if data.is_empty() {
                return Ok(());
            }
            let start_pen = cursor.position(state)?;
            let advance = metrics.advance(data, state.size, state.char_space, state.word_space);
            cursor.advance += advance * state.hscale;
            let end_pen = cursor.position(state)?;
            if let Some(actual) = &mut self.actual {
                if let Some(s) = actual.pending.take() {
                    if !s.is_empty() {
                        let prior = self.text.len();
                        self.text.push_str(&s);
                        start_pen.separate(self.last, !cursor.shown, &mut self.text, prior);
                    }
                }
            } else {
                let prior = self.text.len();
                map.write_to_string(data, &mut self.text)?;
                let adjusted = metrics.spacing(&mut self.text, prior, data, state);
                let start = start_pen.separate(self.last, !cursor.shown, &mut self.text, prior);
                if self.record && !adjusted && self.active.is_empty() && self.text.len() > start {
                    if self.runs.len() >= 200_000 {
                        return Err(Problem::Limit("Too many PDF text runs."));
                    }
                    self.runs.push(TextRun {
                        font: source_font,
                        op,
                        item,
                        span: start..self.text.len(),
                    });
                }
            }
            self.last = Some(end_pen);
            cursor.shown = true;
            if self.text.len() > MAX_RECORD {
                return Err(Problem::Limit("8 MiB of extracted text"));
            }
            Ok(())
        };
        match value {
            Object::String(data, _) => emit(data, None, cursor)?,
            Object::Array(parts) => {
                for (i, part) in parts.iter().enumerate() {
                    match part {
                        Object::String(data, _) => emit(data, Some(i), cursor)?,
                        Object::Integer(_) | Object::Real(_) => {
                            cursor.advance -=
                                f64::from(part.as_float()?) * state.size * state.hscale / 1000.
                        }
                        _ => return Err(Problem::Invalid),
                    }
                }
            }
            _ => return Err(Problem::Invalid),
        }
        Ok(())
    }

    fn paint_object(
        &mut self,
        parent: &'a Dictionary,
        name: &[u8],
        state: State<'a>,
    ) -> Result<()> {
        let objects = self.doc.get_dict_in_dict(parent, b"XObject")?;
        let (id, object) = self.doc.dereference(objects.get(name)?)?;
        let stream = object.as_stream()?;
        match stream.dict.get_deref(b"Subtype", self.doc)?.as_name()? {
            b"Image" | b"PS" => return Ok(()),
            b"Form" => {}
            _ => return Err(Problem::Invalid),
        }
        self.paint_form(id.ok_or(Problem::Invalid)?, stream, state)
    }
    fn paint_form(
        &mut self,
        id: ObjectId,
        stream: &'a lopdf::Stream,
        mut state: State<'a>,
    ) -> Result<()> {
        if self.active.contains(&id) {
            return Err(Problem::Invalid);
        }
        if self.active.len() >= MAX_FORM_DEPTH || self.calls >= MAX_FORM_CALLS {
            return Err(Problem::Limit("the form nesting or invocation limit"));
        }
        self.calls += 1;
        // Older forms without Resources use the resources of the page.
        let resources = if stream.dict.has(b"Resources") {
            self.doc.get_dict_in_dict(&stream.dict, b"Resources")?
        } else {
            self.resources
        };
        // Cache operations, not text: a reused form inherits the font active
        // at each call. Charge every invocation, including cache hits.
        let (ops, size) = if let Some(cached) = self.forms.get(&id) {
            cached.clone()
        } else {
            let bytes = stream.get_plain_content()?;
            if bytes.len() > MAX_DOCUMENT - self.expanded {
                return Err(Problem::Limit("32 MiB of expanded form content"));
            }
            let ops = Rc::new(Content::decode_strict(&bytes)?);
            self.forms.insert(id, (Rc::clone(&ops), bytes.len()));
            (ops, bytes.len())
        };
        self.expanded += size;
        if self.expanded > MAX_DOCUMENT {
            return Err(Problem::Limit("32 MiB of expanded form content"));
        }
        self.active.push(id);
        if stream.dict.has(b"Matrix") {
            let m = stream.dict.get_deref(b"Matrix", self.doc)?.as_array()?;
            state.matrix = state.matrix.concat(Matrix::read(m)?);
        }
        self.paint(&ops, resources, state)?;
        self.active.pop();
        Ok(())
    }
}
