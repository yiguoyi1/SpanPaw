//! ZIP file names have a separate encoding from the member payload.
//! Keep the ZIP crate's index (including its Unicode extra-field checks)
//! and override only legacy, non-ASCII names. Never use them as OS paths.
use super::{bad, missing};
use crate::{
    encoding::Encoding,
    error::{Fault, Result},
};
use std::{
    collections::{HashMap, HashSet},
    io::Cursor,
};
use zip::{HasZipMetadata, ZipArchive};

type Package<'a> = ZipArchive<Cursor<&'a [u8]>>;

#[derive(Default)]
pub(crate) struct Names {
    legacy: HashMap<usize, (String, &'static str)>,
    pub inferred: bool,
}

fn decode(raw: &[u8], enc: Encoding) -> Option<String> {
    if enc == Encoding::Utf8 {
        return std::str::from_utf8(raw).ok().map(str::to_owned);
    }
    let codec = enc.legacy()?;
    let s = codec.decode_without_bom_handling_and_without_replacement(raw)?;
    let (bytes, _, lossy) = codec.encode(&s);
    if lossy || bytes.as_ref() != raw {
        return None;
    }
    Some(s.into_owned())
}

impl Names {
    pub fn new(
        zip: &mut Package<'_>,
        hint: Option<Encoding>,
        wanted: Option<&str>,
    ) -> Result<Self> {
        if hint.is_some_and(Encoding::is_wide) {
            return Err(Fault::arg("ZIP names support utf-8, gbk, gb18030 and windows-1252. Select a member for UTF-16 content."));
        }
        let mut names = Self::default();
        for i in 0..zip.len() {
            if zip.name_for_index(i).ok_or_else(bad)?.is_ascii() {
                continue;
            }
            let f = zip.by_index_raw(i).map_err(|_| bad())?;
            let raw = f.name_raw();
            if f.get_metadata().is_utf8 {
                if f.name().as_bytes() != raw {
                    return Err(bad());
                }
                continue;
            }
            let choice = if let Some(enc) = hint {
                let text = decode(raw, enc).ok_or_else(|| {
                    Fault::data(
                    "Invalid ZIP name for this encoding. Omit --encoding to inspect inferred names."
                )
                })?;
                (text, enc.name())
            } else {
                names.inferred = true;
                let mut preferred = None;
                for enc in [
                    Encoding::Utf8,
                    Encoding::Gbk,
                    Encoding::Gb18030,
                    Encoding::Windows1252,
                ] {
                    let Some(text) = decode(raw, enc) else {
                        continue;
                    };
                    // A name picked from an explicitly decoded listing is
                    // still selectable without changing the payload codec.
                    if wanted == Some(text.as_str()) {
                        preferred = Some((text, enc.name()));
                        break;
                    }
                    if preferred.is_none() && (enc==Encoding::Utf8 ||
                        matches!(enc,Encoding::Gbk|Encoding::Gb18030) &&
                        text.chars().any(|c| matches!(c,'\u{3400}'..='\u{9fff}' | '\u{20000}'..='\u{323af}'))) {
                        preferred=Some((text,enc.name()));
                    }
                    if wanted.is_none() && preferred.is_some() {
                        break;
                    }
                }
                preferred.unwrap_or_else(|| (f.name().into(), "cp437"))
            };
            names.legacy.insert(i, choice);
        }
        // A Unicode entry and a legacy one may normalize to the same
        // spelling. Refuse to read or update either by an ambiguous name.
        let mut seen = HashSet::new();
        for (i, (name, _)) in &names.legacy {
            if !seen.insert(name) || zip.index_for_name(name).is_some_and(|other| other != *i) {
                return Err(bad());
            }
        }
        Ok(names)
    }

    pub fn name<'a>(&'a self, i: usize, original: &'a str) -> &'a str {
        self.legacy.get(&i).map_or(original, |(name, _)| name)
    }
    pub fn encoding(&self, i: usize) -> Option<&'static str> {
        self.legacy.get(&i).map(|v| v.1)
    }
    pub fn index(&self, zip: &Package<'_>, name: &str) -> Result<usize> {
        self.legacy
            .iter()
            .find_map(|(&i, (s, _))| (s == name).then_some(i))
            .or_else(|| {
                zip.index_for_name(name)
                    .filter(|i| !self.legacy.contains_key(i))
            })
            .ok_or_else(missing)
    }
}
