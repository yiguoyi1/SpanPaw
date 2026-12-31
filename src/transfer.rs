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
use std::io::{self, Read, Seek, SeekFrom, Write};

const PIPE_DEFAULT: u64 = 64 * 1024 * 1024;
pub(crate) const INLINE_MAX: usize = 64 * 1024;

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
/// A byte selection need never fetch an unrelated tail. Grow the buffer
/// only for long contiguous file transfers, retaining the stream defaults.
fn transfer_block(input: &mut Input, remain: u64) -> Result<&[u8]> {
    if !input.is_pipe() && remain >= crate::source::SCAN_BLOCK as u64 {
        input.scan_block()
    } else {
        input.fill_up_to(remain)
    }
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
    /// Only sizes known without consuming the source. Pipes, filtered
    /// copies and line windows retain their streaming validation.
    fn transfer_len(&self, req: &Request) -> Result<Option<u64>> {
        let size = match self {
            Self::Inline(bytes) => bytes.len() as u64,
            Self::Stream(input) => {
                let Some(len) = input.len.filter(|_| !req.selected_copy()) else {
                    return Ok(None);
                };
                match req.selection()? {
                    None => len,
                    Some(("bytes", span)) => {
                        if span.start == span.end || span.end > len {
                            return Err(short());
                        }
                        span.end - span.start
                    }
                    _ => return Ok(None),
                }
            }
        };
        if req.num("max_input_bytes").is_some_and(|cap| size > cap) {
            return Err(too_large());
        }
        Ok(Some(size))
    }

    /// Only for a version-guarded equal-size replacement. Stop at the first
    /// different block. Delivery can reuse that block or seek back to the
    /// start of the file selection. Neither pipes nor filters enter here.
    fn equals<R: Read + Seek>(
        &mut self,
        req: &Request,
        original: &mut R,
        len: u64,
    ) -> Result<bool> {
        if len == 0 {
            return Ok(true);
        }
        let mut scratch = vec![0; len.min(crate::source::SCAN_BLOCK as u64) as usize];
        let mut matches = |data: &[u8], original: &mut R| -> Result<bool> {
            for part in data.chunks(scratch.len()) {
                let before = &mut scratch[..part.len()];
                original
                    .read_exact(before)
                    .map_err(|err| match err.kind() {
                        io::ErrorKind::UnexpectedEof => Fault::conflict(),
                        _ => err.into(),
                    })?;
                if before != part {
                    return Ok(false);
                }
            }
            Ok(true)
        };
        let input = match self {
            Self::Inline(bytes) => return matches(bytes, original),
            Self::Stream(input) => input,
        };
        let start = req.selection()?.map_or(0, |(_, span)| span.start);
        let mut segment = |offset: u64, mut left: u64| -> Result<bool> {
            input.seek(start + offset)?;
            if offset != 0 {
                original.seek(SeekFrom::Start(offset))?;
            }
            while left > 0 {
                let part = transfer_block(input, left)?;
                if part.is_empty() {
                    return Err(Fault::conflict());
                }
                let n = left.min(part.len() as u64) as usize;
                if !matches(&part[..n], original)? {
                    return Ok(false);
                }
                input.advance(n);
                left -= n as u64;
            }
            Ok(true)
        };
        // A different prefix or suffix proves a change. If both match,
        // compare the entire interior too, without rereading either end.
        let edge = crate::source::BLOCK as u64;
        if len < 4 * edge {
            return segment(0, len);
        }
        Ok(segment(0, edge)? && segment(len - edge, edge)? && segment(edge, len - 2 * edge)?)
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
    // A complete line selected from inside a file may begin with bytes
    // that look like a signature only after export.
    fn deliver(
        &mut self,
        req: &Request,
        scope: &Scope,
        sink: &mut Sink<'_>,
        mut on_literal: impl FnMut() -> Result<()>,
    ) -> Result<()> {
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
            let mut send_lines = |sink: &mut Sink<'_>, data: &[u8]| {
                if sink.written == 0 && span.start != 0 && Encoding::marker(data).is_some() {
                    on_literal()?;
                }
                sink.send(data)
            };
            let mut buf = Vec::new();
            let mut index = 0;
            // A pipe's input cap counts skipped bytes too. Preserve its
            // one-shot behavior and use block skipping only on files.
            let mut scan = if !input.is_pipe() && span.start != 0 {
                // Only reuse previously verified text positions on a version-
                // guarded transfer. A raw copy never creates new checkpoints.
                if scope.mcp && req.s("if_source_version").is_some() {
                    if let Some(points) = scope
                        .caches
                        .checkpoints
                        .take(input, crate::checkpoints::Layout::Lines)?
                    {
                        index = points.seek(input, span.start)?;
                        scope.caches.checkpoints.remember(points);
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
                        send_lines(sink, &bounded[..n])?;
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
                    send_lines(sink, &buf)?;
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
                let block = transfer_block(input, remain)?;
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
    let check = |receipt: &mut Value| -> Result<()> {
        if req.s("lines").is_some() {
            // A pipe can reveal its encoding only after reading the BOM.
            // Test every possible label before emitting irreversible bytes.
            let candidates = match &req.encoding {
                Some(hint) => std::slice::from_ref(hint),
                None => &[Encoding::Utf8, Encoding::Utf16Le, Encoding::Utf16Be][..],
            };
            for enc in candidates {
                receipt["source"]["encoding"] = enc.name().into();
                ensure_budget(budget, receipt)?;
            }
        } else {
            ensure_budget(budget, receipt)?;
        }
        Ok(())
    };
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
        check(&mut receipt)?;
    }
    let mut stdout = io::stdout().lock();
    let mut sink = Sink {
        writer: &mut stdout,
        written: 0,
        max: req.num("max_input_bytes").unwrap_or(u64::MAX),
    };
    let result = source
        .deliver(req, scope, &mut sink, || {
            // Recheck before the first byte only if the selected line
            // actually needs the extra field. Ordinary receipts still fit.
            receipt["bom_as_data"] = true.into();
            if show {
                check(&mut receipt)?;
            }
            Ok(())
        })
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
    match req.s("strategy") {
        Some("direct") => return publish::direct::append(req, scope, budget),
        Some("staged") if req.s("mode") == Some("append") => {}
        Some(_) => {
            return Err(Fault::arg(
                "Use strategy staged or direct with mode append.",
            ))
        }
        None => {}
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
    let make_source = |head: &[u8], receipt: &mut Value| -> Result<_> {
        let (encoding, bom) = text_settings(req, head)?;
        let source = Source::new(req, scope, (encoding, bom))?;
        if let (Some(_), Source::Inline(bytes)) = (req.s("text"), &source) {
            if update || req.encoding.is_some() || bom {
                receipt["encoding"] = encoding.name().into();
            }
            let retained = if mode == "append" { head } else { &[] };
            if !bom
                && Encoding::marker(retained).is_none()
                && crate::delimited::starts_with_marker(retained, bytes)
            {
                receipt["bom_as_data"] = true.into();
            }
        }
        receipt["source"] = source.describe(req);
        Ok((source, encoding))
    };
    let mut receipt = json!({"v":1,"op":"write","state":"done","mode":mode,"resource":req.resource(),"committed":true});
    if req.raw() {
        if req.s("if_source_version").is_some() || req.num("expect_bytes").is_some() {
            return Err(Fault::arg(
                "Raw output cannot enforce expected length or source version.",
            ));
        }
        let (source, _) = make_source(&[], &mut receipt)?;
        return raw(req, scope, budget, source, receipt);
    }
    let mut dst = publish::Destination::open(req, scope, update)?;
    if directory {
        return dst.directory(receipt, budget);
    }
    let mut prefix = [0u8; 3];
    let head = if update && req.s("text").is_some() {
        let (file, len) = dst.original()?;
        let head = &mut prefix[..len.min(3) as usize];
        file.read_exact(head)?;
        &*head
    } else {
        &[][..]
    };
    let (mut source, encoding) = make_source(head, &mut receipt)?;
    receipt["bytes_written"] = 0.into();
    receipt["version"] = Value::Null;
    ensure_budget(budget, &receipt)?;
    let input_size = source.transfer_len(req)?;
    let mut unchanged = None;
    let mut out = if mode == "append" {
        dst.append_stage(input_size, req.s("text").map(|_| encoding))?
    } else if let (Some(size), "replace", false) = (input_size, mode, dst.plan()) {
        // Reject an impossible contract before comparing two large files.
        dst.check_size(size)?;
        let (old, len) = dst.original()?;
        if size == len {
            let same = source.equals(req, old, len)?;
            unchanged = same.then_some(len);
            dst.compared(len, !same)?
        } else {
            dst.result(input_size)?
        }
    } else {
        dst.result(input_size)?
    };
    let written = if let Some(n) = unchanged {
        n
    } else {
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
            source.deliver(req, scope, &mut sink, || {
                if mode != "append" || dst.original_stamp()?.len == 0 {
                    receipt["bom_as_data"] = true.into();
                }
                Ok(())
            })?;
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
    fn byte_copies_stop_at_the_requested_end_and_equal_replacements_skip_staging() {
        let tmp = tempfile::tempdir_in(
            std::env::var_os("TEST_TMPDIR")
                .map(std::path::PathBuf::from)
                .unwrap_or_else(std::env::temp_dir),
        )
        .unwrap();
        let scope = Scope::open(tmp.path(), false, None).unwrap();
        let do_write = |args: Value| {
            let opts = args.as_object().unwrap().clone();
            let budget = Budget::new(&opts);
            let req = Request::parse(crate::contract::Op::Write, opts, false).unwrap();
            publish::STAGES.set(0);
            crate::source::LOADED.set(0);
            write(&req, &scope, budget).unwrap()
        };
        let file = tmp.path().join("source.bin");
        let mut raw = vec![b'x'; 3 * crate::source::SCAN_BLOCK + 17];
        raw[16] = b'y';
        std::fs::write(&file, &raw).unwrap();
        let copied = do_write(json!({"resource":"chunk","from":"source.bin","bytes":"2:17"}));
        assert_eq!(copied["bytes_written"], 15);
        assert_eq!(std::fs::read(tmp.path().join("chunk")).unwrap(), raw[2..17]);
        assert_eq!(crate::source::LOADED.get(), 15);
        let target = tmp.path().join("target.bin");
        std::fs::write(&target, &raw).unwrap();
        let version = crate::scope::version(&std::fs::File::open(&target).unwrap()).unwrap();
        let args = json!({"resource":"target.bin","from":"source.bin","mode":"replace","if_version":version,"backup":"orig"});
        let same = do_write(args.clone());
        assert_eq!(same["committed"], false);
        assert_eq!(same["version"], version);
        assert_eq!(same["input_bytes"], raw.len());
        assert_eq!(crate::source::LOADED.get(), raw.len() as u64);
        assert_eq!(publish::STAGES.get(), 0);
        let old = raw.clone();
        *raw.last_mut().unwrap() = b'z';
        std::fs::write(&file, &raw).unwrap();
        let changed = do_write(args);
        assert_eq!(changed["committed"], true);
        assert_eq!(changed["bytes_written"], raw.len());
        // A changed suffix need not read two full files before writing.
        assert!(crate::source::LOADED.get() <= (raw.len() + 2 * crate::source::BLOCK) as u64);
        assert_eq!(std::fs::read(target).unwrap(), raw);
        assert_eq!(std::fs::read(tmp.path().join("orig")).unwrap(), old);
        // Equal ends still require a full interior comparison. The tail is
        // relative to the selected range, not the end of the source file.
        let target = tmp.path().join("target.bin");
        let version = crate::scope::version(&std::fs::File::open(&target).unwrap()).unwrap();
        let mut wrapped = vec![b'a'; 33];
        wrapped.extend_from_slice(&raw);
        wrapped.extend_from_slice(b"not selected");
        std::fs::write(&file, &wrapped).unwrap();
        let select = json!({"resource":"target.bin","from":"source.bin","mode":"replace",
            "bytes":format!("33:{}", 33 + raw.len()),"if_version":version});
        assert_eq!(do_write(select.clone())["committed"], false);
        assert_eq!(crate::source::LOADED.get(), raw.len() as u64);
        wrapped[33 + raw.len() / 2] = b'm';
        std::fs::write(&file, &wrapped).unwrap();
        assert_eq!(do_write(select)["committed"], true);
        assert_eq!(std::fs::read(target).unwrap(), wrapped[33..33 + raw.len()]);
    }

    #[test]
    fn known_transfer_sizes_reject_before_staging_or_reading_a_large_source() {
        let tmp = tempfile::tempdir_in(
            std::env::var_os("TEST_TMPDIR")
                .map(std::path::PathBuf::from)
                .unwrap_or_else(std::env::temp_dir),
        )
        .unwrap();
        let scope = Scope::open(tmp.path(), false, None).unwrap();
        let path = tmp.path().join("target.log");
        std::fs::write(&path, vec![b'x'; 1 << 20]).unwrap();
        std::fs::write(tmp.path().join("source"), vec![b'a'; 2 << 20]).unwrap();
        let version = crate::scope::version(&std::fs::File::open(&path).unwrap()).unwrap();
        let request = |mut args: Value| {
            args["if_version"] = json!(version);
            if args.get("mode").is_none() {
                args["mode"] = json!("append");
            }
            args["resource"] = json!("target.log");
            let opts = args.as_object().unwrap().clone();
            let budget = Budget::new(&opts);
            let req = Request::parse(crate::contract::Op::Write, opts, false).unwrap();
            publish::STAGES.set(0);
            crate::source::LOADED.set(0);
            write(&req, &scope, budget)
        };
        for (args, code) in [
            (json!({"from":"source","expect_bytes":0}), "INVALID_DATA"),
            (
                json!({"from":"source","bytes":"0:1048576","mode":"replace","expect_bytes":10}),
                "INVALID_DATA",
            ),
            (
                json!({"from":"source","bytes":"4:19","expect_bytes":15}),
                "INVALID_DATA",
            ),
            (
                json!({"from":"source","bytes":"0:9999999"}),
                "INVALID_ARGUMENT",
            ),
            (json!({"from":"source","max_input_bytes":1}), "INPUT_LIMIT"),
            (json!({"text":"㊣","expect_bytes":1}), "INVALID_DATA"),
            (json!({"base64":"YWI=","max_input_bytes":1}), "INPUT_LIMIT"),
        ] {
            assert_eq!(request(args).unwrap_err().code, code);
            assert_eq!(publish::STAGES.get(), 0);
            assert_eq!(crate::source::LOADED.get(), 0);
        }
        let noop = request(json!({"base64":"","backup":"none"})).unwrap();
        assert_eq!(noop["committed"], false);
        assert_eq!(noop["version"], version);
        assert_eq!(publish::STAGES.get(), 0);
        assert!(!tmp.path().join("none").exists());
        assert_eq!(std::fs::read(&path).unwrap(), vec![b'x'; 1 << 20]);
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
