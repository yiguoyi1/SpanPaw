//! Byte-preserving transfers. Creation is exclusive, updates are explicit.
mod container;
mod copy;
pub(crate) mod edit;
mod filtered;
mod publish;
mod spans;
pub(crate) use spans::SpanWrite;
pub(crate) mod structured;
use crate::{
    budget::Budget,
    contract::{Request, Span},
    encoding::Encoding,
    error::{Fault, Result},
    line_scan::{raw_prefix, LineScan},
    scope::Scope,
    source::{Input, Scan},
};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use std::io::{self, Read, Write};

const PIPE_DEFAULT: u64 = 64 * 1024 * 1024;
const INLINE_MAX: usize = 64 * 1024;

struct Sink<'a> {
    writer: &'a mut dyn Write,
    written: u64,
    max: u64,
}
impl Sink<'_> {
    fn send(&mut self, mut data: &[u8]) -> Result<()> {
        if data.len() as u64 > self.max - self.written {
            return Err(too_large());
        }
        while !data.is_empty() {
            let n = match self.writer.write(data) {
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Ok(0) => return Err(io::Error::from(io::ErrorKind::WriteZero).into()),
                r => r?,
            };
            self.written += n as u64;
            data = &data[n..];
        }
        Ok(())
    }
}

fn too_large() -> Fault {
    Fault::limit("Input exceeds max_input_bytes.")
}
fn input_error(err: Fault) -> Fault {
    if err.code == "SCAN_LIMIT" {
        too_large()
    } else {
        err
    }
}
fn short() -> Fault {
    Fault::arg("A transfer range must be nonempty and fully available.")
}
enum Source {
    Inline(Vec<u8>),
    Stream(Box<Input>),
}
impl Source {
    fn new(req: &Request, scope: &Scope, settings: (Encoding, bool)) -> Result<Self> {
        if let Some(path) = req.s("from") {
            if path == "-" && req.s("if_source_version").is_some() {
                return Err(Fault::arg("Standard input has no version."));
            }
            // Read at most one byte past the stdin cap to distinguish exact EOF from overflow.
            let cap = (path == "-").then(|| {
                req.num("max_input_bytes")
                    .unwrap_or(PIPE_DEFAULT)
                    .saturating_add(1)
            });
            let input = Input::open(
                scope,
                path,
                Scan::new(cap.or(req.num("max_scan_bytes"))),
                req.encoding,
            )?;
            if req
                .s("if_source_version")
                .is_some_and(|v| input.version.as_deref() != Some(v))
            {
                return Err(Fault::conflict());
            }
            return Ok(Self::Stream(Box::new(input)));
        }
        if req.selection()?.is_some() || req.s("if_source_version").is_some() {
            return Err(Fault::arg("Ranges and source versions require --from."));
        }
        let data = if let Some(s) = req.s("text") {
            let (enc, bom) = settings;
            let mut data = if bom {
                enc.encode("\u{feff}")?
            } else {
                Vec::new()
            };
            if data.is_empty() {
                data = enc.encode(s)?;
            } else {
                data.extend(enc.encode(s)?);
            }
            data
        } else {
            STANDARD
                .decode(req.s("base64").unwrap_or_default())
                .map_err(|_| Fault::arg("Expected standard padded Base64."))?
        };
        if scope.mcp && data.len() > INLINE_MAX {
            return Err(Fault::limit(
                "Inline content exceeds 64 KiB. Use a file source.",
            ));
        }
        Ok(Self::Inline(data))
    }
    fn describe(&self, req: &Request) -> Value {
        match self {
            Self::Inline(_) => json!({"kind":"inline"}),
            Self::Stream(s) => {
                let mut info = json!({"resource":req.s("from"),"version":s.version});
                for key in ["lines", "rows"] {
                    if let Some(range) = req.s(key) {
                        info[key] = range.into();
                    }
                }
                if req.s("lines").is_some() || req.selected_copy() {
                    if let Some(enc) = s.known_encoding() {
                        info["encoding"] = enc.name().into();
                    }
                }
                if let Some(bytes) = req.s("bytes") {
                    info["bytes"] = bytes.into();
                }
                info
            }
        }
    }
    fn verify(&self, scope: &Scope) -> Result<()> {
        if let Self::Stream(input) = self {
            input.verify(scope)?;
        }
        Ok(())
    }
    fn deliver(&mut self, req: &Request, scope: &Scope, sink: &mut Sink<'_>) -> Result<()> {
        let input = match self {
            Self::Inline(bytes) => return sink.send(bytes),
            Self::Stream(s) => s,
        };
        if input.is_pipe() {
            sink.max = sink
                .max
                .min(req.num("max_input_bytes").unwrap_or(PIPE_DEFAULT));
        }
        let selection = req.selection()?;
        if let Some(("lines", span)) = selection {
            let mut buf = Vec::new();
            let mut index = 0;
            // A pipe's input cap counts skipped bytes too. Preserve its
            // one-shot behavior and use block skipping only on files.
            let mut scan = if !input.is_pipe() && span.start != 0 {
                // Only reuse previously verified text positions on a version-
                // guarded transfer. A raw copy never creates new checkpoints.
                if scope.mcp && req.s("if_source_version").is_some() {
                    if let Some(points) = scope
                        .checkpoints
                        .take(input, crate::checkpoints::Layout::Lines)?
                    {
                        index = points.seek(input, span.start)?;
                        scope.checkpoints.remember(points);
                    }
                }
                Some(LineScan::new(input.encoding()?, None, Some(scope)))
            } else {
                None
            };
            while index < span.end {
                if let Some(scan) = &mut scan {
                    if index < span.start {
                        index = scan.skip(input, index, span, None)?;
                    }
                }
                if index >= span.start && span.end - index >= 32 {
                    // Write complete lines together. Only a whole line that
                    // fits the remaining input cap can reach an irreversible
                    // destination, just as with the one-line fallback.
                    let consumed = if input.is_pipe() {
                        input.position()
                    } else {
                        sink.written
                    };
                    let remaining = sink.max.saturating_sub(consumed);
                    let enc = input.encoding().map_err(input_error)?;
                    let block = input.scan_block().map_err(input_error)?;
                    let bounded = &block[..remaining.min(block.len() as u64) as usize];
                    let (n, count) = raw_prefix(bounded, enc, span.end - index);
                    if count > 0 {
                        sink.send(&bounded[..n])?;
                        input.advance(n);
                        index += count;
                        continue;
                    }
                }
                if !input.raw_line(&mut buf).map_err(input_error)? {
                    return Err(short());
                }
                if input.is_pipe() && input.position() > sink.max {
                    return Err(too_large());
                }
                if index >= span.start {
                    sink.send(&buf)?;
                }
                index += 1;
            }
        } else {
            let span = selection.map_or(Span::ALL, |s| s.1);
            if selection.is_some()
                && (span.start == span.end || input.len.is_some_and(|len| len < span.end))
            {
                return Err(short());
            }
            let end = input.len.unwrap_or(u64::MAX).min(span.end);
            if (input.is_pipe() && selection.is_some() && end > sink.max)
                || (!input.is_pipe() && end - span.start > sink.max)
            {
                return Err(too_large());
            }
            input.seek(span.start)?;
            while input.position() < end {
                let remain = end - input.position();
                let block = input.fill()?;
                if block.is_empty() {
                    break;
                }
                let n = remain.min(block.len() as u64) as usize;
                sink.send(&block[..n])?;
                input.advance(n);
            }
            if selection.is_some() && input.position() != end {
                return Err(short());
            }
        }
        Ok(())
    }
}

fn ensure_budget(budget: Budget, receipt: &Value) -> Result<()> {
    if budget.fits(receipt) {
        Ok(())
    } else {
        Err(Fault::budget())
    }
}

fn raw(
    req: &Request,
    scope: &Scope,
    budget: Budget,
    mut source: Source,
    mut receipt: Value,
) -> Result<Value> {
    let show = req.args.contains_key("receipt");
    receipt["committed"] = Value::Null;
    receipt["mode"] = "stream".into();
    if show {
        // The pinned o200k tokenizer splits decimal integers into standalone
        // groups of up to three digits. Each group is one token, so the
        // largest possible byte count also bounds the count's token cost.
        let max_written = match &source {
            Source::Inline(data) => data.len() as u64,
            Source::Stream(input) => match req.selection()? {
                Some(("bytes", span)) => span.end - span.start,
                _ => input
                    .len
                    .unwrap_or_else(|| req.num("max_input_bytes").unwrap_or(PIPE_DEFAULT)),
            },
        };
        receipt["bytes_written"] = max_written
            .min(req.num("max_input_bytes").unwrap_or(u64::MAX))
            .into();
        if req.s("lines").is_some() {
            // A pipe can reveal its encoding only after reading the BOM.
            // Test every possible label before emitting irreversible bytes.
            let candidates = match &req.encoding {
                Some(hint) => std::slice::from_ref(hint),
                None => &[Encoding::Utf8, Encoding::Utf16Le, Encoding::Utf16Be][..],
            };
            for enc in candidates {
                receipt["source"]["encoding"] = enc.name().into();
                ensure_budget(budget, &receipt)?;
            }
        } else {
            ensure_budget(budget, &receipt)?;
        }
    }
    let mut stdout = io::stdout().lock();
    let mut sink = Sink {
        writer: &mut stdout,
        written: 0,
        max: req.num("max_input_bytes").unwrap_or(u64::MAX),
    };
    let result = source
        .deliver(req, scope, &mut sink)
        .and_then(|_| sink.writer.flush().map_err(Fault::from))
        .and_then(|_| source.verify(scope));
    if let Err(e) = result {
        return Err(if sink.written > 0 || e.code == "STREAM_CLOSED" {
            e.after_output(sink.written)
        } else {
            e
        });
    }
    receipt["bytes_written"] = sink.written.into();
    receipt["source"] = source.describe(req);
    Ok(receipt)
}

pub fn write(req: &Request, scope: &Scope, budget: Budget) -> Result<Value> {
    if !scope.allows_write() {
        return Err(Fault::denied());
    }
    if let Some(name) = container::selected(req)? {
        return container::write(req, scope, budget, name);
    }
    if structured::is_picture(req) {
        return structured::picture(req, scope, budget);
    }
    if req.s("text").is_some() && crate::image::change::supported(req.resource()) {
        return Err(Fault::arg(
            "Use image JSON to create a canvas or from/base64 for an exact copy.",
        ));
    }
    if let Some(format) = structured::write_format(req)? {
        return structured::write(req, scope, budget, format);
    }
    filtered::validate(req)?;
    let directory = match req.s("kind").unwrap_or("file") {
        "file" => false,
        "directory" => true,
        _ => return Err(Fault::arg("Expected kind file or directory.")),
    };
    let mode = req.s("mode").unwrap_or("create");
    if !matches!(mode, "create" | "replace" | "append") {
        return Err(Fault::arg("Expected mode create, append or replace."));
    }
    let update = mode != "create";
    if req.args.contains_key("bom") && (req.s("text").is_none() || mode == "append") {
        return Err(Fault::arg(
            "Use bom with text when creating or replacing a file.",
        ));
    }
    if update && !scope.allow_edit {
        return Err(Fault::denied());
    }
    let count = ["from", "text", "base64"]
        .iter()
        .filter(|k| req.s(k).is_some())
        .count();
    if directory {
        if count != 0
            || update
            || req.raw()
            || [
                "bytes",
                "lines",
                "rows",
                "path",
                "if_source_version",
                "max_input_bytes",
                "expect_bytes",
            ]
            .iter()
            .any(|k| req.args.contains_key(*k))
        {
            return Err(Fault::arg(
                "Directory creation takes no input or transfer options.",
            ));
        }
    } else if count != 1 {
        return Err(Fault::arg("Choose exactly one of from, text and base64."));
    }
    if req.raw()
        && (update
            || ["if_version", "dry_run", "backup", "if_plan"]
                .iter()
                .any(|k| req.args.contains_key(*k)))
    {
        return Err(Fault::arg("Raw output cannot preview, append or replace."));
    }
    if scope.mcp
        && !scope.allow_edit
        && (req.s("if_version").is_some() || req.s("backup").is_some())
    {
        return Err(Fault::denied());
    }
    if !req.raw() && req.args.contains_key("receipt") {
        return Err(Fault::arg("--receipt is only for raw stdout."));
    }
    let mut receipt = json!({"v":1,"op":"write","state":"done","mode":mode,"resource":req.resource(),"committed":true});
    if req.raw() {
        if req.s("if_source_version").is_some() || req.num("expect_bytes").is_some() {
            return Err(Fault::arg(
                "Raw output cannot enforce expected length or source version.",
            ));
        }
        let source = Source::new(req, scope, text_settings(req, &[])?)?;
        receipt["source"] = source.describe(req);
        return raw(req, scope, budget, source, receipt);
    }
    let mut dst = publish::Destination::open(req, scope, update)?;
    if directory {
        return dst.directory(receipt, budget);
    }
    let settings = if update && req.s("text").is_some() {
        let (file, len) = dst.original()?;
        let mut prefix = [0u8; 3];
        let head = &mut prefix[..len.min(3) as usize];
        file.read_exact(head)?;
        text_settings(req, head)?
    } else {
        text_settings(req, &[])?
    };
    if req.s("text").is_some() && (update || req.encoding.is_some() || settings.1) {
        receipt["encoding"] = settings.0.name().into();
    }
    let mut source = Source::new(req, scope, settings)?;
    receipt["source"] = source.describe(req);
    receipt["bytes_written"] = 0.into();
    receipt["version"] = Value::Null;
    ensure_budget(budget, &receipt)?;
    let mut out = dst.result(None)?;
    if mode == "append" {
        dst.append_prefix(&mut out, req.s("text").map(|_| settings.0))?;
    }
    let written = {
        let mut sink = Sink {
            writer: &mut out,
            written: 0,
            max: req.num("max_input_bytes").unwrap_or(u64::MAX),
        };
        if req.selected_copy() {
            let Source::Stream(input) = &mut source else {
                return Err(Fault::arg("Missing file source."));
            };
            let mut buffered =
                io::BufWriter::with_capacity(crate::source::BLOCK, &mut *sink.writer);
            let mut staged = Sink {
                writer: &mut buffered,
                written: 0,
                max: sink.max,
            };
            filtered::deliver(req, scope, input, &mut staged, &mut receipt)?;
            staged.writer.flush()?;
            sink.written = staged.written;
        } else {
            source.deliver(req, scope, &mut sink)?;
            sink.writer.flush()?;
        }
        sink.written
    };
    if update {
        receipt["input_bytes"] = written.into();
    }
    receipt["source"] = source.describe(req);
    dst.finish(out, receipt, budget, || source.verify(scope))
}

fn text_settings(req: &Request, head: &[u8]) -> Result<(Encoding, bool)> {
    let enc = Encoding::detect(head, req.encoding)?;
    let marker = req.args.contains_key("bom")
        || req.s("mode") == Some("replace") && Encoding::marker(head).is_some();
    if marker && enc.legacy().is_some() {
        return Err(Fault::arg("A BOM requires UTF-8, UTF-16LE or UTF-16BE."));
    }
    Ok((enc, marker))
}

/// An incomplete final scalar may span consecutive reads. Reject all
/// malformed sequences, including an incomplete scalar at the real EOF.
fn utf8_window(bytes: &[u8], last: bool) -> Option<&str> {
    match simdutf8::compat::from_utf8(bytes) {
        Ok(text) => Some(text),
        Err(e) if !last && e.error_len().is_none() => {
            simdutf8::basic::from_utf8(&bytes[..e.valid_up_to()]).ok()
        }
        Err(_) => None,
    }
}

/// Copy validated UTF-8 without transcoding it into a second full buffer.
fn copy_utf8(
    input: &mut impl Read,
    out: &mut impl Write,
    invalid: impl Fn() -> Fault,
) -> Result<u64> {
    let mut buf = vec![0; crate::source::SCAN_BLOCK];
    let mut carried = 0;
    let mut total = 0;
    loop {
        let n = match input.read(&mut buf[carried..]) {
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            r => r?,
        };
        let used = carried + n;
        let text = utf8_window(&buf[..used], n == 0).ok_or_else(&invalid)?;
        if memchr::memchr(0, text.as_bytes()).is_some() {
            return Err(invalid());
        }
        if n == 0 {
            return Ok(total);
        }
        out.write_all(text.as_bytes())?;
        let complete = text.len();
        total += complete as u64;
        carried = used - complete;
        if carried != 0 {
            buf.copy_within(complete..used, 0);
        }
    }
}

/// Validate during the copy. In particular, a short trailing code unit in a
/// UTF-16 log must not be silently combined with the first appended byte.
fn copy_text(input: &mut impl Read, out: &mut impl Write, enc: Encoding) -> Result<u64> {
    use encoding_rs::DecoderResult;
    let invalid = || {
        Fault::data(format!(
            "Existing bytes are not {} text. Check encoding or append raw bytes.",
            enc.name()
        ))
    };
    let codec = match enc {
        Encoding::Utf8 => return copy_utf8(input, out, invalid),
        Encoding::Utf16Le => encoding_rs::UTF_16LE,
        Encoding::Utf16Be => encoding_rs::UTF_16BE,
        _ => enc.legacy().expect("legacy codec"),
    };
    let mut decoder = codec.new_decoder_without_bom_handling();
    let mut buf = vec![0u8; crate::source::BLOCK];
    let mut text = vec![0u8; crate::source::BLOCK];
    let mut total = 0;
    loop {
        let n = match input.read(&mut buf) {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            r => r?,
        };
        let mut chunk = &buf[..n];
        loop {
            let (state, consumed, produced) =
                decoder.decode_to_utf8_without_replacement(chunk, &mut text, n == 0);
            if memchr::memchr(0, &text[..produced]).is_some() {
                return Err(invalid());
            }
            chunk = &chunk[consumed..];
            match state {
                DecoderResult::InputEmpty => break,
                DecoderResult::OutputFull => continue,
                DecoderResult::Malformed(..) => return Err(invalid()),
            }
        }
        if n == 0 {
            return Ok(total);
        }
        out.write_all(&buf[..n])?;
        total += n as u64;
    }
}

#[cfg(test)]
mod text_copy_tests {
    use super::*;
    use std::io::Cursor;

    #[derive(Default)]
    struct Meter(Vec<u8>, usize);
    impl Write for Meter {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.extend_from_slice(bytes);
            self.1 += 1;
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    struct Pieces<'a>(&'a [u8], usize, bool);
    impl Read for Pieces<'_> {
        fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
            if self.2 {
                self.2 = false;
                return Err(io::ErrorKind::Interrupted.into());
            }
            let n = self.1.min(out.len());
            self.0.read(&mut out[..n])
        }
    }

    #[test]
    fn append_checks_utf8_across_partial_reads_and_preserves_bom_and_crlf() {
        let raw = "\u{feff}Aé中文🐾\r\n".repeat(117);
        for width in 1..=13 {
            let mut out = Vec::new();
            let size = copy_text(
                &mut Pieces(raw.as_bytes(), width, true),
                &mut out,
                Encoding::Utf8,
            )
            .unwrap();
            assert_eq!(size, raw.len() as u64);
            assert_eq!(out, raw.as_bytes());
            for bytes in [
                &b"A\0B"[..],
                b"A\xf0\x9f\x90",
                b"\xed\xa0\x80",
                b"A\xe0\n",
                b"\x80",
                b"\xc0\x80",
            ] {
                assert_eq!(
                    copy_text(
                        &mut Pieces(bytes, width, false),
                        &mut io::sink(),
                        Encoding::Utf8
                    )
                    .unwrap_err()
                    .code,
                    "INVALID_DATA"
                );
            }
        }
    }

    #[test]
    fn utf8_append_does_not_decode_and_rewrite_every_small_block() {
        let raw = vec![b'x'; 4 * crate::source::SCAN_BLOCK];
        let mut out = Meter::default();
        copy_text(&mut Cursor::new(&raw), &mut out, Encoding::Utf8).unwrap();
        assert_eq!(out.0, raw);
        assert_eq!(out.1, 4);
    }
}
