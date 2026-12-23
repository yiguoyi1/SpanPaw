//! Optional native downsampling for large, ordinary JPEG previews on Windows.
//! Only decode from the checked in-memory input. Explicit edits and OCR use
//! the full decoder, and the portable path remains available for all previews.
use ::image::{imageops::FilterType, DynamicImage, RgbImage};
use windows::{
    core::{Interface, Result},
    Win32::{
        Graphics::Imaging::{
            CLSID_WICImagingFactory, CLSID_WICJpegDecoder, GUID_WICPixelFormat24bppBGR,
            GUID_WICPixelFormat24bppRGB, IWICBitmapDecoder, IWICBitmapSourceTransform,
            IWICImagingFactory, WICBitmapTransformRotate0, WICDecodeMetadataCacheOnDemand,
        },
        System::Com::{
            CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
            COINIT_MULTITHREADED,
        },
    },
};

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: the apartment is created only on success, and remains on this thread.
        unsafe { CoUninitialize() };
    }
}

// Restrict this fast path to a single baseline, three-channel JPEG. In
// particular, progressive images can use substantially more decoder memory.
fn baseline(data: &[u8]) -> bool {
    let mut cursor = 2;
    for _ in 0..1024 {
        let Some(&[0xff, tag, hi, lo]) = data.get(cursor..cursor + 4) else {
            return false;
        };
        let len = u16::from_be_bytes([hi, lo]) as usize;
        if len < 2 || cursor + 2 + len > data.len() {
            return false;
        }
        match tag {
            0xc0 => return len == 17 && data[cursor + 4] == 8 && data[cursor + 9] == 3,
            0xe0..=0xef | 0xfe | 0xdb | 0xc4 | 0xdd => cursor += len + 2,
            _ => return false,
        }
    }
    false
}

/// The nearest supported decoded size at or above twice the requested
/// edge limits detail loss. If this would expand the whole image, fall back.
pub(super) fn scaled(
    data: &[u8],
    width: u32,
    height: u32,
    edge: u32,
) -> Result<Option<DynamicImage>> {
    let longest = width.max(height);
    if edge == 0
        || edge > 4096
        || longest < edge.saturating_mul(4)
        || u64::from(width) * u64::from(height) < 1_000_000
        || !data.starts_with(&[0xff, 0xd8, 0xff])
        || !data.ends_with(&[0xff, 0xd9])
        || !baseline(data)
    {
        return Ok(None);
    }
    let ratio = f64::from(edge) / f64::from(longest);
    let scaled = |x| ((f64::from(x) * ratio).round() as u32).max(1);
    let (tw, th) = (scaled(width), scaled(height));
    // SAFETY: pair successful COM initialization on this thread with Drop.
    // Keep the input buffer alive past all stream and decoder references.
    // Only the built-in JPEG decoder receives these bytes. Check its format,
    // dimensions and stride before passing the exact output slice.
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let _apartment = Apartment;
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let stream = factory.CreateStream()?;
        stream.InitializeFromMemory(data)?;
        let decoder: IWICBitmapDecoder =
            CoCreateInstance(&CLSID_WICJpegDecoder, None, CLSCTX_INPROC_SERVER)?;
        decoder.Initialize(&stream, WICDecodeMetadataCacheOnDemand)?;
        if decoder.GetFrameCount()? != 1 {
            return Ok(None);
        }
        let frame = decoder.GetFrame(0)?;
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&mut w, &mut h)?;
        if (w, h) != (width, height) || frame.GetPixelFormat()? != GUID_WICPixelFormat24bppBGR {
            return Ok(None);
        }
        let transform: IWICBitmapSourceTransform = frame.cast()?;
        w = tw * 2;
        h = th * 2;
        transform.GetClosestSize(&mut w, &mut h)?;
        if w < tw
            || h < th
            || w > width
            || h > height
            || w == width
            || u64::from(w) * u64::from(h) > 16_000_000
        {
            return Ok(None);
        }
        let mut format = GUID_WICPixelFormat24bppBGR;
        transform.GetClosestPixelFormat(&mut format)?;
        if format != GUID_WICPixelFormat24bppBGR && format != GUID_WICPixelFormat24bppRGB {
            return Ok(None);
        }
        let mut buf = vec![0u8; w as usize * h as usize * 3];
        transform.CopyPixels(
            std::ptr::null(),
            w,
            h,
            &format,
            WICBitmapTransformRotate0,
            3 * w,
            &mut buf,
        )?;
        if format == GUID_WICPixelFormat24bppBGR {
            for pixel in buf.chunks_exact_mut(3) {
                pixel.swap(0, 2);
            }
        }
        Ok(RgbImage::from_raw(w, h, buf)
            .map(|img| DynamicImage::ImageRgb8(img).resize_exact(tw, th, FilterType::Triangle)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ::image::{codecs::jpeg::JpegEncoder, Rgb};

    #[test]
    fn preview_preserves_shape_and_channels_and_skips_unsuitable_sources() {
        let img = RgbImage::from_pixel(1600, 900, Rgb([233, 110, 12]));
        let mut data = Vec::new();
        JpegEncoder::new(&mut data).encode_image(&img).unwrap();
        assert!(baseline(&data));
        assert!(scaled(&data, 1600, 900, 600).unwrap().is_none());
        assert!(scaled(&data[..data.len() - 2], 1600, 900, 320)
            .unwrap()
            .is_none());
        let result = scaled(&data, 1600, 900, 320).unwrap().unwrap().into_rgb8();
        assert_eq!(result.dimensions(), (320, 180));
        let [r, g, b] = result.get_pixel(100, 90).0;
        assert!(r > 225 && (100..120).contains(&g) && b < 20);
        let sof = data.windows(2).position(|v| v == [0xff, 0xc0]).unwrap();
        data[sof + 1] = 0xc2;
        assert!(!baseline(&data));
        assert!(scaled(&data, 1600, 900, 320).unwrap().is_none());
    }
}
