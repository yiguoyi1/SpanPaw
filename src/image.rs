//! Header inspection has no image payload. Only an explicit image view
//! delivers the original image bytes, including any embedded metadata.
pub(crate) mod change;
mod preview;
pub(crate) use preview::decode;

use crate::{
    budget::{Budget, Payload},
    contract::{Op, Request},
    error::{Fault, Result},
    source::Input,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use imagesize::ImageType;
use serde_json::{json, Value};

pub fn describe(bytes: &[u8], out: &mut Value) -> bool {
    let format = match imagesize::image_type(bytes) {
        Ok(ImageType::Jpeg) => "jpeg",
        Ok(ImageType::Png) => "png",
        Ok(ImageType::Gif) => "gif",
        Ok(ImageType::Webp) => "webp",
        Ok(ImageType::Bmp) => "bmp",
        _ => return false,
    };
    let Ok(size) = imagesize::blob_size(bytes) else {
        return false;
    };
    if size.width == 0 || size.height == 0 {
        return false;
    }
    out["format"] = format.into();
    out["mime_type"] = format!("image/{format}").into();
    out["width"] = size.width.into();
    out["height"] = size.height.into();
    true
}

/// The normal header sample can end inside an EXIF/ICC/APP segment. Skip
/// payloads by their length instead of reading every metadata byte. Input
/// still charges all fetched blocks to max_scan_bytes, including readahead.
pub(super) fn long_jpeg(input: &mut Input, out: &mut Value) -> Result<bool> {
    let end = input
        .len
        .unwrap_or(0)
        .min(crate::source::MAX_DOCUMENT as u64);
    let mut at = 2u64;
    // Bound work even when an input contains many zero-payload segments.
    for _ in 0..1024 {
        if at + 4 > end {
            return Ok(false);
        }
        input.seek(at)?;
        let header = input.bytes(4, true)?;
        let [0xff, tag, hi, lo] = header[..] else {
            return Ok(false);
        };
        if tag == 0xff {
            at += 1;
            continue;
        }
        let length = u16::from_be_bytes([hi, lo]) as u64;
        at += length + 2;
        if length < 2 || at > end {
            return Ok(false);
        }
        match tag {
            0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf => {
                if length < 11 {
                    return Ok(false);
                }
                let fields = input.bytes(6, true)?;
                let [_, h1, h2, w1, w2, channels] = fields[..] else {
                    return Ok(false);
                };
                let width = u16::from_be_bytes([w1, w2]);
                let height = u16::from_be_bytes([h1, h2]);
                if width == 0
                    || height == 0
                    || channels == 0
                    || length != 8 + 3 * u64::from(channels)
                {
                    return Ok(false);
                }
                out["format"] = "jpeg".into();
                out["mime_type"] = "image/jpeg".into();
                out["width"] = width.into();
                out["height"] = height.into();
                return Ok(true);
            }
            // No length field, end of image, or already in scan data.
            0x00 | 0x01 | 0xd0..=0xda => return Ok(false),
            _ => {}
        }
    }
    Ok(false)
}

pub fn read(
    cache: &crate::extraction::Cache,
    req: &Request,
    input: &mut Input,
    budget: Budget,
) -> Result<Payload> {
    if req.op != Op::Read
        || req.s("as").is_some()
        || req.encoding.is_some()
        || req.offsets()
        || req.s("cursor").is_some()
        || req.s("save_next").is_some()
        || req.num("limit").is_some()
    {
        return Err(Fault::arg(
            "Use read --view image without selectors, encoding or paging options.",
        ));
    }
    let len = input
        .len
        .ok_or_else(|| Fault::unsupported("The image view needs a local file."))?;
    if req.num("max_scan_bytes").is_some_and(|n| n < len) {
        return Err(Fault::scan());
    }
    let edge = req.num("max_edge");
    if edge.is_some() && len > crate::source::MAX_DOCUMENT as u64 {
        return Err(Fault::limit(
            "Image input exceeds 32 MiB. Use inspect or bytes.",
        ));
    }
    if edge.is_none() && len > budget.base64_input_limit() as u64 {
        return Err(Fault::budget());
    }
    let bytes = input.bytes(len as usize, true)?;
    let mut out =
        json!({"v":1,"state":"done","next":null,"version":input.version,"size_bytes":len});
    req.describe_member(&mut out);
    if !req.args.contains_key("compact") {
        out["op"] = "read".into();
        out["view"] = "image".into();
        out["resource"] = req.resource().into();
    }
    if !describe(&bytes, &mut out) {
        return Err(Fault::unsupported(
            "Expected a JPEG, PNG, GIF, WebP or BMP header. Use bytes for other data.",
        ));
    }
    let pixels = out["width"]
        .as_u64()
        .unwrap()
        .saturating_mul(out["height"].as_u64().unwrap());
    if pixels > 64_000_000 {
        return Err(Fault::limit(
            "Image exceeds 64 megapixels. Use inspect or bytes.",
        ));
    }
    if let Some(edge) = edge {
        return preview::build(cache, &bytes, edge as u32, out, budget);
    }
    out["data_b64"] = STANDARD.encode(bytes).into();
    budget.pack(out)
}

/// Charge the CLI representation before framing the same bytes as one MCP
/// image. Never include the Base64 in a second block or in model-facing text.
pub fn mcp_result(payload: Payload, structured_only: bool) -> Value {
    let mut meta: Value = serde_json::from_str(payload.as_json()).expect("serialized image");
    let data = meta
        .as_object_mut()
        .unwrap()
        .remove("data_b64")
        .expect("image bytes");
    let mut blocks = Vec::new();
    if !structured_only {
        blocks.push(json!({"type":"text","text":meta.to_string()}));
    }
    let mut image = json!({"type":"image","mimeType":meta["mime_type"]});
    image["data"] = data;
    blocks.push(image);
    let mut result = json!({"isError":false,"structuredContent":meta});
    result["content"] = blocks.into();
    result
}

#[cfg(test)]
mod header_tests {
    use super::*;
    use crate::{
        scope::Scope,
        source::{Resource, Scan},
    };

    #[test]
    fn jpeg_metadata_seeks_respect_the_input_read_budget() {
        let dir = tempfile::tempdir().unwrap();
        let mut content = vec![0xff, 0xd8, 0xff, 0xe1, 0xea, 0x62];
        content.resize(60_006, 0);
        content.extend([
            0xff, 0xc0, 0, 11, 8, 0, 20, 0, 30, 1, 1, 0x11, 0, 0xff, 0xd9,
        ]);
        std::fs::write(dir.path().join("meta.jpg"), content).unwrap();
        let scope = Scope::open(dir.path(), true, None).unwrap();
        let inspect = |limit| {
            let mut input = Resource::resolve(&scope, "meta.jpg")?.buffered(
                Scan::new(Some(limit)),
                None,
                4096,
            )?;
            input.fill()?;
            long_jpeg(&mut input, &mut json!({}))
        };
        assert!(inspect(4096).is_err());
        assert!(inspect(8192).unwrap());
    }
}
