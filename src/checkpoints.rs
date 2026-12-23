//! Session-local hints for revisiting lines and records. Never cache contents,
//! trust client cursor positions as hints or bypass a caller's scan cap.
use crate::{encoding::Encoding, error::Result, source::Input};
use std::{cell::RefCell, collections::VecDeque, fs::File};

const INDEXES: usize = 8;
const POINTS: u64 = 2048;
const MIN_STEP: u64 = 256 * 1024;

#[derive(Default)]
pub struct Cache(RefCell<VecDeque<Checkpoints>>);

#[derive(PartialEq, Eq)]
pub enum Layout {
    Lines,
    JsonLines,
    Delimited(crate::delimited::Dialect),
}

#[derive(PartialEq, Eq)]
struct Key {
    version: String,
    changed: (i64, i64),
    encoding: Encoding,
    layout: Layout,
}

// Version already includes identity, length and mtime. Additionally check the
// metadata change time so that restoring an old mtime won't revive an index.
#[cfg(unix)]
fn change_time(file: &File) -> Option<(i64, i64)> {
    use std::os::unix::fs::MetadataExt;
    let m = file.metadata().ok()?;
    Some((m.ctime(), m.ctime_nsec()))
}
#[cfg(windows)]
fn change_time(file: &File) -> Option<(i64, i64)> {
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

impl Cache {
    /// Check out an index for one validated request. Discard on error.
    pub fn take(&self, input: &mut Input, layout: Layout) -> Result<Option<Checkpoints>> {
        let Some(len) = input.len.filter(|n| *n >= 4 * MIN_STEP) else {
            return Ok(None);
        };
        let Some(changed) = input.file().and_then(change_time) else {
            return Ok(None);
        };
        let key = Key {
            version: input.version.clone().expect("regular file"),
            changed,
            encoding: input.encoding()?,
            layout,
        };
        let mut recent = self.0.borrow_mut();
        if let Some(i) = recent.iter().position(|s| s.key == key) {
            return Ok(recent.remove(i));
        }
        Ok(Some(Checkpoints {
            key,
            step: len.div_ceil(POINTS).max(MIN_STEP),
            points: Vec::new(),
        }))
    }

    pub fn remember(&self, index: Checkpoints) {
        if !index.points.is_empty() {
            let mut recent = self.0.borrow_mut();
            if recent.len() == INDEXES {
                recent.pop_front();
            }
            recent.push_back(index);
        }
    }
}

pub struct Checkpoints {
    key: Key,
    step: u64,
    // (number of completed lines or data records, original byte offset)
    points: Vec<(u64, u64)>,
}

impl Checkpoints {
    pub fn seek(&self, input: &mut Input, before: u64) -> Result<u64> {
        let n = self.points.partition_point(|&(i, _)| i <= before);
        if n == 0 {
            return Ok(0);
        }
        let (i, offset) = self.points[n - 1];
        input.seek_text(offset)?;
        Ok(i)
    }

    pub fn record(&mut self, i: u64, offset: u64) {
        let last = self.points.last().map_or(0, |&(_, pos)| pos);
        if offset.saturating_sub(last) >= self.step {
            self.points.push((i, offset));
        }
    }
}
