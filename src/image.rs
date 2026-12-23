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
