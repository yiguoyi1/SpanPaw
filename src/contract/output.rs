//! Which results to produce is independent of metadata and transport.
//! Only item-bearing modes admit a packed layout. Keep normalized strings
//! in the argument map so cursor binding never needs a second copy.
use super::{Fault, Map, Op, Request, Result, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Layout {
    Objects,
    Packed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Output {
    Values(Layout),
    Locations(Layout),
    Count,
    CountBy,
}

impl Output {
    pub(super) fn parse(args: &Map<String, Value>) -> Result<Self> {
        let has = |k: &str| args.contains_key(k);
        let row_options = || {
            [
                "locations",
                "first",
                "offsets",
                "cursor",
                "save_next",
                "select",
            ]
            .iter()
            .any(|key| has(key))
        };
        if let Some(field) = args.get("count_by") {
            if field.as_str().is_none_or(|s| s.trim().is_empty()) || has("count") || row_options() {
                return Err(Fault::arg("Use count_by with a scalar field, filters and an optional limit. Omit paging and row options."));
            }
            reject_packed(args)?;
            return Ok(Self::CountBy);
        }
        if has("count") {
            if row_options() || has("limit") {
                return Err(Fault::arg("Count returns one total. Omit locations, offsets, select, first and paging options."));
            }
            reject_packed(args)?;
            return Ok(Self::Count);
        }
        let layout = if has("packed") {
            Layout::Packed
        } else {
            Layout::Objects
        };
        if has("locations") {
            if has("select") {
                return Err(Fault::arg("Locations omit all values. Omit select."));
            }
            return Ok(Self::Locations(layout));
        }
        Ok(Self::Values(layout))
    }
}

fn reject_packed(args: &Map<String, Value>) -> Result<()> {
    if args.contains_key("packed") {
        return Err(Fault::arg(
            "Use packed for lines or records without counts, snippets or context.",
        ));
    }
    Ok(())
}

impl Request {
    pub(super) fn validate_layout(&self) -> Result<()> {
        if !self.packed() {
            return Ok(());
        }
        if self.op == Op::Diff {
            if self.s("lines").is_some() || self.s("view").is_some_and(|s| s != "bytes") {
                return Err(Fault::arg("Use packed only with byte differences."));
            }
        } else if ["full", "ocr", "snippet", "context", "cells"]
            .iter()
            .any(|&key| self.args.contains_key(key))
            || self
                .s("view")
                .is_some_and(|v| !matches!(v, "lines" | "records"))
            || self
                .selection()?
                .is_some_and(|(v, _)| !matches!(v, "lines" | "records"))
        {
            return Err(Fault::arg(
                "Use packed for lines or records without counts, snippets or context.",
            ));
        }
        Ok(())
    }

    pub(crate) fn counting(&self) -> bool {
        self.output == Output::Count
    }
    pub(crate) fn aggregate(&self) -> bool {
        matches!(self.output, Output::Count | Output::CountBy)
    }
    pub(crate) fn locations(&self) -> bool {
        matches!(self.output, Output::Locations(_))
    }
    pub(crate) fn group_field(&self) -> Option<&str> {
        match self.output {
            Output::CountBy => self.s("count_by"),
            _ => None,
        }
    }
    pub(crate) fn packed(&self) -> bool {
        matches!(
            self.output,
            Output::Values(Layout::Packed) | Output::Locations(Layout::Packed)
        )
    }
    /// A reference keeps source ranges and skips materializing item values.
    /// No count flag is injected into a read operation that does not allow it.
    pub(crate) fn retain_spans(&mut self) {
        debug_assert!(matches!(self.op, Op::Query | Op::Read | Op::Search));
        debug_assert_eq!(self.output, Output::Values(Layout::Objects));
        self.output = Output::Count;
    }
}
