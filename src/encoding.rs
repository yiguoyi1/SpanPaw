//! Decode textual views after locating boundaries in the original byte stream.
use crate::error::{Fault, Result};

/// Shared character ranges for layout-aware PDF text and Windows OCR.
pub(crate) fn han(c: char) -> bool {
    matches!(c, '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{f900}'..='\u{faff}'
        | '\u{20000}'..='\u{2fa1f}' | '\u{30000}'..='\u{3347f}')
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoding {
    Utf8,
    Utf16Le,
    Utf16Be,
    Gbk,
    Gb18030,
    Windows1252,
}

impl Encoding {
    pub fn parse(name: &str) -> Result<Self> {
        match name {
            "utf-8" => Ok(Self::Utf8),
            "utf-16le" => Ok(Self::Utf16Le),
            "utf-16be" => Ok(Self::Utf16Be),
            "gbk" => Ok(Self::Gbk),
            "gb18030" => Ok(Self::Gb18030),
            "windows-1252" => Ok(Self::Windows1252),
            _ => Err(Fault::arg(
                "Use utf-8, utf-16le, utf-16be, gbk, gb18030 or windows-1252.",
            )),
        }
    }
    pub fn marker(data: &[u8]) -> Option<Self> {
        match data {
            [0xff, 0xfe, ..] => Some(Self::Utf16Le),
            [0xfe, 0xff, ..] => Some(Self::Utf16Be),
            [0xef, 0xbb, 0xbf, ..] => Some(Self::Utf8),
            _ => None,
        }
    }

    pub fn marker_len(data: &[u8]) -> usize {
        match Self::marker(data) {
            None => 0,
            Some(Self::Utf8) => 3,
            Some(_) => 2,
        }
    }

    pub fn detect(head: &[u8], hint: Option<Self>) -> Result<Self> {
        let marker = Self::marker(head);
        if marker.is_some() && hint.is_some() && marker != hint {
            return Err(Fault::data(
                "Requested encoding conflicts with the byte order mark.",
            ));
        }
        Ok(marker.or(hint).unwrap_or(Self::Utf8))
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Utf8 => "utf-8",
            Self::Utf16Le => "utf-16le",
            Self::Utf16Be => "utf-16be",
            Self::Gbk => "gbk",
            Self::Gb18030 => "gb18030",
            Self::Windows1252 => "windows-1252",
        }
    }

    pub fn is_wide(self) -> bool {
        matches!(self, Self::Utf16Le | Self::Utf16Be)
    }
    pub fn legacy(self) -> Option<&'static encoding_rs::Encoding> {
        match self {
            Self::Gbk => Some(encoding_rs::GBK),
            Self::Gb18030 => Some(encoding_rs::GB18030),
            Self::Windows1252 => Some(encoding_rs::WINDOWS_1252),
            _ => None,
        }
    }
    /// Encode only the replacement fragment. BOMs belong to the document.
    pub(crate) fn encode(self, text: &str) -> Result<Vec<u8>> {
        match self {
            Self::Utf8 => Ok(text.as_bytes().to_vec()),
            Self::Utf16Be | Self::Utf16Le => Ok(text
                .encode_utf16()
                .flat_map(|u| {
                    if self == Self::Utf16Le {
                        u.to_le_bytes()
                    } else {
                        u.to_be_bytes()
                    }
                })
                .collect()),
            _ => {
                let codec = self.legacy().expect("legacy encoding");
                let (bytes, _, lossy) = codec.encode(text);
                if lossy
                    || codec
                        .decode_without_bom_handling_and_without_replacement(&bytes)
                        .as_deref()
                        != Some(text)
                {
                    return Err(Fault::data(format!(
                        "Replacement cannot round-trip as {}.",
                        self.name()
                    )));
                }
                Ok(bytes.into_owned())
            }
        }
    }
    /// Length in the original encoding. Legacy values were verified for a
    /// lossless round trip before offsets, snippets or cursors can use this.
    pub fn source_len(self, text: &str) -> usize {
        match self {
            Self::Utf8 => text.len(),
            Self::Utf16Le | Self::Utf16Be => text.encode_utf16().count() * 2,
            Self::Windows1252 => text.chars().count(),
            Self::Gbk | Self::Gb18030 if text.is_ascii() => text.len(),
            Self::Gbk | Self::Gb18030 => self.legacy().unwrap().encode(text).0.len(),
        }
    }
    /// Drop only an incomplete trailing GB sequence at a non-final read
    /// boundary. A malformed sequence within the page still fails decoding.
    pub fn complete_prefix(self, bytes: &[u8]) -> usize {
        if !matches!(self, Self::Gbk | Self::Gb18030) {
            return bytes.len();
        }
        let mut i = 0;
        while i < bytes.len() {
            if (0x81..=0xfe).contains(&bytes[i]) {
                let width =
                    if self == Self::Gb18030 && bytes.get(i + 1).is_some_and(u8::is_ascii_digit) {
                        4
                    } else {
                        2
                    };
                if i + width > bytes.len() {
                    return i;
                }
                i += width;
            } else {
                i += 1;
            }
        }
        i
    }

    pub(crate) fn line_breaks(self) -> (&'static [u8], &'static [u8]) {
        match self {
            Self::Utf16Le => (b"\r\0", b"\n\0"),
            Self::Utf16Be => (b"\0\r", b"\0\n"),
            _ => (b"\r", b"\n"),
        }
    }

    pub fn line_end(self, pending: &[u8], block: &[u8]) -> Option<usize> {
        self.find_break(pending, block, false)
    }

    /// Number of new bytes through LF or, for delimited rows, CR. Check
    /// whole UTF-16 units, including one split across two pipe reads.
    pub(crate) fn find_break(self, pending: &[u8], block: &[u8], allow_cr: bool) -> Option<usize> {
        if !self.is_wide() {
            return if allow_cr {
                memchr::memchr2(b'\r', b'\n', block)
            } else {
                memchr::memchr(b'\n', block)
            }
            .map(|i| i + 1);
        }
        let (cr, lf) = self.line_breaks();
        let is_break = |pair: &[u8]| pair == lf || (allow_cr && pair == cr);
        let split = pending.len() % 2;
        if split == 1 && is_break(&[*pending.last()?, *block.first()?]) {
            return Some(1);
        }
        block[split..]
            .chunks_exact(2)
            .position(is_break)
            .map(|i| split + (i + 1) * 2)
    }

    /// Only offset zero may have a BOM. Never insert replacement characters.
    pub fn decode(self, buf: &mut Vec<u8>, offset: u64) -> Result<()> {
        self.decode_at(buf, offset, offset == 0)
    }

    pub(crate) fn decode_at(self, buf: &mut Vec<u8>, offset: u64, file_start: bool) -> Result<()> {
        if self == Self::Utf8 {
            if file_start && buf.starts_with(b"\xef\xbb\xbf") {
                buf.drain(..3);
            }
            return Ok(());
        }
        let invalid = || {
            Fault::data(format!(
                "Invalid {} content starting at byte {offset}. Use bytes.",
                self.name()
            ))
        };
        if let Some(codec) = self.legacy() {
            if buf.is_ascii() {
                return Ok(());
            }
            let text = codec
                .decode_without_bom_handling_and_without_replacement(buf)
                .ok_or_else(invalid)?;
            // Some noncanonical sequences decode to a character whose preferred
            // bytes have a different length. Refuse ambiguous source positions.
            let (raw, _, lossy) = codec.encode(&text);
            if lossy || raw.as_ref() != buf.as_slice() {
                return Err(Fault::data(format!("Non-round-tripping {} input at byte {offset}. Use bytes to preserve the source.",self.name())));
            }
            *buf = text.into_owned().into_bytes();
            return Ok(());
        }
        if buf.len() % 2 != 0 {
            return Err(invalid());
        }
        let skip = if file_start && Self::marker(buf) == Some(self) {
            2
        } else {
            0
        };
        let raw = buf.get(skip..).ok_or_else(invalid)?;
        let units = raw.chunks_exact(2).map(|bytes| {
            let pair = [bytes[0], bytes[1]];
            if self == Self::Utf16Le {
                u16::from_le_bytes(pair)
            } else {
                u16::from_be_bytes(pair)
            }
        });
        let mut text = String::with_capacity(raw.len());
        for ch in char::decode_utf16(units) {
            text.push(ch.map_err(|_| invalid())?);
        }
        *buf = text.into_bytes();
        Ok(())
    }
}

// A complete UTF-8 suffix suffices only for an explicitly append-only file.
// This makes no claim about the validity of bytes before the last scalar.
pub(crate) fn utf8_boundary(sample: &[u8], len: u64) -> Result<()> {
    if matches!(
        Encoding::marker(sample),
        Some(Encoding::Utf16Le | Encoding::Utf16Be)
    ) {
        return Err(Fault::data("Expected an append-only UTF-8 file."));
    }
    let tail = &sample[sample.len().saturating_sub(4)..];
    let first = tail
        .iter()
        .position(|b| b & 0xc0 != 0x80)
        .unwrap_or(tail.len());
    if (len != 0 && first == tail.len())
        || (first != 0 && len <= 4)
        || std::str::from_utf8(&tail[first..]).is_err()
    {
        return Err(Fault::data(
            "Invalid or incomplete UTF-8 at the append boundary.",
        ));
    }
    Ok(())
}
