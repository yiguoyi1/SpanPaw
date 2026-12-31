//! The first exclusive create consumes a key. A missing end frame is never
//! permission to re-run the operation. Chained checksums detect accidental
//! truncation and reordering within a trusted store.
use super::{digest, proof::Proof, Store};
use crate::{
    error::{Fault, Result},
    scope::{self, Scope},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    cell::Cell,
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    time::{SystemTime, UNIX_EPOCH},
};

const MAX_LOG: u64 = 128 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Event {
    Begin {
        format: u8,
        key: String,
        request: String,
        grant: String,
        unix_ms: u64,
    },
    Prepare(Vec<Proof>),
    Confirm {
        id: String,
        version: String,
        backup_version: Option<String>,
        #[serde(default, skip_serializing_if = "super::Args::is_empty")]
        details: super::Args,
    },
    End {
        exit: u8,
        receipt: Value,
    },
}

// A live Ticket belongs to exactly one sequential operation. Worker scopes
// never inherit a ticket. No session cache is needed for historical lookups.
pub(crate) struct Ticket {
    file: File,
    _parent: File,
    chain: Cell<[u8; 32]>,
}

fn next(previous: [u8; 32], event: &Event) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(previous);
    serde_json::to_writer(&mut hash, event).expect("serializable receipt");
    hash.finalize().into()
}

impl Ticket {
    pub(super) fn record(&self, event: Event) -> Result<()> {
        // Exclusive creation already blocks competing requests. Flush the
        // header with the first intent, before publishing anything. If there
        // is no mutation, End flushes both records before returning instead.
        let flush = !matches!(event, Event::Begin { .. });
        let chain = next(self.chain.get(), &event);
        let mut line = serde_json::to_vec(&(digest(chain), event)).expect("receipt frame");
        line.push(b'\n');
        (&self.file).write_all(&line)?;
        if flush {
            self.file.sync_all()?;
        }
        self.chain.set(chain);
        Ok(())
    }

    pub(crate) fn confirm(&self, id: &str, file: &super::FileFacts, receipt: &Value) -> Result<()> {
        let mut details = super::publication_details(receipt);
        if let Some(verified) = file.verified {
            details.insert("verified".into(), verified.into());
        }
        self.record(Event::Confirm {
            id: id.into(),
            version: file.version.clone().ok_or_else(Fault::unknown)?,
            backup_version: file.backup_version.clone(),
            details,
        })
    }
}

#[derive(Default)]
pub(super) struct History {
    pub proofs: Vec<Proof>,
    pub confirmed: Vec<String>,
    pub steps: super::Args,
    pub end: Option<(u8, Value)>,
}

pub(super) struct Operation {
    pub fingerprint: String,
    pub can_start: bool,
}

pub(super) enum Claim {
    Fresh(Ticket),
    Existing(History),
}

fn grant(scope: &Scope) -> Result<String> {
    use crate::contract::OPS;
    let root = scope.resolve(".", false)?;
    let name = scope.write_root()?.ok_or_else(Fault::denied)?;
    let writable = scope.resolve(&name, false)?;
    let enabled = OPS.map(|op| scope.surface.has(op));
    let info = (
        &root,
        scope::identity(&scope.open_dir(&root)?)?,
        &writable,
        scope::identity(&scope.open_dir(&writable)?)?,
        scope.mcp,
        scope.allow_edit,
        enabled,
        scope.surface.pipeline,
    );
    Ok(digest(
        serde_json::to_vec(&info).map_err(|_| Fault::denied())?,
    ))
}

impl Store {
    pub(crate) fn open(scope: &Scope, path: &std::path::Path) -> Result<Self> {
        if !scope.allows_write() {
            return Err(Fault::denied());
        }
        let dir = Scope::open(path, false, None)?;
        let root = scope.resolve(".", false)?;
        let log = dir.resolve(".", false)?;
        if log.starts_with(&root)
            || root.starts_with(&log)
            || scope::identity(&scope.open_dir(&root)?)? == scope::identity(&dir.open_dir(&log)?)?
        {
            return Err(Fault::arg("Use a private receipt directory outside --root. The two directories must not overlap."));
        }
        Ok(Self { dir })
    }

    pub(super) fn access(
        &self,
        scope: &Scope,
        key: &str,
        request: Option<Operation>,
    ) -> Result<Claim> {
        let grant = grant(scope)?;
        let key = digest(key);
        let name = format!("spanpaw-{key}.jsonl");
        let (path, parent, exists) = self.dir.destination(&name)?;
        if !exists {
            let Some(request) = request.as_ref() else {
                return Err(Fault::new(
                    "RECEIPT_NOT_FOUND",
                    "No record here. Check the store and key before deciding whether to retry.",
                    4,
                ));
            };
            if !request.can_start {
                return Err(Fault::budget());
            }
            let mut opts = OpenOptions::new();
            opts.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                opts.mode(0o600);
            }
            #[cfg(windows)]
            {
                use std::os::windows::fs::OpenOptionsExt;
                opts.share_mode(windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ);
            }
            match opts.open(&path) {
                Ok(file) => {
                    if self.dir.publication_stamp(&path)?.file_id() != scope::identity(&file)? {
                        return Err(Fault::denied());
                    }
                    let ticket = Ticket {
                        file,
                        _parent: parent,
                        chain: Cell::new([0; 32]),
                    };
                    let unix_ms = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_millis() as u64;
                    ticket.record(Event::Begin {
                        format: 1,
                        key,
                        request: request.fingerprint.clone(),
                        grant,
                        unix_ms,
                    })?;
                    #[cfg(unix)]
                    ticket._parent.sync_all()?;
                    return Ok(Claim::Fresh(ticket));
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e.into()),
            }
        }
        let history = (|| {
            let (mut file, stamp) = self.dir.open_stamped(&path)?;
            if stamp.len > MAX_LOG {
                return Err(Fault::unknown());
            }
            let mut data = Vec::new();
            (&mut file).take(MAX_LOG + 1).read_to_end(&mut data)?;
            if data.len() as u64 != stamp.len
                || !stamp.matches(&file)?
                || self.dir.publication_stamp(&path)? != stamp
            {
                return Err(Fault::unknown());
            }
            Ok(data)
        })();
        match history {
            Ok(bytes) => History::decode(
                &bytes,
                &key,
                &grant,
                request.as_ref().map(|op| op.fingerprint.as_str()),
            )
            .map(Claim::Existing),
            // A concurrent claim can still be initializing. Never infer that
            // the name is free from a sharing violation or unreadable file.
            Err(_) => Ok(Claim::Existing(History::default())),
        }
    }
}

impl History {
    fn decode(bytes: &[u8], key: &str, grant: &str, request: Option<&str>) -> Result<Self> {
        let mut result = Self::default();
        let mut chain = [0; 32];
        let mut lines = bytes.split_inclusive(|b| *b == b'\n').peekable();
        let mut first = true;
        while let Some(line) = lines.next() {
            if !line.ends_with(b"\n") {
                break;
            }
            let Ok((check, event)) = serde_json::from_slice::<(String, Event)>(line) else {
                break;
            };
            chain = next(chain, &event);
            if check != digest(chain) {
                break;
            }
            match event {
                Event::Begin {
                    format: 1,
                    key: k,
                    request: r,
                    grant: g,
                    ..
                } if first && key == k => {
                    if grant != g {
                        return Err(Fault::denied());
                    }
                    if request.is_some_and(|expected| expected != r) {
                        return Err(Fault::new("IDEMPOTENCY_CONFLICT",
                            "Key already belongs to another request. Check its status before using a new key.",4));
                    }
                    first = false;
                }
                Event::Prepare(items) if !first => result.proofs.extend(items),
                Event::Confirm {
                    id,
                    version,
                    backup_version,
                    details,
                } if !first => {
                    let mut step = Value::Object(details);
                    step["version"] = version.into();
                    if let Some(backup) = backup_version {
                        step["backup_version"] = backup.into();
                    }
                    result.steps.insert(id.clone(), step);
                    result.confirmed.push(id);
                }
                Event::End { exit, receipt }
                    if !first && lines.peek().is_none() && receipt.is_object() =>
                {
                    result.end = Some((exit, receipt));
                }
                _ => break,
            }
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{budget::Budget, contract::Op};
    use serde_json::json;

    fn fixture() -> (tempfile::TempDir, Scope, Ticket, std::path::PathBuf) {
        let temp = tempfile::tempdir().unwrap();
        let files = temp.path().join("data");
        let receipts = temp.path().join("state");
        for p in [&files, &receipts] {
            std::fs::create_dir(p).unwrap();
        }
        let scope = Scope::open(&files, false, None).unwrap();
        let store = Store::open(&scope, &receipts).unwrap();
        let Claim::Fresh(ticket) = store
            .access(
                &scope,
                "t",
                Some(Operation {
                    fingerprint: "operation".into(),
                    can_start: true,
                }),
            )
            .unwrap()
        else {
            panic!()
        };
        let file = std::fs::read_dir(receipts)
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        (temp, scope, ticket, file)
    }

    #[test]
    fn inaccessible_journal_stops_before_creating_a_file_or_backup() {
        let (temp, scope, mut ticket, log) = fixture();
        let orig = temp.path().join("data/a.txt");
        std::fs::write(&orig, b"initial").unwrap();
        let version = scope::version(&File::open(&orig).unwrap()).unwrap();
        ticket.file = File::open(log).unwrap();
        let scope = scope.for_recording(ticket);
        for req in [
            json!({"resource":"b.txt","text":"new"}),
            json!({"resource":"a.txt","text":"new","mode":"replace","if_version":version,"backup":"saved"}),
            json!({"resource":"a.txt","text":"new","mode":"append","strategy":"direct","if_version":version}),
        ] {
            let result = crate::dispatch(Op::Write, req.as_object().unwrap().clone(), &scope).reply;
            assert_ne!(result.1, 0);
            let body: Value = serde_json::from_str(result.0.unwrap().as_json()).unwrap();
            assert_eq!(body["committed"], false);
            assert!(
                matches!(
                    body["error"]["code"].as_str(),
                    Some("ACCESS_DENIED" | "IO_ERROR")
                ),
                "{body}"
            );
            assert_eq!(std::fs::read(&orig).unwrap(), b"initial");
            assert_eq!(
                std::fs::read_dir(temp.path().join("data")).unwrap().count(),
                1
            );
        }
    }

    #[test]
    fn failed_terminal_flush_preserves_the_known_commit_for_the_live_caller() {
        let (temp, scope, ticket, log) = fixture();
        let scope = scope.for_recording(ticket);
        let args = json!({"resource":"new.txt","text":"published"})
            .as_object()
            .unwrap()
            .clone();
        let budget = Budget::new(&args);
        let execution = crate::dispatch(Op::Write, args, &scope);
        assert_eq!(execution.reply.1, 0);
        let expected: Value =
            serde_json::from_str(execution.reply.0.as_ref().unwrap().as_json()).unwrap();
        let mut ticket = scope.into_ticket().unwrap();
        ticket.file = File::open(log).unwrap();
        let (failure, exit) = ticket.finish("write", budget, execution);
        let body: Value = serde_json::from_str(failure.unwrap().as_json()).unwrap();
        assert_eq!(exit, 6);
        assert_eq!(body["committed"], true);
        assert_eq!(body["version"], expected["version"]);
        assert_eq!(body["error"]["code"], "RECEIPT_INCOMPLETE");
        assert_eq!(
            std::fs::read(temp.path().join("data/new.txt")).unwrap(),
            b"published"
        );
    }
}
