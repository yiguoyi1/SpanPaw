//! Resolve header names once. Filtering or counting a sheet does not require
//! constructing and then discarding a JSON object for every source row.
use super::{unique_fields, Condition};
use crate::{
    contract::Request,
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
            known
                .get(name)
                .copied()
                .ok_or_else(|| Fault::arg("Unknown worksheet column. Inspect fields first."))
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
    pub fn matches<'b>(&self, cell: impl Fn(u16) -> Option<&'b Value>) -> bool {
        self.filters
            .iter()
            .all(|(i, test)| cell(*i).is_some_and(|v| test.matches_json(v)))
    }
    pub fn key(&self, col: u16) -> Option<&'a str> {
        self.output[usize::from(col)]
    }
}
