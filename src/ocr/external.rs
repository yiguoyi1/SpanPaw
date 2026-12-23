//! Optional locally configured executables. Only the operator can select
//! these binaries. All documents are transferred over pipes, never by path.
use super::{Text, PDF_EDGE};
use crate::{
    error::{Fault, Result},
    source::{MAX_DOCUMENT, MAX_RECORD},
};
use ::image::ImageFormat;
use std::{
    env,
    io::{Cursor, Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

fn tool(name: &str) -> Result<PathBuf> {
    let invalid = || {
        Fault::unsupported(format!(
            "Configure {name} with a trusted absolute local executable path."
        ))
    };
    let path = PathBuf::from(env::var_os(name).ok_or_else(invalid)?);
    if !path.is_absolute() || !path.is_file() {
        return Err(invalid());
    }
    #[cfg(windows)]
    if path.as_os_str().to_string_lossy().starts_with(r"\\")
        || !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
    {
        return Err(invalid());
    }
    Ok(path)
}

fn run(exe: &Path, args: &[&str], input: &[u8], cap: usize) -> Result<Vec<u8>> {
    let failed =
        || Fault::data("Local OCR or PDF renderer failed. Check the executable and language data.");
    let mut cmd = Command::new(exe);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let mut child = cmd
        .args(args)
        .current_dir(exe.parent().ok_or_else(failed)?)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| Fault::unsupported("Cannot start the configured local OCR tool."))?;
    let mut stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    thread::scope(|s| {
        let sender = s.spawn(move || stdin.write_all(input));
        let reader = s.spawn(move || {
            let mut result = Vec::new();
            stdout
                .take(cap as u64 + 1)
                .read_to_end(&mut result)
                .map(|_| result)
        });
        let start = Instant::now();
        let success = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status.success(),
                Ok(None) if start.elapsed() < Duration::from_secs(30) => {
                    thread::sleep(Duration::from_millis(10))
                }
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(Fault::limit(
                        "Local OCR or PDF rendering exceeded its time limit.",
                    ));
                }
            }
        };
        let data = reader.join().map_err(|_| failed())?.map_err(|_| failed())?;
        if data.len() > cap {
            return Err(Fault::limit("OCR output exceeds its size limit."));
        }
        if !success || !matches!(sender.join(), Ok(Ok(()))) {
            return Err(failed());
        }
        Ok(data)
    })
}

pub fn recognize(
    bytes: &[u8],
    pdf: bool,
    range: std::ops::Range<usize>,
    lang: &str,
) -> Result<Text> {
    let engine = tool("SPANPAW_TESSERACT")?;
    let renderer = pdf.then(|| tool("SPANPAW_PDFTOPPM")).transpose()?;
    let language = if lang.is_empty() { "eng" } else { lang };
    let mut pages = Vec::new();
    for index in range {
        let image = if let Some(ref renderer) = renderer {
            let n = (index + 1).to_string();
            let edge = PDF_EDGE.to_string();
            run(
                renderer,
                &[
                    "-f",
                    &n,
                    "-l",
                    &n,
                    "-scale-to",
                    &edge,
                    "-singlefile",
                    "-png",
                    "-",
                ],
                bytes,
                MAX_DOCUMENT,
            )?
        } else {
            // Normalize the first frame and orientation for every input format.
            let raw = crate::image::decode(bytes)?;
            let pixels = if raw.width().max(raw.height()) > 4096 {
                raw.thumbnail(4096, 4096)
            } else {
                raw
            };
            let mut png = Cursor::new(Vec::new());
            pixels
                .into_luma8()
                .write_to(&mut png, ImageFormat::Png)
                .map_err(|_| Fault::data("Could not prepare OCR input."))?;
            png.into_inner()
        };
        let result = run(
            &engine,
            &["stdin", "stdout", "-l", language],
            &image,
            MAX_RECORD,
        )?;
        let result = String::from_utf8(result).map_err(|_| Fault::data("Invalid OCR output."))?;
        pages.push(result.trim_end_matches(['\n', '\r', '\x0c']).to_owned());
    }
    Ok(Text {
        engine: "tesseract",
        language: language.into(),
        pages,
    })
}
