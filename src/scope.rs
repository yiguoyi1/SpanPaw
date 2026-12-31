//! Resolution and identity checks shared by all views and both transports.
use crate::error::{Fault, Result};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, Metadata, OpenOptions},
    path::{Component, Path, PathBuf},
};

#[derive(Clone)]
struct Roots {
    read: PathBuf,
    write: Option<PathBuf>,
    identity: [u8; 16],
}

pub(crate) struct Caches {
    pub checkpoints: crate::checkpoints::Cache,
    pub arrays: Option<crate::query::document::ArrayCache>,
    pub extraction: crate::extraction::Cache,
}

impl Caches {
    fn new(enabled: bool) -> Self {
        Self {
            checkpoints: Default::default(),
            arrays: enabled.then(Default::default),
            extraction: crate::extraction::Cache::new(enabled),
        }
    }
}

/// A background worker can never own the caller's mutation ticket.
enum Context {
    Session,
    Worker,
    Recording(Box<crate::receipt::Ticket>),
}

pub struct Scope {
    roots: Roots,
    pub mcp: bool,
    pub(crate) surface: crate::contract::Surface,
    pub allow_edit: bool,
    pub(crate) caches: Caches,
    context: Context,
}

/// On Windows hold the checked root without delete sharing for one batch.
/// On Unix an open directory can be renamed, so recheck it for every path.
/// Pipeline scheduling uses only check(), which never grants access.
pub(crate) struct Preflight<'a> {
    pub(crate) scope: &'a Scope,
    #[cfg(windows)]
    _root: File,
    #[cfg(windows)]
    parents: Vec<(PathBuf, File)>,
}
impl Preflight<'_> {
    /// Only enumerated paths. Every leaf still goes through the ordinary
    /// checked data open, including type, reparse and containment checks.
    pub(crate) fn open_input(&mut self, name: &str) -> Result<(PathBuf, File, Stamp)> {
        #[cfg(windows)]
        let path = self.pinned_path(name)?;
        #[cfg(not(windows))]
        let path = {
            let (p, directory) = self.scope.resolve_input(name)?;
            if directory {
                return Err(Fault::denied());
            }
            p
        };
        let (file, stamp) = self.scope.open_stamped(&path)?;
        Ok((path, file, stamp))
    }

    #[cfg(windows)]
    fn pinned_path(&mut self, name: &str) -> Result<PathBuf> {
        // Keep at most eight ancestors of the previous sibling. Each directory
        // is opened without following reparse points or sharing delete access.
        // Drop the old suffix immediately when descending a different branch.
        const MAX_PINNED: usize = 8;
        check_local(name)?;
        let mut path = self.scope.roots.read.clone();
        let mut parts = Path::new(name).components().peekable();
        let mut depth = 0;
        while let Some(part) = parts.next() {
            match part {
                Component::CurDir => continue,
                Component::Normal(n) => path.push(n),
                _ => return Err(Fault::denied()),
            }
            if parts.peek().is_none() {
                self.parents.truncate(depth);
                return Ok(path);
            }
            if depth >= MAX_PINNED {
                local_dir(&path)?;
            } else if self.parents.get(depth).is_none_or(|(p, _)| *p != path) {
                self.parents.truncate(depth);
                let handle = self.scope.open_dir(&path)?;
                self.parents.push((path.clone(), handle));
            }
            depth += 1;
        }
        Err(Fault::denied())
    }

    /// A size hint from the existing metadata lookup can guide read scheduling.
    /// The executor always checks the opened file again.
    pub(crate) fn check(&self, name: &str, write: bool) -> Result<Option<u64>> {
        #[cfg(not(windows))]
        let _root = self.scope.anchor()?;
        Ok(match self.scope.resolve_checked(name, write)?.1 {
            Entry::File(bytes) => Some(bytes),
            _ => None,
        })
    }
}

#[derive(PartialEq, Eq)]
enum Entry {
    Directory,
    File(u64),
    Absent,
}

// Lexical equality for version and selection bindings. A leading ./ must not break
// version pinning. Keep case and leave all authorization to Scope.
pub(crate) fn same_path(a: &str, b: &str) -> bool {
    fn parts(s: &str) -> impl Iterator<Item = Component<'_>> {
        Path::new(s)
            .components()
            .filter(|c| *c != Component::CurDir)
    }
    parts(a).eq(parts(b))
}

#[cfg(windows)]
fn equal_windows_names(a: &std::ffi::OsStr, b: &std::ffi::OsStr) -> bool {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Globalization::{CompareStringOrdinal, CSTR_EQUAL};
    if a.is_ascii() && b.is_ascii() {
        return a.eq_ignore_ascii_case(b);
    }
    let a: Vec<_> = a.encode_wide().collect();
    let b: Vec<_> = b.encode_wide().collect();
    // SAFETY: both UTF-16 slices live through the call. Input lengths are
    // bounded by the request size. Ordinal comparison does not expand ß to SS.
    unsafe {
        CompareStringOrdinal(a.as_ptr(), a.len() as i32, b.as_ptr(), b.len() as i32, 1)
            == CSTR_EQUAL
    }
}

#[cfg(windows)]
fn case_sensitive(dir: &File) -> bool {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::{
        Storage::FileSystem::{
            FileCaseSensitiveInfo, GetFileInformationByHandleEx, FILE_CASE_SENSITIVE_INFO,
        },
        System::SystemServices::FILE_CS_FLAG_CASE_SENSITIVE_DIR,
    };
    let mut info = FILE_CASE_SENSITIVE_INFO::default();
    // SAFETY: the open directory handle, output class, type and size agree.
    let ok = unsafe {
        GetFileInformationByHandleEx(
            dir.as_raw_handle(),
            FileCaseSensitiveInfo,
            std::ptr::from_mut(&mut info).cast(),
            std::mem::size_of_val(&info) as u32,
        )
    };
    // Older filesystems may not expose the flag. Reject an ambiguous pair.
    ok != 0 && info.Flags & FILE_CS_FLAG_CASE_SENSITIVE_DIR != 0
}

fn check_local(name: &str) -> Result<()> {
    if name.contains("://") {
        return Err(Fault::unsupported("Remote resources are disabled."));
    }
    if name.is_empty() || name.contains('\0') || name.starts_with(r"\\") || name.starts_with("//") {
        return Err(Fault::denied());
    }
    if name.split(['\\', '/']).any(|part| part == "..") {
        let mut err = Fault::denied();
        err.message = "Use a local path without '..' components.".into();
        return Err(err);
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum Access {
    Content,
    Directory,
    Publication,
}

fn checked_open(p: &Path, access: Access, root: &Path) -> Result<(File, Metadata)> {
    let dir = access == Access::Directory;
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
            // Attribute-only handles do not reliably block renames even
            // without FILE_SHARE_DELETE. Request traversal (no listing) so
            // the checked directory participates in Windows share checks.
            opts.access_mode(FILE_READ_ATTRIBUTES | FILE_TRAVERSE)
                .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE);
        } else if access == Access::Publication {
            // This handle is only used for identity, time, size and containment.
            // Readers and checks of readable sources still request data access.
            opts.access_mode(FILE_READ_ATTRIBUTES);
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
            return Err(name_mismatch(&f));
        }
        // The handle supplies a canonical path. On the usual exact spelling
        // there is no need to reopen the name just to canonicalize it again.
        // Still check the actual handle's containment, even on the fast path.
        let actual = OsString::from_wide(&buf[..n]);
        let actual = Path::new(&actual);
        if !actual.starts_with(root) || (actual != p && fs::canonicalize(p)? != actual) {
            return Err(name_mismatch(&f));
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
            return Err(name_mismatch(&f));
        }
    }
    Ok((f, m))
}

fn file_open(p: &Path, access: Access, root: &Path) -> Result<File> {
    checked_open(p, access, root).map(|(f, _)| f)
}

#[cfg(windows)]
pub(crate) fn handle_info(
    f: &File,
) -> Result<windows_sys::Win32::Storage::FileSystem::BY_HANDLE_FILE_INFORMATION> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
    };
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: f is a live handle and info is writable and correctly aligned.
    if unsafe { GetFileInformationByHandle(f.as_raw_handle(), &mut info) } == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(info)
}

// A concurrent replacement can unlink an open file between opening it
// and checking its name. Reject the handle in either case. Only a proven
// unlink changes the error from a scope violation to a version conflict.
fn name_mismatch(f: &File) -> Fault {
    #[cfg(windows)]
    let unlinked = handle_info(f).is_ok_and(|info| info.nNumberOfLinks == 0);
    #[cfg(unix)]
    let unlinked = {
        use std::os::unix::fs::MetadataExt;
        f.metadata().is_ok_and(|m| m.nlink() == 0)
    };
    if unlinked {
        Fault::conflict()
    } else {
        Fault::denied()
    }
}

pub fn identity(f: &File) -> Result<[u8; 16]> {
    #[cfg(windows)]
    let (volume, index) = {
        let info = handle_info(f)?;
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
// Version already includes identity, length and mtime. Additionally check the
// metadata change time so that restoring an old mtime won't revive cached positions or evidence.
#[cfg(unix)]
pub(crate) fn change_time(file: &File) -> Option<(i64, i64)> {
    use std::os::unix::fs::MetadataExt;
    let m = file.metadata().ok()?;
    Some((m.ctime(), m.ctime_nsec()))
}
#[cfg(windows)]
pub(crate) fn change_time(file: &File) -> Option<(i64, i64)> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        FileBasicInfo, GetFileInformationByHandleEx, FILE_BASIC_INFO,
    };
    let mut info = FILE_BASIC_INFO::default();
    // SAFETY: the handle is live; the class, output type and its size agree.
    let ok = unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileBasicInfo,
            std::ptr::from_mut(&mut info).cast(),
            std::mem::size_of::<FILE_BASIC_INFO>() as u32,
        )
    };
    (ok != 0 && info.ChangeTime != 0).then_some((info.ChangeTime, 0))
}

#[derive(Debug, PartialEq, Eq)]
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
    pub(crate) fn file_id(&self) -> [u8; 16] {
        self.id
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
        let root_id = identity(&file_open(&root, Access::Directory, &root)?)?;
        let caching = mcp && std::env::var_os("SPANPAW_NO_CACHE").is_none();
        let mut scope = Self {
            roots: Roots {
                read: root,
                write: None,
                identity: root_id,
            },
            mcp,
            surface: if mcp {
                Default::default()
            } else {
                crate::contract::Surface::CLI
            },
            allow_edit: !mcp,
            caches: Caches::new(caching),
            context: Context::Session,
        };
        scope.roots.write = if !mcp {
            Some(scope.roots.read.clone())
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
        self.roots.write.is_some()
    }
    /// Human- and machine-readable write grant. Never advertise a host path.
    pub fn write_root(&self) -> Result<Option<String>> {
        self.roots
            .write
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
        self.roots
            .write
            .as_ref()
            .is_some_and(|root| p.starts_with(root))
    }
    fn check(&self, p: &Path) -> Result<()> {
        if !fs::canonicalize(p)?.starts_with(&self.roots.read) {
            return Err(Fault::denied());
        }
        Ok(())
    }
    fn anchor(&self) -> Result<File> {
        let root = self.open_dir(&self.roots.read)?;
        if identity(&root)? != self.roots.identity {
            return Err(Fault::denied());
        }
        Ok(root)
    }
    pub(crate) fn preflight(&self) -> Result<Preflight<'_>> {
        Ok(Preflight {
            scope: self,
            #[cfg(windows)]
            _root: self.anchor()?,
            #[cfg(windows)]
            parents: Vec::new(),
        })
    }
    /// Only a destination's final path component may be missing.
    pub fn resolve(&self, name: &str, write: bool) -> Result<PathBuf> {
        let _root = self.anchor()?;
        self.resolve_checked(name, write).map(|(path, _)| path)
    }
    fn resolve_checked(&self, name: &str, write: bool) -> Result<(PathBuf, Entry)> {
        let (path, entry) = self.walk(name, write)?;
        if write {
            let parent = path.parent().ok_or_else(Fault::denied)?;
            let resolved = fs::canonicalize(parent)?;
            if !resolved.starts_with(&self.roots.read) || !self.can_create(&resolved) {
                return Err(Fault::denied());
            }
        } else {
            self.check(&path)?;
        }
        Ok((path, entry))
    }
    /// A rejection-only check for an output and another planned path.
    /// Never use it to grant access or to bind a version reference.
    pub(crate) fn output_conflict(&self, a: &str, b: &str) -> Result<bool> {
        if same_path(a, b) {
            return Ok(true);
        }
        #[cfg(windows)]
        {
            let (Some(x), Some(y)) = (Path::new(a).file_name(), Path::new(b).file_name()) else {
                return Ok(false);
            };
            // Only candidate aliases need to open their authorized parents.
            if equal_windows_names(x, y) {
                let (_, left, _) = self.destination(a)?;
                // The second leaf need not exist, and may be a read outside
                // the write grant. Compare only the two live parent directories.
                let parent = Path::new(b)
                    .parent()
                    .and_then(Path::to_str)
                    .ok_or_else(Fault::denied)?;
                let (dir, _) = self.walk(if parent.is_empty() { "." } else { parent }, false)?;
                let right = self.open_dir(&dir)?;
                return Ok(
                    identity(&left)? == identity(&right)? && (x == y || !case_sensitive(&left))
                );
            }
        }
        Ok(false)
    }
    /// Keep the parent that proved containment. Its live canonical path must
    /// be within the (possibly narrower) canonical write grant. The presence
    /// bit is for early errors only, never permission to overwrite a file.
    pub(crate) fn destination(&self, name: &str) -> Result<(PathBuf, File, bool)> {
        let root = self.anchor()?;
        let (path, entry) = self.walk(name, true)?;
        let dir = path.parent().ok_or_else(Fault::denied)?;
        let grant = self.roots.write.as_deref().ok_or_else(Fault::denied)?;
        let parent = if dir == self.roots.read && grant == self.roots.read {
            root
        } else {
            file_open(dir, Access::Directory, grant)?
        };
        Ok((path, parent, entry != Entry::Absent))
    }
    // Resource opens the file or directory and checks the actual handle.
    pub(crate) fn resolve_input(&self, name: &str) -> Result<(PathBuf, bool)> {
        let _root = self.anchor()?;
        let (path, entry) = self.walk(name, false)?;
        Ok((path, entry == Entry::Directory))
    }
    // Called only under a checked, live root. Check every component and
    // retain the result of the final lookup for both reads and writes.
    fn walk(&self, name: &str, write: bool) -> Result<(PathBuf, Entry)> {
        check_local(name)?;
        let input = Path::new(name);
        let relative = if input.is_absolute() {
            if self.mcp {
                return Err(Fault::denied());
            }
            #[cfg(windows)]
            let prefix = self
                .roots
                .read
                .to_str()
                .and_then(|s| s.strip_prefix(r"\\?\"))
                .map(Path::new)
                .unwrap_or(&self.roots.read);
            #[cfg(not(windows))]
            let prefix = &self.roots.read;
            input.strip_prefix(prefix).map_err(|_| Fault::denied())?
        } else {
            input
        };
        let mut path = self.roots.read.clone();
        let mut entry = Entry::Directory;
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
                    if is_link(&m) {
                        return Err(Fault::denied());
                    }
                    entry = if m.is_dir() {
                        Entry::Directory
                    } else if m.is_file() && last {
                        Entry::File(m.len())
                    } else {
                        return Err(Fault::denied());
                    };
                }
                Err(e) if write && last && e.kind() == std::io::ErrorKind::NotFound => {
                    entry = Entry::Absent;
                }
                Err(e) => return Err(e.into()),
            }
        }
        if write && (!self.can_create(&path) || path == self.roots.read) {
            return Err(Fault::denied());
        }
        Ok((path, entry))
    }
    // Use the metadata already obtained from the checked live handle.
    pub fn open_stamped(&self, p: &Path) -> Result<(File, Stamp)> {
        let (file, meta) = checked_open(p, Access::Content, &self.roots.read)?;
        let stamp = Stamp::read(&file, &meta)?;
        Ok((file, stamp))
    }
    /// Only for new siblings and their final names. This does not grant a
    /// content handle and must not be used to validate a readable input.
    pub(crate) fn publication_stamp(&self, p: &Path) -> Result<Stamp> {
        let (file, meta) = checked_open(p, Access::Publication, &self.roots.read)?;
        Stamp::read(&file, &meta)
    }
    // Preserve the entire grant. Mutable reader caches and the journal
    // ticket belong to one execution and must never cross a worker boundary.
    fn isolated(&self, context: Context) -> Self {
        Self {
            roots: self.roots.clone(),
            mcp: self.mcp,
            surface: self.surface,
            allow_edit: self.allow_edit,
            caches: Caches::new(false),
            context,
        }
    }
    pub fn for_batch_worker(&self) -> Self {
        self.isolated(Context::Worker)
    }
    pub(crate) fn is_worker(&self) -> bool {
        matches!(self.context, Context::Worker)
    }
    pub(crate) fn for_recording(&self, ticket: crate::receipt::Ticket) -> Self {
        self.isolated(Context::Recording(Box::new(ticket)))
    }
    pub(crate) fn recording(&self) -> Option<&crate::receipt::Ticket> {
        match &self.context {
            Context::Recording(ticket) => Some(ticket),
            _ => None,
        }
    }
    pub(crate) fn into_ticket(self) -> Option<Box<crate::receipt::Ticket>> {
        match self.context {
            Context::Recording(ticket) => Some(ticket),
            _ => None,
        }
    }
    pub fn open_file(&self, p: &Path) -> Result<File> {
        file_open(p, Access::Content, &self.roots.read)
    }
    pub fn open_dir(&self, p: &Path) -> Result<File> {
        file_open(p, Access::Directory, &self.roots.read)
    }
    pub fn relative(&self, p: &Path) -> Result<String> {
        let path = p
            .strip_prefix(&self.roots.read)
            .map_err(|_| Fault::denied())?;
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
    #[cfg(windows)]
    #[test]
    fn preflight_and_publication_hold_their_directory_until_drop() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("root");
        std::fs::create_dir_all(root.join("out")).unwrap();
        let scope = Scope::open(&root, false, None).unwrap();
        let preflight = scope.preflight().unwrap();
        let old = temp.path().join("old");
        assert_eq!(
            std::fs::rename(&root, &old).unwrap_err().raw_os_error(),
            Some(32)
        );
        drop(preflight);

        let (_, parent, _) = scope.destination("out/file").unwrap();
        let src = root.join("out");
        let dst = root.join("moved");
        assert_eq!(
            std::fs::rename(&src, &dst).unwrap_err().raw_os_error(),
            Some(32)
        );
        drop(parent);
        std::fs::rename(&src, &dst).unwrap();
        std::fs::rename(&root, &old).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn publication_metadata_never_needs_a_content_reader() {
        use std::io::Read;
        let root = std::env::var_os("TEST_TMPDIR")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let dir = tempfile::tempdir_in(root).unwrap();
        fs::write(dir.path().join("stage.bin"), b"value").unwrap();
        let scope = Scope::open(dir.path(), false, None).unwrap();
        let path = scope.resolve("stage.bin", false).unwrap();
        let (mut handle, meta) =
            checked_open(&path, Access::Publication, &scope.roots.read).unwrap();
        let stamp = Stamp::read(&handle, &meta).unwrap();
        assert_eq!(
            stamp.version(),
            scope.open_stamped(&path).unwrap().1.version()
        );
        assert_eq!(
            handle.read(&mut [0]).unwrap_err().kind(),
            std::io::ErrorKind::PermissionDenied
        );
    }

    #[test]
    fn a_second_request_must_see_a_replaced_root_and_keep_the_write_grant() {
        let tmp = tempfile::tempdir_in(
            std::env::var_os("TEST_TMPDIR")
                .map(PathBuf::from)
                .unwrap_or_else(std::env::temp_dir),
        )
        .unwrap();
        let root = tmp.path().join("root");
        fs::create_dir_all(root.join("out")).unwrap();
        fs::write(root.join("in"), b"1").unwrap();
        let scope = Scope::open(&root, true, Some("out")).unwrap();
        {
            let verified = scope.preflight().unwrap();
            verified.check("in", false).unwrap();
            verified.check("out/data", true).unwrap();
            assert!(verified.check("data", true).is_err());
        }
        let (_, parent, exists) = scope.destination("out/data").unwrap();
        assert!(!exists);
        drop(parent);
        assert!(scope.destination("data").is_err());
        fs::write(root.join("out/data"), b"present").unwrap();
        assert!(scope.destination("out/data").unwrap().2);
        fs::rename(&root, tmp.path().join("old")).unwrap();
        fs::create_dir_all(root.join("out")).unwrap();
        fs::write(root.join("in"), b"2").unwrap();
        assert!(scope.resolve_input("in").is_err());
        assert!(scope.destination("out/data").is_err());
        assert!(scope
            .preflight()
            .and_then(|p| p.check("in", false))
            .is_err());
    }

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
