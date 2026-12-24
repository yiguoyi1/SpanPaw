//! Refine a rejected publication budget without guessing a worksheet name.
//! This cold path buffers at most one document limit across the whole plan.
//! The first count consumes the metered input after rechecking its identity.
use super::{Logical, Report, Step};
use crate::{
    archive,
    budget::Budget,
    error::{Fault, Result},
    office,
    scope::{change_time, Scope},
    source::{Input, Scan, MAX_DOCUMENT},
};
use std::cell::RefCell;

#[derive(Default)]
pub(super) struct Sheets(RefCell<Vec<Prepared>>);

struct Prepared {
    path: String,
    member: Option<String>,
    outer_version: Option<String>,
    changed: Option<(i64, i64)>,
    sheet: String,
    input: Option<Input>,
}

impl Prepared {
    fn matches(&self, step: &Step) -> bool {
        super::super::plan::same_path(&self.path, step.req.resource())
            && self.member.as_deref() == step.member()
    }
}

fn implicit(step: &Step) -> bool {
    // Never inspect an output before its producer has installed it.
    step.logical == Some(Logical::Worksheet)
        && step.req.s("sheet").is_none()
        && step.size_hint.is_some()
}

impl Sheets {
    fn name(&self, step: &Step, scope: &Scope, scan: &Scan) -> Result<String> {
        let mut entries = self.0.borrow_mut();
        if let Some(saved) = entries.iter().find(|s| s.matches(step)) {
            return Ok(saved.sheet.clone());
        }
        let used: u64 = entries.iter().filter_map(|s| s.input.as_ref()?.len).sum();
        let available = (MAX_DOCUMENT as u64).saturating_sub(used);
        let mut input = Input::open(scope, step.req.resource(), scan.clone(), None)?;
        let len = input.len.ok_or_else(Fault::denied)?;
        if len > scan.remaining().min(available) {
            return Err(Fault::budget());
        }
        let outer_version = input.version.clone();
        let changed = input.file().and_then(change_time);
        let data = if step.member().is_some() {
            archive::select_metered(&step.req, &mut input, scan)?;
            let data = input.member_bytes().expect("selected member");
            if data.len() as u64 > available {
                return Err(Fault::budget());
            }
            data
        } else {
            input.window(len as usize, len)?
        };
        let sheet = office::default_sheet(data)?;
        input.verify(scope)?;
        entries.push(Prepared {
            path: step.req.resource().to_owned(),
            member: step.member().map(str::to_owned),
            outer_version,
            changed,
            sheet: sheet.clone(),
            input: Some(input),
        });
        Ok(sheet)
    }

    pub(super) fn check(
        &self,
        mut pending: Report<'_>,
        future: &[Step],
        scope: &Scope,
        scan: &Scan,
        budget: Budget,
    ) -> Result<()> {
        if budget.pack_done(&pending).is_ok() {
            return Ok(());
        }
        // A budget that cannot even contain the rest of the envelope must
        // fail without opening another file. Keep all other upper bounds.
        let candidates = || future.iter().filter(|s| s.selected && implicit(s));
        for step in candidates() {
            pending
                .results
                .get_mut(step.id.as_str())
                .expect("selected")
                .to_mut()["sheet"] = "".into();
        }
        budget.pack_done(&pending)?;
        for step in candidates() {
            let name = self.name(step, scope, scan).map_err(|_| Fault::budget())?;
            pending
                .results
                .get_mut(step.id.as_str())
                .expect("selected")
                .to_mut()["sheet"] = name.into();
        }
        budget.pack_done(&pending).map(|_| ())
    }

    pub(super) fn restore(&self, step: &Step, input: &mut Input, scope: &Scope) -> Result<()> {
        if !implicit(step) {
            return Ok(());
        }
        let mut entries = self.0.borrow_mut();
        if let Some(saved) = entries.iter_mut().find(|s| s.matches(step)) {
            if saved.outer_version != input.version
                || saved.changed != input.file().and_then(change_time)
            {
                return Err(Fault::conflict());
            }
            if let Some(ready) = saved.input.take() {
                ready.verify(scope)?;
                *input = ready;
            }
        }
        Ok(())
    }
}
