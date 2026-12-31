//! A logical document position or decoded archive offset never names
//! bytes in the physical container. Keep these selections count-only.
use super::plan::{Guard, Step, Version};
use crate::{
    archive,
    contract::{Op, Request},
    document,
    error::{Fault, Result},
    office,
};
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Logical {
    Worksheet,
    Sections(&'static str),
    Entries,
    Member,
}

impl Logical {
    pub(super) fn classify(
        req: &Request,
        keep: bool,
        id: &str,
        inherited: bool,
    ) -> Result<Option<Self>> {
        let op = req.op;
        if !matches!(op, Op::Query | Op::Search | Op::Read) || req.s("bytes").is_some() {
            return Ok(None);
        }
        // A table copy inherits its record layout, even with a new suffix.
        if inherited && req.s("member").is_none() && req.s("sheet").is_none() {
            return Ok(None);
        }
        if op == Op::Query {
            crate::query::check_source(req)?;
        }
        let kind = if archive::listing(req, None) {
            if req.s("sheet").is_some() {
                return Err(Fault::arg(
                    "Set member to the exact XLSX entry for a ZIP worksheet count.",
                ));
            }
            archive::validate_listing(req)?;
            Some(Self::Entries)
        } else if let Some(view) = office::view(req, None)?.or_else(|| document::view(req, None)) {
            if req.encoding.is_some() {
                return Err(Fault::arg("Omit encoding for document counts."));
            }
            Some(match view {
                "records" | "cells" => Self::Worksheet,
                other => Self::Sections(other),
            })
        } else if req.member().is_some() {
            Some(Self::Member)
        } else {
            None
        };
        if req.s("sheet").is_some() && kind != Some(Self::Worksheet) {
            return Err(Fault::arg("Use sheet for an XLSX count."));
        }
        if kind.is_some() && keep {
            let hint = if op == Op::Read {
                "Select bytes of the physical file for a raw copy."
            } else {
                "Use count:true instead of return:ref."
            };
            return Err(Fault::unsupported(format!(
                "Step {id}: logical matches have no original container ranges. {hint}"
            )));
        }
        Ok(kind)
    }

    /// A member literal comes from a direct read or inspect of that member.
    /// A reference to a physical inspect, listing or write pins the archive
    /// before decoding. Never accept one member's version as another's.
    pub(super) fn guard(
        kind: Option<Self>,
        req: &Request,
        version: Option<Version>,
        steps: &[Step],
    ) -> Result<Option<Guard>> {
        let Some(version) = version else {
            return Ok(None);
        };
        let member = kind.and_then(|_| req.member());
        if let Version::Step(i) = &version {
            if let Some(name) = steps[*i].member() {
                if member != Some(name) {
                    return Err(Fault::arg(
                        "Use if_version_ref with the same member or pin the archive version.",
                    ));
                }
                return Ok(Some(Guard::Member(version)));
            }
        }
        Ok(Some(
            if member.is_some() && matches!(version, Version::Literal(_)) {
                Guard::Member(version)
            } else {
                Guard::File(version)
            },
        ))
    }

    /// Reserve coverage in the pre-publication envelope. An implicit
    /// worksheet name can contain escaped characters, and is not known yet.
    pub(super) fn project(self, req: &Request, summary: &mut Value) {
        req.describe_member(summary);
        match self {
            Self::Worksheet => {
                summary["view"] = "records".into();
                summary["sheet"] = req.s("sheet").map_or_else(
                    || "\u{1}".repeat(office::MAX_SHEET_NAME).into(),
                    Value::from,
                );
                summary["sheet_count"] = u32::MAX.into();
                summary["sheets_not_scanned"] = u32::MAX.into();
                summary["visibility"] = "veryHidden".into();
                summary["formula_mode"] = "cached".into();
            }
            Self::Sections(view) => {
                summary["view"] = view.into();
                summary["text_only"] = true.into();
                match view {
                    "pages" => {
                        summary["page_count"] = u32::MAX.into();
                        summary["pages_without_text"] = u32::MAX.into();
                    }
                    "slides" => {
                        summary["slide_count"] = u32::MAX.into();
                        summary["slides_without_text"] = u32::MAX.into();
                    }
                    _ => {
                        summary["paragraph_count"] = u32::MAX.into();
                        summary["story"] = "main".into();
                    }
                }
            }
            Self::Entries => {
                summary["view"] = "entries".into();
                summary["format"] = "zip".into();
                summary["entries"] = 32768.into();
                if req.op == Op::Search {
                    summary["names_only"] = true.into();
                }
            }
            Self::Member => summary["view"] = "records".into(),
        }
    }
}

impl Step {
    pub(super) fn member(&self) -> Option<&str> {
        self.logical().and_then(|_| self.req.member())
    }
}
