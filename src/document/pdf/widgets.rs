//! Page-local, visible AcroForm widget values. Neither actions nor rich
//! text are evaluated. Never follow a field name into an external file.
use super::{text_string, Details, PageText, Problem, Result, State, MAX_RECORD};
use lopdf::{Dictionary, Document, Object};
use std::collections::HashMap;

const MAX_WIDGETS: usize = 16384;
const PASSWORD: i64 = 1 << 13;
const PUSHBUTTON: i64 = 1 << 16;

fn inherited<'a>(
    doc: &'a Document,
    mut field: &'a Dictionary,
    key: &[u8],
) -> Result<Option<&'a Object>> {
    for _ in 0..64 {
        if field.has(key) {
            return Ok(Some(field.get_deref(key, doc)?));
        }
        if !field.has(b"Parent") {
            return Ok(None);
        }
        field = doc.get_dict_in_dict(field, b"Parent")?;
    }
    Err(Problem::Limit("the form field inheritance limit"))
}

fn choice(doc: &Document, field: &Dictionary, v: &Object) -> Result<String> {
    let mut names = HashMap::new();
    let mut bytes = 0;
    if let Some(options) = inherited(doc, field, b"Opt")? {
        let opts = options.as_array()?;
        if opts.len() > MAX_WIDGETS {
            return Err(Problem::Limit("the form option limit"));
        }
        for option in opts {
            if let Object::Array(pair) = doc.dereference(option)?.1 {
                let [key, display] = pair.as_slice() else {
                    return Err(Problem::Invalid);
                };
                let key = text_string(doc.dereference(key)?.1)?;
                let display = text_string(doc.dereference(display)?.1)?;
                bytes += key.len() + display.len();
                if bytes > MAX_RECORD {
                    return Err(Problem::Limit("8 MiB of form options"));
                }
                if names.insert(key, display).is_some() {
                    return Err(Problem::Invalid);
                }
            }
        }
    }
    let entries = match v {
        Object::Array(values) => values.as_slice(),
        _ => std::slice::from_ref(v),
    };
    if entries.len() > MAX_WIDGETS {
        return Err(Problem::Limit("the form choice limit"));
    }
    let mut output = String::new();
    for item in entries {
        let value = text_string(doc.dereference(item)?.1)?;
        if !output.is_empty() {
            output.push('\n');
        }
        output.push_str(names.get(&value).unwrap_or(&value));
        if output.len() > MAX_RECORD {
            return Err(Problem::Limit("8 MiB of selected form options"));
        }
    }
    Ok(output)
}

impl<'a> PageText<'a> {
    pub(super) fn widgets(&mut self, id: lopdf::ObjectId, details: &mut Details) -> Result<()> {
        let page = self.doc.get_dictionary(id)?;
        if !page.has(b"Annots") {
            return Ok(());
        }
        let a = page.get_deref(b"Annots", self.doc)?;
        if matches!(a, Object::Null) {
            return Ok(());
        }
        let annots = a.as_array()?;
        if annots.len() > MAX_WIDGETS {
            return Err(Problem::Limit("the annotation limit"));
        }
        for object in annots {
            let obj = self.doc.dereference(object)?.1;
            if matches!(obj, Object::Null) {
                continue;
            }
            let annot = obj.as_dict()?;
            if !annot
                .get_deref(b"Subtype", self.doc)
                .and_then(Object::as_name)
                .is_ok_and(|s| s == b"Widget")
            {
                continue;
            }
            let flags = if annot.has(b"F") {
                annot.get_deref(b"F", self.doc)?.as_i64()?
            } else {
                0
            };
            // Invisible, Hidden or NoView. A printed copy may differ.
            if flags & (1 | 2 | 32) != 0 {
                continue;
            }
            let previous = self.text.len();
            self.newline();
            self.last = None;
            let before = self.text.len();
            match self.widget(annot) {
                Ok(true) => {}
                Ok(false) => details.form_omitted = true,
                Err(Problem::Invalid) => {
                    self.text.truncate(previous);
                    self.actual = None;
                    self.active.clear();
                    details.form_omitted = true;
                    continue;
                }
                Err(e) => return Err(e),
            }
            if self.text.len() > MAX_RECORD {
                return Err(Problem::Limit("8 MiB of text with form fields"));
            }
            if self.text[before..].trim().is_empty() {
                self.text.truncate(previous);
            } else {
                details.form_fields += 1;
            }
        }
        Ok(())
    }

    fn widget(&mut self, field: &'a Dictionary) -> Result<bool> {
        let doc = self.doc;
        let kind = inherited(doc, field, b"FT")?
            .ok_or(Problem::Invalid)?
            .as_name()?;
        let flags = inherited(doc, field, b"Ff")?
            .map(Object::as_i64)
            .transpose()?
            .unwrap_or(0);
        if kind == b"Tx" && flags & PASSWORD != 0 {
            // Do not inspect the value, an ancestor's value, or an appearance.
            return Ok(false);
        }
        let value = inherited(doc, field, b"V")?.filter(|v| !matches!(v, Object::Null));
        let text = match (kind, value) {
            (b"Tx", Some(v)) => text_string(v)?,
            (b"Ch", Some(v)) => choice(doc, field, v)?,
            (b"Btn", _) if flags & PUSHBUTTON == 0 => {
                let state = if field.has(b"AS") {
                    Some(field.get_deref(b"AS", doc)?)
                } else {
                    value
                };
                let Some(state) = state else {
                    return Ok(false);
                };
                if state.as_name()? == b"Off" {
                    "☐".into()
                } else {
                    "☑".into()
                }
            }
            (b"Tx" | b"Ch", None) => return self.appearance(field),
            _ => return Ok(false),
        };
        self.text.push_str(&text);
        Ok(true)
    }

    fn appearance(&mut self, field: &'a Dictionary) -> Result<bool> {
        // Only the active normal stream; never synthesize a value from a
        // default, script, rollover state, or unused resource dictionary.
        if !field.has(b"AP") {
            return Ok(true);
        }
        let ap = self.doc.get_dict_in_dict(field, b"AP")?;
        let mut normal = self.doc.dereference(ap.get(b"N")?)?;
        if let Object::Dictionary(states) = normal.1 {
            let key = field.get_deref(b"AS", self.doc)?.as_name()?;
            normal = self.doc.dereference(states.get(key)?)?;
        }
        let id = normal.0.ok_or(Problem::Invalid)?;
        let stream = normal.1.as_stream()?;
        if stream.dict.get_deref(b"Subtype", self.doc)?.as_name()? != b"Form" {
            return Ok(false);
        }
        let before = self.text.len();
        self.paint_form(id, stream, State::default())?;
        Ok(!self.text[before..].trim().is_empty() || stream.content.is_empty())
    }
}
