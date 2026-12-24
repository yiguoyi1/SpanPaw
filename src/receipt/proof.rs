//! Check a caller-supplied destination against a prepared publication without
//! disclosing paths. Observed evidence never promotes an unknown commit.
use super::{
    digest,
    journal::{Event, Ticket},
};
use crate::{
    error::{Fault, Result},
    scope::{self, Scope},
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::{Read, Seek, SeekFrom};

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Expected {
    Version {
        after: String,
        before: Option<String>,
    },
    Append {
        file: String,
        offset: u64,
        length: usize,
        hash: String,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Proof {
    path: String,
    expected: Expected,
}

impl Ticket {
    pub(crate) fn staged(&self, name: &str, receipt: &Value) -> Result<()> {
        let mut items = vec![Proof {
            path: digest(name),
            expected: Expected::Version {
                after: receipt["version"]
                    .as_str()
                    .ok_or_else(Fault::conflict)?
                    .into(),
                before: receipt["previous_version"].as_str().map(str::to_owned),
            },
        }];
        if let Some(backup) = receipt["backup"].as_str() {
            items.push(Proof {
                path: digest(backup),
                expected: Expected::Version {
                    after: receipt["backup_version"]
                        .as_str()
                        .ok_or_else(Fault::conflict)?
                        .into(),
                    before: None,
                },
            });
        }
        self.record(Event::Prepare(items))
    }

    pub(crate) fn direct(&self, name: &str, id: [u8; 16], offset: u64, bytes: &[u8]) -> Result<()> {
        self.record(Event::Prepare(vec![Proof {
            path: digest(name),
            expected: Expected::Append {
                file: digest(id),
                offset,
                length: bytes.len(),
                hash: digest(bytes),
            },
        }]))
    }
}

pub(super) fn observe(scope: &Scope, items: &[Proof], name: &str) -> Result<Value> {
    let tag = digest(name);
    let proof = items
        .iter()
        .rev()
        .find(|p| p.path == tag)
        .ok_or_else(Fault::denied)?;
    let path = match scope.destination(name) {
        Ok((path, _, true)) => path,
        Ok((_, _, false)) => return Ok(json!({"state":"missing"})),
        Err(e) if e.code == "NOT_FOUND" => return Ok(json!({"state":"missing"})),
        Err(e) => return Err(e),
    };
    let (mut reader, stamp) = scope.open_stamped(&path)?;
    let current = stamp.version();
    let mut observed = json!({"version":current});
    let state = match &proof.expected {
        Expected::Version { after, before } => {
            if &current == after {
                "version_matches"
            } else if before.as_ref() == Some(&current) {
                "previous_version"
            } else {
                "different"
            }
        }
        Expected::Append {
            file,
            offset,
            length,
            hash,
        } => {
            if *length > crate::transfer::INLINE_MAX {
                return Err(Fault::unknown());
            }
            let same_file = &digest(stamp.file_id()) == file;
            observed["same_file"] = same_file.into();
            let end = offset
                .checked_add(*length as u64)
                .ok_or_else(Fault::unknown)?;
            if same_file {
                // Availability says only how much of the interval exists.
                // A short prefix has no independently verifiable digest.
                let available = stamp.len.min(end).saturating_sub(*offset);
                observed["size_bytes"] = stamp.len.into();
                observed["range"] = json!({"start":offset, "end":end, "available_bytes":available});
            }
            if !same_file || stamp.len < end {
                "different"
            } else {
                let mut data = vec![0; *length];
                reader.seek(SeekFrom::Start(*offset))?;
                reader.read_exact(&mut data)?;
                if &digest(data) == hash {
                    "append_matches"
                } else {
                    "different"
                }
            }
        }
    };
    if !stamp.matches(&reader)? || scope::version(&scope.open_file(&path)?)? != current {
        return Err(Fault::conflict());
    }
    observed["state"] = state.into();
    Ok(observed)
}
