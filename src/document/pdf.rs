//! Extract text in painting order. A Do operator may paint another text
//! stream with its own font names. Resource dictionaries are not a list of
//! visible objects: unused entries and image data must never become text.
use super::symbol;
use crate::{
    error::Fault,
    source::{MAX_DOCUMENT, MAX_RECORD},
};
use lopdf::{content::Content, Dictionary, Document, Encoding, Object, ObjectId};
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

fn extract(doc: &Document, id: ObjectId) -> Result<String> {
    let empty = Dictionary::new();
    let resources = page_resources(doc, id)?.unwrap_or(&empty);
    let mut page = PageText {
        doc,
        resources,
        fonts: HashMap::new(),
        forms: HashMap::new(),
        active: Vec::new(),
        calls: 0,
        expanded: 0,
        text: String::new(),
    };
    let contents = Content::decode_strict(&doc.get_page_content(id)?)?;
    page.paint(&contents, resources, None)?;
    Ok(page.text)
}

struct PageText<'a> {
    doc: &'a Document,
    resources: &'a Dictionary,
    // Use dictionary identity, not the font name. The borrowed document
    // remains immutable and these keys are never dereferenced.
    fonts: HashMap<*const Dictionary, Encoding<'a>>,
    forms: HashMap<ObjectId, (Rc<Content>, usize)>,
    active: Vec<ObjectId>,
    calls: usize,
    expanded: usize,
    text: String,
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
        mut font: Option<&'a Dictionary>,
    ) -> Result<()> {
        let mut saved = Vec::new();
        for op in &content.operations {
            let args = op.operands.as_slice();
            match op.operator.as_str() {
                "q" => saved.push(font),
                "Q" => font = saved.pop().ok_or(Problem::Invalid)?,
                "Tf" => {
                    let fonts = self.doc.get_dict_in_dict(resources, b"Font")?;
                    font = Some(self.doc.get_dict_in_dict(fonts, name(args)?)?);
                }
                "Do" => self.paint_object(resources, name(args)?, font)?,
                "T*" | "ET" => self.newline(),
                "Tj" | "TJ" | "'" | "\"" => {
                    if matches!(op.operator.as_str(), "'" | "\"") {
                        self.newline();
                    }
                    // In the double-quote operator the first two operands are spacing.
                    let value = args.last().ok_or(Problem::Invalid)?;
                    self.show(font.ok_or(Problem::Invalid)?, value)?;
                }
                _ => {}
            }
            if self.text.len() > MAX_RECORD {
                return Err(Problem::Limit("8 MiB of extracted text"));
            }
        }
        Ok(())
    }

    fn show(&mut self, font: &'a Dictionary, value: &Object) -> Result<()> {
        use std::collections::hash_map::Entry;
        let font = symbol::effective_font(font);
        let encoding = match self.fonts.entry(ptr::from_ref(font)) {
            Entry::Occupied(e) => e.into_mut(),
            Entry::Vacant(e) => e.insert(font.get_font_encoding(self.doc)?),
        };
        match value {
            Object::String(data, _) => encoding.write_to_string(data, &mut self.text)?,
            Object::Array(parts) => {
                for part in parts {
                    match part {
                        Object::String(data, _) => {
                            encoding.write_to_string(data, &mut self.text)?
                        }
                        Object::Integer(n) if *n < -100 => self.text.push(' '),
                        Object::Real(n) if *n < -100.0 => self.text.push(' '),
                        Object::Integer(_) | Object::Real(_) => {}
                        _ => return Err(Problem::Invalid),
                    }
                }
                // Maintain the word boundary emitted by lopdf for a TJ array.
                self.text.push(' ');
            }
            _ => return Err(Problem::Invalid),
        }
        Ok(())
    }

    fn paint_object(
        &mut self,
        parent: &'a Dictionary,
        name: &[u8],
        font: Option<&'a Dictionary>,
    ) -> Result<()> {
        let objects = self.doc.get_dict_in_dict(parent, b"XObject")?;
        let (id, object) = self.doc.dereference(objects.get(name)?)?;
        let stream = object.as_stream()?;
        match stream.dict.get_deref(b"Subtype", self.doc)?.as_name()? {
            b"Image" | b"PS" => return Ok(()),
            b"Form" => {}
            _ => return Err(Problem::Invalid),
        }
        let id = id.ok_or(Problem::Invalid)?;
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
        self.paint(&ops, resources, font)?;
        self.active.pop();
        Ok(())
    }
}
