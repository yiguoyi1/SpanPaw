//! One level of local ZIP/gzip access. Names are data, never OS paths.
//! Read the checked outer file, bound the expansion and expose the selected
//! bytes to the same parsers as a regular file. Nothing is extracted to disk.
mod names;
use crate::{
    budget::Budget,
    contract::{Op, Request},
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
    Fault::data("Invalid, incomplete or ambiguous archive. Read the original bytes with full.")
}
fn missing() -> Fault {
    Fault::new(
        "NOT_FOUND",
        "No such member. Inspect gzip or list ZIP entries first.",
        3,
    )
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
pub fn zip_name(resource: &str) -> bool {
    Path::new(resource).extension().is_some_and(|ext| {
        ["zip", "jar", "whl", "epub"]
            .iter()
            .any(|s| ext.eq_ignore_ascii_case(s))
    })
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
pub(crate) fn open_zip(data: &[u8]) -> Result<ZipArchive<Cursor<&[u8]>>> {
    let package = ZipArchive::new(Cursor::new(data)).map_err(|_| bad())?;
    if package.len() > 32768 {
        return Err(Fault::limit("ZIP contains more than 32768 entries."));
    }
    // zip indexes by decoded name. Reject ambiguous inputs instead of
    // returning the last file with a duplicate name. The variable lengths
    // follow the 46-byte fixed central directory header (APPNOTE 4.3.12).
    let mut directory = data
        .get(package.central_directory_start() as usize..)
        .ok_or_else(bad)?;
    for _ in 0..package.len() {
        let header = directory.get(..46).ok_or_else(bad)?;
        if !header.starts_with(b"PK\x01\x02") {
            return Err(bad());
        }
        let extra = header[28..34]
            .chunks_exact(2)
            .map(|v| usize::from(u16::from_le_bytes([v[0], v[1]])))
            .sum::<usize>();
        directory = directory.get(46 + extra..).ok_or_else(bad)?;
    }
    if directory.starts_with(b"PK\x01\x02") {
        return Err(bad());
    }
    Ok(package)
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
    let bytes = with_member(req.resource(), &data, name, cap, |reader, size| {
        decode(reader, cap, size)
    })?;
    scan.charge(bytes.len() as u64)?;
    input.select_member(name, bytes);
    Ok(())
}
pub(crate) fn extract(req: &Request, data: &[u8], name: &str) -> Result<Vec<u8>> {
    let cap = req
        .num("max_scan_bytes")
        .unwrap_or(u64::MAX)
        .saturating_sub(data.len() as u64)
        .min(MAX_DOCUMENT as u64) as usize;
    with_member(req.resource(), data, name, cap, |reader, size| {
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
    with_member(resource, data, name, MAX_DOCUMENT, |reader, size| {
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
    data: &[u8],
    name: &str,
    cap: usize,
    consume: impl FnOnce(&mut dyn Read, Option<usize>) -> Result<T>,
) -> Result<T> {
    if let Some(expected) = gzip_name(resource) {
        if name != expected {
            return Err(missing());
        }
        consume(&mut MultiGzDecoder::new(data), None)
    } else {
        let mut package = open_zip(data)?;
        let names = Names::new(&mut package, None, Some(name))?;
        let index = names.index(&package, name)?;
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
}

pub fn listing(req: &Request, requested: Option<&str>) -> bool {
    matches!(req.op, Op::Read | Op::Sample | Op::Search)
        && req.member().is_none()
        && (requested == Some("entries")
            || (requested.is_none() && req.s("as").is_none() && zip_name(req.resource())))
}
pub fn list(req: &Request, input: &mut Input, budget: Budget) -> Result<DocumentReply> {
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
    let data = load(input, req)?;
    let mut package = open_zip(&data)?;
    let mut page = Page::new(req, budget, "entries", input.version.as_deref(), None)?;
    let n = package.len();
    let names = Names::new(&mut package, req.encoding, None)?;
    page.annotate(json!({"format":"zip","entries":n}));
    if names.inferred {
        page.annotate(json!({"name_encoding_inferred":true}));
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
