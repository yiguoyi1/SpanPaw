//! In-process Windows OCR and PDF rendering, using only memory streams.
use super::{Text, PDF_EDGE};
use crate::encoding::han;
use crate::error::{Fault, Result};
use windows::{
    core::{Result as WinResult, HSTRING},
    Data::Pdf::{PdfDocument, PdfPageRenderOptions},
    Globalization::Language,
    Graphics::Imaging::{BitmapAlphaMode, BitmapDecoder, BitmapPixelFormat, SoftwareBitmap},
    Media::Ocr::OcrEngine,
    Storage::Streams::{DataWriter, IBuffer, InMemoryRandomAccessStream},
    Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED},
};

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: created only after a successful RoInitialize on this thread.
        unsafe { RoUninitialize() }
    }
}

fn buffer(bytes: &[u8]) -> WinResult<IBuffer> {
    let writer = DataWriter::new()?;
    writer.WriteBytes(bytes)?;
    writer.DetachBuffer()
}
fn bitmap(bytes: &[u8]) -> Result<SoftwareBitmap> {
    let raw = crate::image::decode(bytes)?;
    let max = OcrEngine::MaxImageDimension().map_err(failed)?.min(4096);
    let image = if raw.width().max(raw.height()) > max {
        raw.thumbnail(max, max)
    } else {
        raw
    };
    let pixels = image.into_luma8();
    let buf = buffer(&pixels).map_err(failed)?;
    SoftwareBitmap::CreateCopyFromBuffer(
        &buf,
        BitmapPixelFormat::Gray8,
        pixels.width() as i32,
        pixels.height() as i32,
    )
    .map_err(failed)
}
fn pdf_document(bytes: &[u8]) -> WinResult<PdfDocument> {
    let stream = InMemoryRandomAccessStream::new()?;
    let written = stream.WriteAsync(&buffer(bytes)?)?.join()?;
    if written as usize != bytes.len() {
        return Err(windows::core::Error::from(windows::core::HRESULT(
            0x80004005u32 as i32,
        )));
    }
    stream.Seek(0)?;
    PdfDocument::LoadFromStreamAsync(&stream)?.join()
}
fn render(doc: &PdfDocument, index: usize) -> WinResult<SoftwareBitmap> {
    let page = doc.GetPage(index as u32)?;
    let size = page.Size()?;
    let options = PdfPageRenderOptions::new()?;
    let scale = (PDF_EDGE as f32 / size.Width.max(size.Height)).min(3.);
    let dim = |v: f32| ((v * scale).round() as u32).clamp(1, PDF_EDGE);
    options.SetDestinationWidth(dim(size.Width))?;
    options.SetDestinationHeight(dim(size.Height))?;
    let stream = InMemoryRandomAccessStream::new()?;
    page.RenderWithOptionsToStreamAsync(&stream, &options)?
        .join()?;
    page.Close()?;
    stream.Seek(0)?;
    let decoder = BitmapDecoder::CreateAsync(&stream)?.join()?;
    decoder
        .GetSoftwareBitmapConvertedAsync(BitmapPixelFormat::Bgra8, BitmapAlphaMode::Premultiplied)?
        .join()
}
// OcrLine.Text inserts spaces even between adjacent single-character Han
// words. Only remove that synthetic separator, preserving English, numbers,
// real column gaps and any punctuation supplied by the recognizer.
fn line_text(line: &windows::Media::Ocr::OcrLine) -> WinResult<String> {
    let raw = line.Text()?.to_string_lossy();
    if !raw.contains(' ') || !raw.chars().any(han) {
        return Ok(raw);
    }
    let words = line.Words()?;
    let mut rest = raw.as_str();
    let mut joined = String::with_capacity(raw.len());
    let mut last: Option<windows::Foundation::Rect> = None;
    for i in 0..words.Size()? {
        let word = words.GetAt(i)?;
        let s = word.Text()?.to_string_lossy();
        let rect = word.BoundingRect()?;
        if let Some(prev) = last {
            let Some(next) = rest.strip_prefix(' ') else {
                return Ok(raw);
            };
            rest = next;
            let em = rect.Height.max(prev.Height).max(rect.Width.min(prev.Width));
            let nearby = rect.X - (prev.X + prev.Width) < em * 0.65;
            if !(nearby && joined.ends_with(han) && s.starts_with(han)) {
                joined.push(' ');
            }
        }
        let Some(next) = rest.strip_prefix(&s) else {
            return Ok(raw);
        };
        rest = next;
        joined.push_str(&s);
        last = Some(rect);
    }
    Ok(if rest.is_empty() { joined } else { raw })
}

fn text(engine: &OcrEngine, bitmap: &SoftwareBitmap) -> WinResult<String> {
    let result = engine.RecognizeAsync(bitmap)?.join()?;
    let lines = result.Lines()?;
    let mut output = String::new();
    for i in 0..lines.Size()? {
        if i > 0 {
            output.push('\n');
        }
        output.push_str(&line_text(&lines.GetAt(i)?)?);
    }
    Ok(output)
}
fn failed(err: windows::core::Error) -> Fault {
    Fault::data(format!(
        "Windows OCR or PDF rendering failed ({:08X}).",
        err.code().0 as u32
    ))
}
pub fn recognize(
    bytes: &[u8],
    pdf: bool,
    range: std::ops::Range<usize>,
    lang: &str,
) -> Result<Text> {
    // SAFETY: scoped to this call, balanced once per successful initialization.
    unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.map_err(failed)?;
    let _apartment = Apartment;
    let engine=if lang.is_empty(){
        OcrEngine::TryCreateFromUserProfileLanguages()
    }else{
        Language::CreateLanguage(&HSTRING::from(lang)).and_then(|language|OcrEngine::TryCreateFromLanguage(&language))
    }.map_err(|_|Fault::unsupported("No matching Windows OCR language. Install a language pack or configure SPANPAW_TESSERACT."))?;
    let language = engine
        .RecognizerLanguage()
        .and_then(|l| l.LanguageTag())
        .map_err(failed)?
        .to_string_lossy();
    let mut pages = Vec::new();
    if pdf {
        let doc = pdf_document(bytes).map_err(failed)?;
        for i in range {
            pages.push(text(&engine, &render(&doc, i).map_err(failed)?).map_err(failed)?);
        }
    } else {
        pages.push(text(&engine, &bitmap(bytes)?).map_err(failed)?);
    }
    Ok(Text {
        engine: "windows",
        language,
        pages,
    })
}
