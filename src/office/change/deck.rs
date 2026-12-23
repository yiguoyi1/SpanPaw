//! Edit existing slide parts in presentation order. Adding a slide allocates
//! new IDs and references the last layout without cloning prior slide content.
use super::{
    bad, base, text,
    xml::{self, esc, HEAD, P, R, REL},
    Package, Parts, TYPES,
};
use crate::{
    error::{Fault, Result},
    office::slides::{order, slide},
    transfer::structured::{Format, Job, Report},
};
use std::collections::HashSet;
mod theme;
const DOC: &str = "ppt/presentation.xml";
const LINKS: &str = "ppt/_rels/presentation.xml.rels";
const NS: &str = r#"xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#;
const ROOT: &str = r#"<p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/><a:chOff x="0" y="0"/><a:chExt cx="0" cy="0"/></a:xfrm></p:grpSpPr>"#;
const DEFAULT_SIZE: (u32, u32) = (12192000, 6858000);

fn slide_xml(body: &str, (width, height): (u32, u32)) -> Result<Vec<u8>> {
    if body.len() > 64 * 1024 || body.lines().count() > 256 {
        return Err(Fault::limit(
            "Split slide text with form feeds (max 64 KiB and 256 lines per slide).",
        ));
    }
    let (x, y) = (width / 15, height / 10);
    let (cx, cy) = (width - 2 * x, height - 2 * y);
    let mut text = String::new();
    for (i, line) in body.split('\n').enumerate() {
        let (size, b, color, space) = if i == 0 {
            (3200, 1, "253962", 1400)
        } else {
            (2000, 0, "2C3951", 650)
        };
        let line = esc(line)?;
        text.push_str(&format!(r#"<a:p><a:pPr><a:spcAft><a:spcPts val="{space}"/></a:spcAft></a:pPr><a:r><a:rPr sz="{size}" b="{b}"><a:solidFill><a:srgbClr val="{color}"/></a:solidFill></a:rPr><a:t>{line}</a:t></a:r></a:p>"#));
    }
    let bytes=format!(r#"{HEAD}<p:sld {NS} showMasterSp="0"><p:cSld><p:bg><p:bgPr><a:solidFill><a:srgbClr val="FFFFFF"/></a:solidFill><a:effectLst/></p:bgPr></p:bg><p:spTree>{ROOT}<p:sp><p:nvSpPr><p:cNvPr id="2" name="Text"/><p:cNvSpPr txBox="1"/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="{x}" y="{y}"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:noFill/></p:spPr><p:txBody><a:bodyPr wrap="square" anchor="t"><a:normAutofit/></a:bodyPr><a:lstStyle/>{text}</p:txBody></p:sp></p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sld>"#).into_bytes();
    slide(&bytes)?;
    Ok(bytes)
}
fn kind(path: &str, subtype: &str) -> String {
    format!(
        r#"<Override xmlns="http://schemas.openxmlformats.org/package/2006/content-types" PartName="/{path}" ContentType="application/vnd.openxmlformats-officedocument.{subtype}+xml"/>"#
    )
}
fn new_parts() -> Parts {
    let extra = [
        kind(
            "ppt/slideMasters/slideMaster1.xml",
            "presentationml.slideMaster",
        ),
        kind(
            "ppt/slideLayouts/slideLayout1.xml",
            "presentationml.slideLayout",
        ),
        kind("ppt/theme/theme1.xml", "theme"),
    ]
    .concat();
    let mut parts = base(Format::Slides, &extra);
    theme::add(&mut parts);
    parts.insert(DOC.into(),format!(r#"{HEAD}<p:presentation {NS}><p:sldMasterIdLst><p:sldMasterId id="2147483648" r:id="rId1"/></p:sldMasterIdLst><p:sldIdLst></p:sldIdLst><p:sldSz cx="12192000" cy="6858000"/><p:notesSz cx="6858000" cy="9144000"/></p:presentation>"#).into_bytes());
    parts.insert(LINKS.into(),format!(r#"{HEAD}<Relationships xmlns="{REL}"><Relationship Id="rId1" Type="{R}/slideMaster" Target="slideMasters/slideMaster1.xml"/></Relationships>"#).into_bytes());
    parts
}

fn layout(pkg: &mut Package, last: &str) -> Result<String> {
    let unsupported =
        || Fault::unsupported("Appending requires a standard internal PowerPoint slide layout.");
    let file = last
        .strip_prefix("ppt/slides/")
        .filter(|s| !s.contains('/'))
        .ok_or_else(unsupported)?;
    let mut found = None;
    xml::visit(
        &pkg.part(&format!("ppt/slides/_rels/{file}.rels"))?,
        |_, t, _, _| {
            if t.is(REL, "Relationship")
                && t.attr("Type")?.as_deref() == Some(&format!("{R}/slideLayout"))
            {
                if found.is_some() || t.attr("TargetMode")?.is_some_and(|m| m != "Internal") {
                    return Err(unsupported());
                }
                let raw = t.attr("Target")?.ok_or_else(unsupported)?;
                let name = raw
                    .strip_prefix("../slideLayouts/")
                    .or_else(|| raw.strip_prefix("/ppt/slideLayouts/"))
                    .filter(|s| !s.contains('/'))
                    .ok_or_else(unsupported)?;
                if !pkg.has(&format!("ppt/slideLayouts/{name}")) {
                    return Err(unsupported());
                }
                found = Some(esc(&format!("../slideLayouts/{name}"))?);
            }
            Ok(())
        },
    )?;
    found.ok_or_else(unsupported)
}
fn extend(data: &[u8], tag: &str, contents: String) -> Result<Vec<u8>> {
    let mut range = None;
    xml::visit(data, |parents, t, close, _| {
        let selected = (parents.is_empty() && t.local() == tag.as_bytes())
            || (parents.len() == 1 && tag == "sldIdLst" && t.is(P, tag));
        if selected && (t.empty || range.replace(close).is_some()) {
            return Err(bad());
        }
        Ok(())
    })?;
    let pos = range.ok_or_else(bad)?;
    xml::splice(data, vec![(pos..pos, contents)])
}

struct Manifest {
    parts: Parts,
    taken: HashSet<String>,
    size: (u32, u32),
    highest: u32,
    existing: usize,
    layout: String,
}
impl Manifest {
    fn open(pkg: Option<&mut Package>, names: &[String]) -> Result<Self> {
        let (parts, layout, taken) = if let Some(p) = pkg {
            let mut parts = Parts::new();
            for name in [DOC, LINKS, TYPES] {
                parts.insert(name.into(), p.part(name)?);
            }
            let last = names.last().ok_or_else(bad)?;
            (parts, layout(p, last)?, p.names_lowercase())
        } else {
            (
                new_parts(),
                "../slideLayouts/slideLayout1.xml".into(),
                HashSet::new(),
            )
        };
        let mut size = DEFAULT_SIZE;
        let mut highest = 255;
        xml::visit(&parts[DOC], |parents, t, _, _| {
            let number = |key| {
                t.attr(key)?
                    .ok_or_else(bad)?
                    .parse::<u32>()
                    .map_err(|_| bad())
            };
            if t.is(P, "sldId") && parents.last().is_some_and(|p| p.is(P, "sldIdLst")) {
                highest = highest.max(number("id")?);
            }
            if t.is(P, "sldSz") {
                size = (number("cx")?, number("cy")?);
                if size.0 == 0 || size.1 == 0 {
                    return Err(bad());
                }
            }
            Ok(())
        })?;
        Ok(Self {
            parts,
            layout,
            taken,
            size,
            highest,
            existing: names.len(),
        })
    }
    fn append(mut self, body: &str, report: &mut Report) -> Result<Parts> {
        let mut ids = HashSet::new();
        xml::visit(&self.parts[LINKS], |_, t, _, _| {
            if t.is(REL, "Relationship") && !ids.insert(t.attr("Id")?.ok_or_else(bad)?) {
                return Err(bad());
            }
            Ok(())
        })?;
        let (mut list, mut links, mut types) = (String::new(), String::new(), String::new());
        let mut n = self.existing;
        let mut bytes = 0;
        for (i, content) in body
            .replace("\r\n", "\n")
            .replace('\r', "\n")
            .split('\u{c}')
            .enumerate()
        {
            if i >= 256 || self.existing >= 10_000 || self.highest >= 2_147_483_647 {
                return Err(Fault::limit(
                    "Add at most 256 slides at a time and 10000 in total.",
                ));
            }
            self.existing += 1;
            self.highest += 1;
            let (path, rel, id) = loop {
                n += 1;
                let path = format!("ppt/slides/slide{n}.xml");
                let rel = format!("ppt/slides/_rels/slide{n}.xml.rels");
                let id = format!("rIdSpanPaw{n}");
                if !self.taken.contains(&path) && !self.taken.contains(&rel) && !ids.contains(&id) {
                    break (path, rel, id);
                }
            };
            list.push_str(&format!(
                r#"<p:sldId xmlns:p="{P}" xmlns:r="{R}" id="{}" r:id="{id}"/>"#,
                self.highest
            ));
            links.push_str(&format!(r#"<Relationship xmlns="{REL}" Id="{id}" Type="{R}/slide" Target="slides/slide{n}.xml"/>"#));
            types.push_str(&kind(&path, "presentationml.slide"));
            let xml = slide_xml(content, self.size)?;
            bytes += xml.len();
            if bytes > crate::source::MAX_DOCUMENT {
                return Err(Fault::limit("Too much slide XML."));
            }
            self.parts.insert(path, xml);
            self.parts.insert(rel,format!(r#"{HEAD}<Relationships xmlns="{REL}"><Relationship Id="rId1" Type="{R}/slideLayout" Target="{}"/></Relationships>"#,self.layout).into_bytes());
        }
        for (path, tag, contents) in [
            (DOC, "sldIdLst", list),
            (LINKS, "Relationships", links),
            (TYPES, "Types", types),
        ] {
            self.parts
                .insert(path.into(), extend(&self.parts[path], tag, contents)?);
        }
        report
            .info
            .insert("slide_count".into(), self.existing.into());
        Ok(self.parts)
    }
}
pub(super) fn run(mut pkg: Option<&mut Package>, job: Job, report: &mut Report) -> Result<Parts> {
    let mut names = Vec::new();
    if let Some(p) = pkg.as_mut() {
        names = order(p)?;
        if names.iter().collect::<HashSet<_>>().len() != names.len() {
            return Err(bad());
        }
        xml::visit(&p.part(DOC)?, |_, t, _, _| {
            if t.is(P, "modifyVerifier") {
                return Err(Fault::unsupported(
                    "Cannot modify a protected presentation.",
                ));
            }
            Ok(())
        })?;
    }
    match job {
        Job::Make { body, .. } => Manifest::open(pkg, &names)?.append(body, report),
        Job::Edit(steps) => {
            let pkg = pkg.ok_or_else(bad)?;
            let mut out = Parts::new();
            for s in steps {
                s.check(names.len())?;
            }
            report.info.insert("slide_count".into(), names.len().into());
            for (i, name) in names.into_iter().enumerate() {
                if !steps.iter().any(|s| s.includes(i + 1)) {
                    continue;
                }
                let xml = pkg.part(&name)?;
                let updated = text::edit_text(&xml, Some(i + 1), steps, report)?;
                slide(&updated)?;
                if updated != xml {
                    out.insert(name, updated);
                }
            }
            Ok(out)
        }
    }
}
