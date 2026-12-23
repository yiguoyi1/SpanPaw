//! Streaming bounded copies for guarded publication. Never consume bytes past
//! the original version's length, even if the file grows during the read.
use crate::error::{Fault, Result};
use std::io::{self, Read, Write};

// An unbuffered Windows File passed through Take and an arbitrary Write can
// otherwise fall back to many tiny ReadFile/WriteFile pairs.
const BLOCK: usize = 256 * 1024;

pub(super) fn exact(
    input: &mut impl Read,
    output: &mut (impl Write + ?Sized),
    len: u64,
) -> Result<()> {
    if len == 0 {
        return Ok(());
    }
    let mut source = input.take(len);
    if len <= 8192 {
        if io::copy(&mut source, output)? != len {
            return Err(Fault::conflict());
        }
        return Ok(());
    }
    let mut buf = vec![0; len.min(BLOCK as u64) as usize];
    while source.limit() > 0 {
        let n = match source.read(&mut buf) {
            Ok(0) => return Err(Fault::conflict()),
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.into()),
        };
        output.write_all(&buf[..n])?;
    }
    Ok(())
}
