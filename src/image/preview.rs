//! Decode only on explicit preview or OCR. Both use oriented pixels without
//! carrying over EXIF data. Cap decoded dimensions before allocating pixels.
use crate::{
    budget::{Budget, Payload},
    error::{Fault, Result},
};
use ::image::{
    codecs::{jpeg::JpegEncoder, png::PngEncoder},
    DynamicImage, ImageDecoder, ImageEncoder, ImageReader, Limits,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::Value;
use std::io::Cursor;

#[cfg(windows)]
mod windows_jpeg;

const MAX_ALLOC: u64 = 256 * 1024 * 1024;

pub(crate) fn decode(bytes: &[u8]) -> Result<DynamicImage> {
    decode_for(bytes, None).map(|(image, _)| image)
}

/// The boolean indicates a target-sized decode. If it exceeds the response
/// budget the retry must resample the original, not this smaller image.
fn decode_for(bytes: &[u8], _edge: Option<u32>) -> Result<(DynamicImage, bool)> {
    let bad = |_| Fault::data("Cannot decode image pixels.");
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| Fault::data("Unknown image header."))?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(65535);
    limits.max_image_height = Some(65535);
    limits.max_alloc = Some(MAX_ALLOC);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(bad)?;
    let (w, h) = decoder.dimensions();
    if w == 0
        || h == 0
        || u64::from(w) * u64::from(h) > 64_000_000
        || decoder.total_bytes() > MAX_ALLOC
    {
        return Err(Fault::limit(
            "Decoded image exceeds the pixel or memory limit.",
        ));
    }
    let orientation = decoder.orientation().map_err(bad)?;
    #[cfg(windows)]
    if let Some(edge) = _edge {
        if let Ok(Some(mut preview)) = windows_jpeg::scaled(bytes, w, h, edge) {
            preview.apply_orientation(orientation);
            return Ok((preview, true));
        }
    }
    let mut image = DynamicImage::from_decoder(decoder).map_err(bad)?;
    image.apply_orientation(orientation);
    Ok((image, false))
}

fn encode(image: &DynamicImage, jpeg: bool) -> Result<Vec<u8>> {
    let mut encoded = Vec::new();
    if jpeg {
        let mut encoder = JpegEncoder::new_with_quality(&mut encoded, 85);
        match image {
            DynamicImage::ImageRgb8(pixels) => encoder.encode_image(pixels),
            DynamicImage::ImageLuma8(pixels) => encoder.encode_image(pixels),
            _ => encoder.encode_image(&image.to_rgb8()),
        }
    } else {
        let encoder = PngEncoder::new(&mut encoded);
        match image.color() {
            ::image::ColorType::Rgba8
            | ::image::ColorType::Rgb8
            | ::image::ColorType::L8
            | ::image::ColorType::La8 => encoder.write_image(
                image.as_bytes(),
                image.width(),
                image.height(),
                image.color().into(),
            ),
            _ if image.color().has_alpha() => encoder.write_image(
                &image.to_rgba8(),
                image.width(),
                image.height(),
                ::image::ExtendedColorType::Rgba8,
            ),
            _ => encoder.write_image(
                &image.to_rgb8(),
                image.width(),
                image.height(),
                ::image::ExtendedColorType::Rgb8,
            ),
        }
    }
    .map_err(|_| Fault::data("Could not encode the image preview."))?;
    Ok(encoded)
}

struct Cached {
    key: String,
    reply: Payload,
}

impl crate::extraction::Retained for Cached {
    fn retained(&self) -> usize {
        self.key.capacity() + self.reply.as_json().len() + 256
    }
}

/// Retain a small and a large preview when a client alternates zoom levels.
/// Both count against the same per-session limit as document extractions.
#[derive(Default)]
struct Previews(Vec<Cached>);

impl crate::extraction::Retained for Previews {
    fn retained(&self) -> usize {
        self.0.iter().map(Cached::retained).sum()
    }
}

/// The source bytes have already passed a new rooted open and scan cap.
/// Include the complete metadata, edge and both output limits: a smaller
/// preview for one client must not reduce the next caller's resolution.
fn render_once(
    cache: &crate::extraction::Cache,
    data: &[u8],
    edge: u32,
    out: Value,
    budget: Budget,
    render: impl FnOnce(&[u8], u32, Value, Budget) -> Result<Payload>,
) -> Result<Payload> {
    use crate::extraction::{Retained, MAX_PARSED};
    cache.with::<Previews, _>(data, |slot| {
        let Some(slot) = slot else {
            return render(data, edge, out, budget);
        };
        let key = serde_json::json!([edge, budget.bytes, budget.token_limit(), &out]).to_string();
        if let Some(i) = slot.0.iter().position(|c| c.key == key) {
            let hit = slot.0.remove(i);
            let reply = hit.reply.clone();
            slot.0.push(hit);
            return Ok(reply);
        }
        let reply = render(data, edge, out, budget)?;
        let charge = key.capacity() + reply.as_json().len() + 256;
        if charge <= MAX_PARSED {
            while slot.0.len() >= 2 || slot.retained() + charge > MAX_PARSED {
                slot.0.remove(0);
            }
            slot.0.push(Cached {
                key,
                reply: reply.clone(),
            });
        }
        Ok(reply)
    })
}
pub fn build(
    cache: &crate::extraction::Cache,
    data: &[u8],
    edge: u32,
    out: Value,
    budget: Budget,
) -> Result<Payload> {
    render_once(cache, data, edge, out, budget, render)
}
fn render(data: &[u8], edge: u32, mut out: Value, budget: Budget) -> Result<Payload> {
    let (mut source, mut reduced) = decode_for(data, Some(edge))?;
    let jpeg = out["format"] == "jpeg";
    out["source_format"] = out["format"].take();
    out["source_width"] = out["width"].take();
    out["source_height"] = out["height"].take();
    out["preview"] = true.into();
    out["format"] = if jpeg { "jpeg" } else { "png" }.into();
    out["mime_type"] = if jpeg { "image/jpeg" } else { "image/png" }.into();
    let longest = source.width().max(source.height());
    let mut side = edge.min(longest);
    let floor = side.min(64);
    loop {
        let scaled;
        let image = if side == source.width().max(source.height()) {
            &source
        } else {
            scaled = source.thumbnail(side, side);
            &scaled
        };
        let encoded = encode(image, jpeg)?;
        out["width"] = image.width().into();
        out["height"] = image.height().into();
        out["image_bytes"] = encoded.len().into();
        if encoded.len() <= budget.base64_input_limit() {
            out["data_b64"] = STANDARD.encode(&encoded).into();
            match budget.try_pack(out) {
                Ok(payload) => return Ok(payload),
                Err(mut value) => {
                    value.as_object_mut().unwrap().remove("data_b64");
                    out = value;
                }
            }
        }
        if side == floor {
            return Err(Fault::budget());
        }
        if reduced {
            source = decode(data)?;
            reduced = false;
        }
        // Each try encodes a complete image. Re-sample the original, never
        // an already compressed preview. Do not silently reduce below 64 px.
        // Token-limited Base64 is usually much denser than the theoretical
        // longest token. Estimate only the next resize, then enforce both
        // hard limits on the actual complete image as above.
        let mut target = budget.base64_input_limit() as f64;
        if let Some(tokens) = budget.token_limit() {
            target = target.min(tokens as f64 * 1.25);
        }
        let scale = (target / encoded.len().max(1) as f64).sqrt().min(0.8);
        side = ((f64::from(side) * scale * 0.9) as u32).clamp(floor, side - 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extraction::Cache;
    use serde_json::json;
    use std::cell::Cell;

    #[test]
    fn memo_reuses_only_the_same_pixels_envelope_and_budgets() {
        let cache = Cache::new(true);
        let n = Cell::new(0);
        let render =
            |data: &[u8], edge: u32, metadata: Value, bytes: usize, tokens: Option<u64>| {
                let budget = Budget { bytes, tokens };
                let result = render_once(&cache, data, edge, metadata, budget, |_, _, _, b| {
                    n.set(n.get() + 1);
                    b.pack(json!({"v":1,"state":"done","n":n.get()}))
                })
                .unwrap();
                serde_json::from_str::<Value>(result.as_json()).unwrap()["n"]
                    .as_u64()
                    .unwrap()
            };
        let head = json!({"resource":"image.jpg","version":"same"});
        assert_eq!(render(b"img", 160, head.clone(), 1024, None), 1);
        assert_eq!(render(b"img", 160, head.clone(), 1024, None), 1);
        assert_eq!(render(b"img", 320, head.clone(), 1024, None), 2);
        assert_eq!(render(b"img", 160, head.clone(), 1024, None), 1);
        assert_eq!(render(b"img", 320, head.clone(), 1024, None), 2);
        assert_eq!(render(b"img", 320, head.clone(), 512, None), 3);
        assert_eq!(render(b"img", 320, head.clone(), 512, Some(90)), 4);
        assert_eq!(render(b"new", 320, head, 512, Some(90)), 5);
        assert_eq!(render(b"new", 320, json!({}), 512, Some(90)), 6);
    }
}
