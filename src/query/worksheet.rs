//! Resolve header names once. Filtering or counting a sheet does not require
//! constructing and then discarding a JSON object for every source row.
use super::{unique_fields, Condition};
use crate::{
    contract::{Op, Request},
    error::{Fault, Result},
};
use serde_json::Value;
use std::collections::HashMap;

pub(crate) struct Plan<'a> {
    filters: Vec<(u16, Condition)>,
    output: Vec<Option<&'a str>>,
}
impl<'a> Plan<'a> {
    pub fn new(req: &Request, names: &[(u16, &'a str)]) -> Result<Self> {
        let known = names
            .iter()
            .map(|&(i, name)| (name, i))
            .collect::<HashMap<_, _>>();
        let index = |name: &str| {
            known.get(name).copied().ok_or_else(|| {
                let hint = match (req.mcp, req.member().is_some()) {
                    (Some(s), _) if !s.has(Op::Inspect) => {
                        return Fault::arg("Unknown worksheet column. Check the header.")
                    }
                    (None, true) => "Keep --sheet/--member for inspect FILE --fields.",
                    (Some(_), true) => "Keep sheet/member for io_inspect fields:true.",
                    (None, false) => "Check columns with inspect FILE --fields. Keep --sheet.",
                    (Some(_), false) => "Check columns with io_inspect fields:true. Keep sheet.",
                };
                Fault::arg(hint).with_brief("Unknown worksheet column.")
            })
        };
        let filters = req
            .args
            .get("where")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|v| {
                let c = Condition::parse(v, false, true)?;
                Ok((index(&c.field.name)?, c))
            })
            .collect::<Result<_>>()?;
        let mut selected = Vec::new();
        if let Some(columns) = req.args.get("select").and_then(Value::as_array) {
            selected = columns
                .iter()
                .map(|c| c.as_str().unwrap_or_default().to_owned())
                .collect();
            unique_fields(&selected)?;
        }
        if let Some(group) = req.group_field() {
            selected.push(group.to_owned());
        }
        let mut output = vec![None; names.last().map_or(0, |&(i, _)| usize::from(i) + 1)];
        if selected.is_empty() {
            for &(col, name) in names {
                output[usize::from(col)] = Some(name);
            }
        } else {
            for field in selected {
                let col = index(&field)?;
                let name = known
                    .get_key_value(field.as_str())
                    .expect("validated header")
                    .0;
                output[usize::from(col)] = Some(*name);
            }
        }
        Ok(Self { filters, output })
    }
    pub fn matches<'b>(&self, cell: impl Fn(u16) -> Option<&'b Value>) -> Result<bool> {
        for (i, test) in &self.filters {
            let Some(v) = cell(*i) else { return Ok(false) };
            if !test
                .matches_json(v)
                .ok_or_else(|| Fault::data(super::predicate::BAD_EXPONENT))?
            {
                return Ok(false);
            }
        }
        Ok(true)
    }
    pub fn key(&self, col: u16) -> Option<&'a str> {
        self.output[usize::from(col)]
    }
}
