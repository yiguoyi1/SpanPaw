//! Create only. A large selection can feed adjacent destinations while its
//! source is still in the parser. Publication always waits for the write step.
use super::publish::{Destination, Stage};
use crate::{
    budget::Budget,
    contract::Request,
    error::{Fault, Result},
    scope::Scope,
    source::{Scan, BLOCK},
    spans::SpanSet,
};
use serde_json::{json, Value};
use std::io::{BufWriter, Write};

struct Staged<'a> {
    dst: Destination<'a>,
    buf: BufWriter<Stage>,
}

impl<'a> Staged<'a> {
    fn new(req: &'a Request, scope: &'a Scope, size: Option<u64>, capacity: usize) -> Result<Self> {
        let dst = Destination::open(req, scope, false)?;
        let buf = BufWriter::with_capacity(capacity, dst.result(size)?);
        Ok(Self { dst, buf })
    }
}

/// No file is opened until the small shared buffer overflows. A staging
/// error belongs to its write step, even if a later input record is invalid.
pub(crate) struct SpanWrite<'a> {
    req: &'a Request,
    scope: &'a Scope,
    header: Option<bool>,
    prepared: Option<Result<Staged<'a>>>,
}

impl<'a> SpanWrite<'a> {
    pub fn new(req: &'a Request, scope: &'a Scope, header: Option<bool>) -> Self {
        Self {
            req,
            scope,
            header,
            prepared: None,
        }
    }

    /// Reserve only the bytes this destination will actually consume.
    /// On exhaustion fall back to reading the saved ranges at write time.
    pub fn append(&mut self, data: &[u8], prefix: usize, spare: &mut u64) -> bool {
        let bytes = if self.header == Some(false) {
            &data[prefix..]
        } else {
            data
        };
        if bytes.is_empty() {
            return true;
        }
        let Some(left) = spare.checked_sub(bytes.len() as u64) else {
            return false;
        };
        *spare = left;
        let staged = self
            .prepared
            .get_or_insert_with(|| Staged::new(self.req, self.scope, None, BLOCK));
        if let Ok(dest) = staged {
            if let Err(err) = dest.buf.write_all(bytes) {
                *staged = Err(err.into());
            }
        }
        true
    }

    pub fn failed(&self) -> bool {
        matches!(self.prepared, Some(Err(_)))
    }

    /// Publish strictly in order. Even when two files were staged during
    /// selection, check each only at its own step and on this thread.
    pub fn finish(
        self,
        selection: &SpanSet,
        scan: Scan,
        budget: Budget,
        accept: &dyn Fn(&Value) -> Result<()>,
    ) -> Result<Value> {
        let size = selection.export_size(self.header)?;
        let mut input = selection.open(self.scope, scan.clone())?;
        let staged = match self.prepared {
            Some(result) => {
                let ready = result?;
                scan.charge(size)?;
                ready
            }
            None => {
                // A complete contiguous slice is written once. Only a sparse
                // replay needs another buffer to combine small writes.
                let copy = selection.buffered_copy(self.header);
                let capacity = if copy.is_some() { 0 } else { BLOCK };
                let mut target = Staged::new(self.req, self.scope, Some(size), capacity)?;
                if let Some(raw) = copy {
                    scan.charge(size)?;
                    target.buf.write_all(raw)?;
                } else {
                    selection.visit(&mut input, self.header, scan.remaining(), |data| {
                        target.buf.write_all(data)?;
                        Ok(true)
                    })?;
                }
                target
            }
        };
        let out = staged.buf.into_inner().map_err(|e| e.into_error())?;
        if out.written != size {
            return Err(Fault::conflict());
        }
        let mut receipt = json!({"v":1,"op":"write","state":"done","mode":"create","resource":self.req.resource(),
            "source":{"resource":selection.source,"version":selection.version},
            "matches":selection.count,"committed":true});
        selection.reopen(self.header).describe(&mut receipt);
        staged.dst.finish_checked(
            out,
            receipt,
            budget,
            || selection.verify(&input, self.scope),
            accept,
        )
    }
}
