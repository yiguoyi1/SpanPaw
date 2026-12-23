//! Strict delimited records. Plain fields borrow the decoded physical line.
//! For quoted records reuse one string and store ranges into it. Neither path
//! builds per-cell Strings or JSON objects until a row passes all predicates.
use crate::{
    contract::Request,
    error::{Fault, Result},
    source::{self, Input, MAX_RECORD},
};
use memchr::{memchr, memchr2, memchr_iter};
use std::ops::Range;

/// Physical row layout also identifies the MCP checkpoint index.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Dialect {
    pub sep: u8,
    pub header: bool,
}

impl Dialect {
    pub fn for_format(kind: &str, req: &Request) -> Option<Self> {
        let default = match kind {
            "csv" => b',',
            "tsv" => b'\t',
            _ => return None,
        };
        Some(Self {
            sep: req.s("delimiter").map_or(default, |s| s.as_bytes()[0]),
            header: !req.args.contains_key("no_header"),
        })
    }

    pub fn missing_column(self, hint: Option<u8>) -> Fault {
        if let Some(sep) = hint {
            let name = if sep == b'\t' {
                "tab".to_owned()
            } else {
                char::from(sep).to_string()
            };
            Fault::arg(format!(
                "Only one column parsed. Check --delimiter '{name}'."
            ))
        } else if self.header {
            Fault::arg("Column missing from the header. Check the delimiter or use --no-header for unnamed data.")
        } else {
            Fault::arg("Unknown column. Use col1, col2, ... with --no-header.")
        }
    }

    pub fn describe(self, out: &mut serde_json::Value) {
        out["delimiter"] = char::from(self.sep).to_string().into();
        out["header"] = self.header.into();
    }
}

#[derive(Default)]
pub struct Delimited {
    line: Vec<u8>,
    joined: String,
    fields: Vec<Range<usize>>,
}

pub struct Cells<'a> {
    data: &'a str,
    fields: &'a [Range<usize>],
}

impl<'a> Cells<'a> {
    pub fn len(&self) -> usize {
        self.fields.len()
    }

    pub fn get(&self, i: usize) -> &'a str {
        &self.data[self.fields[i].clone()]
    }

    pub fn iter(&self) -> impl Iterator<Item = &'a str> + '_ {
        self.fields.iter().map(|range| &self.data[range.clone()])
    }
}

fn end_field(fields: &mut Vec<Range<usize>>, start: usize, end: usize) -> Result<()> {
    if fields.len() >= 65_536 {
        return Err(Fault::limit("More than 65536 fields."));
    }
    fields.push(start..end);
    Ok(())
}

fn invalid(start: u64) -> Fault {
    Fault::data(format!("Malformed delimited record at byte {start}."))
}

impl Delimited {
    /// A single unquoted field can suggest a separator. Never reinterpret
    /// the input on that basis: the file may really have just one column.
    pub fn separator_hint(&self) -> Option<u8> {
        if self.fields.len() != 1 || self.line.contains(&b'"') {
            return None;
        }
        let mut candidates = b";|\t,".iter().copied().filter(|c| self.line.contains(c));
        let first = candidates.next()?;
        candidates.next().is_none().then_some(first)
    }

    pub fn read(&mut self, input: &mut Input, sep: u8) -> Result<Option<Cells<'_>>> {
        let start = input.position();
        if !input.line(&mut self.line)? {
            return Ok(None);
        }
        self.fields.clear();
        if memchr(b'"', &self.line).is_none() {
            let body = source::strip_eol(&self.line);
            let data = std::str::from_utf8(body).map_err(|e| {
                source::bad_text_at_byte(
                    input.position() - self.line.len() as u64 + e.valid_up_to() as u64,
                )
            })?;
            let mut pos = 0;
            for end in memchr_iter(sep, body) {
                end_field(&mut self.fields, pos, end)?;
                pos = end + 1;
            }
            end_field(&mut self.fields, pos, body.len())?;
            return Ok(Some(Cells {
                data,
                fields: &self.fields,
            }));
        }
        read_quoted(
            input,
            sep,
            start,
            &mut self.line,
            &mut self.joined,
            &mut self.fields,
        )?;
        Ok(Some(Cells {
            data: &self.joined,
            fields: &self.fields,
        }))
    }
}

/// Each field starts either quoted or plain. A closing quote must be followed
/// by a delimiter or the end of the physical line.
fn read_quoted(
    input: &mut Input,
    sep: u8,
    start: u64,
    line: &mut Vec<u8>,
    joined: &mut String,
    fields: &mut Vec<Range<usize>>,
) -> Result<()> {
    joined.clear();
    let mut at = 0;
    let mut cell = 0;
    let mut quoted = false;
    loop {
        let text = std::str::from_utf8(line).map_err(|e| {
            source::bad_text_at_byte(input.position() - line.len() as u64 + e.valid_up_to() as u64)
        })?;
        let end = source::strip_eol(line).len();
        let body = &line[..end];
        while at < end {
            if quoted {
                let Some(next) = memchr(b'"', &body[at..]) else {
                    joined.push_str(&text[at..end]);
                    break;
                };
                joined.push_str(&text[at..at + next]);
                at += next + 1;
                if body.get(at) == Some(&b'"') {
                    joined.push('"');
                    at += 1;
                    continue;
                }
                quoted = false;
                if at == end {
                    break;
                }
                if body[at] != sep {
                    return Err(invalid(start));
                }
            } else if body[at] == b'"' {
                quoted = true;
                at += 1;
                continue;
            } else {
                let width = memchr2(sep, b'"', &body[at..]).unwrap_or(end - at);
                joined.push_str(&text[at..at + width]);
                at += width;
                if at == end {
                    break;
                }
                if body[at] != sep {
                    return Err(invalid(start));
                }
            }
            // Both paths end here only after a full field and its separator.
            if fields.len() == 65_535 {
                return Err(Fault::limit("More than 65536 fields."));
            }
            end_field(fields, cell, joined.len())?;
            cell = joined.len();
            at += 1;
        }
        if !quoted {
            return end_field(fields, cell, joined.len());
        }
        if end == text.len() {
            return Err(invalid(start));
        }
        joined.push_str(&text[end..]);
        if !input.line(line)? {
            return Err(invalid(start));
        }
        if input.position() - start > MAX_RECORD as u64 {
            return Err(source::record_limit(start));
        }
        at = 0;
    }
}
