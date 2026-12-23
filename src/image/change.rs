//! Explicit, bounded pixel operations for still images. This path never
//! copies EXIF, text chunks, thumbnails or other embedded metadata.
use crate::{
    contract::{Op, Request},
    error::{Fault, Result},
    source::MAX_DOCUMENT,
};
use ::image::{
    codecs::{gif::GifDecoder, jpeg::JpegEncoder, png::PngDecoder, webp::WebPDecoder},
    imageops::FilterType,
    AnimationDecoder, DynamicImage, GenericImageView, ImageEncoder, ImageFormat, Rgba, RgbaImage,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{io::Cursor, path::Path};

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Spec {
    size: Option<[u32; 2]>,
    background: Option<String>,
    crop: Option<[u32; 4]>,
    rotate: Option<u16>,
    flip: Option<String>,
    resize: Option<[u32; 2]>,
    max_edge: Option<u32>,
    #[serde(default)]
    rects: Vec<(u32, u32, u32, u32, String)>,
    quality: Option<u8>,
}
fn format(path: &str) -> Option<ImageFormat> {
    let format = ImageFormat::from_path(Path::new(path)).ok()?;
    matches!(
        format,
        ImageFormat::Png
            | ImageFormat::Jpeg
            | ImageFormat::WebP
            | ImageFormat::Bmp
            | ImageFormat::Gif
    )
    .then_some(format)
}
pub(crate) fn supported(path: &str) -> bool {
    format(path).is_some()
}
fn name(f: ImageFormat) -> &'static str {
    match f {
        ImageFormat::Jpeg => "jpeg",
        ImageFormat::Png => "png",
        ImageFormat::WebP => "webp",
        ImageFormat::Gif => "gif",
        ImageFormat::Bmp => "bmp",
        _ => unreachable!(),
    }
}
fn invalid() -> Fault {
    Fault::arg("Image JSON: size [w,h] and background on write. On edit use crop [x,y,w,h], rotate, flip, resize [w,h] or max_edge. Both accept rects [[x,y,w,h,\"#RRGGBB\"]].")
}
fn bad() -> Fault {
    Fault::data("Invalid or mismatched image data.")
}
fn color(s: &str) -> Result<Rgba<u8>> {
    let hex = s
        .strip_prefix('#')
        .filter(|s| matches!(s.len(), 6 | 8) && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or_else(invalid)?;
    let mut rgba = [255; 4];
    for (i, c) in hex.as_bytes().chunks_exact(2).enumerate() {
        rgba[i] = u8::from_str_radix(std::str::from_utf8(c).map_err(|_| invalid())?, 16)
            .map_err(|_| invalid())?;
    }
    Ok(Rgba(rgba))
}
fn check_size(w: u32, h: u32) -> Result<()> {
    if w == 0 || h == 0 {
        return Err(invalid());
    }
    if w > 16384 || h > 16384 || u64::from(w) * u64::from(h) > 16_777_216 {
        return Err(Fault::limit(
            "Use up to 16384 pixels per side and 16777216 pixels total.",
        ));
    }
    Ok(())
}
fn inside((width, height): (u32, u32), [x, y, w, h]: [u32; 4]) -> Result<()> {
    check_size(w, h)?;
    if x > width.saturating_sub(w) || y > height.saturating_sub(h) || w > width || h > height {
        return Err(Fault::arg(
            "The entire rectangle must lie inside the image. Use zero-based x,y,width,height.",
        ));
    }
    Ok(())
}
fn decode_still(bytes: &[u8], kind: ImageFormat) -> Result<DynamicImage> {
    if ::image::guess_format(bytes).ok() != Some(kind) {
        return Err(bad());
    }
    let dims = imagesize::blob_size(bytes).map_err(|_| bad())?;
    check_size(
        dims.width.try_into().map_err(|_| bad())?,
        dims.height.try_into().map_err(|_| bad())?,
    )?;
    let c = Cursor::new(bytes);
    let animated = match kind {
        ImageFormat::WebP => WebPDecoder::new(c).map_err(|_| bad())?.has_animation(),
        ImageFormat::Gif => GifDecoder::new(c)
            .map_err(|_| bad())?
            .into_frames()
            .nth(1)
            .is_some(),
        ImageFormat::Png => PngDecoder::new(c)
            .map_err(|_| bad())?
            .is_apng()
            .map_err(|_| bad())?,
        _ => false,
    };
    if animated {
        return Err(Fault::unsupported(
            "Animated images cannot be edited as stills.",
        ));
    }
    let image = super::decode(bytes)?;
    check_size(image.width(), image.height())?;
    if image.color().bits_per_pixel() > u16::from(image.color().channel_count()) * 8 {
        return Err(Fault::unsupported(
            "Editing would reduce image bit depth. Use an 8-bit image.",
        ));
    }
    Ok(image)
}
fn encode(image: RgbaImage, kind: ImageFormat, quality: Option<u8>) -> Result<Vec<u8>> {
    let mut bytes = Cursor::new(Vec::new());
    let dims = image.dimensions();
    if kind == ImageFormat::Jpeg {
        if image.pixels().any(|p| p[3] != 255) {
            return Err(Fault::unsupported(
                "JPEG cannot keep transparency. Use PNG or WebP.",
            ));
        }
        let rgb = DynamicImage::ImageRgba8(image).into_rgb8();
        JpegEncoder::new_with_quality(&mut bytes, quality.unwrap_or(90))
            .write_image(
                rgb.as_raw(),
                rgb.width(),
                rgb.height(),
                ::image::ExtendedColorType::Rgb8,
            )
            .map_err(|_| bad())?;
    } else {
        if kind == ImageFormat::Gif && image.pixels().any(|p| !matches!(p[3], 0 | 255)) {
            return Err(Fault::unsupported(
                "GIF cannot keep partial transparency. Use PNG or WebP.",
            ));
        }
        DynamicImage::ImageRgba8(image)
            .write_to(&mut bytes, kind)
            .map_err(|_| bad())?;
    }
    let data = bytes.into_inner();
    if data.len() > MAX_DOCUMENT {
        return Err(Fault::limit("Resulting image exceeds 32 MiB."));
    }
    if ::image::guess_format(&data).ok() != Some(kind) || super::decode(&data)?.dimensions() != dims
    {
        return Err(bad());
    }
    Ok(data)
}
impl Spec {
    fn transform(&self, mut image: DynamicImage) -> Result<(DynamicImage, usize)> {
        let mut changes = 0;
        if let Some([x, y, w, h]) = self.crop {
            inside(image.dimensions(), [x, y, w, h])?;
            image = image.crop_imm(x, y, w, h);
            changes += 1;
        }
        if let Some(deg) = self.rotate {
            image = match deg {
                90 => image.rotate90(),
                180 => image.rotate180(),
                270 => image.rotate270(),
                _ => return Err(invalid()),
            };
            changes += 1;
        }
        if let Some(axis) = self.flip.as_deref() {
            image = match axis {
                "horizontal" => image.fliph(),
                "vertical" => image.flipv(),
                _ => return Err(invalid()),
            };
            changes += 1;
        }
        if self.resize.is_some() && self.max_edge.is_some() {
            return Err(invalid());
        }
        if let Some([w, h]) = self.resize {
            check_size(w, h)?;
            check_size(image.width(), h)?;
            image = image.resize_exact(w, h, FilterType::Triangle);
            changes += 1;
        }
        if let Some(edge) = self.max_edge {
            check_size(edge, 1)?;
            if edge < image.width().max(image.height()) {
                image = image.resize(edge, edge, FilterType::Triangle);
                changes += 1;
            }
        }
        Ok((image, changes))
    }
    fn paint(&self, img: &mut RgbaImage) -> Result<()> {
        let mut budget = 64_000_000u64;
        for (x, y, w, h, c) in &self.rects {
            inside(img.dimensions(), [*x, *y, *w, *h])?;
            budget = budget
                .checked_sub(u64::from(*w) * u64::from(*h))
                .ok_or_else(|| Fault::limit("Too much rectangle area."))?;
            let pixel = color(c)?;
            for row in *y..*y + h {
                for col in *x..*x + w {
                    img.put_pixel(col, row, pixel);
                }
            }
        }
        Ok(())
    }
}

pub(crate) fn render(
    req: &Request,
    original: Option<&[u8]>,
    report: &mut Value,
) -> Result<Vec<u8>> {
    let input = format(req.resource()).ok_or_else(invalid)?;
    let output = if let Some(path) = req.s("output") {
        format(path).ok_or_else(invalid)?
    } else {
        input
    };
    let raw = req.s("json").ok_or_else(invalid)?;
    if raw.len() > 64 * 1024 {
        return Err(Fault::limit("Image instructions exceed 64 KiB."));
    }
    if req
        .num("max_input_bytes")
        .is_some_and(|n| raw.len() as u64 > n)
    {
        return Err(Fault::limit("Image instructions exceed max_input_bytes."));
    }
    if !crate::query::unique::valid(raw.as_bytes()) {
        return Err(invalid());
    }
    let spec: Spec = serde_json::from_str(raw).map_err(|_| invalid())?;
    if spec
        .quality
        .is_some_and(|q| output != ImageFormat::Jpeg || !(1..=100).contains(&q))
        || spec.rects.len() > 1024
    {
        return Err(invalid());
    }
    let (image, n) = if req.op == Op::Write {
        if spec.rotate.is_some()
            || spec.crop.is_some()
            || spec.flip.is_some()
            || spec.resize.is_some()
            || spec.max_edge.is_some()
        {
            return Err(invalid());
        }
        let [w, h] = spec.size.ok_or_else(invalid)?;
        check_size(w, h)?;
        let background = color(spec.background.as_deref().unwrap_or("#FFFFFF"))?;
        (
            DynamicImage::ImageRgba8(RgbaImage::from_pixel(w, h, background)),
            0,
        )
    } else {
        if spec.size.is_some() || spec.background.is_some() {
            return Err(invalid());
        }
        let image = decode_still(original.ok_or_else(bad)?, input)?;
        report["original_size"] = json!([image.width(), image.height()]);
        report["source_format"] = name(input).into();
        spec.transform(image)?
    };
    let count = n + spec.rects.len() + usize::from(output != input || spec.quality.is_some());
    report["format"] = name(output).into();
    report["width"] = image.width().into();
    report["height"] = image.height().into();
    if req.op == Op::Edit {
        report["change_count"] = count.into();
        if count == 0 {
            if spec.max_edge.is_none() {
                return Err(invalid());
            }
            report["reencoded"] = false.into();
            return Ok(original.ok_or_else(bad)?.to_vec());
        }
    }
    let mut data = image.into_rgba8();
    spec.paint(&mut data)?;
    report["metadata_copied"] = false.into();
    report["reencoded"] = true.into();
    report["lossy"] = matches!(output, ImageFormat::Jpeg | ImageFormat::Gif).into();
    if output == ImageFormat::Jpeg {
        report["quality"] = spec.quality.unwrap_or(90).into();
    }
    encode(data, output, spec.quality)
}
