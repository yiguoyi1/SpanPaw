//! Stateless polling of local append-only logs. Page cursors remain strict:
//! a checkpoint only witnesses the file identity and bounded byte samples.
use crate::{
    budget::{Budget, Payload},
    contract::Request,
    error::{Fault, Result},
    scope,
    source::{Input, Scan},
};
use base64::{
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
    Engine,
};
use serde_json::json;
use sha2::{Digest, Sha256};

const HEAD: usize = 256;
const TAIL: usize = 4096 - HEAD;

fn stale() -> Fault {
    Fault::new("STALE_CHECKPOINT", "Log identity, size or sampled bytes changed. Inspect the file before restarting from start or end.", 4)
}

// Bind the previous size and version as well as the consumed offset. Growth
// can change the version. A same-size rewrite must not look like an idle poll.
struct Mark {
    offset: u64,
    size: u64,
    version: [u8; 8],
}
impl Mark {
    fn parse(token: &str) -> Result<Self> {
        if token.len() != 54 {
            return Err(stale());
        }
        let b = URL_SAFE_NO_PAD.decode(token).map_err(|_| stale())?;
        if b.len() != 40 {
            return Err(stale());
        }
        Ok(Self {
            offset: u64::from_le_bytes(b[0..8].try_into().unwrap()),
            size: u64::from_le_bytes(b[8..16].try_into().unwrap()),
            version: b[16..24].try_into().unwrap(),
        })
    }
    fn token(&self, binding: &Sha256, sample: &[u8], added: &[u8]) -> String {
        let mut b = [0; 40];
        b[..8].copy_from_slice(&self.offset.to_le_bytes());
        b[8..16].copy_from_slice(&self.size.to_le_bytes());
        b[16..24].copy_from_slice(&self.version);
        // Hash the two edges across the slice boundary without copying
        // the payload. Middle bytes never participate in a checkpoint.
        let head_new = HEAD.saturating_sub(sample.len()).min(added.len());
        let tail_old = TAIL.saturating_sub(added.len()).min(sample.len());
        let hash = binding
            .clone()
            .chain_update(&b[..24])
            .chain_update(&sample[..sample.len().min(HEAD)])
            .chain_update(&added[..head_new])
            .chain_update(&sample[sample.len() - tail_old..])
            .chain_update(&added[added.len().saturating_sub(TAIL)..])
            .finalize();
        b[24..].copy_from_slice(&hash[..16]);
        URL_SAFE_NO_PAD.encode(b)
    }
}

fn history(input: &mut Input, offset: u64, scan: &Scan) -> Result<Vec<u8>> {
    let need = offset.min((HEAD + TAIL) as u64);
    if need > scan.remaining() {
        return Err(Fault::scan());
    }
    if offset == need {
        return input.bytes(need as usize);
    }
    let mut bytes = input.bytes(HEAD)?;
    input.seek(offset - TAIL as u64)?;
    bytes.extend(input.bytes(TAIL)?);
    Ok(bytes)
}

pub(super) fn read(
    req: &Request,
    input: &mut Input,
    budget: Budget,
    scan: &Scan,
    since: &str,
) -> Result<Payload> {
    let file = input
        .file()
        .ok_or_else(|| Fault::arg("Since requires a local file."))?;
    let size = input.len.expect("regular file");
    let version = input.version.clone().expect("regular file");
    let tag: [u8; 8] = version.as_bytes()[..8].try_into().unwrap();
    let binary = req.s("as") == Some("binary");
    let binding = Sha256::new()
        .chain_update(b"SpanPaw/since/v1\0")
        .chain_update(scope::identity(file)?)
        .chain_update([binary as u8])
        .chain_update(req.resource().as_bytes());
    let mark = match since {
        "start" => Mark {
            offset: 0,
            size,
            version: tag,
        },
        "end" => Mark {
            offset: size,
            size,
            version: tag,
        },
        _ => Mark::parse(since)?,
    };
    let start = mark.offset;
    if start > mark.size || mark.size > size || mark.size == size && mark.version != tag {
        return Err(stale());
    }
    let sample = history(input, start, scan)?;
    if !matches!(since, "start" | "end") && mark.token(&binding, &sample, &[]) != since {
        return Err(stale());
    }
    if !binary && since == "end" {
        crate::encoding::utf8_boundary(&sample, size)?;
    }
    let window = if binary {
        budget.base64_input_limit()
    } else {
        budget.encoded_limit()
    };
    let take = (size - start).min(scan.remaining()).min(window as u64);
    if start < size && take == 0 {
        return Err(Fault::scan());
    }
    let raw = input.bytes(take as usize)?;
    if raw.len() as u64 != take {
        return Err(Fault::conflict());
    }
    let eof = start + take == size;
    let text = if binary {
        ""
    } else {
        match std::str::from_utf8(&raw) {
            Ok(s) => s,
            Err(e) if e.error_len().is_none() => {
                if e.valid_up_to() == 0 && !eof {
                    return Err(if scan.remaining() == 0 {
                        Fault::scan()
                    } else {
                        Fault::budget()
                    });
                }
                std::str::from_utf8(&raw[..e.valid_up_to()]).unwrap()
            }
            Err(_) => {
                return Err(Fault::data(
                    "Expected UTF-8 log chunks. Use since with as binary for raw bytes.",
                ))
            }
        }
    };
    let full = if binary { raw.len() } else { text.len() };
    let mut n = full;
    loop {
        let end = start + n as u64;
        let checkpoint = Mark {
            offset: end,
            size,
            version: tag,
        }
        .token(&binding, &sample, &raw[..n]);
        let done = eof && n == full;
        let mut r = json!({"v":1,"state":if done {"done"} else {"more"},"version":version,
            "start":start,"end":end,"size_bytes":size,"checkpoint":checkpoint});
        if !req.args.contains_key("compact") {
            r["op"] = "read".into();
            r["resource"] = req.resource().into();
            r["view"] = "since".into();
        }
        if binary {
            r["data_b64"] = STANDARD.encode(&raw[..n]).into();
        } else {
            r["text"] = text[..n].into();
            // A writer can be in the middle of a UTF-8 scalar. The checkpoint
            // stays before those bytes; the next poll will include them.
            if done && n < raw.len() {
                r["pending_bytes"] = (raw.len() - n).into();
            }
        }
        if let Ok(p) = budget.try_pack(r) {
            return Ok(p);
        }
        if n <= 1 {
            return Err(Fault::budget());
        }
        let previous = n;
        n /= 2;
        if !binary {
            while n > 0 && !text.is_char_boundary(n) {
                n -= 1;
            }
            if n == 0 {
                n = text.chars().next().unwrap().len_utf8();
            }
        }
        if n >= previous {
            return Err(Fault::budget());
        }
    }
}
