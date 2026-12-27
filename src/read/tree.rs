//! One ordered, budgeted result across a directory of explicitly selected
//! text files. No document extraction, subprocesses or unbounded hit lists.
mod manifest;
use super::{
    context, snippet, At, Budget, Fault, Input, Item, LineScan, Page, Payload, Pos, Request,
    Result, Scan, Scope, Span,
};
use crate::{encoding::Encoding, source};
use memchr::memmem::Finder;
use serde_json::{json, Value};
use std::path::Path;

// The low six bits are the context replay distance (at most 50). The
// remaining bits select the file, leaving line, byte and fragment intact.
const FILE_UNIT: u64 = 64;

pub(super) fn search(
    req: &Request,
    scope: &Scope,
    dir: &Path,
    pattern: &str,
    scan: Scan,
    budget: Budget,
) -> Result<Payload> {
    let mut tree = manifest::build(scope, req, dir, pattern, &scan)?;
    let file_count = tree.len();
    let make_page = |version: &str| -> Result<Page> {
        let mut page = Page::new(req, budget, "tree", Some(version), None)?;
        // A done page can be the tail of an earlier selection. Mark it
        // inside the envelope so the normal byte and token caps include it.
        let mut metadata = json!({"files":file_count});
        if page.resume.is_some() {
            metadata["continued"] = true.into();
        }
        // A later edit cannot infer an explicit encoding from ASCII-only hits.
        if let Some(enc) = req.encoding {
            metadata["encoding"] = enc.name().into();
        }
        page.annotate(metadata);
        Ok(page)
    };
    // gather uses the byte width only. The actual version is mandatory for
    // parsing a cursor, issuing one, token fitting and the final reply.
    let initial = tree.version();
    let mut page = match &initial {
        Some(v) => make_page(v)?,
        None => make_page(&crate::scope::tag([]))?,
    };
    let needle = Finder::new(req.s("contains").expect("validated search"));
    if req.counting() {
        let mut count = 0;
        for batch in tree.sources.chunks_mut(manifest::OPEN_FILES) {
            if batch[0].count.is_none() && batch[0].needs_handle() {
                manifest::fill(scope, batch)?;
            }
            for file in batch {
                if let Some(n) = file.count {
                    count += n;
                    continue;
                }
                let mut input = file.open(req, &scan)?;
                let result = count_file(&mut input, req, &needle, &mut count);
                input.verify(scope)?;
                match result {
                    Err(e) if e.code == "SCAN_LIMIT" => return page.count_result(count, false),
                    other => other.map_err(|e| e.at_tree_file(&file.name))?,
                }
            }
        }
        return page.count_result(count, true);
    }
    let mut resume = page.resume.unwrap_or_default();
    let mut index = usize::try_from(resume.other / FILE_UNIT).map_err(|_| Fault::stale())?;
    resume.other %= FILE_UNIT;
    if page.resume.is_some()
        && (index >= file_count || resume.other > req.num("context").unwrap_or(0))
    {
        return Err(Fault::stale());
    }
    let mut active = None::<Reader<'_>>;
    let mut checks = manifest::Checks::default();
    let gathered = page.gather(|| loop {
        if index >= file_count {
            return Ok(None);
        }
        if index == tree.sources.len() {
            checks.finish(scope)?;
            tree.window(scope, req)?;
        } else if active.is_none() && tree.sources[index].needs_handle() {
            checks.finish(scope)?;
            manifest::fill(scope, &mut tree.sources[index..])?;
        }
        let file = &mut tree.sources[index];
        if active.is_none() {
            let input = file.open(req, &scan)?;
            active = Some(
                Reader::new(input, req, std::mem::take(&mut resume))
                    .map_err(|e| e.at_tree_file(&file.name))?,
            );
        }
        let reader = active.as_mut().unwrap();
        if let Some((mut pos, mut item)) = reader
            .next(req, &needle)
            .map_err(|e| e.at_tree_file(&file.name))?
        {
            pos.other += index as u64 * FILE_UNIT;
            item["at"]["path"] = Value::String(file.name.clone());
            if !req.packed() {
                item["version"] = Value::String(file.version.clone());
            }
            return Ok(Some((pos, item)));
        }
        checks.push(scope, active.take().unwrap().input)?;
        index += 1;
    })?;
    if let Some(reader) = active {
        checks.push(scope, reader.input)?;
    }
    checks.finish(scope)?;
    if initial.is_none() {
        page = make_page(&tree.seal(scope, req)?)?;
    }
    page.finish(gathered)
}

fn count_file(
    input: &mut Input,
    req: &Request,
    needle: &Finder<'_>,
    count: &mut u64,
) -> Result<()> {
    let mut scan = LineScan::new(input.encoding()?, req.s("contains"), None);
    let mut index = if req.num("max_scan_bytes").is_none() {
        scan.count_prefix(input, None, count)?
    } else {
        0
    };
    let mut buf = Vec::new();
    loop {
        index = scan.skip(input, index, Span::ALL, None)?;
        if !input.line(&mut buf)? {
            return Ok(());
        }
        index += 1;
        let line = source::strip_eol(&buf);
        source::text(line, index)?;
        *count += u64::from(needle.find(line).is_some());
    }
}

struct Reader<'a> {
    input: Input,
    enc: Encoding,
    index: u64,
    lines: LineScan<'a>,
    context: Option<context::Window<'a>>,
    buf: Vec<u8>,
}
impl<'a> Reader<'a> {
    fn new(mut input: Input, req: &'a Request, resume: Pos) -> Result<Self> {
        if resume.offset < resume.index || resume.offset > input.len.unwrap_or(0) {
            return Err(Fault::stale());
        }
        let enc = input.encoding()?;
        if resume.offset > 0 {
            input.seek_text(resume.offset)?;
        }
        let context = req
            .num("context")
            .map(|_| context::Window::new(req, resume, input.position()))
            .transpose()?;
        Ok(Self {
            input,
            enc,
            context,
            index: resume.index,
            lines: LineScan::new(enc, req.s("contains"), None),
            buf: Vec::new(),
        })
    }
    fn next(&mut self, req: &Request, needle: &Finder<'_>) -> Result<Option<(Pos, Value)>> {
        let input = &mut self.input;
        if let Some(window) = &mut self.context {
            return window.next(self.enc, |buf| {
                Ok(input.line(buf)?.then_some(input.position()))
            });
        }
        loop {
            self.index = self.lines.skip(input, self.index, Span::ALL, None)?;
            let pos = Pos {
                index: self.index,
                offset: input.position(),
                ..Default::default()
            };
            if !input.line(&mut self.buf)? {
                return Ok(None);
            }
            self.index += 1;
            let line = source::strip_eol(&self.buf);
            let text = source::text(line, self.index)?;
            let Some(start) = needle.find(line) else {
                continue;
            };
            let at = if req.offsets() || req.num("snippet").is_some() {
                At::LineRange {
                    line: self.index,
                    start: pos.offset,
                    end: input.position(),
                }
            } else {
                At::Line { line: self.index }
            };
            let item = if let Some(radius) = req.num("snippet") {
                let hit = start..start + needle.needle().len();
                let Item::Other(v) = snippet(
                    &self.buf,
                    hit,
                    radius.min(line.len() as u64) as usize,
                    self.enc,
                    self.index,
                    at,
                    input.position(),
                )?
                else {
                    unreachable!()
                };
                v
            } else if req.locations() {
                json!({"at":at})
            } else {
                json!({"at":at,"value":text})
            };
            return Ok(Some((pos, item)));
        }
    }
}
