//! Windows owns deletion of each private sibling until it is the current
//! edit's turn. A process exit cannot strand the rest of the window. No
//! staging data is written unless both exclusive creation and arming work.
use super::{platform, Destination, Fault, NamedTempFile, Result, Stage};
use std::fs::OpenOptions;
use std::io;
use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
use windows_sys::Win32::Storage::FileSystem::*;

#[derive(PartialEq, Eq)]
pub(super) enum Guard {
    Ordinary,
    Armed,
    Synced,
}

fn on_close(temp: &NamedTempFile, delete: bool) -> io::Result<()> {
    let info = FILE_DISPOSITION_INFO_EX {
        Flags: FILE_DISPOSITION_FLAG_ON_CLOSE
            | if delete {
                FILE_DISPOSITION_FLAG_DELETE
            } else {
                FILE_DISPOSITION_FLAG_DO_NOT_DELETE
            },
    };
    // SAFETY: the exclusive handle has DELETE access. The initialized
    // record remains valid for the synchronous SetFileInformationByHandle.
    let ok = unsafe {
        SetFileInformationByHandle(
            temp.as_file().as_raw_handle(),
            FileDispositionInfoEx,
            (&info as *const FILE_DISPOSITION_INFO_EX).cast(),
            std::mem::size_of_val(&info) as u32,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub(super) fn retain(temp: &mut NamedTempFile) -> io::Result<()> {
    on_close(temp, false)?;
    // The existing close, identity check and installation code now owns it.
    temp.disable_cleanup(false);
    Ok(())
}

impl Destination<'_> {
    pub(in crate::transfer) fn guarded(&self, size: u64) -> Result<Stage> {
        if self.dry
            || self.backup.is_some()
            || self.req.s("output").is_some()
            || self.req.s("if_plan").is_none()
            || self.scope.recording().is_some()
        {
            return Err(Fault::conflict());
        }
        self.check_size(size)?;
        let old = self.old.as_ref().ok_or_else(Fault::conflict)?;
        let temp = tempfile::Builder::new()
            .prefix(".spanpaw-")
            .disable_cleanup(true)
            .make_in(self.dst.dir()?, |path| {
                OpenOptions::new()
                    .create_new(true)
                    .read(true)
                    .write(true)
                    .access_mode(FILE_GENERIC_READ | FILE_GENERIC_WRITE | DELETE)
                    .share_mode(0)
                    .custom_flags(FILE_ATTRIBUTE_TEMPORARY | FILE_FLAG_DELETE_ON_CLOSE)
                    .open(path)
            })?;
        // Probe this handle, without creating or removing a second name.
        // If FileDispositionInfoEx is unavailable the caller stages serially.
        on_close(&temp, true)?;
        platform::preserve(&old.file, temp.as_file())?;
        let mut stage = Stage::new(Some(temp), true, Some(size), None);
        stage.guard = Guard::Armed;
        Ok(stage)
    }
}

impl Stage {
    pub(in crate::transfer) fn sync_guarded(&mut self) -> Result<()> {
        if self.guard != Guard::Armed || self.exact_size != Some(self.written) {
            return Err(Fault::conflict());
        }
        self.temp
            .as_ref()
            .ok_or_else(Fault::conflict)?
            .as_file()
            .sync_all()?;
        self.guard = Guard::Synced;
        Ok(())
    }
}
