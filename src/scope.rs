//! Resolution and identity checks shared by all views and both transports.
use crate::error::{Fault, Result};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, Metadata, OpenOptions},
    path::{Component, Path, PathBuf},
};

pub struct Scope {
    root: PathBuf,
    writable: Option<PathBuf>,
    pub mcp: bool,
    pub allow_edit: bool,
    pub checkpoints: crate::checkpoints::Cache,
    pub extraction: crate::extraction::Cache,
    root_id: [u8; 16],
}

fn check_local(name: &str) -> Result<()> {
    if name.contains("://") {
        return Err(Fault::unsupported("Remote resources are disabled."));
    }
    if name.is_empty()
        || name.contains('\0')
        || name.starts_with(r"\\")
        || name.starts_with("//")
        || name.split(['\\', '/']).any(|part| part == "..")
    {
        return Err(Fault::denied());
    }
    #[cfg(windows)]
    {
        let bytes = name.as_bytes();
        let part = if bytes.get(1) == Some(&b':') && bytes[0].is_ascii_alphabetic() {
            if !matches!(bytes.get(2), Some(b'\\' | b'/')) {
                return Err(Fault::denied());
            }
            &name[2..]
        } else {
            if name.starts_with(['\\', '/']) {
                return Err(Fault::denied());
            }
            name
        };
        for s in part
            .split(['\\', '/'])
            .filter(|s| !s.is_empty() && *s != ".")
        {
            let stem = s
                .split('.')
                .next()
                .unwrap_or_default()
                .trim_end()
                .to_ascii_uppercase();
            if s.contains([':', '*', '?', '"', '<', '>', '|'])
                || s.ends_with([' ', '.'])
                || matches!(
                    stem.as_str(),
                    "CON" | "AUX" | "NUL" | "PRN" | "CONIN$" | "CONOUT$" | "CLOCK$"
                )
                || (stem.starts_with("COM") || stem.starts_with("LPT"))
                    && matches!(
                        &stem[3..],
                        "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                    )
            {
                return Err(Fault::denied());
            }
        }
    }
    Ok(())
}

pub fn is_link(m: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    {
        m.is_symlink()
    }
}

fn local_dir(p: &Path) -> Result<()> {
    let m = fs::symlink_metadata(p)?;
    if is_link(&m) || !m.is_dir() {
        return Err(Fault::denied());
    }
    Ok(())
}

fn checked_open(p: &Path, dir: bool, root: &Path) -> Result<(File, Metadata)> {
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::*;
        opts.custom_flags(
            FILE_FLAG_OPEN_REPARSE_POINT | if dir { FILE_FLAG_BACKUP_SEMANTICS } else { 0 },
        );
        if dir {
            // Hold the parent in place during create and publish, including on Windows.
            opts.access_mode(FILE_READ_ATTRIBUTES)
                .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE);
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(
            libc::O_NOFOLLOW | libc::O_NONBLOCK | if dir { libc::O_DIRECTORY } else { 0 },
        );
    }
    let f = opts.open(p)?;
    let m = f.metadata()?;
    if is_link(&m) || if dir { !m.is_dir() } else { !m.is_file() } {
        return Err(Fault::denied());
    }
    #[cfg(windows)]
    {
        use std::{
            ffi::OsString,
            os::windows::{ffi::OsStringExt, io::AsRawHandle},
        };
        use windows_sys::Win32::Storage::FileSystem::GetFinalPathNameByHandleW;
        let final_path = |buf: &mut [u16]| {
            // SAFETY: f remains open and buf has the indicated writable length.
            unsafe {
                GetFinalPathNameByHandleW(f.as_raw_handle(), buf.as_mut_ptr(), buf.len() as u32, 0)
                    as usize
            }
        };
        let mut short = [0u16; 512];
        let mut n = final_path(&mut short);
        let mut long;
        let buf: &[u16] = if n >= short.len() {
            if n > 32768 {
                return Err(Fault::denied());
            }
            long = vec![0u16; n + 1];
            n = final_path(&mut long);
            &long
        } else {
            &short
        };
        if n == 0 || n >= buf.len() {
            return Err(Fault::denied());
        }
        // The handle supplies a canonical path. On the usual exact spelling
        // there is no need to reopen the name just to canonicalize it again.
        // Still check the actual handle's containment, even on the fast path.
        let actual = OsString::from_wide(&buf[..n]);
        let actual = Path::new(&actual);
        if !actual.starts_with(root) || (actual != p && fs::canonicalize(p)? != actual) {
            return Err(Fault::denied());
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let canonical = fs::canonicalize(p)?;
        if !canonical.starts_with(root) {
            return Err(Fault::denied());
        }
        let by_name = fs::symlink_metadata(&canonical)?;
        if (m.dev(), m.ino()) != (by_name.dev(), by_name.ino()) {
            return Err(Fault::denied());
        }
    }
    Ok((f, m))
}

fn file_open(p: &Path, dir: bool, root: &Path) -> Result<File> {
    checked_open(p, dir, root).map(|(f, _)| f)
}

pub fn identity(f: &File) -> Result<[u8; 16]> {
    #[cfg(windows)]
    let (volume, index) = {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{
            GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
        };
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: f is a live handle and info is writable and correctly aligned.
        if unsafe { GetFileInformationByHandle(f.as_raw_handle(), &mut info) } == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        (
            info.dwVolumeSerialNumber as u64,
            ((info.nFileIndexHigh as u64) << 32) | info.nFileIndexLow as u64,
        )
    };
    #[cfg(unix)]
    let (volume, index) = {
        use std::os::unix::fs::MetadataExt;
        let m = f.metadata()?;
        (m.dev(), m.ino())
    };
    let mut buf = [0; 16];
    buf[..8].copy_from_slice(&volume.to_le_bytes());
    buf[8..].copy_from_slice(&index.to_le_bytes());
    Ok(buf)
}

pub fn tag(bytes: impl AsRef<[u8]>) -> String {
    URL_SAFE_NO_PAD.encode(&Sha256::digest(bytes)[..16])
}
pub(crate) fn member_tag(outer: &str, name: &str, bytes: &[u8]) -> String {
    // Outer versions are fixed-width and validated member names cannot
    // contain NUL. Feed the expanded bytes directly, without a second copy.
    let digest = Sha256::new()
        .chain_update(b"SpanPaw/Member/v1\0")
        .chain_update(outer)
        .chain_update(name)
        .chain_update([0])
        .chain_update(bytes)
        .finalize();
    URL_SAFE_NO_PAD.encode(&digest[..16])
}
#[derive(PartialEq, Eq)]
pub(crate) struct Stamp {
    id: [u8; 16],
    pub len: u64,
    modified: std::time::SystemTime,
}
impl Stamp {
    fn read(f: &File, m: &Metadata) -> Result<Self> {
        Ok(Self {
            id: identity(f)?,
            len: m.len(),
            modified: m.modified()?,
        })
    }
    pub fn version(&self) -> String {
        // Keep the existing v1 version tokens and saved cursors compatible.
        tag(format!("{:?}:{}:{:?}", self.id, self.len, self.modified))
    }
    pub fn matches(&self, f: &File) -> Result<bool> {
        // The open handle still refers to the very same file. Re-read its
        // mutable metadata. The separate fresh open below checks the name.
        let meta = f.metadata()?;
        Ok(self.len == meta.len() && self.modified == meta.modified()?)
    }
}
pub fn version(f: &File) -> Result<String> {
    Ok(Stamp::read(f, &f.metadata()?)?.version())
}

impl Scope {
    pub fn open(root: &Path, mcp: bool, write_root: Option<&str>) -> Result<Self> {
        check_local(root.to_str().ok_or_else(Fault::denied)?)?;
        let abs = std::path::absolute(root)?;
        for component in abs.ancestors() {
            if component.has_root() {
                local_dir(component)?;
            }
        }
        let root = fs::canonicalize(&abs)?;
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStrExt;
            use std::path::Prefix;
            use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
            use windows_sys::Win32::System::WindowsProgramming::DRIVE_REMOTE;
            if !matches!(root.components().next(),Some(Component::Prefix(p)) if matches!(p.kind(),Prefix::VerbatimDisk(_)|Prefix::Disk(_)))
            {
                return Err(Fault::denied());
            }
            let drive = root.ancestors().last().ok_or_else(Fault::denied)?;
            let raw: Vec<u16> = drive.as_os_str().encode_wide().chain([0]).collect();
            // SAFETY: drive is a NUL-terminated UTF-16 path.
            if unsafe { GetDriveTypeW(raw.as_ptr()) } == DRIVE_REMOTE {
                return Err(Fault::denied());
            }
        }
        let root_id = identity(&file_open(&root, true, &root)?)?;
        let mut scope = Self {
            root,
            writable: None,
            mcp,
            allow_edit: !mcp,
            checkpoints: Default::default(),
            extraction: crate::extraction::Cache::new(
                mcp && std::env::var_os("SPANPAW_NO_CACHE").is_none(),
            ),
            root_id,
        };
        scope.writable = if !mcp {
            Some(scope.root.clone())
        } else if let Some(path) = write_root {
            let p = scope.resolve(path, false)?;
            local_dir(&p)?;
            Some(fs::canonicalize(p)?)
        } else {
            None
        };
        Ok(scope)
    }

    pub fn allows_write(&self) -> bool {
        self.writable.is_some()
    }
    /// Human- and machine-readable write grant. Never advertise a host path.
    pub fn write_root(&self) -> Result<Option<String>> {
        self.writable
            .as_deref()
            .map(|path| {
                let name = self.relative(path)?;
                Ok(if name.is_empty() {
                    ".".to_owned()
                } else {
                    name
                })
            })
            .transpose()
    }
    pub fn can_create(&self, p: &Path) -> bool {
        self.writable
            .as_ref()
            .is_some_and(|root| p.starts_with(root))
    }
    fn check(&self, p: &Path) -> Result<()> {
        if !fs::canonicalize(p)?.starts_with(&self.root) {
            return Err(Fault::denied());
        }
        Ok(())
    }
    /// Only a destination's final path component may be missing.
    pub fn resolve(&self, name: &str, write: bool) -> Result<PathBuf> {
        let (path, _) = self.resolve_parts(name, write)?;
        if !write {
            self.check(&path)?;
        }
        Ok(path)
    }
    // Used only by Resource. Both possible opens perform containment
    // checks on the live handle before exposing any file data.
    pub(crate) fn resolve_input(&self, name: &str) -> Result<(PathBuf, bool)> {
        self.resolve_parts(name, false)
    }
    fn resolve_parts(&self, name: &str, write: bool) -> Result<(PathBuf, bool)> {
        check_local(name)?;
        if identity(&file_open(&self.root, true, &self.root)?)? != self.root_id {
            return Err(Fault::denied());
        }
        let input = Path::new(name);
        let relative = if input.is_absolute() {
            if self.mcp {
                return Err(Fault::denied());
            }
            #[cfg(windows)]
            let prefix = self
                .root
                .to_str()
                .and_then(|s| s.strip_prefix(r"\\?\"))
                .map(Path::new)
                .unwrap_or(&self.root);
            #[cfg(not(windows))]
            let prefix = &self.root;
            input.strip_prefix(prefix).map_err(|_| Fault::denied())?
        } else {
            input
        };
        let mut path = self.root.clone();
        let mut is_directory = true;
        let mut parts = relative.components().peekable();
        while let Some(part) = parts.next() {
            match part {
                Component::CurDir => continue,
                Component::Normal(n) => path.push(n),
                _ => return Err(Fault::denied()),
            }
            let last = parts.peek().is_none();
            match fs::symlink_metadata(&path) {
                Ok(m) => {
                    is_directory = m.is_dir();
                    if is_link(&m) || !is_directory && (!m.is_file() || !last) {
                        return Err(Fault::denied());
                    }
                }
                Err(e) if write && last && e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
        }
        if write {
            if !self.can_create(&path) || path == self.root {
                return Err(Fault::denied());
            }
            let parent = path.parent().ok_or_else(Fault::denied)?;
            self.check(parent)?;
            if !self.can_create(&fs::canonicalize(parent)?) {
                return Err(Fault::denied());
            }
        }
        Ok((path, is_directory))
    }
    // Use the metadata already obtained from the checked live handle.
    pub fn open_stamped(&self, p: &Path) -> Result<(File, Stamp)> {
        let (file, meta) = checked_open(p, false, &self.root)?;
        let stamp = Stamp::read(&file, &meta)?;
        Ok((file, stamp))
    }
    pub fn for_inspection(&self) -> Self {
        Self {
            root: self.root.clone(),
            writable: self.writable.clone(),
            mcp: self.mcp,
            allow_edit: self.allow_edit,
            root_id: self.root_id,
            checkpoints: Default::default(),
            extraction: crate::extraction::Cache::new(false),
        }
    }
    pub fn open_file(&self, p: &Path) -> Result<File> {
        file_open(p, false, &self.root)
    }
    pub fn open_dir(&self, p: &Path) -> Result<File> {
        file_open(p, true, &self.root)
    }
    pub fn relative(&self, p: &Path) -> Result<String> {
        let path = p.strip_prefix(&self.root).map_err(|_| Fault::denied())?;
        let s = path
            .to_str()
            .ok_or_else(|| Fault::unsupported("Non-UTF-8 path."))?;
        #[cfg(windows)]
        let s = s.replace('\\', "/");
        Ok(if s == "-" {
            "./-".to_owned()
        } else {
            s.to_owned()
        })
    }
}

#[cfg(test)]
mod stamp_tests {
    use super::*;
    use std::io::Write;
    #[test]
    fn comparisons_retain_the_wire_version_and_detect_replaced_names() {
        let root = std::env::var_os("TEST_TMPDIR")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let dir = tempfile::tempdir_in(root).unwrap();
        let path = dir.path().join("report.txt");
        fs::write(&path, b"unchanged").unwrap();
        let scope = Scope::open(dir.path(), false, None).unwrap();
        let resolved = scope.resolve("report.txt", false).unwrap();
        let (f, stamp) = scope.open_stamped(&resolved).unwrap();
        let expected = tag(format!(
            "{:?}:{}:{:?}",
            identity(&f).unwrap(),
            9,
            f.metadata().unwrap().modified().unwrap()
        ));
        assert_eq!(stamp.version(), expected);
        assert!(stamp.matches(&f).unwrap());
        OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap()
            .write_all(b"!")
            .unwrap();
        assert!(!stamp.matches(&f).unwrap());
        fs::rename(&path, dir.path().join("moved.txt")).unwrap();
        fs::write(&path, b"unchanged").unwrap();
        let (_, replacement) = scope.open_stamped(&resolved).unwrap();
        assert_ne!(replacement.id, stamp.id);
    }
}
