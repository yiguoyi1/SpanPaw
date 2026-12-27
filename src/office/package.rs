use super::{
    bad,
    xml::{walk, Node, Ns},
};
use crate::{
    error::{Fault, Result},
    source::MAX_DOCUMENT,
};
use std::{
    collections::HashMap,
    io::{Cursor, Read},
};

pub(super) struct Package<'a> {
    // Reuse this validated index for raw entry checks and passthrough.
    // Expanded parts must still go through part() and its shared allowance.
    pub(super) archive: zip::ZipArchive<Cursor<&'a [u8]>>,
    remaining: usize,
}
impl<'a> Package<'a> {
    pub fn new(bytes: &'a [u8]) -> Result<Self> {
        let archive = crate::archive::open_zip(bytes)?;
        Ok(Self {
            archive,
            remaining: MAX_DOCUMENT * 2,
        })
    }
    pub fn has(&self, name: &str) -> bool {
        self.archive.index_for_name(name).is_some()
    }
    pub fn names_lowercase(&self) -> std::collections::HashSet<String> {
        self.archive
            .file_names()
            .map(str::to_ascii_lowercase)
            .collect()
    }
    pub fn part(&mut self, name: &str) -> Result<Vec<u8>> {
        self.decode_part(name, false, Ok)
    }

    /// For a small, explicit range near the beginning of a worksheet, stop
    /// inflating when the selection is complete. On a split XML token or an
    /// incomplete selection, continue the *same* inflater through the end.
    pub fn decode_part<T>(
        &mut self,
        name: &str,
        try_prefix: bool,
        decode: impl Fn(Vec<u8>) -> Result<T>,
    ) -> Result<T> {
        const PREFIX: usize = 32 << 10;
        let mut file = self.archive.by_name(name).map_err(|_| bad())?;
        if !file.is_file() {
            return Err(bad());
        }
        let expected = file.size();
        let limit = self.remaining.min(MAX_DOCUMENT);
        let too_big = || Fault::limit("Office XML exceeds 32 MiB per part or 64 MiB per request.");
        if file.size() > limit as u64 {
            return Err(too_big());
        }
        let mut buf = Vec::new();
        if try_prefix && file.size() > PREFIX as u64 {
            buf.resize(PREFIX, 0);
            file.read_exact(&mut buf).map_err(|_| bad())?;
            if let Ok(result) = decode(buf.clone()) {
                self.remaining -= PREFIX;
                return Ok(result);
            }
        }
        buf.reserve(
            (file.size() as usize)
                .min(4 << 20)
                .saturating_sub(buf.len()),
        );
        file.take((limit - buf.len()) as u64 + 1)
            .read_to_end(&mut buf)
            .map_err(|_| bad())?;
        if buf.len() > limit {
            return Err(too_big());
        }
        if buf.len() as u64 != expected {
            return Err(bad());
        }
        self.remaining -= buf.len();
        decode(buf)
    }
    pub fn links(&mut self, kind: Kind<'_>) -> Result<Links> {
        let part = match kind {
            Kind::Sheets => "xl/workbook.xml",
            Kind::Slides => "ppt/presentation.xml",
            Kind::Tables(sheet) => sheet,
        };
        let (folder, file) = part.rsplit_once('/').ok_or_else(bad)?;
        let relationships = format!("{folder}/_rels/{file}.rels");
        let mut paths = HashMap::new();
        let mut strings = None;
        walk(
            &self.part(&relationships)?,
            Ns::Package,
            b"Relationships",
            |depth, evt| {
                let Node::Start(tag) = evt else {
                    return Ok(());
                };
                if depth != 2
                    || tag.ns != Ns::Package
                    || tag.name != b"Relationship"
                    || tag.attr(b"TargetMode")?.is_some_and(|s| s != "Internal")
                {
                    return Ok(());
                }
                let ty = tag.required(b"Type")?;
                let Some(suffix) = ty
                    .strip_prefix(
                        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/",
                    )
                    .or_else(|| {
                        ty.strip_prefix("http://purl.oclc.org/ooxml/officeDocument/relationships/")
                    })
                else {
                    return Ok(());
                };
                if !matches!(
                    (kind, suffix),
                    (Kind::Sheets, "worksheet" | "chartsheet" | "sharedStrings")
                        | (Kind::Slides, "slide")
                        | (Kind::Tables(_), "table")
                ) {
                    return Ok(());
                }
                let target = tag.required(b"Target")?;
                let name = if let Some(path) = target.strip_prefix('/') {
                    path.to_owned()
                } else if matches!(kind, Kind::Tables(_)) {
                    // Worksheet relationships commonly use ../tables/...
                    // Resolve ZIP path components only, never a filesystem path.
                    if target.len() > 4096 {
                        return Err(bad());
                    }
                    let mut path: Vec<_> = folder.split('/').collect();
                    for part in target.split('/') {
                        match part {
                            "." => {}
                            ".." => {
                                path.pop().ok_or_else(bad)?;
                            }
                            "" => return Err(bad()),
                            name => path.push(name),
                        }
                    }
                    path.join("/")
                } else {
                    format!("{folder}/{target}")
                };
                if name.len() > 4096
                    || name.contains(['\\', ':', '?', '#', '\0'])
                    || name.split('/').any(|p| matches!(p, "" | "." | ".."))
                {
                    return Err(bad());
                }
                if suffix == "sharedStrings" {
                    if strings.replace(name).is_some() {
                        return Err(bad());
                    }
                } else {
                    if paths.len() >= 10_000 {
                        return Err(Fault::limit("Too many slides, worksheets or tables."));
                    }
                    if paths
                        .insert(
                            tag.required(b"Id")?,
                            PartLink {
                                path: name,
                                chart: suffix == "chartsheet",
                            },
                        )
                        .is_some()
                    {
                        return Err(bad());
                    }
                }
                Ok(())
            },
        )?;
        Ok(Links { paths, strings })
    }
}

#[derive(Clone, Copy)]
pub(super) enum Kind<'a> {
    Sheets,
    Slides,
    Tables(&'a str),
}
pub(super) struct PartLink {
    pub path: String,
    pub chart: bool,
}
pub(super) struct Links {
    paths: HashMap<String, PartLink>,
    pub strings: Option<String>,
}
impl Links {
    pub fn take(&mut self, id: &str) -> Result<PartLink> {
        self.paths.remove(id).ok_or_else(bad)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::{write::SimpleFileOptions, ZipWriter};

    #[test]
    fn selected_prefix_avoids_full_inflation_but_never_loses_a_split_row() {
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        let data = b"read this cell; more values follow\n".repeat(8_000);
        writer
            .start_file(
                "sheet",
                SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated),
            )
            .unwrap();
        writer.write_all(&data).unwrap();
        let bytes = writer.finish().unwrap().into_inner();
        let mut pkg = Package::new(&bytes).unwrap();
        let before = pkg.remaining;
        let got = pkg
            .decode_part("sheet", true, |buf| Ok(buf[..14].to_vec()))
            .unwrap();
        assert_eq!(got, data[..14]);
        assert!(before - pkg.remaining < data.len());
        let before = pkg.remaining;
        let full = pkg
            .decode_part("sheet", true, |buf| {
                if buf.len() < data.len() {
                    return Err(bad());
                }
                Ok(buf)
            })
            .unwrap();
        assert_eq!(full, data);
        assert_eq!(before - pkg.remaining, data.len());
        pkg.remaining = 16_000;
        let err = pkg.decode_part("sheet", true, |_| Ok(())).unwrap_err();
        assert_eq!(err.code, "INPUT_LIMIT");
    }
}
