//! Reject targets whose basic ownership, sharing or stream semantics a new
//! sibling cannot reproduce. The lock protects against other SpanPaw updates.
use crate::error::{Fault, Result};
use std::{
    fs::{File, OpenOptions},
    io,
    path::Path,
};

fn check_links(count: u64) -> Result<()> {
    match count {
        0 => Err(Fault::conflict()),
        1 => Ok(()),
        _ => Err(Fault::unsupported(
            "Cannot replace a file with multiple hard links.",
        )),
    }
}
fn special() -> Fault {
    Fault::unsupported(
        "Cannot preserve this file's permissions or special metadata. Save a new file instead.",
    )
}

pub(super) fn validate(file: &File) -> Result<()> {
    let meta = file.metadata()?;
    if !meta.is_file() || meta.permissions().readonly() {
        return Err(Fault::denied());
    }
    details(file)
}

#[cfg(windows)]
fn details(file: &File) -> Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::*;
    let info = crate::scope::handle_info(file)?;
    check_links(u64::from(info.nNumberOfLinks))?;
    if info.dwFileAttributes & !(FILE_ATTRIBUTE_NORMAL | FILE_ATTRIBUTE_ARCHIVE) != 0 {
        return Err(special());
    }
    // Check for additional NTFS streams before replacing the default stream.
    // Treat any overflow or unavailable stream enumeration conservatively.
    let mut streams = [0u64; 128];
    // SAFETY: this buffer is 8-byte aligned, lives through the call and has
    // the exact size given below. A successful call fills a FILE_STREAM_INFO.
    let ok = unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileStreamInfo,
            streams.as_mut_ptr().cast(),
            std::mem::size_of_val(&streams) as u32,
        )
    };
    if ok == 0 || (streams[0] as u32) != 0 {
        return Err(special());
    }
    Ok(())
}

#[cfg(windows)]
pub(super) fn preserve(old: &File, new: &File) -> Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Security::*;
    fn descriptor(f: &File) -> Result<Vec<u32>> {
        let mut data = vec![0u32; 16384];
        let mut n = 0;
        // SAFETY: the file handle and aligned output buffer remain valid for
        // the call. A security descriptor longer than this fails closed.
        let ok = unsafe {
            GetKernelObjectSecurity(
                f.as_raw_handle(),
                OWNER_SECURITY_INFORMATION | GROUP_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                data.as_mut_ptr().cast(),
                (data.len() * 4) as u32,
                &mut n,
            )
        };
        if ok == 0 {
            return Err(special());
        }
        data.truncate((n as usize).div_ceil(4));
        Ok(data)
    }
    if descriptor(old)? != descriptor(new)? {
        return Err(special());
    }
    Ok(())
}

pub(super) fn lock(path: &Path) -> Result<File> {
    open_locked(path, false)
}

pub(super) fn lock_append(path: &Path) -> Result<File> {
    open_locked(path, true)
}

#[cfg(windows)]
fn open_locked(path: &Path, append: bool) -> Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::{Foundation::ERROR_SHARING_VIOLATION, Storage::FileSystem::*};
    // A staged update needs rename access. An append can deny renaming.
    OpenOptions::new()
        .read(true)
        .write(!append)
        .append(append)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .share_mode(if append {
            FILE_SHARE_READ
        } else {
            FILE_SHARE_READ | FILE_SHARE_DELETE
        })
        .open(path)
        .map_err(|e| {
            if e.raw_os_error() == Some(ERROR_SHARING_VIOLATION as i32)
                || e.kind() == io::ErrorKind::NotFound
            {
                Fault::conflict()
            } else {
                e.into()
            }
        })
}

#[cfg(unix)]
fn details(file: &File) -> Result<()> {
    use std::os::unix::fs::MetadataExt;
    let m = file.metadata()?;
    check_links(m.nlink())?;
    if m.mode() & 0o7000 != 0 {
        return Err(special());
    }
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        use std::os::fd::AsRawFd;
        // SAFETY: a null buffer with length zero only requests the list size.
        #[cfg(target_os = "linux")]
        let count = unsafe { libc::flistxattr(file.as_raw_fd(), std::ptr::null_mut(), 0) };
        #[cfg(target_os = "macos")]
        let count = unsafe { libc::flistxattr(file.as_raw_fd(), std::ptr::null_mut(), 0, 0) };
        if count != 0
            && !(count < 0 && io::Error::last_os_error().raw_os_error() == Some(libc::ENOTSUP))
        {
            return Err(special());
        }
    }
    Ok(())
}

#[cfg(unix)]
pub(super) fn preserve(old: &File, new: &File) -> Result<()> {
    use std::os::unix::fs::MetadataExt;
    let (a, b) = (old.metadata()?, new.metadata()?);
    if a.uid() != b.uid() || a.gid() != b.gid() {
        return Err(special());
    }
    details(new)?;
    new.set_permissions(a.permissions())?;
    Ok(())
}

#[cfg(unix)]
fn open_locked(path: &Path, append: bool) -> Result<File> {
    use std::os::{fd::AsRawFd, unix::fs::OpenOptionsExt};
    let file = OpenOptions::new()
        .read(true)
        .write(!append)
        .append(append)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(|e| {
            if e.kind() == io::ErrorKind::NotFound {
                Fault::conflict()
            } else {
                e.into()
            }
        })?;
    // SAFETY: file owns the live descriptor. Closing it releases the advisory lock.
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        let e = io::Error::last_os_error();
        return Err(if e.kind() == io::ErrorKind::WouldBlock {
            Fault::conflict()
        } else {
            e.into()
        });
    }
    Ok(file)
}

#[cfg(unix)]
pub(super) fn replace(
    staged: tempfile::TempPath,
    target: &Path,
    _stamp: &crate::scope::Stamp,
) -> Result<()> {
    staged.persist(target).map_err(|e| Fault::from(e.error))
}

#[cfg(windows)]
pub(super) fn replace(
    mut staged: tempfile::TempPath,
    target: &Path,
    stamp: &crate::scope::Stamp,
) -> Result<()> {
    use std::{
        mem::{offset_of, size_of},
        os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawHandle},
    };
    use windows_sys::Win32::Storage::FileSystem::*;
    // MoveFileEx cannot replace an open target. Keep the update lock through
    // the switch by using FileRenameInfoEx on the verified staging handle.
    let f = OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES | DELETE | FILE_WRITE_ATTRIBUTES)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(&staged)?;
    if crate::scope::version(&f)? != stamp.version() {
        return Err(Fault::conflict());
    }
    let attrs = FILE_BASIC_INFO {
        FileAttributes: FILE_ATTRIBUTE_NORMAL,
        ..Default::default()
    };
    // SAFETY: live handle, valid initialized record with its exact length.
    if unsafe {
        SetFileInformationByHandle(
            f.as_raw_handle(),
            FileBasicInfo,
            (&attrs as *const FILE_BASIC_INFO).cast(),
            size_of::<FILE_BASIC_INFO>() as u32,
        )
    } == 0
    {
        return Err(io::Error::last_os_error().into());
    }
    let name: Vec<u16> = target.as_os_str().encode_wide().collect();
    if name.len() > 32767 {
        return Err(Fault::denied());
    }
    let bytes = 2 * name.len();
    let len = size_of::<FILE_RENAME_INFO>() + bytes;
    let mut buf = vec![0usize; len.div_ceil(size_of::<usize>())];
    let info = buf.as_mut_ptr().cast::<FILE_RENAME_INFO>();
    const REPLACE_IF_EXISTS: u32 = 1;
    const POSIX_SEMANTICS: u32 = 2;
    // SAFETY: buf is pointer-aligned and zeroed (RootDirectory is NULL).
    // Its allocation covers the fixed header, every UTF-16 unit and padding.
    // Copy via the backing allocation, not the one-element trailing field.
    let ok = unsafe {
        (*info).Anonymous.Flags = REPLACE_IF_EXISTS | POSIX_SEMANTICS;
        (*info).FileNameLength = bytes as u32;
        let data = buf
            .as_mut_ptr()
            .cast::<u8>()
            .add(offset_of!(FILE_RENAME_INFO, FileName));
        std::ptr::copy_nonoverlapping(name.as_ptr().cast::<u8>(), data, bytes);
        SetFileInformationByHandle(f.as_raw_handle(), FileRenameInfoEx, info.cast(), len as u32)
    };
    if ok == 0 {
        let e = io::Error::last_os_error();
        if e.kind() == io::ErrorKind::InvalidInput || e.kind() == io::ErrorKind::Unsupported {
            return Err(Fault::unsupported(
                "The filesystem does not support guarded replacement. Create a new file.",
            ));
        }
        return Err(e.into());
    }
    staged.disable_cleanup(true);
    Ok(())
}
