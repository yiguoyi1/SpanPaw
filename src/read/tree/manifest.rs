//! Scope-check the directory listing and each open, including ignore files.
//! Inherit rules through the authorized root only. No global Git configuration.
use crate::{
    contract::Request,
    error::{Fault, Result},
    inspect,
    scope::{self, Scope},
    source::{FileCheck, Input, Opened, Scan, BLOCK},
};
use ignore::gitignore::{Gitignore, GitignoreBuilder};
use sha2::{Digest, Sha256};
use std::{
    collections::VecDeque,
    ops::Range,
    path::{Path, PathBuf},
};

const MAX_FILES: usize = 4096;
const MAX_ENTRIES: usize = 50_000;
const MAX_NAMES: usize = 16 * 1024 * 1024;
const MAX_RULE_BYTES: usize = 1024 * 1024;
const MAX_RULES: usize = 4096;
const MAX_DEPTH: usize = 64;
// Windows benefits from amortizing the cost of checked opens over 128
// handles. Larger windows also delay the first hit and hold unused files.
pub(super) const OPEN_FILES: usize = if cfg!(windows) { 128 } else { 96 };

pub(super) struct Source {
    pub name: String,
    pub version: String,
    handle: Option<Opened>,
    pub count: Option<u64>,
}

impl Source {
    pub(super) fn needs_handle(&self) -> bool {
        self.handle.is_none()
    }
    pub(super) fn open(&mut self, req: &Request, scan: &Scan) -> Result<Input> {
        Ok(self.handle.take().ok_or_else(Fault::conflict)?.buffered(
            scan.clone(),
            req.encoding,
            BLOCK,
        ))
    }
}

struct Inventory<'a> {
    scope: &'a Scope,
    scan: &'a Scan,
    include: Gitignore,
    bookmark: Option<(PathBuf, String)>,
    rules: Vec<Gitignore>,
    entries: usize,
    names: usize,
    rule_bytes: usize,
    rule_count: usize,
    files: Vec<String>,
}

fn glob(root: &Path, pattern: &str) -> Result<Gitignore> {
    let invalid =
        || Fault::arg("Use one relative file glob like *.rs or sub/**/*.rs, with / separators.");
    if pattern.len() > 1024
        || pattern.trim() != pattern
        || pattern.starts_with(['!', '#'])
        || pattern.contains(['\\', '\0', '\n', '\r', ':'])
        || pattern.split('/').any(|s| matches!(s, "" | "." | ".."))
    {
        return Err(invalid());
    }
    let mut builder = GitignoreBuilder::new(root);
    builder.allow_unclosed_class(false);
    builder.add_line(None, pattern).map_err(|_| invalid())?;
    builder.build().map_err(|_| invalid())
}

// A bookmark must not become a new input to its own cursor. Compare real
// parents (also for different path casing on Windows), then use the same
// spelling as the traversal so the existing glob and ignore rules apply.
fn bookmark(scope: &Scope, req: &Request, dir: &Path) -> Result<Option<(PathBuf, String)>> {
    let Some(name) = req.s("save_next") else {
        return Ok(None);
    };
    let path = scope.resolve(name, true)?;
    let parent = path.parent().ok_or_else(Fault::denied)?.canonicalize()?;
    let root = dir.canonicalize()?;
    let file = path
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(Fault::denied)?;
    if (file.eq_ignore_ascii_case(".ignore") || file.eq_ignore_ascii_case(".gitignore"))
        && (parent.starts_with(&root) || root.starts_with(&parent))
    {
        return Err(Fault::arg(
            "Do not save a search bookmark as an ignore file.",
        ));
    }
    Ok(parent
        .strip_prefix(root)
        .ok()
        .map(|relative| (dir.join(relative), file.to_owned())))
}

impl Inventory<'_> {
    fn ignore(&mut self, dir: &Path, name: &str) -> Result<()> {
        let file = self.scope.relative(&dir.join(name))?;
        let mut input = Input::open(self.scope, &file, self.scan.clone(), None)?;
        let limit = || {
            Fault::limit(
                "Directory ignore files exceed 1 MiB or 4096 rules. Choose a narrower directory.",
            )
        };
        let len = input
            .len
            .filter(|&n| n <= (MAX_RULE_BYTES - self.rule_bytes) as u64)
            .ok_or_else(limit)? as usize;
        self.rule_bytes += len;
        if self.scan.remaining() < len as u64 {
            return Err(Fault::scan());
        }
        let bytes = input.bytes(len)?;
        if bytes.len() != len {
            return Err(Fault::conflict());
        }
        input.verify(self.scope)?;
        let invalid = || Fault::data("Invalid local ignore file. Check UTF-8 and glob syntax.");
        let text = std::str::from_utf8(&bytes).map_err(|_| invalid())?;
        let mut builder = GitignoreBuilder::new(dir);
        for line in text.trim_start_matches('\u{feff}').lines() {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            self.rule_count += 1;
            if self.rule_count > MAX_RULES {
                return Err(limit());
            }
            builder.add_line(None, line).map_err(|_| invalid())?;
        }
        self.rules.push(builder.build().map_err(|_| invalid())?);
        Ok(())
    }

    fn ignore_if_present(&mut self, dir: &Path, name: &str) -> Result<()> {
        match self.ignore(dir, name) {
            Err(err) if err.code == "NOT_FOUND" => Ok(()),
            result => result,
        }
    }

    fn ignored(&self, path: &Path, is_dir: bool) -> bool {
        self.rules
            .iter()
            .rev()
            .map(|set| set.matched(path, is_dir))
            .find(|m| !m.is_none())
            .is_some_and(|m| m.is_ignore())
    }

    fn selected(&self, path: &Path, is_dir: bool) -> bool {
        (is_dir || self.include.matched(path, false).is_ignore()) && !self.ignored(path, is_dir)
    }

    // A request for "src" rooted at the repository inherits the repository's
    // ignores. A server rooted at "src" must never inspect the repository.
    fn ancestors(&mut self, dir: &Path) -> Result<bool> {
        let mut chain = Vec::new();
        let mut child = dir;
        while !self.scope.relative(child)?.is_empty() {
            if chain.len() >= MAX_DEPTH {
                return Err(Fault::limit(
                    "Search root is more than 64 levels below the granted root.",
                ));
            }
            let parent = child.parent().ok_or_else(Fault::denied)?;
            chain.push((parent, child));
            child = parent;
        }
        for (parent, child) in chain.into_iter().rev() {
            for file in [".gitignore", ".ignore"] {
                self.ignore_if_present(parent, file)?;
            }
            if self.ignored(child, true) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn directory(&mut self, dir: &Path, depth: usize) -> Result<()> {
        let limit = || {
            Fault::limit("Tree exceeds 64 levels, 50000 entries, 16 MiB of names or 4096 selected files. Narrow the directory or glob.")
        };
        if depth > MAX_DEPTH {
            return Err(limit());
        }
        let (entries, _) = inspect::directory(self.scope, dir, None)?;
        // Count the future entry only if we actually visit its parent. Even a
        // hidden or excluded name consumes listing capacity on the next page.
        let bookmark = self
            .bookmark
            .take_if(|(parent, _)| parent.as_path() == dir)
            .map(|(_, name)| name);
        if let Some(name) = &bookmark {
            self.entries += 1;
            self.names += name.len();
        }
        self.entries += entries.len();
        self.names += entries.iter().map(|e| e.name.len()).sum::<usize>();
        if self.entries > MAX_ENTRIES || self.names > MAX_NAMES {
            return Err(limit());
        }
        let inherited = self.rules.len();
        for name in [".gitignore", ".ignore"] {
            if let Some(entry) = entries.iter().find(|e| e.name == name) {
                if entry.kind != "file" {
                    return Err(Fault::denied());
                }
                self.ignore(dir, name)?;
            } else if entries.iter().any(|e| e.name.eq_ignore_ascii_case(name)) {
                // As for ancestors, let the filesystem decide whether the
                // conventional name opens this differently spelled entry.
                self.ignore_if_present(dir, name)?;
            }
        }
        if bookmark
            .is_some_and(|name| !name.starts_with('.') && self.selected(&dir.join(name), false))
        {
            return Err(Fault::arg(
                "Save the bookmark outside the search or use a name the glob excludes.",
            ));
        }
        for entry in entries {
            let is_dir = entry.kind == "directory";
            if entry.name.starts_with('.') || !is_dir && entry.kind != "file" {
                continue;
            }
            let path = dir.join(&entry.name);
            if !self.selected(&path, is_dir) {
                continue;
            }
            if is_dir {
                self.directory(&path, depth + 1)?;
            } else {
                let name = self.scope.relative(&path)?;
                self.names += name.len() - entry.name.len();
                if self.files.len() >= MAX_FILES || self.names > MAX_NAMES {
                    return Err(limit());
                }
                self.files.push(name);
            }
        }
        self.rules.truncate(inherited);
        Ok(())
    }
}

/// A fresh search needs the complete ordered version only when packing
/// its reply. Probe one handle window at a time and stamp the unread tail
/// without reading it. A cursor, in contrast, must be checked before reading.
pub(super) struct Manifest {
    pub sources: Vec<Source>,
    pending: VecDeque<String>,
}

impl Manifest {
    pub(super) fn len(&self) -> usize {
        self.sources.len() + self.pending.len()
    }

    pub(super) fn version(&self) -> Option<String> {
        if !self.pending.is_empty() {
            return None;
        }
        let mut hash = Sha256::new().chain_update(b"SpanPaw/Tree/v1\0");
        for source in &self.sources {
            hash.update(source.name.as_bytes());
            hash.update([0]);
            hash.update(&source.version);
        }
        Some(scope::tag(hash.finalize()))
    }

    pub(super) fn window(&mut self, scope: &Scope, req: &Request) -> Result<()> {
        self.load(scope, req, OPEN_FILES, 0..OPEN_FILES)
    }

    pub(super) fn seal(&mut self, scope: &Scope, req: &Request) -> Result<String> {
        self.load(scope, req, self.pending.len(), 0..0)?;
        self.version().ok_or_else(Fault::conflict)
    }

    fn load(
        &mut self,
        scope: &Scope,
        req: &Request,
        limit: usize,
        keep: Range<usize>,
    ) -> Result<()> {
        let n = self.pending.len().min(limit);
        if n != 0 {
            let names = &self.pending.make_contiguous()[..n];
            let batches = chunks(scope, names, |local, names, offset| {
                probe(local, req, names, offset, &keep)
            })?;
            self.sources.extend(batches.into_iter().flatten());
            self.pending.drain(..n);
        }
        Ok(())
    }
}

pub(super) fn build(
    scope: &Scope,
    req: &Request,
    dir: &Path,
    pattern: &str,
    scan: &Scan,
) -> Result<Manifest> {
    // Match ancestor patterns against the spelling a walk from the granted
    // root would see. Directory access still goes through Scope.
    #[cfg(windows)]
    let dir: &Path = &dir.canonicalize()?;
    let mut inv = Inventory {
        scope,
        scan,
        include: glob(dir, pattern)?,
        bookmark: bookmark(scope, req, dir)?,
        rules: Vec::new(),
        entries: 0,
        names: 0,
        rule_bytes: 0,
        rule_count: 0,
        files: Vec::new(),
    };
    if inv.ancestors(dir)? {
        inv.directory(dir, 0)?;
    }
    inv.files.sort_unstable();
    let mut manifest = Manifest {
        sources: Vec::with_capacity(inv.files.len()),
        pending: inv.files.into(),
    };
    if req.counting()
        || req.s("cursor").is_some()
        || req.args.contains_key("first")
        || req.num("max_scan_bytes").is_some()
    {
        // The hint affects handle retention only. Probe every selected path.
        // Page::new must validate the cursor against this complete manifest
        // before any file content is read or the real position is used.
        let start = req
            .s("cursor")
            .and_then(crate::page::Page::retention_hint)
            .and_then(|n| usize::try_from(n / super::FILE_UNIT).ok())
            .filter(|&i| i < manifest.len())
            .unwrap_or(0);
        manifest.load(scope, req, manifest.len(), start..start + OPEN_FILES)?;
    } else {
        manifest.window(scope, req)?;
    }
    Ok(manifest)
}

// Version probes are independent. Only an uncapped total authorizes
// reading *all* contents ahead of time. Capped scans, first matches and
// cursors always consume content strictly in result order.
fn chunks<T: Sync, R: Send>(
    scope: &Scope,
    items: &[T],
    work: impl Fn(&Scope, &[T], usize) -> Result<R> + Sync,
) -> Result<Vec<R>> {
    let workers = if items.len() < 16 || scope.batch_worker {
        1
    } else {
        std::thread::available_parallelism()
            .map_or(1, usize::from)
            .min(crate::batch::count_workers(items.len()))
    };
    if workers < 2 {
        return Ok(vec![work(scope, items, 0)?]);
    }
    let width = items.len().div_ceil(workers);
    std::thread::scope(|pool| {
        let mut handles = Vec::new();
        let work = &work;
        for (i, chunk) in items.chunks(width).enumerate() {
            let local = scope.for_batch_worker();
            handles.push(
                std::thread::Builder::new()
                    .spawn_scoped(pool, move || work(&local, chunk, i * width))?,
            );
        }
        handles
            .into_iter()
            .map(|task| {
                task.join()
                    .map_err(|_| Fault::data("Directory worker stopped."))?
            })
            .collect()
    })
}

// Verify only files actually consumed, before releasing a page. Checking a
// completed batch in parallel avoids serial reopens while keeping the same
// live-handle AND path comparison as a single-file search.
#[derive(Default)]
pub(super) struct Checks(Vec<FileCheck>);
impl Checks {
    pub(super) fn push(&mut self, scope: &Scope, input: Input) -> Result<()> {
        self.0.push(input.file_check()?);
        if self.0.len() == OPEN_FILES {
            self.finish(scope)?;
        }
        Ok(())
    }
    pub(super) fn finish(&mut self, scope: &Scope) -> Result<()> {
        if !self.0.is_empty() {
            chunks(scope, &self.0, |local, checks, _| {
                checks.iter().try_for_each(|c| c.verify(local))
            })?;
            self.0.clear();
        }
        Ok(())
    }
}

fn probe(
    scope: &Scope,
    req: &Request,
    names: &[String],
    from: usize,
    keep: &Range<usize>,
) -> Result<Vec<Source>> {
    let count = req.counting() && req.num("max_scan_bytes").is_none();
    let needle = memchr::memmem::Finder::new(req.s("contains").expect("validated search"));
    let mut out = Vec::with_capacity(names.len());
    let mut root = scope.preflight()?;
    for (i, name) in names.iter().enumerate() {
        let handle = Opened::in_tree(&mut root, name)?;
        let version = handle.version().ok_or_else(Fault::denied)?.to_owned();
        let (handle, count) = if count {
            let mut input = handle.buffered(Scan::new(None), req.encoding, BLOCK);
            let mut total = 0;
            super::count_file(&mut input, req, &needle, &mut total)
                .map_err(|e| e.at_tree_file(name))?;
            input.verify(scope)?;
            (None, Some(total))
        } else {
            // Reopening a later source must prove it still matches this cursor.
            (keep.contains(&(from + i)).then_some(handle), None)
        };
        out.push(Source {
            name: name.clone(),
            version,
            handle,
            count,
        });
    }
    Ok(out)
}

// Continue from the first unconsumed name. Keep checked handles for at
// most one window, and compare every new open to the page manifest.
// File contents are still consumed strictly in order under one scan limit.
pub(super) fn fill(scope: &Scope, files: &mut [Source]) -> Result<()> {
    let n = files.len().min(OPEN_FILES);
    let batch = &mut files[..n];
    let handles = chunks(scope, batch, |local, part, _| {
        let mut root = local.preflight()?;
        part.iter()
            .map(|file| {
                let handle = Opened::in_tree(&mut root, &file.name)?;
                if handle.version() != Some(file.version.as_str()) {
                    return Err(Fault::conflict());
                }
                Ok(handle)
            })
            .collect::<Result<Vec<_>>>()
    })?;
    for (file, handle) in batch.iter_mut().zip(handles.into_iter().flatten()) {
        file.handle = Some(handle);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tree_bookmarks_must_fit_the_next_directory_listing() {
        use crate::contract::Op;
        let tmp = tempfile::tempdir().unwrap();
        let scope = Scope::open(tmp.path(), false, None).unwrap();
        let dir = scope.resolve(".", false).unwrap();
        let scan = Scan::new(None);
        for file in ["next.sp", ".下一页"] {
            let args =
                serde_json::json!({"resource":".","glob":"*.rs","contains":"hit","save_next":file});
            let req = Request::parse(Op::Search, args.as_object().unwrap().clone(), false).unwrap();
            // Model the total already visited without creating 50,000 files per test.
            let list = |entries, names| {
                Inventory {
                    scope: &scope,
                    scan: &scan,
                    include: glob(&dir, "*.rs").unwrap(),
                    bookmark: bookmark(&scope, &req, &dir).unwrap(),
                    entries,
                    names,
                    rules: Vec::new(),
                    rule_bytes: 0,
                    rule_count: 0,
                    files: Vec::new(),
                }
                .directory(&dir, 0)
            };
            let fits = MAX_NAMES - file.len();
            list(MAX_ENTRIES - 1, fits).unwrap();
            assert_eq!(list(MAX_ENTRIES, fits).unwrap_err().code, "INPUT_LIMIT");
            assert_eq!(list(0, fits + 1).unwrap_err().code, "INPUT_LIMIT");
        }
    }

    #[test]
    fn fresh_and_resumed_pages_reuse_the_active_input_window() {
        use crate::{
            budget::Budget,
            contract::Op,
            source::{LOADED, TREE_OPENS},
        };
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("src");
        std::fs::create_dir(&dir).unwrap();
        let n = 2 * OPEN_FILES + 23;
        for i in 0..n {
            let row = if i == 0 || i == 1 || i == n - 1 {
                "hit"
            } else {
                "xxx"
            };
            std::fs::write(dir.join(format!("{i:04}.rs")), row).unwrap();
        }
        // Run probes in this thread so the test counters see every input.
        let scope = Scope::open(tmp.path(), false, None)
            .unwrap()
            .for_batch_worker();
        let dir = scope.resolve("src", false).unwrap();
        let search = |limit, cursor: Option<&str>| {
            let mut args =
                serde_json::json!({"resource":"src","glob":"*.rs","contains":"hit","limit":limit});
            if let Some(c) = cursor {
                args["cursor"] = c.into();
            }
            let req = Request::parse(Op::Search, args.as_object().unwrap().clone(), false).unwrap();
            TREE_OPENS.set(0);
            LOADED.set(0);
            let p = super::super::search(
                &req,
                &scope,
                &dir,
                "*.rs",
                Scan::new(None),
                Budget::new(&req.args),
            )
            .unwrap();
            let page: serde_json::Value = serde_json::from_str(p.as_json()).unwrap();
            assert_eq!(page["files"], n);
            assert_eq!(TREE_OPENS.get(), n, "reopened a file in the active window");
            page
        };
        let full = search(5, None);
        assert_eq!(full["state"], "done");
        assert_eq!(full["items"].as_array().unwrap().len(), 3);
        assert_eq!(LOADED.get(), n as u64 * 3);
        let p = search(2, None);
        let cursor = p["next"].as_str().unwrap();
        let tail = search(2, Some(cursor));
        assert_eq!(tail["state"], "done");
        assert_eq!(tail["items"][0], full["items"][2]);
        assert_eq!(LOADED.get(), 3, "a cursor must not reread earlier contents");
        let first = search(1, None);
        assert_eq!(first["state"], "more");
        assert_eq!(first["version"], full["version"]);
        assert_eq!(
            LOADED.get(),
            6,
            "version-only tail read content past the lookahead"
        );
    }

    #[test]
    fn completing_a_page_rechecks_even_the_last_consumed_file() {
        let tmp = tempfile::tempdir().unwrap();
        let scope = Scope::open(tmp.path(), false, None).unwrap();
        let mut pending = Checks::default();
        for i in 0..32 {
            let file = format!("{i}.txt");
            std::fs::write(tmp.path().join(&file), "a").unwrap();
            let mut input = Input::open(&scope, &file, Scan::new(None), None).unwrap();
            assert_eq!(input.bytes(1).unwrap(), b"a");
            pending.push(&scope, input).unwrap();
        }
        std::fs::write(tmp.path().join("31.txt"), "changed").unwrap();
        assert_eq!(pending.finish(&scope).unwrap_err().code, "VERSION_CONFLICT");
    }

    #[test]
    fn batches_never_accept_changed_late_paths_or_keep_unbounded_handles() {
        let tmp = tempfile::tempdir().unwrap();
        let scope = Scope::open(tmp.path(), false, None).unwrap();
        let mut files = Vec::new();
        for i in 0..OPEN_FILES + 2 {
            let name = format!("t{i}");
            std::fs::write(tmp.path().join(&name), "ok").unwrap();
            let f = Opened::in_tree(&mut scope.preflight().unwrap(), &name).unwrap();
            files.push(Source {
                name,
                version: f.version().unwrap().to_string(),
                handle: None,
                count: None,
            });
        }
        fill(&scope, &mut files).unwrap();
        assert!(files[..OPEN_FILES].iter().all(|f| f.handle.is_some()));
        assert!(files[OPEN_FILES..].iter().all(|f| f.handle.is_none()));
        std::fs::write(tmp.path().join(&files[OPEN_FILES].name), "changed").unwrap();
        assert_eq!(
            fill(&scope, &mut files[OPEN_FILES..]).unwrap_err().code,
            "VERSION_CONFLICT"
        );
    }

    #[cfg(windows)]
    #[test]
    fn tree_pins_only_the_active_parent_chain_during_a_batch() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        for dir in ["src/a", "src/b"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
            std::fs::write(root.join(dir).join("unit.rs"), "ok").unwrap();
        }
        let scope = Scope::open(root, true, None).unwrap();
        let mut pre = scope.preflight().unwrap();
        drop(Opened::in_tree(&mut pre, "src/a/unit.rs").unwrap());
        let rename = |from: &str, to: &str| std::fs::rename(root.join(from), root.join(to));
        assert!(
            rename("src/a", "src/old").is_err(),
            "a verified parent was not held"
        );
        assert!(rename("src", "other").is_err(), "an ancestor was not held");
        assert!(Opened::in_tree(&mut pre, "src/a/../b/unit.rs").is_err());
        drop(Opened::in_tree(&mut pre, "src/b/unit.rs").unwrap());
        rename("src/a", "src/old").unwrap();
        assert!(rename("src/b", "src/new").is_err());
        drop(pre);
        rename("src/b", "src/new").unwrap();
        rename("src", "other").unwrap();
    }

    #[test]
    fn sharing_a_checked_root_never_accepts_a_directory_or_an_external_name() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("in");
        std::fs::create_dir(&dir).unwrap();
        std::fs::create_dir(dir.join("child")).unwrap();
        std::fs::write(tmp.path().join("out"), "external").unwrap();
        std::fs::write(dir.join("child").join("ok"), "local").unwrap();
        let scope = Scope::open(&dir, true, None).unwrap();
        let mut pre = scope.preflight().unwrap();
        for name in [
            ".",
            "child",
            "../out",
            "child/../../out",
            tmp.path().join("out").to_str().unwrap(),
        ] {
            assert!(Opened::in_tree(&mut pre, name).is_err(), "{name}");
        }
        assert!(Opened::in_tree(&mut pre, "child/ok").is_ok());
    }
}
