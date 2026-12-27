mod capabilities;
mod fields;
use crate::{
    budget::Budget,
    contract::Request,
    error::{Fault, Result},
    scope::{self, Scope},
    source::{Resource, Scan},
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{fs, path::Path};

pub struct Entry {
    pub name: String,
    pub kind: &'static str,
}

fn entry_kind(item: &fs::DirEntry) -> Result<&'static str> {
    // Use the directory enumeration's type information. In particular, keep
    // all Windows reparse points classified as links, including junctions.
    #[cfg(windows)]
    let ty = {
        let m = item.metadata()?;
        if scope::is_link(&m) {
            return Ok("link");
        }
        m.file_type()
    };
    #[cfg(not(windows))]
    let ty = item.file_type()?;
    Ok(if ty.is_symlink() {
        "link"
    } else if ty.is_file() {
        "file"
    } else if ty.is_dir() {
        "directory"
    } else {
        "other"
    })
}

pub fn directory(scope: &Scope, p: &Path, cap: Option<u64>) -> Result<(Vec<Entry>, String)> {
    let handle = scope.open_dir(p)?;
    let before = scope::version(&handle)?;
    let mut names = Vec::new();
    let mut total = 0usize;
    for item in fs::read_dir(p)? {
        let item = item?;
        let name = item
            .file_name()
            .into_string()
            .map_err(|_| Fault::unsupported("Cannot represent this directory name in UTF-8."))?;
        total += name.len();
        if names.len() >= 50_000 || total > 16 * 1024 * 1024 {
            return Err(Fault::limit(
                "Sorted listing exceeds 50000 entries or 16 MiB of names.",
            ));
        }
        if cap.is_some_and(|c| c < total as u64) {
            return Err(Fault::scan());
        }
        names.push(Entry {
            name,
            kind: entry_kind(&item)?,
        });
    }
    names.sort_unstable_by(|a, b| a.name.cmp(&b.name));
    let mut hash = Sha256::new();
    hash.update(scope::identity(&handle)?);
    for item in &names {
        hash.update(item.name.as_bytes());
        hash.update([0]);
        hash.update(item.kind);
        hash.update([0]);
    }
    if scope::version(&handle)? != before || scope::version(&scope.open_dir(p)?)? != before {
        return Err(Fault::conflict());
    }
    Ok((names, scope::tag(hash.finalize())))
}

// Batch items share one budget. Fit each schema before batch::normalize
// strips v and op, so earlier fields don't spend the margin for later files.
fn envelope(req: &Request) -> Value {
    if !req.batch_item && req.args.contains_key("compact") {
        json!({"v":1,"state":"done"})
    } else {
        json!({"v":1,"op":"inspect","state":"done","resource":req.resource()})
    }
}

pub fn inspect(req: &Request, scope: &Scope, budget: Budget) -> Result<Value> {
    let hints = req.args.contains_key("edit_hints");
    if hints && (!scope.allow_edit || !scope.surface.has(crate::contract::Op::Edit)) {
        return Err(Fault::denied());
    }
    let name = req.resource();
    if hints && name == "-" {
        return Err(Fault::arg("Edit hints require a local file."));
    }
    let mut out = envelope(req);
    let resource = Resource::resolve(scope, name)?;
    if let Some(path) = resource.directory() {
        if hints
            || req.s("member").is_some()
            || req.table_options()
            || req.s("as").is_some()
            || req.encoding.is_some()
            || req.args.contains_key("fields")
        {
            return Err(Fault::arg("A directory has only the entries view."));
        }
        let (entries, version) = directory(scope, path, None)?;
        let mut caps = vec!["list", "read", "resume"];
        if scope.can_create(path) && !path.metadata()?.permissions().readonly() {
            caps.push("create_child");
        }
        if scope.mcp && scope.relative(path)?.is_empty() {
            if let Some(dir) = scope.write_root()? {
                out["write_root"] = dir.into();
            }
        }
        out["kind"] = "directory".into();
        out["size_bytes"] = Value::Null;
        out["views"] = json!(["entries"]);
        out["capabilities"] = json!(caps);
        out["version"] = version.into();
        out["entries"] = entries.len().into();
        if req.args.contains_key("capabilities") {
            capabilities::directory(scope, &mut out);
        }
        return Ok(out);
    }
    // Known image names usually need only the first header. Keep full-size
    // scanning for text discovery and retry unusual JPEGs with long APP data.
    let small = req.s("as").is_none()
        && req.encoding.is_none()
        && !req.args.contains_key("fields")
        && Path::new(name).extension().is_some_and(|e| {
            ["jpg", "jpeg", "png", "bmp", "gif", "webp"]
                .iter()
                .any(|s| e.eq_ignore_ascii_case(s))
        });
    let capacity = if small { 4096 } else { crate::source::BLOCK };
    let mut input =
        resource.buffered(Scan::new(req.num("max_scan_bytes")), req.encoding, capacity)?;
    if hints && req.member().is_some() {
        out["archive_version"] = json!(input.version);
    }
    let resolved = if req.s("sheet").is_some() {
        crate::archive::select_document(req, &mut input, None)?
    } else {
        None
    };
    if resolved.is_none() {
        crate::archive::select(req, &mut input)?;
    }
    let req = resolved.as_ref().unwrap_or(req);
    req.describe_member(&mut out);
    let name = req.logical_name();
    let kind = input.format(name, req)?;
    if req.args.contains_key("fields") {
        let workbook = req.zip_workbook
            || (crate::office::format(name) == Some("xlsx") && req.s("as").is_none());
        if req.s("sheet").is_some() && !workbook {
            return Err(Fault::arg("Use sheet with XLSX."));
        }
        if workbook && (req.table_options() || req.encoding.is_some()) {
            return Err(Fault::arg("Omit encoding and CSV options for XLSX."));
        }
        let out = fields::discover(
            scope,
            req,
            &mut input,
            if workbook { "xlsx" } else { kind },
            budget,
        )?;
        input.verify(scope)?;
        return Ok(out);
    }
    out["kind"] = if input.is_pipe() { "stdin" } else { "file" }.into();
    out["format"] = kind.into();
    if let Some(dialect) = crate::delimited::Dialect::for_format(kind, req) {
        dialect.describe(&mut out);
    }
    let mut views = vec!["bytes"];
    if kind != "binary" {
        if !input.is_pipe() {
            out["encoding"] = input.encoding()?.name().into();
        } else if let Some(enc) = req.encoding {
            out["encoding"] = enc.name().into();
        }
        views.push("lines");
    }
    if matches!(kind, "csv" | "tsv" | "jsonl") {
        views.push("records");
    }
    if kind == "json" {
        views.push("node");
    }
    if kind == "binary" && !input.is_pipe() && req.s("as").is_none() {
        let sample = input.fill()?;
        if sample.starts_with(b"%PDF-") {
            out["format"] = "pdf".into();
            views.push("pages");
        } else if sample.starts_with(b"PK\x03\x04") && crate::document::is_docx(name) {
            out["format"] = "docx".into();
            views.push("paragraphs");
        } else if sample.starts_with(b"PK\x03\x04") && crate::office::format(name).is_some() {
            let kind = crate::office::format(name).unwrap();
            out["format"] = kind.into();
            if kind == "xlsx" {
                views.extend(["sheets", "cells", "records"]);
            } else {
                views.push("slides");
            }
        } else if req.member().is_none() && crate::archive::looks_like_zip(name, sample) {
            out["format"] = "zip".into();
            views.push("entries");
        } else if req.member().is_none()
            && sample.starts_with(&[0x1f, 0x8b])
            && crate::archive::gzip_name(name).is_some()
        {
            out["format"] = "gzip".into();
            out["member"] = json!(crate::archive::gzip_name(name));
        } else if crate::image::describe(sample, &mut out)
            || sample.starts_with(&[0xff, 0xd8, 0xff])
                && sample.len() == capacity
                && crate::image::long_jpeg(&mut input, &mut out)?
        {
            views.push("image");
        }
    }
    out["views"] = json!(views);
    out["capabilities"] = if input.is_pipe() {
        json!(["read"])
    } else {
        json!(["read", "seek", "resume"])
    };
    out["version"] = json!(input.version);
    out["size_bytes"] = json!(input.len);
    if req.args.contains_key("capabilities") {
        capabilities::file(req, scope, &input, &mut out);
    }
    if hints {
        let selectors =
            capabilities::edit_selectors(req, out["format"].as_str().unwrap_or("binary"));
        out["edit_hint"] = if req.args.contains_key("bom_as_data") {
            json!({"next":"Editing cannot apply bom_as_data. Keep this setting when reading the first field."})
        } else if selectors.is_empty() {
            json!({"next":"No format-specific edit template for this file type and name. Keep the original unchanged."})
        } else if input.in_write_root(scope) {
            edit_hint(req, &out, selectors)
        } else {
            json!({"next":"Preview an edited copy with output under write_root. Leave the original unchanged.",
            "write_root": scope.write_root()?})
        };
    }
    input.verify(scope)?;
    Ok(out)
}

// A template, not a claim that a protected file, font or range is editable.
// The caller chooses the target and values. Never supply a commit token.
fn edit_hint(req: &Request, info: &Value, selectors: &[&str]) -> Value {
    let (mut example,note)=match info["format"].as_str().unwrap_or("") {
        "docx"=>(json!({"paragraphs":"1","text":"<text>"}),"One body paragraph. For a literal use old/new. Tables count by paragraph."),
        "pptx"=>(json!({"slides":"1","old":"<source>","new":"<text>"}),"Literal slide text. Check the rendered layout."),
        "pdf"=>(json!({"pages":"1","old":"<source>","new":"<text>"}),"Text layer only. Keep it short and verify the rendered page. Not for redaction."),
        "xlsx"=>(json!({"cells":"A1","text":"<text>"}),"First visible sheet unless sheet is set. Use json for a scalar or matrix, delete to clear."),
        "png"|"jpeg"|"gif"|"bmp"|"webp"=>(json!({"json":r#"{"crop":[0,0,1,1]}"#}),"Oriented pixels [x,y,w,h]. Still images only. Re-encoding drops metadata."),
        "zip"=>return json!({"next":"List entries, then inspect the same resource with member and edit_hints."}),
        "gzip"=>return json!({"next":"Inspect the uncompressed data with member and edit_hints.","member":info["member"]}),
        "binary"=>return json!({"next":"Check exact byte offsets with read. Use bytes plus base64 only for an intentional raw edit."}),
        "json"=>(json!({"path":"/<key>","json":"42"}),"Replace an existing JSON Pointer. Send the value as JSON source."),
        _=>(json!({"old":"<source>","new":"<text>"}),"One match by default. Limit old/new or replace to lines. Preview all_matches only for intentional replace-all.")
    };
    example["resource"] = req.resource().into();
    if selectors.contains(&"as") {
        example["as"] = info["format"].clone();
    }
    if let Some(enc) = req.encoding.filter(|_| info.get("encoding").is_some()) {
        example["encoding"] = enc.name().into();
    }
    if let Some(member) = req.member() {
        example["member"] = member.into();
    }
    example["dry_run"] = true.into();
    example["if_version"] = info["version"].clone();
    json!({"preview":example,"note":note,"apply":"After approval swap dry_run for if_plan. Keep paths fixed. Add verify for a full readback."})
}
