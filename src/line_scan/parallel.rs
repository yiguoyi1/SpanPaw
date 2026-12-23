//! Bounded read-ahead for large uncapped regular files. Workers can only
//! prove a *contiguous prefix* skippable. A boundary gap, possible match,
//! decoding fault or I/O issue leaves that region to the sequential reader.
use super::{prefix, utf8_prefix, Checkpoints, Encoding, Finder, Input, Result, Scope, Span};
use std::{
    io::{Read, Seek, SeekFrom},
    sync::mpsc,
    thread,
};

const STRIDE: usize = 256 * 1024;
const OVERLAP: usize = 4096;
const MIN_REMAINING: u64 = 32 * 1024 * 1024;

struct Step {
    start: u64,
    end: u64,
    lines: u64,
}

fn first_end(bytes: &[u8], encoding: Encoding) -> Option<usize> {
    encoding.line_end(&[], &bytes[..OVERLAP])
}

fn step(
    buf: &[u8],
    offset: u64,
    first: bool,
    enc: Encoding,
    pattern: Option<&Finder<'_>>,
) -> Option<Step> {
    // Both neighbors split immediately *after* the same physical newline.
    // All windows start at a code unit boundary, including for UTF-16.
    let start = if first { 0 } else { first_end(buf, enc)? };
    let end = STRIDE + first_end(&buf[STRIDE..], enc)?;
    let body = &buf[start..end];
    if pattern.is_some_and(|p| p.find(body).is_some()) {
        return None;
    }
    let (used, lines) = if enc == Encoding::Utf8 && pattern.is_none() {
        // Seeking past earlier lines, matching the sequential UTF-8 reader.
        utf8_prefix(body, u64::MAX, false)
    } else {
        prefix(body, enc, 0, Span::ALL)
    };
    (used == body.len()).then_some(Step {
        start: offset + start as u64,
        end: offset + end as u64,
        lines,
    })
}

pub(super) fn advance(
    scope: &Scope,
    input: &mut Input,
    enc: Encoding,
    pattern: Option<&Finder<'_>>,
    mut index: u64,
    limit: u64,
    mut points: Option<&mut Checkpoints>,
) -> Result<u64> {
    let origin = input.position();
    let remaining = input.len.unwrap_or(origin) - origin;
    if remaining < MIN_REMAINING || limit - index < 8192 {
        return Ok(index);
    }
    let workers = thread::available_parallelism().map_or(1, |n| n.get().min(4));
    if workers <= 1 {
        return Ok(index);
    }
    let stride = STRIDE as u64;
    let count = (remaining - OVERLAP as u64) / stride;
    let mut position = origin;
    thread::scope(|group| {
        let mut lanes = Vec::with_capacity(workers);
        for lane in 0..workers {
            let Some(mut file) = input.reopen(scope) else {
                return;
            };
            // One small queue per lane caps speculative work even while the
            // reader is waiting for the slowest handle. No data leaves a worker.
            let (send, recv) = mpsc::sync_channel(2);
            let worker = move || {
                let mut buf = vec![0u8; STRIDE + OVERLAP];
                for i in (lane as u64..count).step_by(workers) {
                    let at = origin + i * stride;
                    if file.seek(SeekFrom::Start(at)).is_err() || file.read_exact(&mut buf).is_err()
                    {
                        break;
                    }
                    let Some(step) = step(&buf, at, i == 0, enc, pattern) else {
                        break;
                    };
                    if send.send(step).is_err() {
                        break;
                    }
                }
            };
            if thread::Builder::new().spawn_scoped(group, worker).is_err() {
                return;
            }
            lanes.push(recv);
        }
        // Consuming in offset order is essential. Later successes cannot hide
        // earlier errors. Dropping all receivers stops the workers before join.
        for lane in lanes.iter().cycle() {
            let Ok(step) = lane.recv() else {
                break;
            };
            if step.start != position || step.lines >= limit - index {
                break;
            }
            index += step.lines;
            position = step.end;
            if let Some(hints) = points.as_deref_mut() {
                hints.record(index, position);
            }
        }
    });
    if position != origin {
        input.seek_text(position)?;
    }
    Ok(index)
}
