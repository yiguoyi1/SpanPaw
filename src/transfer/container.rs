//! Keep members in memory. The guarded destination is always the outer file.
//! No member name is interpreted as a local filesystem path.
use super::{publish::Destination, structured};
use crate::{
    archive,
    budget::Budget,
    contract::{Op, Request},
    error::{Fault, Result},
    scope::Scope,
    source::MAX_DOCUMENT,
};
use serde_json::{json, Value};
use std::{
    collections::HashSet,
    io::{Cursor, Write},
    path::Path,
};
use zip::{write::SimpleFileOptions, CompressionMethod, ZipWriter};

fn invalid() -> Fault {
    Fault::arg(
        "Select a safe member name within a .zip file or use the logical name of a .gz file.",
    )
}
fn bad() -> Fault {
    Fault::data("Invalid or ambiguous ZIP archive.")
}
fn zip(name: &str) -> bool {
    Path::new(name)
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("zip"))
}
fn raw_edit(req: &Request) -> bool {
    req.s("bytes").is_some()
        || req
            .args
            .get("edits")
            .and_then(Value::as_array)
            .is_some_and(|steps| steps.iter().any(|s| s.get("bytes").is_some()))
}
pub(super) fn selected(req: &Request) -> Result<Option<&str>> {
    let path = req.resource();
    let gzip = archive::gzip_name(path);
    let explicit = req.s("member");
    let verbatim = if req.op == Op::Edit {
        raw_edit(req)
    } else {
        req.s("text").is_none()
            && req.s("json").is_none()
            && req.s("as").is_none()
            && req.s("mode") != Some("append")
    };
    if explicit.is_none() && verbatim {
        return Ok(None);
    }
    if let Some(name) = gzip {
        if explicit.is_some_and(|s| s != name)
            || req
                .s("output")
                .is_some_and(|s| archive::gzip_name(s).is_none())
        {
            return Err(invalid());
        }
        return Ok(Some(name));
    }
    if zip(path) {
        if req.s("output").is_some_and(|s| !zip(s)) {
            return Err(invalid());
        }
        return explicit.map(Some).ok_or_else(invalid);
    }
    if explicit.is_some() {
        return Err(invalid());
    }
    Ok(None)
}
fn inner(req: &Request, name: &str) -> Request {
    let mut r = req.clone();
    r.args.remove("member");
    r.args.remove("output");
    r.args.insert("resource".into(), name.into());
    r
}

fn zip_data(src: Option<&[u8]>, name: &str, content: &[u8], replace: bool) -> Result<Vec<u8>> {
    let mut out = ZipWriter::new(Cursor::new(Vec::new()));
    let default = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .last_modified_time(zip::DateTime::default());
    let mut found = false;
    let mut previous = src.map(archive::open_zip).transpose()?;
    if let Some(zip) = &mut previous {
        if !replace && zip.len() >= 32768 {
            return Err(Fault::limit("ZIP entry count exceeds 32768."));
        }
        let names = archive::Names::new(zip, None, Some(name))?;
        let mut seen = HashSet::new();
        let wanted = name.to_lowercase();
        out.set_raw_comment(zip.comment().into());
        for i in 0..zip.len() {
            let f = zip.by_index_raw(i).map_err(|_| bad())?;
            let decoded = names.name(i, f.name());
            let entry = decoded.trim_end_matches('/');
            let key = entry.to_lowercase();
            if !archive::safe_name(entry)
                || f.is_symlink()
                || f.encrypted()
                || !seen.insert(key.clone())
                || key.starts_with("_xmlsignatures/")
                || key.starts_with("meta-inf/")
                    && (key.ends_with(".sf") || key.ends_with(".rsa") || key.ends_with(".dsa"))
            {
                return Err(Fault::unsupported(
                    "Cannot modify signed, ambiguous, encrypted or unsafe ZIP archives.",
                ));
            }
            if key == wanted {
                if !replace {
                    return Err(Fault::new(
                        "ALREADY_EXISTS",
                        "ZIP member already exists.",
                        4,
                    ));
                }
                if decoded != name
                    || !f.is_file()
                    || !matches!(
                        f.compression(),
                        CompressionMethod::Deflated | CompressionMethod::Stored
                    )
                {
                    return Err(invalid());
                }
                out.start_file(name, archive::replacement_options(&f))
                    .map_err(|_| bad())?;
                out.write_all(content)?;
                found = true;
            } else {
                if key
                    .strip_prefix(&wanted)
                    .is_some_and(|s| s.starts_with('/'))
                    || f.is_file()
                        && wanted
                            .strip_prefix(&key)
                            .is_some_and(|s| s.starts_with('/'))
                {
                    return Err(invalid());
                }
                if names.encoding(i).is_some() {
                    let dest = decoded.to_owned();
                    out.raw_copy_file_rename(f, dest).map_err(|_| bad())?;
                } else {
                    out.raw_copy_file(f).map_err(|_| bad())?;
                }
            }
        }
    }
    if replace && !found {
        return Err(Fault::new("NOT_FOUND", "No such ZIP member.", 3));
    }
    if !found {
        out.start_file(name, default).map_err(|_| bad())?;
        out.write_all(content)?;
    }
    // repack reopens the result once to validate both the directory and content.
    archive::finish_zip(out, previous)
}

fn repack(
    req: &Request,
    old: Option<&[u8]>,
    name: &str,
    content: &[u8],
    replace: bool,
    receipt: &mut Value,
) -> Result<Vec<u8>> {
    if content.len() > MAX_DOCUMENT {
        return Err(Fault::limit("Unpacked member exceeds 32 MiB."));
    }
    let data = if zip(req.resource()) {
        zip_data(old, name, content, replace)?
    } else {
        let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        enc.write_all(content)?;
        enc.finish()?
    };
    if data.len() > MAX_DOCUMENT {
        return Err(Fault::limit("Resulting archive exceeds 32 MiB."));
    }
    if !archive::matches_member(req.resource(), &data, name, content)? {
        return Err(bad());
    }
    receipt["member_bytes"] = content.len().into();
    Ok(data)
}
fn describe(req: &Request, name: &str, receipt: &mut Value) {
    receipt["resource"] = req.resource().into();
    receipt["member"] = name.into();
    // Keep the reviewed selector. Gzip derives its logical name from the
    // path, so reopening a renamed copy may need a different member.
    if let Some(output) = req
        .s("output")
        .and_then(archive::gzip_name)
        .filter(|&s| s != name)
    {
        receipt["output_member"] = output.into();
    }
    receipt["archive"] = if zip(req.resource()) { "zip" } else { "gzip" }.into();
    receipt["offset_basis"] = "member".into();
}

pub(super) fn edit(req: &Request, scope: &Scope, budget: Budget, name: &str) -> Result<Value> {
    let (mut dst, outer, original) = Destination::open_member(req, scope, name)?;
    let inner = inner(req, name);
    let original_len = original.len();
    let typed = if structured::is_picture(&inner) {
        Some(structured::picture_data(&inner, Some(&original))?)
    } else if let Some(fmt) = structured::edit_format(&inner)? {
        Some(structured::edit_data(&inner, scope, fmt, &original)?)
    } else {
        None
    };
    let (content, mut receipt) = if let Some((bytes, receipt)) = typed {
        let changed = bytes != original;
        drop(original);
        (changed.then_some(bytes), receipt)
    } else {
        let (file, _) = dst.original()?;
        super::edit::member(&inner, scope, req.resource(), file, original)?
    };
    describe(req, name, &mut receipt);
    let data = if let Some(bytes) = content {
        repack(req, Some(&outer), name, &bytes, true, &mut receipt)?
    } else {
        receipt["member_bytes"] = original_len.into();
        outer
    };
    let mut stage = dst.result(Some(data.len() as u64))?;
    stage.write_all(&data)?;
    dst.finish(stage, receipt, budget, || Ok(()))
}

pub(super) fn write(req: &Request, scope: &Scope, budget: Budget, name: &str) -> Result<Value> {
    let mode = req.s("mode").unwrap_or("create");
    if !matches!(mode, "create" | "append" | "replace")
        || req.s("kind").is_some_and(|s| s != "file")
        || req.args.keys().any(|k| {
            !structured::COMMON.contains(&k.as_str())
                && !matches!(
                    k.as_str(),
                    "kind"
                        | "member"
                        | "text"
                        | "json"
                        | "sheet"
                        | "base64"
                        | "from"
                        | "if_source_version"
                        | "mode"
                        | "strategy"
                )
        })
        || ["text", "json", "from", "base64"]
            .iter()
            .filter(|k| req.s(k).is_some())
            .count()
            != 1
        || req.s("if_source_version").is_some() && req.s("from").is_none()
    {
        return Err(Fault::arg(
            "Write one ZIP/gzip member with text, base64, from or structured JSON.",
        ));
    }
    let append = mode == "append" && !zip(req.resource());
    let (dst, outer, old) = if append || mode == "replace" {
        let (dst, outer, member) = Destination::open_member(req, scope, name)?;
        (dst, Some(outer), append.then_some(member))
    } else {
        let mut dst = Destination::open(req, scope, mode != "create")?;
        let outer = if mode == "create" {
            None
        } else {
            Some(structured::original(&mut dst, req)?)
        };
        (dst, outer, None)
    };
    let mut inner = inner(req, name);
    inner.args.insert(
        "mode".into(),
        if append { "append" } else { "create" }.into(),
    );
    let (src, input) = structured::input(&inner, scope)?;
    let mut receipt = json!({"v":1,"op":"write","mode":mode,"committed":true,"input_bytes":input.len(),"state":"done","source":src.describe(&inner)});
    let content = if structured::is_picture(&inner) {
        let (data, info) = structured::picture_data(&inner, None)?;
        for k in [
            "width",
            "height",
            "format",
            "lossy",
            "metadata_copied",
            "reencoded",
            "quality",
        ] {
            if let Some(v) = info.get(k) {
                receipt[k] = v.clone();
            }
        }
        data
    } else if let Some(fmt) = structured::write_format(&inner)? {
        if req.s("base64").is_some() || req.s("as").is_some_and(|s| s != fmt.name()) {
            return Err(invalid());
        }
        let (data, report) = structured::make_data(&inner, fmt, old.as_deref(), &input)?;
        receipt["format"] = fmt.name().into();
        report.finish(&mut receipt);
        data
    } else {
        if req.s("as").is_some() || crate::image::change::supported(name) && req.s("text").is_some()
        {
            return Err(invalid());
        }
        if old.as_ref().is_none_or(Vec::is_empty)
            && req.s("text").is_some_and(|s| s.starts_with('\u{feff}'))
        {
            receipt["bom_as_data"] = true.into();
        }
        if let Some(mut existing) = old {
            if existing.len() + input.len() > MAX_DOCUMENT {
                return Err(Fault::limit("Appended member exceeds 32 MiB."));
            }
            if req.s("text").is_some() && std::str::from_utf8(&existing).is_err() {
                return Err(Fault::arg("Use UTF-8 for gzip text append."));
            }
            existing.extend(input);
            existing
        } else {
            input
        }
    };
    describe(req, name, &mut receipt);
    let data = repack(
        req,
        outer.as_deref(),
        name,
        &content,
        mode == "replace",
        &mut receipt,
    )?;
    let mut stage = dst.result(Some(data.len() as u64))?;
    stage.write_all(&data)?;
    dst.finish(stage, receipt, budget, || src.verify(scope))
}
