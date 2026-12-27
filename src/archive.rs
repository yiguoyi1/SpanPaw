//! One level of local ZIP/gzip access. Names are data, never OS paths.
//! Read the checked outer file, bound the expansion and expose the selected
//! bytes to the same parsers as a regular file. Nothing is extracted to disk.
mod names;
use crate::{
    budget::Budget,
    contract::{Op, Request, Surface},
    document::DocumentReply,
    error::{Fault, Result},
    page::{Page, Pos},
    source::{Input, Scan, MAX_DOCUMENT},
};
use flate2::read::MultiGzDecoder;
pub(crate) use names::Names;
use serde_json::{json, Value};
use std::{
    io::{Cursor, Read},
    path::Path,
};
use zip::{CompressionMethod, ZipArchive};

fn bad() -> Fault {
    Fault::data("Invalid, incomplete or ambiguous archive. Check the original file.")
}
fn missing(tools: Option<Surface>, gzip: bool) -> Fault {
    let message = match tools {
        None => "No such member. Inspect gzip or list ZIP entries first.",
        Some(s) if gzip && s.has(Op::Inspect) => "No such member. Check gzip with io_inspect.",
        Some(_) if gzip => "No such member. Use the file name without .gz.",
        Some(s) if s.has(Op::Read) => "No such member. Use io_read to list ZIP entries.",
        Some(_) => "No such member. Use the exact path inside the ZIP.",
    };
    Fault::new("NOT_FOUND", message, 3)
}
fn oversized() -> Fault {
    Fault::limit("Archive reads allow 32 MiB compressed and 32 MiB per expanded member.")
}
pub fn safe_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 4096
        && !name.contains(['\\', ':'])
        && !name.chars().any(char::is_control)
        && !name.split('/').any(|s| matches!(s, "" | "." | ".."))
}
pub fn gzip_name(resource: &str) -> Option<&str> {
    let path = Path::new(resource);
    if !path.extension()?.eq_ignore_ascii_case("gz") {
        return None;
    }
    path.file_stem()?.to_str().filter(|s| safe_name(s))
}
pub(crate) fn plain_zip(resource: &str) -> bool {
    Path::new(resource)
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("zip"))
}

pub fn zip_name(resource: &str) -> bool {
    Path::new(resource).extension().is_some_and(|ext| {
        ["zip", "jar", "whl", "epub"]
            .iter()
            .any(|s| ext.eq_ignore_ascii_case(s))
    })
}
pub(crate) fn looks_like_zip(name: &str, sample: &[u8]) -> bool {
    zip_name(name) && zip_signature(sample)
}

pub(crate) fn zip_signature(sample: &[u8]) -> bool {
    sample.starts_with(b"PK\x03\x04") || sample.starts_with(b"PK\x05\x06")
}

pub fn implicit_member(req: &Request) -> Option<&str> {
    if !matches!(req.op, Op::Read | Op::Search | Op::Sample | Op::Query)
        && !(req.op == Op::Inspect && req.args.contains_key("fields"))
    {
        return None;
    }
    if req.args.contains_key("full")
        || req.args.contains_key("bytes")
        || req.s("view") == Some("bytes")
        || req.s("as") == Some("binary")
    {
        return None;
    }
    gzip_name(req.resource())
}

fn load(input: &mut Input, req: &Request) -> Result<Vec<u8>> {
    let len = input
        .len
        .ok_or_else(|| Fault::arg("Archive access needs a local file."))?;
    if req.num("max_scan_bytes").is_some_and(|n| n < len) {
        return Err(Fault::scan());
    }
    if len > MAX_DOCUMENT as u64 {
        return Err(oversized());
    }
    let data = input.bytes(len as usize)?;
    if data.len() != len as usize {
        return Err(Fault::conflict());
    }
    Ok(data)
}
// APPNOTE 4.3.12: the three lengths follow the fixed-size fields.
// Never scan for a signature inside a file name, comment or payload.
fn central_record_size(directory: &[u8]) -> Result<usize> {
    let header = directory.get(..46).ok_or_else(bad)?;
    if !header.starts_with(b"PK\x01\x02") {
        return Err(bad());
    }
    let extra = header[28..34]
        .chunks_exact(2)
        .map(|v| usize::from(u16::from_le_bytes([v[0], v[1]])))
        .sum::<usize>();
    let size = 46 + extra;
    if size > directory.len() {
        return Err(bad());
    }
    Ok(size)
}

pub(crate) fn open_zip(data: &[u8]) -> Result<ZipArchive<Cursor<&[u8]>>> {
    let package = ZipArchive::new(Cursor::new(data)).map_err(|_| bad())?;
    if package.len() > 32768 {
        return Err(Fault::limit("ZIP contains more than 32768 entries."));
    }
    // zip indexes by decoded name. Reject ambiguous inputs instead of
    // returning the last file with a duplicate name.
    let mut directory = data
        .get(package.central_directory_start() as usize..)
        .ok_or_else(bad)?;
    for _ in 0..package.len() {
        directory = &directory[central_record_size(directory)?..];
    }
    if directory.starts_with(b"PK\x01\x02") {
        return Err(bad());
    }
    Ok(package)
}

/// Both writers emit existing entries in original order before any additions.
/// ZipWriter resets the originating platform and marks raw-copied directories
/// as regular files. Restore only ordinary entry attributes, leaving the new
/// offsets, compression metadata, sizes and CRCs entirely to the writer.
pub(crate) fn finish_zip(
    writer: zip::ZipWriter<Cursor<Vec<u8>>>,
    previous: Option<ZipArchive<Cursor<&[u8]>>>,
) -> Result<Vec<u8>> {
    let Some(previous) = previous else {
        return Ok(writer.finish().map_err(|_| bad())?.into_inner());
    };
    let count = previous.len();
    let start = previous.central_directory_start() as usize;
    let mut old = previous
        .into_inner()
        .into_inner()
        .get(start..)
        .ok_or_else(bad)?;
    let archive = writer.finish_into_readable().map_err(|_| bad())?;
    let start = archive.central_directory_start() as usize;
    let mut data = archive.into_inner().into_inner();
    let mut out = data.get_mut(start..).ok_or_else(bad)?;
    for _ in 0..count {
        let old_size = central_record_size(old)?;
        let out_size = central_record_size(out)?;
        let mode = u16::from_le_bytes([old[40], old[41]]);
        if matches!(mode & 0o170000, 0 | 0o040000 | 0o100000) {
            out[5] = old[5];
            out[38..40].copy_from_slice(&old[38..40]);
            // Keep rwx and the file kind, never elevate a replacement.
            out[40..42].copy_from_slice(&(mode & !0o7000).to_le_bytes());
        }
        old = &old[old_size..];
        out = &mut out[out_size..];
    }
    Ok(data)
}

/// Carry over the same public metadata for rewritten ZIP members and OPC
/// parts as for raw-copied entries. A new CRC and sizes come from the writer.
pub(crate) fn replacement_options(
    file: &zip::read::ZipFile<'_, Cursor<&[u8]>>,
) -> zip::write::FullFileOptions<'static> {
    let options = file.options().into_full_options();
    if file.comment().is_empty() {
        options
    } else {
        options.with_file_comment(file.comment())
    }
}
fn supported(file: &zip::read::ZipFile<'_, Cursor<&[u8]>>, safe: bool) -> bool {
    file.is_file()
        && !file.encrypted()
        && safe
        && matches!(
            file.compression(),
            CompressionMethod::Deflated | CompressionMethod::Stored
        )
}
fn decode(reader: impl Read, cap: usize, size: Option<usize>) -> Result<Vec<u8>> {
    // ZIP metadata was checked against both the scan and document caps.
    // It is still a claim. Read one further byte to detect over-expansion
    // and force the CRC check on exact matches. gzip can concatenate
    // multiple streams, so it has no trustworthy aggregate size hint.
    let limit = size.unwrap_or(cap).min(cap);
    let mut bytes = Vec::with_capacity(size.map_or(0, |_| limit + 1));
    reader
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| bad())?;
    if bytes.len() > cap {
        return Err(if cap == MAX_DOCUMENT {
            oversized()
        } else {
            Fault::scan()
        });
    }
    if size.is_some_and(|n| n != bytes.len()) {
        return Err(bad());
    }
    Ok(bytes)
}

pub fn select(req: &Request, input: &mut Input) -> Result<()> {
    let Some(name) = req.member() else {
        return Ok(());
    };
    let data = load(input, req)?;
    let bytes = extract(req, &data, name)?;
    input.select_member(name, bytes);
    Ok(())
}
/// Pipeline budgets are shared by every step. Bound the expansion before
/// allocating it and debit it once, in addition to the compressed input.
pub(crate) fn select_metered(req: &Request, input: &mut Input, scan: &Scan) -> Result<()> {
    let name = req.member().expect("selected archive member");
    if input.len.is_some_and(|n| n > scan.remaining()) {
        return Err(Fault::scan());
    }
    let data = load(input, req)?;
    let cap = scan.remaining().min(MAX_DOCUMENT as u64) as usize;
    let bytes = with_member(req.resource(), req.mcp, &data, name, cap, |reader, size| {
        decode(reader, cap, size)
    })?;
    scan.charge(bytes.len() as u64)?;
    input.select_member(name, bytes);
    Ok(())
}
fn member_limit(req: &Request, data: &[u8]) -> usize {
    req.num("max_scan_bytes")
        .unwrap_or(u64::MAX)
        .saturating_sub(data.len() as u64)
        .min(MAX_DOCUMENT as u64) as usize
}

pub(crate) fn extract(req: &Request, data: &[u8], name: &str) -> Result<Vec<u8>> {
    let cap = member_limit(req, data);
    with_member(req.resource(), req.mcp, data, name, cap, |reader, size| {
        decode(reader, cap, size)
    })
}

/// A read needs the member contents. After an edit they are already in
/// memory, so compare the resulting stream in bounded chunks instead.
/// An exact match requires the final read through EOF (including the CRC).
pub(crate) fn matches_member(
    resource: &str,
    data: &[u8],
    name: &str,
    expected: &[u8],
) -> Result<bool> {
    with_member(resource, None, data, name, MAX_DOCUMENT, |reader, size| {
        if size.is_some_and(|n| n != expected.len()) {
            return Ok(false);
        }
        let mut remaining = expected;
        let mut block = vec![0; expected.len().clamp(1, crate::source::BLOCK)];
        loop {
            let n = reader.read(&mut block).map_err(|_| bad())?;
            if n == 0 {
                return Ok(remaining.is_empty());
            }
            let Some(rest) = remaining.strip_prefix(&block[..n]) else {
                return Ok(false);
            };
            remaining = rest;
        }
    })
}

fn with_member<T>(
    resource: &str,
    tools: Option<Surface>,
    data: &[u8],
    name: &str,
    cap: usize,
    consume: impl FnOnce(&mut dyn Read, Option<usize>) -> Result<T>,
) -> Result<T> {
    if let Some(expected) = gzip_name(resource) {
        if name != expected {
            return Err(missing(tools, true));
        }
        consume(&mut MultiGzDecoder::new(data), None)
    } else {
        let mut package = open_zip(data)?;
        let index = zip_index(&mut package, name, tools)?;
        with_zip_entry(&mut package, index, name, cap, consume)
    }
}

fn zip_index(
    package: &mut ZipArchive<Cursor<&[u8]>>,
    name: &str,
    tools: Option<Surface>,
) -> Result<usize> {
    Names::new(package, None, Some(name))?
        .index(package, name)
        .ok_or_else(|| missing(tools, false))
}

/// A direct query may reject a member by its suffix. Check an explicit
/// name before advising a different tool, without expanding the member.
pub(crate) fn member_error(req: &Request, input: &mut Input, reason: Fault) -> Fault {
    let Some(name) = req.s("member") else {
        return reason;
    };
    if let Some(expected) = gzip_name(req.resource()) {
        return if name == expected {
            reason
        } else {
            missing(req.mcp, true)
        };
    }
    match load(input, req).and_then(|data| zip_index(&mut open_zip(&data)?, name, req.mcp)) {
        Ok(_) => reason,
        Err(e) if e.code == "SCAN_LIMIT" => {
            Fault::unsupported("Query needs records. Member not checked within the scan limit.")
        }
        Err(e) => e,
    }
}

fn with_zip_entry<T>(
    package: &mut ZipArchive<Cursor<&[u8]>>,
    index: usize,
    name: &str,
    cap: usize,
    consume: impl FnOnce(&mut dyn Read, Option<usize>) -> Result<T>,
) -> Result<T> {
    let size = {
        let file = package.by_index_raw(index).map_err(|_| bad())?;
        if !supported(&file, safe_name(name)) {
            return Err(Fault::unsupported(
                "Use a regular, unencrypted stored or deflated ZIP entry.",
            ));
        }
        if file.size() > MAX_DOCUMENT as u64 {
            return Err(oversized());
        }
        if file.size() > cap as u64 {
            return Err(Fault::scan());
        }
        file.size()
    };
    let mut file = package.by_index(index).map_err(|_| bad())?;
    consume(&mut file, Some(size as usize))
}

pub(crate) fn table_hint(req: &Request) -> &'static str {
    if req.mcp.is_some() {
        "Set sheet for a single workbook or member for an exact ZIP entry."
    } else {
        "Use --sheet NAME for a single workbook or --member NAME for an exact ZIP entry."
    }
}

// Direct read-only calls may infer a document from an explicit position.
// Plans and transfers use their own explicit, metered member selection.
// Work from one directory and expand at most one entry. Never use archive
// order, a matching sheet name or a successful parse to break a tie.
pub(crate) fn select_document(
    req: &Request,
    input: &mut Input,
    requested: Option<&str>,
) -> Result<Option<Request>> {
    if !matches!(
        req.op,
        Op::Read | Op::Inspect | Op::Search | Op::Query | Op::Sample
    ) || req.s("member").is_some()
        || req.s("as").is_some()
        || req.args.contains_key("ocr")
        || req.args.contains_key("full")
    {
        return Ok(None);
    }
    let ext = match requested {
        Some("cells" | "sheets") => "xlsx",
        None | Some("records") if req.s("cells").is_some() || req.s("sheet").is_some() => "xlsx",
        None | Some("records")
            if (req.op == Op::Query || requested.is_some()) && plain_zip(req.resource()) =>
        {
            return Err(Fault::arg(table_hint(req)));
        }
        Some("pages") => "pdf",
        Some("paragraphs") => "docx",
        Some("slides") => "pptx",
        _ => return Ok(None),
    };
    if !plain_zip(req.resource()) {
        return Ok(None);
    }
    let data = load(input, req)?;
    // A direct PDF can itself contain a ZIP attachment. Test only the
    // header here and retain every original byte for offsets and scan limits.
    if ext == "pdf" {
        let head = data.trim_ascii_start();
        if head
            .strip_prefix(b"\xef\xbb\xbf")
            .unwrap_or(head)
            .trim_ascii_start()
            .starts_with(b"%PDF-")
        {
            input.buffer_document(data);
            return Ok(None);
        }
    }
    let mut package = match open_zip(&data) {
        // A longer preamble is valid for the PDF reader. Do not mistake
        // a stored PDF inside a truncated ZIP for the outer file.
        Err(_)
            if ext == "pdf"
                && !looks_like_zip(req.resource(), &data)
                && memchr::memmem::find(&data, b"%PDF-").is_some_and(|start| {
                    memchr::memmem::find(&data[..start], b"PK\x03\x04").is_none()
                }) =>
        {
            input.buffer_document(data);
            return Ok(None);
        }
        result => result?,
    };
    let main = match ext {
        "xlsx" => Some("xl/workbook.xml"),
        "docx" => Some("word/document.xml"),
        "pptx" => Some("ppt/presentation.xml"),
        _ => None,
    };
    let matches_ext = |name: &str| {
        !name.ends_with(['/', '\\'])
            && Path::new(name)
                .extension()
                .is_some_and(|suffix| suffix.eq_ignore_ascii_case(ext))
    };
    // A loose XML file in an ordinary ZIP must not mask a matching document.
    // Keep reading minimal Office packages when there is no competing member.
    let has = |name: &str| package.index_for_name(name).is_some();
    if main.is_some_and(has)
        && ((has("[Content_Types].xml") && has("_rels/.rels"))
            || !package.file_names().any(matches_ext))
    {
        drop(package);
        input.buffer_document(data);
        if ext == "xlsx" {
            let mut resolved = req.clone();
            resolved.zip_workbook = true;
            return Ok(Some(resolved));
        }
        return Ok(None);
    }
    let names = Names::new(&mut package, None, None)?;
    let mut candidates = (0..package.len()).filter_map(|i| {
        let name = names.name(i, package.name_for_index(i)?);
        matches_ext(name).then_some((i, name))
    });
    let Some((index, name)) = candidates.next() else {
        return Err(Fault::new(
            "NOT_FOUND",
            match req.mcp {
                Some(tools) if !tools.has(Op::Read) => format!("No .{ext} member in this ZIP."),
                Some(_) => format!("No .{ext} member. Use io_read on the ZIP to list entries."),
                None => {
                    format!("No .{ext} member. Read the ZIP without a selector to list entries.")
                }
            },
            3,
        ));
    };
    if let Some(second) = candidates.next() {
        let key = if req.mcp.is_some() {
            "member"
        } else {
            "--member"
        };
        let choice = Fault::arg(format!(
            "Multiple .{ext} files. Set {key} to an exact ZIP entry name."
        ));
        return Err(choice.choices(
            "member",
            std::iter::once(name)
                .chain(std::iter::once(second.1))
                .chain(candidates.map(|(_, entry)| entry))
                .filter(|entry| safe_name(entry)),
        ));
    }
    let name = name.to_owned();
    let cap = member_limit(req, &data);
    let bytes = with_zip_entry(&mut package, index, &name, cap, |reader, size| {
        decode(reader, cap, size)
    })?;
    input.select_member(&name, bytes);
    let mut resolved = req.clone();
    resolved.inferred_member_name = names.encoding(index).is_some();
    resolved.args.insert("member".into(), name.into());
    Ok(Some(resolved))
}

pub fn listing(req: &Request, requested: Option<&str>) -> bool {
    matches!(req.op, Op::Read | Op::Sample | Op::Search)
        && !req.zip_workbook
        && req.member().is_none()
        && (requested == Some("entries")
            || (requested.is_none() && req.s("as").is_none() && zip_name(req.resource())))
}

// A ZIP name hit must remain distinguishable from a document hit.
// Drop only listing details, never scope, cursor or encoding warnings.
pub(crate) fn trim_listing(body: &mut Value) -> bool {
    if body["names_only"] != true {
        return false;
    }
    let fields = body.as_object_mut().expect("page");
    fields
        .remove("format")
        .or_else(|| fields.remove("entries"))
        .is_some()
}

pub(crate) fn omit_listing_details(body: &mut Value) {
    while trim_listing(body) {}
}

pub(crate) fn validate_listing(req: &Request) -> Result<()> {
    if req.table_options()
        || req.args.contains_key("reverse")
        || req.args.contains_key("offsets")
        || req.s("as").is_some()
        || req.num("snippet").is_some()
        || req.num("context").is_some()
    {
        return Err(Fault::arg(
            "ZIP entries are names. Select a member for file content or offsets.",
        ));
    }
    if req.encoding.is_some_and(|enc| enc.is_wide()) {
        return Err(Fault::arg("ZIP names support utf-8, gbk, gb18030 and windows-1252. Select a member for UTF-16 content."));
    }
    Ok(())
}

pub fn list(req: &Request, input: &mut Input, budget: Budget) -> Result<DocumentReply> {
    validate_listing(req)?;
    let data = load(input, req)?;
    let mut package = open_zip(&data)?;
    let mut page = Page::new(req, budget, "entries", input.version.as_deref(), None)?;
    let n = package.len();
    let names = Names::new(&mut package, req.encoding, None)?;
    let mut coverage = json!({"format":"zip","entries":n});
    if req.op == Op::Search {
        coverage["names_only"] = true.into();
    }
    if names.inferred {
        coverage["name_encoding_inferred"] = true.into();
    }
    if page
        .resume
        .is_some_and(|p| p.index >= n as u64 || p.offset != 0 || p.other != 0)
    {
        return Err(Fault::stale());
    }
    let mut idx = page.resume.map_or(0, |p| p.index as usize);
    let mut next = || -> Result<Option<(Pos, Value)>> {
        while idx < n {
            let i = idx;
            idx += 1;
            let name = names.name(i, package.name_for_index(i).ok_or_else(bad)?);
            if req.s("contains").is_some_and(|s| !name.contains(s)) {
                continue;
            }
            let pos = Pos {
                index: i as u64,
                ..Default::default()
            };
            if req.counting() {
                return Ok(Some((pos, Value::Null)));
            }
            let mut entry = json!({"at":{"entry":idx},"name":name});
            if !req.metadata_only() {
                let readable_name = safe_name(name);
                if let Some(enc) = names.encoding(i) {
                    entry["name_encoding"] = enc.into();
                }
                let f = package.by_index_raw(i).map_err(|_| bad())?;
                entry["kind"] = if f.is_dir() {
                    "directory"
                } else if f.is_symlink() {
                    "symlink"
                } else {
                    "file"
                }
                .into();
                entry["size_bytes"] = f.size().into();
                entry["compressed_bytes"] = f.compressed_size().into();
                entry["readable"] =
                    (supported(&f, readable_name) && f.size() <= MAX_DOCUMENT as u64).into();
            }
            return Ok(Some((pos, entry)));
        }
        Ok(None)
    };
    if req.op == Op::Search && !req.counting() {
        // Gather before adding listing details. An otherwise complete hit
        // must still be available when only the scope fits next to it.
        let hits = page.gather(next)?;
        if req.batch_item {
            omit_listing_details(&mut coverage);
        }
        page.annotate(coverage);
        return DocumentReply::window(req, page, hits, Some(n));
    }
    page.annotate(coverage);
    if req.counting() {
        let mut total = 0;
        while next()?.is_some() {
            total += 1;
        }
        Ok(DocumentReply::Count {
            page,
            total,
            exact: !names.inferred,
        })
    } else {
        page.collect(next).map(DocumentReply::Items)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn declared_size_bounds_inflation_and_avoids_capacity_doubling() {
        let raw = vec![b'x'; 7 * crate::source::BLOCK + 10];
        let mut oversized = raw.as_slice();
        let err = decode(&mut oversized, MAX_DOCUMENT, Some(18)).unwrap_err();
        assert_eq!(err.code, bad().code);
        assert_eq!(oversized.len(), raw.len() - 19);
        let data = decode(raw.as_slice(), MAX_DOCUMENT, Some(raw.len())).unwrap();
        assert_eq!(data, raw);
        assert!(data.capacity() <= raw.len() + 1);
        let short = decode(raw.as_slice(), MAX_DOCUMENT, Some(raw.len() + 1)).unwrap_err();
        assert_eq!(short.code, bad().code);
        let scan = decode(raw.as_slice(), 100, None).unwrap_err();
        assert_eq!(scan.code, Fault::scan().code);
        let exact = decode(raw.as_slice(), raw.len(), None).unwrap();
        assert_eq!(exact, raw);
    }

    #[test]
    fn verification_compares_the_complete_member_and_forces_checksum_at_eof() {
        let mut raw = vec![b'Z'; crate::source::BLOCK * 3 + 17];
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        writer
            .start_file(
                "data",
                zip::write::SimpleFileOptions::default()
                    .compression_method(CompressionMethod::Stored),
            )
            .unwrap();
        writer.write_all(&raw).unwrap();
        let mut archive = writer.finish().unwrap().into_inner();
        assert!(matches_member("a.zip", &archive, "data", &raw).unwrap());
        assert!(!matches_member("a.zip", &archive, "data", &raw[..raw.len() - 1]).unwrap());
        assert!(matches_member("a.zip", &archive, "other", &raw).is_err());
        raw[crate::source::BLOCK + 3] = b'Y';
        assert!(!matches_member("a.zip", &archive, "data", &raw).unwrap());
        raw[crate::source::BLOCK + 3] = b'Z';
        // Keep the payload intact, but change the central directory CRC.
        let dir = open_zip(&archive).unwrap().central_directory_start() as usize;
        archive[dir + 16] ^= 1;
        assert!(matches_member("a.zip", &archive, "data", &raw).is_err());

        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gz.write_all(&raw).unwrap();
        let packed = gz.finish().unwrap();
        assert!(matches_member("data.gz", &packed, "data", &raw).unwrap());
        assert!(!matches_member("data.gz", &packed, "data", &raw[..raw.len() - 1]).unwrap());
        assert!(!matches_member("data.gz", &packed, "data", &[]).unwrap());
        raw.push(0);
        assert!(!matches_member("data.gz", &packed, "data", &raw).unwrap());
        raw.pop();
        assert!(matches_member("data.gz", &packed[..packed.len() - 2], "data", &raw).is_err());
    }
}
