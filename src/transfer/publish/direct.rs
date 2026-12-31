//! In-place, opt-in append for small, materialized payloads only.
//! No rename, rollback or full-file content plan. Never retry a short write.
use super::{platform, Destination};
use crate::{
    budget::Budget,
    contract::Request,
    encoding::Encoding,
    error::{Fault, Result},
    scope::{self, Scope},
    transfer::{self, Source, INLINE_MAX},
};
use serde_json::{json, Value};
use std::io::{Read, Seek, SeekFrom, Write};

pub(in crate::transfer) fn append(req: &Request, scope: &Scope, budget: Budget) -> Result<Value> {
    if !scope.allows_write() || !scope.allow_edit {
        return Err(Fault::denied());
    }
    if req.s("mode") != Some("append")
        || req.s("if_version").is_none_or(str::is_empty)
        || req.s("text").is_some() == req.s("base64").is_some()
        || req.raw()
        || req.args.keys().any(|k| {
            !matches!(
                k.as_str(),
                "resource"
                    | "mode"
                    | "strategy"
                    | "text"
                    | "base64"
                    | "if_version"
                    | "expect_bytes"
                    | "max_bytes"
                    | "max_tokens"
                    | "max_input_bytes"
            )
        })
    {
        return Err(Fault::arg("Direct append needs if_version and inline UTF-8 text or base64. Use staged for a plan, backup, conversion or file source."));
    }
    // Direct appends bypass repacking. Base64 input also bypasses
    // format inference for ordinary byte copies.
    if transfer::structured::write_format(req)?.is_some()
        || req.s("base64").is_some() && transfer::structured::non_native(req.resource())
        || crate::image::change::supported(req.resource())
        || crate::archive::zip_name(req.resource())
        || crate::archive::gzip_name(req.resource()).is_some()
    {
        return Err(Fault::arg(
            "Use a regular log or byte file for direct append.",
        ));
    }
    let Source::Inline(data) = Source::new(req, scope, (Encoding::Utf8, false))? else {
        return Err(Fault::arg("Expected inline bytes."));
    };
    if data.len() > INLINE_MAX
        || req
            .num("max_input_bytes")
            .is_some_and(|n| n < data.len() as u64)
    {
        return Err(Fault::limit(
            "Direct input exceeds 64 KiB or max_input_bytes.",
        ));
    }
    let mut dst = Destination::open(req, scope, true)?;
    let old = dst.old.as_mut().ok_or_else(Fault::conflict)?;
    let start = old.stamp.len;
    let end = start
        .checked_add(data.len() as u64)
        .ok_or_else(|| Fault::limit("Result is too large."))?;
    let version = old.stamp.version();
    if req.s("text").is_some() {
        check_utf8_boundary(&mut old.file, start)?;
    }
    dst.check_size(end)?;
    let changed = !data.is_empty();
    // The version is a fixed-width ASCII tag. Reserve for every possible
    // value before the first irreversible write, including under a token cap.
    let mut receipt = json!({
        "v":1, "op":"write", "state":"done", "mode":"append", "strategy":"direct",
        "resource":req.resource(), "previous_version":version, "version":version,
        "previous_bytes":start, "result_bytes":end, "input_bytes":data.len(),
        "bytes_written":data.len(), "committed":changed, "changed":changed,
        "range_verified":changed
    });
    if start == 0 && req.s("text").is_some_and(|s| s.starts_with('\u{feff}')) {
        receipt["bom_as_data"] = true.into();
    }
    transfer::ensure_budget(budget, &receipt)?;
    if !changed {
        dst.check()?;
        return Ok(receipt);
    }
    if let Some(cap) = budget.token_limit() {
        let json = receipt.to_string();
        let (prefix, _) = json
            .rsplit_once(r#""version":""#)
            .ok_or_else(Fault::budget)?;
        let reserve = crate::tokens::with_variable_suffix(prefix, json.len() + 1 - prefix.len());
        if reserve as u64 > cap {
            return Err(Fault::budget());
        }
    }

    if let Some(ticket) = scope.recording() {
        let id = dst
            .old
            .as_ref()
            .ok_or_else(Fault::conflict)?
            .stamp
            .file_id();
        ticket.direct(dst.dst.name, id, start, &data)?;
    }
    let mut writer = platform::lock_append(&dst.dst.path)?;
    if scope::version(&writer)? != version {
        return Err(Fault::conflict());
    }
    platform::validate(&writer)?;
    dst.check()?;
    write_once(&mut writer, &data)?;
    writer.sync_all().map_err(|_| Fault::unknown())?;
    receipt["version"] = verified_version(&mut dst, writer, &data, end)
        .map_err(|_| Fault::unknown())?
        .into();
    Ok(receipt)
}

// Keep the original in-scope reader for the exact tail. On Windows,
// opening a second data reader after close can trigger an extra flush.
fn verified_version(
    dst: &mut Destination<'_>,
    writer: std::fs::File,
    data: &[u8],
    end: u64,
) -> Result<String> {
    let old = dst.old.as_mut().ok_or_else(Fault::unknown)?;
    let mut actual = vec![0; data.len()];
    old.file.seek(SeekFrom::Start(old.stamp.len))?;
    old.file.read_exact(&mut actual)?;
    if actual != data || old.file.metadata()?.len() != end {
        return Err(Fault::unknown());
    }
    // Last-write metadata may settle only after closing the Windows writer.
    // Unix can keep its advisory lock until the final name and stamp check.
    #[cfg(windows)]
    drop(writer);
    dst.dst.confirm(dst.scope)?;
    let stamp = dst.scope.publication_stamp(&dst.dst.path)?;
    if stamp.file_id() != old.stamp.file_id() || stamp.len != end || !stamp.matches(&old.file)? {
        return Err(Fault::unknown());
    }
    #[cfg(unix)]
    drop(writer);
    Ok(stamp.version())
}

fn write_once(out: &mut impl Write, bytes: &[u8]) -> Result<()> {
    match out.write(bytes) {
        Ok(n) if n == bytes.len() => Ok(()),
        _ => Err(Fault::unknown()),
    }
}

// Check only the BOM and the last scalar. Direct text explicitly assumes
// that earlier contents are already UTF-8. Staged text validates every byte.
fn check_utf8_boundary(file: &mut std::fs::File, len: u64) -> Result<()> {
    let mut buf = [0; 4];
    let head = &mut buf[..len.min(3) as usize];
    file.read_exact(head)?;
    if len <= 3 {
        return crate::encoding::utf8_boundary(head, len);
    }
    let mut boundary = [0; 7];
    boundary[..3].copy_from_slice(head);
    file.seek(SeekFrom::Start(len - 4))?;
    file.read_exact(&mut boundary[3..])?;
    crate::encoding::utf8_boundary(&boundary, len)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_writes_are_uncertain_and_never_rolled_back() {
        let mut file = [0; 2];
        let err = write_once(&mut file.as_mut_slice(), b"abcd").unwrap_err();
        assert_eq!(file, *b"ab");
        let body = err.response("write");
        assert_eq!(body["state"], "unknown");
        assert!(body["committed"].is_null());
        assert_eq!(body["error"]["code"], "COMMIT_UNKNOWN");
        assert_eq!(body["error"]["retryable"], false);
    }

    #[test]
    fn suffixes_cover_split_unicode_and_do_not_validate_older_bytes() {
        let mut f = tempfile::tempfile().unwrap();
        for text in ["", "雪", "🐾", "🐾a", "fn π", "测试🐾", "\u{feff}log\r\n"] {
            f.set_len(0).unwrap();
            f.rewind().unwrap();
            f.write_all(text.as_bytes()).unwrap();
            f.rewind().unwrap();
            check_utf8_boundary(&mut f, text.len() as u64).unwrap();
        }
        f.set_len(0).unwrap();
        f.rewind().unwrap();
        f.write_all(b"abcd\xffolder\n").unwrap();
        f.rewind().unwrap();
        check_utf8_boundary(&mut f, 11).unwrap();
        for invalid in [
            &b"\xfe\xffA\0"[..],
            b"\xe2",
            b"a\xe2\x82",
            b"tail\x80",
            b"o\xfe",
        ] {
            f.set_len(0).unwrap();
            f.rewind().unwrap();
            f.write_all(invalid).unwrap();
            f.rewind().unwrap();
            assert_eq!(
                check_utf8_boundary(&mut f, invalid.len() as u64)
                    .unwrap_err()
                    .code,
                "INVALID_DATA"
            );
        }
    }
}
