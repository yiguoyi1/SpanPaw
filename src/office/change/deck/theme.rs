//! Minimal blank slide master, layout and theme for newly created files.
use super::{
    xml::{A, HEAD, R, REL},
    Parts, NS, ROOT,
};

fn theme() -> String {
    let mut scheme = String::new();
    for (name, color) in [
        ("dk1", "19253B"),
        ("lt1", "FFFFFF"),
        ("dk2", "263550"),
        ("lt2", "F4F5FA"),
        ("accent1", "3854A4"),
        ("accent2", "8B4663"),
        ("accent3", "B47B36"),
        ("accent4", "637F4C"),
        ("accent5", "327F94"),
        ("accent6", "9268AC"),
        ("hlink", "264EAC"),
        ("folHlink", "743D83"),
    ] {
        scheme.push_str(&format!(
            r#"<a:{name}><a:srgbClr val="{color}"/></a:{name}>"#
        ));
    }
    let font = r#"<a:latin typeface="Calibri"/><a:ea typeface=""/><a:cs typeface=""/>"#;
    let fill = r#"<a:solidFill><a:schemeClr val="phClr"/></a:solidFill>"#.repeat(3);
    let line=r#"<a:ln w="12700"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:prstDash val="solid"/></a:ln>"#.repeat(3);
    let effect = "<a:effectStyle><a:effectLst/></a:effectStyle>".repeat(3);
    format!(
        r#"{HEAD}<a:theme xmlns:a="{A}" name="Paper"><a:themeElements><a:clrScheme name="Paper">{scheme}</a:clrScheme><a:fontScheme name="Text"><a:majorFont>{font}</a:majorFont><a:minorFont>{font}</a:minorFont></a:fontScheme><a:fmtScheme name="Plain"><a:fillStyleLst>{fill}</a:fillStyleLst><a:lnStyleLst>{line}</a:lnStyleLst><a:effectStyleLst>{effect}</a:effectStyleLst><a:bgFillStyleLst>{fill}</a:bgFillStyleLst></a:fmtScheme></a:themeElements></a:theme>"#
    )
}

pub(super) fn add(parts: &mut Parts) {
    let nodes = format!("<p:spTree>{ROOT}</p:spTree>");
    parts.insert("ppt/slideMasters/slideMaster1.xml".into(),format!(r#"{HEAD}<p:sldMaster {NS}><p:cSld>{nodes}</p:cSld><p:clrMap accent1="accent1" accent2="accent2" accent3="accent3" accent4="accent4" accent5="accent5" accent6="accent6" bg1="lt1" bg2="lt2" folHlink="folHlink" hlink="hlink" tx1="dk1" tx2="dk2"/><p:sldLayoutIdLst><p:sldLayoutId id="2147483649" r:id="rId1"/></p:sldLayoutIdLst><p:txStyles><p:titleStyle/><p:bodyStyle/><p:otherStyle/></p:txStyles></p:sldMaster>"#).into_bytes());
    parts.insert("ppt/slideMasters/_rels/slideMaster1.xml.rels".into(),format!(r#"{HEAD}<Relationships xmlns="{REL}"><Relationship Id="rId1" Type="{R}/slideLayout" Target="../slideLayouts/slideLayout1.xml"/><Relationship Id="rId2" Type="{R}/theme" Target="../theme/theme1.xml"/></Relationships>"#).into_bytes());
    parts.insert("ppt/slideLayouts/slideLayout1.xml".into(),format!(r#"{HEAD}<p:sldLayout {NS} type="blank" preserve="1"><p:cSld name="Blank">{nodes}</p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sldLayout>"#).into_bytes());
    parts.insert("ppt/slideLayouts/_rels/slideLayout1.xml.rels".into(),format!(r#"{HEAD}<Relationships xmlns="{REL}"><Relationship Id="rId1" Type="{R}/slideMaster" Target="../slideMasters/slideMaster1.xml"/></Relationships>"#).into_bytes());
    parts.insert("ppt/theme/theme1.xml".into(), theme().into_bytes());
}
