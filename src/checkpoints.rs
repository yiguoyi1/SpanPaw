//! Session-local hints for revisiting lines and records. Never cache contents,
//! trust client cursor positions as hints or bypass a caller's scan cap.
use crate::{encoding::Encoding, error::Result, scope::change_time, source::Input};
use std::{cell::RefCell, collections::VecDeque};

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
    starts_in_data: bool,
    layout: Layout,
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
            starts_in_data: input.starts_in_data,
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
