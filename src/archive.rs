//! One level of local ZIP/gzip access. Names are data, never OS paths.
//! Read the checked outer file, bound the expansion and expose the selected
//! bytes to the same parsers as a regular file. Nothing is extracted to disk.
use crate::{
    budget::{Budget, Payload},
    contract::{Op, Request},
    error::{Fault, Result},
    page::{Page, Pos},
    source::{Input, MAX_DOCUMENT},
};
use flate2::read::MultiGzDecoder;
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
    let data = input.bytes(len as usize, true)?;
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
fn supported(file: &zip::read::ZipFile<'_, Cursor<&[u8]>>) -> bool {
    file.is_file()
        && !file.encrypted()
        && safe_name(file.name())
        && matches!(
            file.compression(),
            CompressionMethod::Deflated | CompressionMethod::Stored
        )
}
fn decode(reader: impl Read, cap: usize) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    reader
        .take(cap as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| bad())?;
    if bytes.len() > cap {
        return Err(if cap == MAX_DOCUMENT {
            oversized()
        } else {
            Fault::scan()
        });
    }
    Ok(bytes)
}

pub fn select(req: &Request, input: &mut Input) -> Result<()> {
    let Some(name) = req.member() else {
        return Ok(());
    };
    let data = load(input, req)?;
    let cap = req
        .num("max_scan_bytes")
        .unwrap_or(u64::MAX)
        .saturating_sub(data.len() as u64)
        .min(MAX_DOCUMENT as u64) as usize;
    let bytes = if let Some(expected) = gzip_name(req.resource()) {
        if name != expected {
            return Err(missing());
        }
        decode(MultiGzDecoder::new(data.as_slice()), cap)?
    } else {
        let mut package = open_zip(&data)?;
        let index = package.index_for_name(name).ok_or_else(missing)?;
        let size = {
            let file = package.by_index_raw(index).map_err(|_| bad())?;
            if !supported(&file) {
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
        let file = package.by_index(index).map_err(|_| bad())?;
        let bytes = decode(file, cap)?;
        if bytes.len() as u64 != size {
            return Err(bad());
        }
        bytes
    };
    input.select_member(name, bytes);
    Ok(())
}

pub fn listing(req: &Request, requested: Option<&str>) -> bool {
    matches!(req.op, Op::Read | Op::Sample | Op::Search)
        && req.member().is_none()
        && (requested == Some("entries")
            || (requested.is_none() && req.s("as").is_none() && zip_name(req.resource())))
}
pub fn list(req: &Request, input: &mut Input, budget: Budget) -> Result<Payload> {
    if req.encoding.is_some()
        || req.table_options()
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
    page.annotate(json!({"format":"zip","entries":n}));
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
            let name = package.name_for_index(i).ok_or_else(bad)?;
            if req.s("contains").is_some_and(|s| !name.contains(s)) {
                continue;
            }
            let pos = Pos {
                index: i as u64,
                ..Default::default()
            };
            if req.args.contains_key("count") {
                return Ok(Some((pos, Value::Null)));
            }
            let mut entry = json!({"at":{"entry":idx},"name":name});
            if !req.metadata_only() {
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
                entry["readable"] = (supported(&f) && f.size() <= MAX_DOCUMENT as u64).into();
            }
            return Ok(Some((pos, entry)));
        }
        Ok(None)
    };
    if req.args.contains_key("count") {
        page.count(|| next().map(|v| v.is_some()))
    } else {
        page.collect(next)
    }
}
