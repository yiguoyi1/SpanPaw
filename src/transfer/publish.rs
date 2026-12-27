//! Staged publication for creates, whole-file updates and patches. Explicit
//! direct appends live in direct.rs. A preview only sends bytes to a digest.
//! Cooperating updaters lock the current file and re-check the name before
//! installing the sibling. This is not a filesystem compare-and-swap against
//! unrelated programs that rename paths behind our back.
pub(super) mod direct;
mod platform;
mod reflink;
#[cfg(windows)]
mod window;
use super::{copy, ensure_budget};
use crate::{
    budget::Budget,
    contract::Request,
    error::{Fault, Result},
    scope::{self, Scope, Stamp},
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Read, Seek, Write},
    path::{Path, PathBuf},
};
use tempfile::{NamedTempFile, TempPath};

#[cfg(test)]
thread_local! {
    pub(super) static STAGES: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

struct Location<'a> {
    name: &'a str,
    path: PathBuf,
    parent: File,
}
impl<'a> Location<'a> {
    fn open(scope: &Scope, name: &'a str, create: bool) -> Result<Self> {
        if name.is_empty() || name == "-" {
            return Err(Fault::arg("Expected a local file path."));
        }
        let (path, parent, exists) = scope.destination(name)?;
        if create && exists {
            return Err(Fault::exists());
        }
        if !create && !exists {
            return Err(Fault::conflict());
        }
        Ok(Self { name, path, parent })
    }
    fn confirm(&self, scope: &Scope) -> Result<()> {
        let (current, parent, _) = scope.destination(self.name)?;
        if current != self.path || scope::identity(&self.parent)? != scope::identity(&parent)? {
            return Err(Fault::denied());
        }
        Ok(())
    }
    // Reopen the published name instead of hashing the temporary file twice.
    // Check the same object before and after reading the full physical result.
    fn readback(&self, scope: &Scope, expected: &Stamp, digest: [u8; 32]) -> Result<()> {
        self.confirm(scope)?;
        let (file, stamp) = scope.open_stamped(&self.path)?;
        if &stamp != expected {
            return Err(Fault::conflict());
        }
        let mut current = Original {
            file,
            stamp,
            path: self.path.clone(),
        };
        if current.digest()? != digest {
            return Err(Fault::conflict());
        }
        current.check(scope)?;
        self.confirm(scope)
    }
    fn dir(&self) -> Result<&Path> {
        self.path.parent().ok_or_else(Fault::denied)
    }
    fn temp(&self, previous: Option<&Original>) -> Result<NamedTempFile> {
        #[cfg(test)]
        STAGES.set(STAGES.get() + 1);
        let temp = tempfile::Builder::new()
            .prefix(".spanpaw-")
            .tempfile_in(self.dir()?)?;
        // Check inherited Windows access before writing any original content.
        // Unix siblings start private and receive final mode bits on close.
        if cfg!(windows) {
            if let Some(old) = previous {
                platform::preserve(&old.file, temp.as_file())?;
            }
        }
        Ok(temp)
    }
}

struct Original {
    path: PathBuf,
    file: File,
    stamp: Stamp,
}
impl Original {
    fn check(&self, scope: &Scope) -> Result<()> {
        if !self.stamp.matches(&self.file)?
            || !scope
                .open_stamped(&self.path)
                .is_ok_and(|(_, s)| s == self.stamp)
        {
            return Err(Fault::conflict());
        }
        Ok(())
    }
    fn digest(&mut self) -> Result<[u8; 32]> {
        self.file.rewind()?;
        let mut digest = Sha256::new();
        copy::exact(&mut &self.file, &mut digest, self.stamp.len)?;
        Ok(digest.finalize().into())
    }
}

pub(super) struct Destination<'a> {
    req: &'a Request,
    scope: &'a Scope,
    dst: Location<'a>,
    old: Option<Original>,
    backup: Option<Location<'a>>,
    dry: bool,
}

pub(super) struct Stage {
    #[cfg(windows)]
    guard: window::Guard,
    temp: Option<NamedTempFile>,
    digest: Option<Sha256>,
    // Filled only while consuming every byte of the same opened original.
    pub(super) source_digest: Option<[u8; 32]>,
    // Non-overlapping, equal-width ranges can prove equality without hashing.
    compared: Option<bool>,
    pub(super) written: u64,
    exact_size: Option<u64>,
}
impl Stage {
    fn new(
        temp: Option<NamedTempFile>,
        hashing: bool,
        exact_size: Option<u64>,
        compared: Option<bool>,
    ) -> Self {
        Self {
            #[cfg(windows)]
            guard: window::Guard::Ordinary,
            temp,
            written: 0,
            digest: hashing.then(Sha256::new),
            compared,
            source_digest: None,
            exact_size,
        }
    }

    /// A reviewed edit can fork this state at the first byte it changes.
    pub(super) fn plan_digest(&self) -> Sha256 {
        self.digest
            .clone()
            .expect("a reviewed stage always hashes its output")
    }

    /// Validate the exact stream sent to the temporary backup. Do this
    /// under the same update lock as a plain content recheck, and never
    /// install a copy that failed to match the reviewed original.
    fn backup(
        old: &mut Original,
        temp: NamedTempFile,
        expected: Option<[u8; 32]>,
    ) -> Result<NamedTempFile> {
        let mut out = Self::new(Some(temp), expected.is_some(), Some(old.stamp.len), None);
        old.file.rewind()?;
        copy::exact(&mut &old.file, &mut out, old.stamp.len)?;
        out.flush()?;
        if out.written != old.stamp.len
            || out.digest.map(|h| <[u8; 32]>::from(h.finalize())) != expected
        {
            return Err(Fault::conflict());
        }
        Ok(out.temp.expect("backup stage"))
    }
}

impl Write for Stage {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        #[cfg(windows)]
        if self.guard == window::Guard::Synced {
            return Err(io::Error::other("Cannot modify a synchronized stage."));
        }
        let n = match &mut self.temp {
            Some(f) => f.write(buf)?,
            None => buf.len(),
        };
        if let Some(d) = &mut self.digest {
            d.update(&buf[..n]);
        }
        self.written += n as u64;
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        if let Some(f) = &mut self.temp {
            f.flush()?;
        }
        Ok(())
    }
}

struct Staged {
    path: TempPath,
    stamp: Stamp,
    #[cfg(windows)]
    unindexed: bool,
}
impl Staged {
    fn observed(scope: &Scope, path: &mut TempPath, id: [u8; 16]) -> Result<Stamp> {
        let stamp = scope.publication_stamp(path)?;
        if stamp.file_id() != id {
            // The name now belongs to another file. Dropping the old
            // TempPath must not remove the newly observed replacement.
            path.disable_cleanup(true);
            return Err(Fault::conflict());
        }
        Ok(stamp)
    }
    fn close(
        scope: &Scope,
        temp: NamedTempFile,
        expected: u64,
        previous: Option<&Original>,
    ) -> Result<Self> {
        let id = scope::identity(temp.as_file())?;
        if let Some(old) = previous {
            platform::preserve(&old.file, temp.as_file())?;
            temp.as_file().sync_all()?;
        }
        Self::closed(scope, temp, expected, id)
    }

    #[cfg(windows)]
    fn flushed(
        scope: &Scope,
        mut temp: NamedTempFile,
        expected: u64,
        previous: &Original,
    ) -> Result<Self> {
        let id = scope::identity(temp.as_file())?;
        platform::preserve(&previous.file, temp.as_file())?;
        window::retain(&mut temp)?;
        Self::closed(scope, temp, expected, id)
    }

    fn closed(scope: &Scope, temp: NamedTempFile, expected: u64, id: [u8; 16]) -> Result<Self> {
        // The final modification time becomes visible on Windows after close.
        #[cfg(windows)]
        let unindexed = platform::unindexed(temp.as_file())?;
        let mut path = temp.into_temp_path();
        let stamp = Self::observed(scope, &mut path, id)?;
        if stamp.len != expected {
            return Err(Fault::conflict());
        }
        Ok(Self {
            path,
            stamp,
            #[cfg(windows)]
            unindexed,
        })
    }
    fn install(mut self, scope: &Scope, dst: &Location, overwrite: bool) -> Result<Stamp> {
        dst.confirm(scope)?;
        if Self::observed(scope, &mut self.path, self.stamp.file_id())? != self.stamp {
            return Err(Fault::conflict());
        }
        let installed = platform::publish(self, &dst.path, overwrite)?;
        if !scope
            .publication_stamp(&dst.path)
            .is_ok_and(|stamp| stamp == installed)
        {
            return Err(Fault::unknown());
        }
        Ok(installed)
    }
}

impl<'a> Destination<'a> {
    pub(super) fn open(req: &'a Request, scope: &'a Scope, update: bool) -> Result<Self> {
        Self::resolve(req, scope, update, |_, _| Ok(false))
    }

    // A member read binds both the archive's version and the exact expanded
    // content. A version for a different entry must never authorize an update.
    pub(super) fn open_member(
        req: &'a Request,
        scope: &'a Scope,
        name: &str,
    ) -> Result<(Self, Vec<u8>, Vec<u8>)> {
        let mut loaded = None;
        let read = |dst: &mut Self| -> Result<(Vec<u8>, Vec<u8>)> {
            let outer = super::structured::original(dst, req)?;
            let bytes = crate::archive::extract(req, &outer, name)?;
            Ok((outer, bytes))
        };
        let mut dst = Self::resolve(req, scope, true, |dst, expected| {
            let (outer, bytes) = read(dst)?;
            let version = dst
                .old
                .as_ref()
                .ok_or_else(Fault::conflict)?
                .stamp
                .version();
            if expected != crate::scope::member_tag(&version, name, &bytes) {
                return Ok(false);
            }
            loaded = Some((outer, bytes));
            Ok(true)
        })?;
        let (outer, bytes) = if let Some(data) = loaded {
            data
        } else {
            read(&mut dst)?
        };
        Ok((dst, outer, bytes))
    }

    fn resolve(
        req: &'a Request,
        scope: &'a Scope,
        update: bool,
        member_check: impl FnOnce(&mut Self, &str) -> Result<bool>,
    ) -> Result<Self> {
        let dry = req.args.contains_key("dry_run");
        if !scope.allows_write() || update && !scope.allow_edit {
            return Err(Fault::denied());
        }
        if req.s("if_plan").is_some() && dry {
            return Err(Fault::arg(
                "Use if_plan when applying a preview, not with dry_run.",
            ));
        }
        if !update && (req.s("if_version").is_some() || req.s("backup").is_some()) {
            return Err(Fault::arg("Only an update accepts if_version or backup."));
        }
        let output = req.s("output");
        if output.is_some() && (req.s("backup").is_some() || req.resource() == "-") {
            return Err(Fault::arg(
                "An edited copy needs a local source and no backup.",
            ));
        }
        if update
            && output.is_none()
            && !dry
            && req.s("if_version").is_none()
            && req.s("if_plan").is_none()
        {
            return Err(Fault::arg(
                "Preview with dry_run or supply if_version or if_plan before updating a file.",
            ));
        }
        let dst = Location::open(
            scope,
            output.unwrap_or(req.resource()),
            !update || output.is_some(),
        )?;
        let old = if update {
            let path = if output.is_some() {
                scope.resolve(req.resource(), false)?
            } else {
                dst.path.clone()
            };
            let (file, stamp) = scope.open_stamped(&path)?;
            if output.is_none() {
                platform::validate(&file)?;
            }
            Some(Original { path, file, stamp })
        } else {
            None
        };
        let backup = req
            .s("backup")
            .map(|name| Location::open(scope, name, true))
            .transpose()?;
        let mut dst = Self {
            req,
            scope,
            dst,
            old,
            backup,
            dry,
        };
        if let Some(expected) = req.s("if_version") {
            let version = dst
                .old
                .as_ref()
                .ok_or_else(Fault::conflict)?
                .stamp
                .version();
            if version != expected && !member_check(&mut dst, expected)? {
                return Err(Fault::conflict());
            }
        }
        Ok(dst)
    }
    pub(super) fn directory(self, mut receipt: Value, budget: Budget) -> Result<Value> {
        if self.req.s("if_plan").is_some() {
            return Err(Fault::arg("Directory creation has no content plan."));
        }
        receipt["kind"] = "directory".into();
        if self.dry {
            receipt["dry_run"] = true.into();
            receipt["committed"] = false.into();
        }
        ensure_budget(budget, &receipt)?;
        self.dst.confirm(self.scope)?;
        if !self.dry {
            fs::create_dir(&self.dst.path)?;
        }
        Ok(receipt)
    }
    pub(super) fn plan(&self) -> bool {
        self.dry || self.req.s("if_plan").is_some()
    }
    pub(super) fn result(&self, exact_size: Option<u64>) -> Result<Stage> {
        self.stage(exact_size, None)
    }
    /// The caller compared equal-length content or disjoint equal-width ranges.
    /// This proof cannot replace a plan digest or authorize a separate output.
    pub(super) fn compared(&self, size: u64, changed: bool) -> Result<Stage> {
        if self.plan()
            || self.req.s("if_version").is_none()
            || self.req.s("output").is_some()
            || self.old.as_ref().is_none_or(|old| old.stamp.len != size)
        {
            return Err(Fault::conflict());
        }
        self.stage(Some(size), Some(changed))
    }
    pub(super) fn check_size(&self, size: u64) -> Result<()> {
        if self.req.num("expect_bytes").is_some_and(|n| n != size) {
            return Err(Fault::data("Result length differs from expect_bytes."));
        }
        Ok(())
    }
    fn stage(&self, exact_size: Option<u64>, compared: Option<bool>) -> Result<Stage> {
        if let Some(n) = exact_size {
            self.check_size(n)?;
        }
        // Repacked documents and archives can change without growing. Only
        // a streaming append copies the old bytes as a guaranteed prefix.
        let existing = self.old.as_ref().filter(|_| self.req.s("output").is_none());
        let hashing = self.plan()
            || compared.is_none()
                && existing.is_some_and(|old| match exact_size {
                    Some(size) => size == old.stamp.len,
                    None => self.req.s("mode") != Some("append"),
                });
        let temp = if self.dry || compared == Some(false) {
            None
        } else {
            Some(self.dst.temp(existing)?)
        };
        Ok(Stage::new(temp, hashing, exact_size, compared))
    }
    pub(super) fn original_stamp(&self) -> Result<&Stamp> {
        self.old
            .as_ref()
            .map(|old| &old.stamp)
            .ok_or_else(Fault::conflict)
    }
    pub(super) fn original(&mut self) -> Result<(&mut File, u64)> {
        let old = self.old.as_mut().ok_or_else(Fault::conflict)?;
        old.file.rewind()?;
        Ok((&mut old.file, old.stamp.len))
    }
    pub(super) fn append_stage(
        &mut self,
        input_size: Option<u64>,
        text: Option<crate::encoding::Encoding>,
    ) -> Result<Stage> {
        let len = self.old.as_ref().ok_or_else(Fault::conflict)?.stamp.len;
        // Only an unreviewed empty append can skip staging. A preview and
        // its commit both need the exact source and result digests.
        let empty = input_size == Some(0) && !self.plan();
        let mut out = if empty {
            self.compared(len, false)?
        } else {
            let size = input_size
                .map(|n| {
                    len.checked_add(n)
                        .ok_or_else(|| Fault::limit("Result is too large."))
                })
                .transpose()?;
            self.result(size)?
        };
        if empty && text.is_none() {
            return Ok(out);
        }
        // Even an empty text append must validate the existing encoding.
        let old = self.old.as_mut().ok_or_else(Fault::conflict)?;
        old.file.rewind()?;
        let mut input = (&old.file).take(old.stamp.len);
        if let Some(enc) = text {
            if super::copy_text(&mut input, &mut out, enc)? != old.stamp.len {
                return Err(Fault::conflict());
            }
        } else {
            copy::exact(&mut input, &mut out, old.stamp.len)?;
        }
        // The validated prefix is byte-for-byte identical to the entire old
        // file. Snapshot its digest before writing the first appended byte.
        out.source_digest = out.digest.clone().map(|hash| hash.finalize().into());
        Ok(out)
    }
    fn check(&self) -> Result<()> {
        self.dst.confirm(self.scope)?;
        if let Some(old) = &self.old {
            old.check(self.scope)?;
        }
        Ok(())
    }
    pub(super) fn finish(
        self,
        out: Stage,
        receipt: Value,
        budget: Budget,
        verify: impl FnOnce() -> Result<()>,
    ) -> Result<Value> {
        self.finish_checked(out, receipt, budget, verify, &|_| Ok(()))
    }
    /// A caller returning several receipts can check its enclosing budget
    /// while even a planned backup is still reversible.
    pub(super) fn finish_checked(
        mut self,
        mut out: Stage,
        mut receipt: Value,
        budget: Budget,
        verify: impl FnOnce() -> Result<()>,
        accept: &dyn Fn(&Value) -> Result<()>,
    ) -> Result<Value> {
        out.flush()?;
        let req = self.req;
        let size = if out.compared == Some(false) {
            out.exact_size.expect("compared size")
        } else {
            out.written
        };
        if out.exact_size.is_some_and(|n| n != size) {
            return Err(Fault::conflict());
        }
        self.check_size(size)?;
        let plan = self.plan();
        let replacing = self.old.is_some() && req.s("output").is_none();
        let after = out.digest.map(|d| <[u8; 32]>::from(d.finalize()));
        let mut before = out.source_digest;
        let mut changed = true;
        if let Some(old) = &mut self.old {
            if before.is_none() && (plan || replacing && old.stamp.len == size && after.is_some()) {
                before = Some(old.digest()?);
            }
            if replacing {
                changed = out
                    .compared
                    .unwrap_or(size != old.stamp.len || before != after);
                receipt["previous_version"] = old.stamp.version().into();
                receipt["previous_bytes"] = old.stamp.len.into();
                receipt["changed"] = changed.into();
            } else {
                receipt["source"] =
                    json!({"resource":req.resource(),"version":old.stamp.version()});
                receipt["resource"] = self.dst.name.into();
            }
        }
        if plan {
            // Both content digests and the original identity are bound. Different
            // budgets, transport framing and whether snippets were shown are not.
            let mut binding = json!([
                "SpanPaw/plan/v1",
                req.op.name(),
                self.scope.relative(&self.dst.path)?,
                scope::identity(&self.dst.parent)?,
                self.backup
                    .as_ref()
                    .map(|b| scope::identity(&b.parent))
                    .transpose()?,
                receipt["mode"],
                receipt["previous_version"],
                req.s("backup"),
                receipt["source"],
                before,
                after
            ]);
            // Bind the interpretation as well as the bytes on ambiguous
            // exports. Ordinary previews keep their existing v1 binding.
            if receipt["bom_as_data"] == true {
                let settings = crate::receipt::reopen_settings(&receipt);
                binding
                    .as_array_mut()
                    .expect("plan fields")
                    .push(Value::Object(settings));
            }
            let token = scope::tag(binding.to_string());
            if req.s("if_plan").is_some_and(|p| p != token) {
                return Err(Fault::new(
                    "PLAN_CONFLICT",
                    "The file or planned output differs from the preview. Preview again.",
                    4,
                ));
            }
            if self.dry {
                receipt["plan"] = token.into();
                receipt["dry_run"] = true.into();
            }
        }
        if req.args.contains_key("compact") {
            let fields = receipt.as_object_mut().expect("edit receipt");
            fields.remove("op");
            if req.s("output").is_none() && req.member().is_none() {
                fields.remove("resource");
            }
        }
        // The plan already has a digest of all intended output. Include the
        // success flag in the budget calculation before any publication.
        let readback = if req.args.contains_key("verify") {
            receipt["verified"] = true.into();
            Some(after.ok_or_else(Fault::conflict)?)
        } else {
            None
        };
        if self.dry || !changed {
            receipt["committed"] = false.into();
            receipt["result_bytes"] = size.into();
            receipt["bytes_written"] = 0.into();
            if !changed {
                receipt["version"] = receipt["previous_version"].clone();
            }
            if self.dry && changed {
                if let Some(backup) = &self.backup {
                    receipt["planned_backup"] = backup.name.into();
                }
            }
            // Trim optional locations first, keeping the plan, total and an
            // explicit count of any omitted changes. Never truncate a patch.
            let detail = if receipt.get("spans").is_some() {
                "spans"
            } else {
                "changes"
            };
            while !budget.fits(&receipt) {
                let Some(items) = receipt.get_mut(detail).and_then(Value::as_array_mut) else {
                    return Err(Fault::budget());
                };
                if items.len() <= 1 {
                    return Err(Fault::budget());
                }
                items.pop();
                receipt["changes_omitted"] =
                    (receipt["changes_omitted"].as_u64().unwrap_or(0) + 1).into();
            }
            verify()?;
            self.check()?;
            if let Some(digest) = readback {
                let old = self.old.as_ref().ok_or_else(Fault::conflict)?;
                self.dst.readback(self.scope, &old.stamp, digest)?;
            }
            return Ok(receipt);
        }
        let temp = out.temp.expect("non-preview stage");
        let previous = self.old.as_ref().filter(|_| replacing);
        #[cfg(windows)]
        let staged = match out.guard {
            window::Guard::Synced => Staged::flushed(
                self.scope,
                temp,
                size,
                previous.ok_or_else(Fault::conflict)?,
            )?,
            window::Guard::Ordinary => Staged::close(self.scope, temp, size, previous)?,
            window::Guard::Armed => return Err(Fault::conflict()),
        };
        #[cfg(not(windows))]
        let staged = Staged::close(self.scope, temp, size, previous)?;
        receipt["version"] = staged.stamp.version().into();
        receipt["bytes_written"] = size.into();
        if let Some(backup) = &self.backup {
            receipt["backup"] = backup.name.into();
        }
        // Reserve both outcomes. A failed readback after publication must
        // never turn into a generic budget error or an invitation to retry.
        let check = if let Some(digest) = readback {
            let failure = Fault::verification(req.s("backup"));
            ensure_budget(budget, &failure.response("edit"))?;
            Some((digest, failure))
        } else {
            None
        };
        // A budget refusal is still reversible here, including the backup.
        ensure_budget(budget, &receipt)?;
        if self.backup.is_none() {
            accept(&receipt)?;
            if let Some(ticket) = &self.scope.recording {
                ticket.staged(self.dst.name, &receipt)?;
            }
        }
        let _lock = if let Some(old) = self.old.as_ref().filter(|_| replacing) {
            let lock = platform::lock(&self.dst.path)?;
            if scope::version(&lock)? != old.stamp.version() {
                return Err(Fault::conflict());
            }
            platform::validate(&lock)?;
            Some(lock)
        } else {
            None
        };
        verify()?;
        // A backup or a second full digest creates a separate interval
        // before the final check. Ordinary creates go straight to install.
        // Do not reuse a path check across a copy or a callback.
        if self.backup.is_some() || self.old.is_some() && req.s("if_plan").is_some() {
            self.check()?;
        }
        if let (Some(backup), Some(old)) = (&self.backup, &mut self.old) {
            let expected = if req.s("if_plan").is_some() {
                Some(before.ok_or_else(Fault::conflict)?)
            } else {
                None
            };
            let file = backup.temp(Some(old))?;
            let file = Stage::backup(old, file, expected)?;
            let copy = Staged::close(self.scope, file, old.stamp.len, Some(old))?;
            // A backup has a new file identity. Return that exact version so
            // undo can guard both inputs without trusting a later inspection.
            receipt["backup_version"] = copy.stamp.version().into();
            ensure_budget(budget, &receipt)?;
            accept(&receipt)?;
            if let Some(ticket) = &self.scope.recording {
                ticket.staged(self.dst.name, &receipt)?;
            }
            self.check()?;
            copy.install(self.scope, backup, false).map_err(|mut e| {
                if e.code == "COMMIT_UNKNOWN" {
                    e.backup = Some(backup.name.to_owned());
                }
                e
            })?;
        } else if let Some(old) = &mut self.old {
            if req.s("if_plan").is_some() && Some(old.digest()?) != before {
                return Err(Fault::conflict());
            }
        }
        // Once created, never delete a backup on a later commit failure.
        // install re-resolves the destination and checks the held parent
        // immediately before publication. Check the original here as well.
        let installed = self
            .old
            .as_ref()
            .map_or(Ok(()), |old| old.check(self.scope))
            .and_then(|()| staged.install(self.scope, &self.dst, replacing))
            .map_err(|mut e| {
                if let Some(b) = self.backup {
                    e.backup = Some(b.name.to_owned());
                }
                e
            })?;
        if let Some((digest, failure)) = check {
            self.dst
                .readback(self.scope, &installed, digest)
                .map_err(|_| failure)?;
        }
        Ok(receipt)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_displaced_open_target_is_a_conflict_not_a_second_link() {
        let tmp = tempfile::tempdir_in(
            std::env::var_os("TEST_TMPDIR")
                .map(PathBuf::from)
                .unwrap_or_else(std::env::temp_dir),
        )
        .unwrap();
        let scope = Scope::open(tmp.path(), false, None).unwrap();
        fs::write(tmp.path().join("file"), b"original").unwrap();
        let dst = Location::open(&scope, "file", false).unwrap();
        let old = scope.open_file(&dst.path).unwrap();
        platform::validate(&old).unwrap();
        let mut replacement = dst.temp(None).unwrap();
        replacement.write_all(b"new").unwrap();
        Staged::close(&scope, replacement, 3, None)
            .unwrap()
            .install(&scope, &dst, true)
            .unwrap();
        assert_eq!(
            platform::validate(&old).unwrap_err().code,
            "VERSION_CONFLICT"
        );
        let fresh = scope.open_file(&dst.path).unwrap();
        platform::validate(&fresh).unwrap();
        fs::hard_link(&dst.path, tmp.path().join("other")).unwrap();
        assert_eq!(platform::validate(&fresh).unwrap_err().code, "UNSUPPORTED");
    }

    #[test]
    fn readback_reopens_the_destination_and_preserves_publication_on_failure() {
        let tmp = tempfile::tempdir_in(
            std::env::var_os("TEST_TMPDIR")
                .map(PathBuf::from)
                .unwrap_or_else(std::env::temp_dir),
        )
        .unwrap();
        let scope = Scope::open(tmp.path(), false, None).unwrap();
        let dst = Location::open(&scope, "target", true).unwrap();
        let mut temp = dst.temp(None).unwrap();
        temp.write_all(b"saved").unwrap();
        let saved = Staged::close(&scope, temp, 5, None)
            .unwrap()
            .install(&scope, &dst, false)
            .unwrap();
        let expected = Sha256::digest(b"saved").into();
        dst.readback(&scope, &saved, expected).unwrap();
        assert!(dst
            .readback(&scope, &saved, Sha256::digest(b"other").into())
            .is_err());
        fs::rename(&dst.path, tmp.path().join("parked")).unwrap();
        fs::write(&dst.path, b"saved").unwrap();
        assert!(dst.readback(&scope, &saved, expected).is_err());
        let e = Fault::verification(Some("original"));
        let result = e.response("edit");
        assert_eq!(e.exit, 6);
        assert_eq!(result["state"], "unknown");
        assert_eq!(result["committed"], true);
        assert_eq!(result["verified"], false);
        assert_eq!(result["backup"], "original");
        assert_eq!(result["error"]["retryable"], false);
    }

    #[test]
    fn closing_an_unpublished_copy_checks_length_and_keeps_cleanup() {
        let tmp = tempfile::tempdir_in(
            std::env::var_os("TEST_TMPDIR")
                .map(PathBuf::from)
                .unwrap_or_else(std::env::temp_dir),
        )
        .unwrap();
        let scope = Scope::open(tmp.path(), false, None).unwrap();
        let file = NamedTempFile::new_in(tmp.path()).unwrap();
        let name = file.path().to_owned();
        let mut output = file;
        output.write_all(b"checked").unwrap();
        let staged = Staged::close(&scope, output, 7, None).unwrap();
        assert_eq!(fs::read(&name).unwrap(), b"checked");
        drop(staged);
        assert!(!name.exists());

        let file = NamedTempFile::new_in(tmp.path()).unwrap();
        let name = file.path().to_owned();
        assert!(Staged::close(&scope, file, 7, None).is_err());
        assert!(!name.exists());
    }

    #[test]
    fn a_replaced_stage_is_neither_published_nor_unlinked() {
        let tmp = tempfile::tempdir_in(
            std::env::var_os("TEST_TMPDIR")
                .map(PathBuf::from)
                .unwrap_or_else(std::env::temp_dir),
        )
        .unwrap();
        let scope = Scope::open(tmp.path(), false, None).unwrap();
        let dst = Location::open(&scope, "result.bin", true).unwrap();
        let mut temp = dst.temp(None).unwrap();
        temp.write_all(b"first").unwrap();
        let staged = Staged::close(&scope, temp, 5, None).unwrap();
        let name = staged.path.to_path_buf();
        let parked = tmp.path().join("parked.bin");
        fs::rename(&name, &parked).unwrap();
        fs::write(&name, b"other").unwrap();
        let failure = staged.install(&scope, &dst, false).unwrap_err();
        assert_eq!(failure.code, "VERSION_CONFLICT");
        assert!(!dst.path.exists());
        assert_eq!(fs::read(parked).unwrap(), b"first");
        assert_eq!(fs::read(name).unwrap(), b"other");
    }

    #[test]
    fn backup_digest_covers_the_bytes_sent_to_the_temporary_copy() {
        let tmp = tempfile::tempdir_in(
            std::env::var_os("TEST_TMPDIR")
                .map(PathBuf::from)
                .unwrap_or_else(std::env::temp_dir),
        )
        .unwrap();
        let scope = Scope::open(tmp.path(), false, None).unwrap();
        let path = tmp.path().join("file.bin");
        let mut bytes = vec![b'x'; 256 * 1024 + 3];
        fs::write(&path, &bytes).unwrap();
        let (file, stamp) = scope.open_stamped(&path).unwrap();
        let mut old = Original { path, file, stamp };
        let temp = NamedTempFile::new_in(tmp.path()).unwrap();
        let wanted = Sha256::digest(&bytes).into();
        let copy = Stage::backup(&mut old, temp, Some(wanted)).unwrap();
        assert_eq!(fs::read(copy.path()).unwrap(), bytes);
        let temp = NamedTempFile::new_in(tmp.path()).unwrap();
        let stale = temp.path().to_owned();
        *bytes.last_mut().unwrap() = b'y';
        let wrong = Sha256::digest(&bytes).into();
        assert_eq!(
            Stage::backup(&mut old, temp, Some(wrong)).unwrap_err().code,
            "VERSION_CONFLICT"
        );
        assert!(!stale.exists());
    }
}
