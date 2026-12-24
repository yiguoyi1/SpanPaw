//! Optional data cloning for a fresh, unpublished sibling only.
use super::Stage;
use crate::error::{Fault, Result};
use std::{
    fs::File,
    io::{Seek, SeekFrom},
};

// Keep plans, previews and small edits on the regular streaming path.
// The caller has already established disjoint ranges of unchanged width.
const MIN_SIZE: u64 = 8 * 1024 * 1024;

impl Stage {
    pub(in crate::transfer) fn clone_for_patch(
        &mut self,
        src: &mut File,
        len: u64,
    ) -> Result<Option<&mut File>> {
        if len < MIN_SIZE
            || self.compared != Some(true)
            || self.digest.is_some()
            || self.written != 0
            || self.exact_size != Some(len)
        {
            return Ok(None);
        }
        let dst = self
            .temp
            .as_mut()
            .ok_or_else(Fault::conflict)?
            .as_file_mut();
        if !seed_with(src, dst, len, clone_prefix)? {
            return Ok(None);
        }
        // Receipts describe the logical size published, not physical disk I/O.
        self.written = len;
        Ok(Some(dst))
    }
}

#[cfg(target_os = "linux")]
fn clone_prefix(src: &File, dst: &File, len: u64) -> u64 {
    use std::os::fd::AsRawFd;
    // SAFETY: FICLONE takes two live file descriptors, no pointer arguments.
    // The private destination is a new sibling and is never the source.
    if unsafe { libc::ioctl(dst.as_raw_fd(), libc::FICLONE, src.as_raw_fd()) } == 0 {
        len
    } else {
        0
    }
}

#[cfg(windows)]
fn clone_prefix(src: &File, dst: &File, len: u64) -> u64 {
    use std::{mem::size_of, os::windows::io::AsRawHandle, ptr::null_mut};
    use windows_sys::Win32::{
        Storage::FileSystem::GetVolumeInformationByHandleW,
        System::{
            Ioctl::{DUPLICATE_EXTENTS_DATA, FSCTL_DUPLICATE_EXTENTS_TO_FILE},
            SystemServices::FILE_SUPPORTS_BLOCK_REFCOUNTING,
            IO::DeviceIoControl,
        },
    };
    let mut flags = 0;
    // SAFETY: only flags is requested. The handle and output live through the call.
    let ok = unsafe {
        GetVolumeInformationByHandleW(
            dst.as_raw_handle(),
            null_mut(),
            0,
            null_mut(),
            null_mut(),
            &mut flags,
            null_mut(),
            0,
        )
    };
    if ok == 0 || flags & FILE_SUPPORTS_BLOCK_REFCOUNTING == 0 || len > i64::MAX as u64 {
        return 0;
    }
    // ReFS requires cluster alignment and a pre-sized destination. Use a
    // common multiple of 4/64 KiB, and keep each request well below 4 GiB.
    let aligned = len / 65536 * 65536;
    if dst.set_len(len).is_err() {
        return 0;
    }
    let mut pos = 0;
    while pos < aligned {
        let bytes = (aligned - pos).min(1 << 30);
        let range = DUPLICATE_EXTENTS_DATA {
            FileHandle: src.as_raw_handle(),
            SourceFileOffset: pos as i64,
            TargetFileOffset: pos as i64,
            ByteCount: bytes as i64,
        };
        let mut returned = 0;
        // SAFETY: this synchronous request borrows two live handles, a fully
        // initialized input record and one output count. No output buffer.
        let ok = unsafe {
            DeviceIoControl(
                dst.as_raw_handle(),
                FSCTL_DUPLICATE_EXTENTS_TO_FILE,
                (&range as *const DUPLICATE_EXTENTS_DATA).cast(),
                size_of::<DUPLICATE_EXTENTS_DATA>() as u32,
                null_mut(),
                0,
                &mut returned,
                null_mut(),
            )
        };
        if ok == 0 {
            return 0;
        }
        pos += bytes;
    }
    aligned
}

#[cfg(not(any(windows, target_os = "linux")))]
fn clone_prefix(_src: &File, _dst: &File, _len: u64) -> u64 {
    0
}

fn seed_with(
    src: &mut File,
    dst: &mut File,
    len: u64,
    clone: impl FnOnce(&File, &File, u64) -> u64,
) -> Result<bool> {
    let shared = clone(src, dst, len);
    if shared == 0 {
        // A partial failure may have pre-sized the sibling or copied blocks.
        // Never let them leak into the ordinary streaming fallback.
        if dst.metadata()?.len() != 0 {
            dst.set_len(0)?;
        }
        dst.rewind()?;
        return Ok(false);
    }
    if shared > len || dst.metadata()?.len() != len || src.metadata()?.len() != len {
        return Err(Fault::conflict());
    }
    if shared < len {
        src.seek(SeekFrom::Start(shared))?;
        dst.seek(SeekFrom::Start(shared))?;
        super::copy::exact(src, dst, len - shared)?;
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn an_unaligned_end_is_copied_from_the_live_source() {
        let mut src = tempfile::tempfile().unwrap();
        let mut dst = tempfile::tempfile().unwrap();
        src.write_all(b"old and tail").unwrap();
        let seeded = seed_with(&mut src, &mut dst, 12, |_, mut dst, len| {
            dst.set_len(len).unwrap();
            dst.write_all(b"old and ").unwrap();
            8
        })
        .unwrap();
        assert!(seeded);
        dst.rewind().unwrap();
        let mut data = Vec::new();
        dst.read_to_end(&mut data).unwrap();
        assert_eq!(data, b"old and tail");
    }

    #[test]
    fn a_failed_clone_clears_partial_progress_before_fallback() {
        let mut src = tempfile::tempfile().unwrap();
        let mut dst = tempfile::tempfile().unwrap();
        src.write_all(b"original").unwrap();
        let seeded = seed_with(&mut src, &mut dst, 8, |_, mut dst, _| {
            dst.write_all(b"bad").unwrap();
            0
        })
        .unwrap();
        assert!(!seeded);
        assert_eq!(dst.metadata().unwrap().len(), 0);
        assert_eq!(dst.stream_position().unwrap(), 0);
        let bad = seed_with(&mut src, &mut dst, 8, |_, _, _| 8);
        assert_eq!(bad.unwrap_err().code, "VERSION_CONFLICT");
    }
}
