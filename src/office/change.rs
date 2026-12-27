//! Preserve every untargeted OPC member. Work only on bounded, internal parts.
use super::package::Package;
use crate::{
    error::{Fault, Result},
    source::MAX_DOCUMENT,
    transfer::structured::{Format, Job, Report},
};
use std::{
    collections::{BTreeMap, HashSet},
    io::{Cursor, Write},
};
use zip::{write::SimpleFileOptions, CompressionMethod, ZipWriter};
mod deck;
mod text;
pub(super) mod xml;
use xml::{HEAD, R, REL};

pub(super) type Parts = BTreeMap<String, Vec<u8>>;
fn bad() -> Fault {
    Fault::data("Invalid Office document. Use an intact, unencrypted DOCX, XLSX or PPTX file.")
}
const TYPES: &str = "[Content_Types].xml";
fn root(fmt: Format) -> (&'static str, &'static str) {
    match fmt {
        Format::Word => ("word/document.xml", "wordprocessingml.document"),
        Format::Book => ("xl/workbook.xml", "spreadsheetml.sheet"),
        Format::Slides => ("ppt/presentation.xml", "presentationml.presentation"),
        _ => unreachable!(),
    }
}
pub(super) fn base(fmt: Format, extra: &str) -> Parts {
    let (path, kind) = root(fmt);
    let mut parts = Parts::new();
    parts.insert(TYPES.into(),format!(r#"{HEAD}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/{path}" ContentType="application/vnd.openxmlformats-officedocument.{kind}.main+xml"/>{extra}</Types>"#).into_bytes());
    parts.insert("_rels/.rels".into(),format!(r#"{HEAD}<Relationships xmlns="{REL}"><Relationship Id="rId1" Type="{R}/officeDocument" Target="{path}"/></Relationships>"#).into_bytes());
    parts
}

fn check(fmt: Format, pkg: &mut Package) -> Result<()> {
    let zip = &mut pkg.archive;
    let mut names = HashSet::new();
    let blocked = || {
        Fault::unsupported(
            "Cannot modify a signed, protected, encrypted or macro-enabled document.",
        )
    };
    for i in 0..zip.len() {
        let file = zip.by_index_raw(i).map_err(|_| bad())?;
        let name = file.name().trim_end_matches('/');
        let lower = name.to_ascii_lowercase();
        if !crate::archive::safe_name(name) || file.is_symlink() || !names.insert(lower.clone()) {
            return Err(bad());
        }
        if file.encrypted()
            || lower.starts_with("_xmlsignatures/")
            || lower.ends_with("vbaproject.bin")
            || lower.ends_with("vbadata.xml")
        {
            return Err(blocked());
        }
    }
    let (path, kind) = root(fmt);
    if zip.index_for_name(path).is_none() || zip.index_for_name("_rels/.rels").is_none() {
        return Err(bad());
    }
    let content = pkg.part(TYPES)?;
    let lower = std::str::from_utf8(&content)
        .map_err(|_| bad())?
        .to_ascii_lowercase();
    if lower.contains("digital-signature")
        || lower.contains("macroenabled")
        || lower.contains("vbaproject")
    {
        return Err(blocked());
    }
    let mut main = false;
    let mut default_xml = false;
    let expected = format!("application/vnd.openxmlformats-officedocument.{kind}.main+xml");
    xml::visit(&content, |_, tag, _, _| {
        if tag.local() == b"Default"
            && tag
                .attr("Extension")?
                .is_some_and(|s| s.eq_ignore_ascii_case("xml"))
        {
            default_xml = tag.attr("ContentType")?.as_deref() == Some(&expected);
        }
        if tag.local() == b"Override"
            && tag.attr("PartName")?.as_deref() == Some(&format!("/{path}"))
        {
            if main || tag.attr("ContentType")?.as_deref() != Some(&expected) {
                return Err(bad());
            }
            main = true;
        }
        Ok(())
    })?;
    if !main && !default_xml {
        return Err(bad());
    }
    let mut root = false;
    xml::visit(&pkg.part("_rels/.rels")?, |_, t, _, _| {
        if t.is(REL, "Relationship")
            && t.attr("Type")?
                .is_some_and(|s| s.ends_with("/officeDocument"))
        {
            let target = t.attr("Target")?.ok_or_else(bad)?;
            if root
                || t.attr("TargetMode")?.is_some_and(|m| m != "Internal")
                || target.strip_prefix('/').unwrap_or(&target) != path
            {
                return Err(bad());
            }
            root = true;
        }
        Ok(())
    })?;
    if !root {
        return Err(bad());
    }
    if fmt == Format::Word && names.contains("word/settings.xml") {
        xml::visit_parts(
            &pkg.part("word/settings.xml")?,
            false,
            |_, tag, _, _, namespaces| {
                if tag.is(xml::W, "documentProtection")
                    || tag.is(xml::W, "writeProtection")
                    || tag.is(xml::W, "trackRevisions") && !tag.explicitly_off(namespaces)?
                {
                    return Err(blocked());
                }
                Ok(())
            },
        )?;
    }
    Ok(())
}
fn pack(pkg: Option<Package<'_>>, mut parts: Parts) -> Result<Vec<u8>> {
    if parts.is_empty() {
        return pkg
            .map(|p| p.archive.into_inner().into_inner().to_vec())
            .ok_or_else(bad);
    }
    let mut out = ZipWriter::new(Cursor::new(Vec::new()));
    let mut total = 0usize;
    for data in parts.values() {
        total = total.saturating_add(data.len());
        if data.len() > MAX_DOCUMENT || total > 2 * MAX_DOCUMENT {
            return Err(Fault::limit(
                "Office XML exceeds 32 MiB per part or 64 MiB total.",
            ));
        }
        xml::visit(data, |_, _, _, _| Ok(()))?;
    }
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .last_modified_time(zip::DateTime::default());
    let mut previous = pkg.map(|p| p.archive);
    if let Some(src) = &mut previous {
        out.set_raw_comment(src.comment().into());
        for i in 0..src.len() {
            let file = src.by_index_raw(i).map_err(|_| bad())?;
            if let Some(data) = parts.remove(file.name()) {
                out.start_file(file.name(), crate::archive::replacement_options(&file))
                    .map_err(|_| bad())?;
                out.write_all(&data)?;
            } else {
                out.raw_copy_file(file).map_err(|_| bad())?;
            }
        }
    }
    for (name, data) in parts {
        out.start_file(name, options).map_err(|_| bad())?;
        out.write_all(&data)?;
    }
    let bytes = crate::archive::finish_zip(out, previous)?;
    if bytes.len() > MAX_DOCUMENT {
        return Err(Fault::limit("Resulting document exceeds 32 MiB."));
    }
    crate::archive::open_zip(&bytes)?;
    Ok(bytes)
}
pub(crate) fn run(
    fmt: Format,
    raw: Option<&[u8]>,
    job: Job,
    report: &mut Report,
) -> Result<Vec<u8>> {
    let mut pkg = raw.map(Package::new).transpose()?;
    if let Some(pkg) = &mut pkg {
        check(fmt, pkg)?;
    }
    let parts = match fmt {
        Format::Word => text::word(pkg.as_mut(), job, report)?,
        Format::Book => super::sheet::update::run(pkg.as_mut(), job, report)?,
        Format::Slides => deck::run(pkg.as_mut(), job, report)?,
        _ => unreachable!(),
    };
    if let Job::Edit(steps) = job {
        report.check(steps)?;
    }
    pack(pkg, parts)
}
