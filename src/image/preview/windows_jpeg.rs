//! Optional native downsampling for large, ordinary JPEG previews on Windows.
//! Only decode from the checked in-memory input. Explicit edits and OCR use
//! the full decoder, and the portable path remains available for all previews.
use ::image::{DynamicImage, RgbImage};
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

// COM teardown must run before the owning thread exits. Store only a flag
// in TLS, never a COM object with a thread-exit destructor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lifetime {
    Call,
    Idle,
    Ready,
}

thread_local! {
    static LIFETIME: std::cell::Cell<Lifetime> = const { std::cell::Cell::new(Lifetime::Call) };
}

// A command balances COM on return. A resident worker can balance once on
// exit. No factory, stream, image or input bytes survive the individual call.
struct Apartment(std::marker::PhantomData<std::rc::Rc<()>>);

impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: one guard per successful initialization, always on the
        // initializing thread. The guard is neither Send nor Sync.
        unsafe { CoUninitialize() };
    }
}

fn enter() -> Result<Option<Apartment>> {
    let mode = LIFETIME.get();
    if mode == Lifetime::Ready {
        return Ok(None);
    }
    // SAFETY: each success is paired with a guard below or on session exit.
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
    if mode == Lifetime::Idle {
        LIFETIME.set(Lifetime::Ready);
        Ok(None)
    } else {
        Ok(Some(Apartment(std::marker::PhantomData)))
    }
}

pub(crate) fn preview_session() -> impl Drop {
    struct Session(Lifetime, std::marker::PhantomData<std::rc::Rc<()>>);
    impl Drop for Session {
        fn drop(&mut self) {
            if LIFETIME.replace(self.0) == Lifetime::Ready {
                drop(Apartment(std::marker::PhantomData));
            }
        }
    }
    Session(LIFETIME.replace(Lifetime::Idle), std::marker::PhantomData)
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
    let _apartment = enter()?;
    // SAFETY: keep the input buffer alive past all stream and decoder references.
    // Only the built-in JPEG decoder receives these bytes. Check its format,
    // dimensions and stride before passing the exact output slice.
    unsafe {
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
        let bgr = format == GUID_WICPixelFormat24bppBGR;
        Ok(Some(DynamicImage::ImageRgb8(resize_rows(
            &buf,
            (w, h),
            (tw, th),
            bgr,
        ))))
    }
}

/// Edge-clipped triangle weights for a downsampled axis. Keep the same
/// f32 centre and normalization order as imageops::FilterType::Triangle.
fn weights(size: u32, target: u32, index: u32, taps: &mut Vec<f32>) -> usize {
    let scale = size as f32 / target as f32;
    let center = (index as f32 + 0.5) * scale;
    let first = (center - scale).floor() as u32;
    let stop = ((center + scale).ceil() as u32).min(size);
    let mut total = 0.0;
    taps.clear();
    for pos in first..stop {
        let distance = (pos as f32 - (center - 0.5)) / scale;
        let weight = (1.0 - distance.abs()).max(0.0);
        total += weight;
        taps.push(weight);
    }
    for weight in taps {
        *weight /= total;
    }
    first as usize
}

/// WIC has already reduced the JPEG. Finish its separable triangle filter
/// one output row at a time. No RGBA float frame or source-wide channel
/// conversion is needed. Round only after both passes.
fn resize_rows(bytes: &[u8], (w, h): (u32, u32), (tw, th): (u32, u32), bgr: bool) -> RgbImage {
    debug_assert!(tw > 0 && th > 0 && tw <= w && th <= h);
    let stride = w as usize * 3;
    let mut taps = Vec::new();
    let mut horizontal = Vec::with_capacity(2 * (w + tw) as usize);
    let columns: Vec<_> = (0..tw)
        .map(|x| {
            let start = weights(w, tw, x, &mut taps);
            let offset = horizontal.len();
            horizontal.extend_from_slice(&taps);
            (start * 3, offset..horizontal.len())
        })
        .collect();
    let mut row = vec![0.0f32; stride];
    let mut result = RgbImage::new(tw, th);
    for (y, out) in result.chunks_exact_mut(3 * tw as usize).enumerate() {
        let first = weights(h, th, y as u32, &mut taps);
        row.fill(0.0);
        for (source, &weight) in bytes[first * stride..].chunks_exact(stride).zip(&taps) {
            for (sum, &sample) in row.iter_mut().zip(source) {
                *sum += f32::from(sample) * weight;
            }
        }
        for (pixel, (start, range)) in out.chunks_exact_mut(3).zip(&columns) {
            let mut rgb = [0.0f32; 3];
            for (p, &weight) in row[*start..]
                .chunks_exact(3)
                .zip(&horizontal[range.clone()])
            {
                for c in 0..3 {
                    rgb[c] += p[c] * weight;
                }
            }
            pixel.copy_from_slice(&rgb.map(|v| v.round() as u8));
            if bgr {
                pixel.swap(0, 2);
            }
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use ::image::{codecs::jpeg::JpegEncoder, Rgb};

    #[test]
    fn row_scaler_matches_the_full_float_image_for_both_channel_orders() {
        use ::image::imageops::FilterType;
        for (w, h, tw, th) in [
            (1, 1, 1, 1),
            (1, 87, 1, 29),
            (79, 1, 30, 1),
            (128, 72, 64, 36),
            (177, 118, 73, 48),
            (67, 53, 17, 14),
            (132, 57, 55, 15),
            (281, 374, 99, 132),
            (1000, 750, 480, 360),
        ] {
            let mut seed = 517883u32;
            let mut rgb: Vec<u8> = (0..w * h * 3)
                .map(|_| {
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    (seed >> 24) as u8
                })
                .collect();
            let oracle = DynamicImage::ImageRgb8(RgbImage::from_raw(w, h, rgb.clone()).unwrap())
                .resize_exact(tw, th, FilterType::Triangle)
                .into_rgb8();
            for bgr in [false, true] {
                if bgr {
                    for px in rgb.chunks_exact_mut(3) {
                        px.swap(0, 2);
                    }
                }
                let got = resize_rows(&rgb, (w, h), (tw, th), bgr);
                assert_eq!(got.dimensions(), (tw, th));
                let mismatch = oracle
                    .as_raw()
                    .iter()
                    .zip(got.as_raw())
                    .position(|(a, b)| a != b);
                assert_eq!(mismatch, None, "{w}x{h} -> {tw}x{th}, BGR={bgr}");
            }
        }
    }

    #[test]
    fn mcp_initializes_com_on_demand_and_releases_on_its_own_thread() {
        assert_eq!(LIFETIME.get(), Lifetime::Call);
        {
            let _session = preview_session();
            assert_eq!(LIFETIME.get(), Lifetime::Idle);
            assert!(scaled(b"not a JPEG", 1920, 1080, 480).unwrap().is_none());
            assert_eq!(LIFETIME.get(), Lifetime::Idle);
            assert!(enter().unwrap().is_none());
            assert_eq!(LIFETIME.get(), Lifetime::Ready);
            assert!(enter().unwrap().is_none());
            std::thread::spawn(|| {
                assert_eq!(LIFETIME.get(), Lifetime::Call);
                let _session = preview_session();
                assert_eq!(LIFETIME.get(), Lifetime::Idle);
                assert!(enter().unwrap().is_none());
            })
            .join()
            .unwrap();
            assert_eq!(LIFETIME.get(), Lifetime::Ready);
        }
        assert_eq!(LIFETIME.get(), Lifetime::Call);
        assert!(enter().unwrap().is_some());
    }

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
