//! Logical reads for spreadsheets and presentations. Package offsets are
//! intentionally absent, since the data can span several compressed parts.
pub(crate) mod change;
mod package;
mod sheet;
pub(crate) use sheet::normalize_cells;
mod slides;
mod xml;
pub(crate) use xml::{Alternatives, MC};

use crate::{
    budget::Budget,
    contract::{Op, Request, Span},
    document::DocumentReply,
    error::{Fault, Result},
    page::Page,
    source::{Input, MAX_DOCUMENT},
};
use std::path::Path;

pub(crate) const MAX_SHEET_NAME: usize = 1024;

fn bad() -> Fault {
    Fault::data("Invalid or incomplete Office XML package. Use a valid, unencrypted XLSX or PPTX.")
}
pub fn format(name: &str) -> Option<&'static str> {
    let ext = Path::new(name).extension()?;
    if ext.eq_ignore_ascii_case("xlsx") {
        Some("xlsx")
    } else if ext.eq_ignore_ascii_case("pptx") {
        Some("pptx")
    } else {
        None
    }
}
pub fn validate(req: &Request) -> Result<()> {
    if req.s("sheet").is_some() || req.s("cells").is_some() {
        let view = req.selection()?.map(|p| p.0).or(req.s("view"));
        if req.table_options() {
            return Err(Fault::arg("Omit CSV options for an XLSX worksheet."));
        }
        if req.s("sheet").is_some_and(str::is_empty)
            || req.args.contains_key("full")
            || req.args.contains_key("ocr")
            || req.num("max_edge").is_some()
            || req.s("as").is_some()
            || req.encoding.is_some()
            || req.op == Op::Inspect && !req.args.contains_key("fields")
            || req.s("cells").is_some() && view.is_some_and(|v| v != "cells")
            || view.is_some_and(|v| !matches!(v, "cells" | "records"))
            || req.resource() == "-"
        {
            return Err(Fault::arg("Use sheet with XLSX cells, records or field discovery. Use cells for a single A1 range."));
        }
    }
    Ok(())
}
pub fn view(req: &Request, requested: Option<&str>) -> Result<Option<&'static str>> {
    if !matches!(req.op, Op::Read | Op::Sample | Op::Query | Op::Search) {
        return Ok(None);
    }
    // An explicit worksheet selector fixes the view before the ZIP is read.
    // Member selection still has to prove the workbook exists and is unique.
    let worksheet = req.s("sheet").is_some() || req.s("cells").is_some();
    let format = if worksheet && req.member().is_none() && crate::archive::plain_zip(req.resource())
    {
        Some("xlsx")
    } else {
        format(req.logical_name())
    };
    let view = match requested {
        Some("slides") => Some("slides"),
        Some("sheets") if matches!(req.op, Op::Read | Op::Sample) => Some("sheets"),
        Some("cells") => Some("cells"),
        Some("records") if format == Some("xlsx") && req.s("as").is_none() => Some("records"),
        None if req.s("as").is_none() => match format {
            Some("xlsx") if req.op == Op::Query => Some("records"),
            Some("xlsx") => Some("cells"),
            Some("pptx") if req.op != Op::Query => Some("slides"),
            _ => None,
        },
        _ => None,
    };
    if worksheet && !matches!(view, Some("cells" | "records")) {
        return Err(Fault::arg("Use sheet and cells with XLSX files."));
    }
    if let Some(v) = view {
        if req.packed() && matches!(v, "cells" | "sheets") {
            return Err(Fault::arg(if req.mcp.is_some() {
                "Use packed with view records for XLSX rows. Omit cells or omit packed."
            } else {
                "Use view records (--view records) with packed for XLSX rows. Omit cells or omit packed."
            }));
        }
        if req.resource() == "-"
            || req.s("as").is_some()
            || req.encoding.is_some()
            || req.table_options()
            || req.args.contains_key("offsets")
            || req.args.contains_key("reverse")
            || req.args.contains_key("pointers")
            || req.num("snippet").is_some()
            || req.num("context").is_some()
            || req.op == Op::Query && v != "records"
        {
            return Err(Fault::arg("Use Office views on a local file with logical locations. Omit text, offset and CSV/JSON options."));
        }
    }
    Ok(view)
}
fn validate_resume(page: &Page, span: Span, end: u64) -> Result<()> {
    if page
        .resume
        .is_some_and(|p| p.index < span.start || p.index >= end || p.offset != 0 || p.other != 0)
    {
        return Err(Fault::stale());
    }
    Ok(())
}
fn load(req: &Request, input: &mut Input) -> Result<Vec<u8>> {
    let cap = req.num("max_scan_bytes").unwrap_or(u64::MAX);
    if input.len.is_some_and(|n| n > cap) {
        return Err(Fault::scan());
    }
    let too_large =
        || Fault::limit("Office file exceeds 32 MiB. Read bytes or use a dedicated reader.");
    if input.len.is_some_and(|n| n > MAX_DOCUMENT as u64) {
        return Err(too_large());
    }
    let data = input.bytes(MAX_DOCUMENT + 1)?;
    if data.len() > MAX_DOCUMENT {
        return Err(too_large());
    }
    if !input.finished() {
        return Err(Fault::scan());
    }
    Ok(data)
}
pub fn read(
    cache: &crate::extraction::Cache,
    req: &Request,
    input: &mut Input,
    budget: Budget,
    view: &str,
    span: Span,
) -> Result<DocumentReply> {
    let page = Page::new(req, budget, view, input.version.as_deref(), None)?;
    // Common read handling validates predicates before returning a partial count.
    let data = load(req, input)?;
    if view == "slides" {
        return slides::read(cache, &data, req, page, span);
    }
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        sheet::read(cache, &data, req, page, view, span)
    }))
    .map_err(|_| bad())?
}
/// The cold pre-publication path only needs the selected sheet name.
/// Do not materialize shared strings, rows or a result table here.
pub(crate) fn default_sheet(data: &[u8]) -> Result<String> {
    std::panic::catch_unwind(|| sheet::default_sheet(data)).map_err(|_| bad())?
}

pub(crate) struct SheetCounts {
    pub coverage: serde_json::Value,
    pub totals: Vec<Result<u64>>,
}

pub(crate) fn sheet_counts(requests: &[&Request], input: &mut Input) -> Result<SheetCounts> {
    let data = load(requests[0], input)?;
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        sheet::pipeline_counts(&data, requests)
    }))
    .map_err(|_| bad())?
}

pub fn fields(
    req: &Request,
    input: &mut Input,
    cache: &crate::extraction::Cache,
) -> Result<sheet::Schema> {
    let data = load(req, input)?;
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        sheet::fields(cache, &data, req)
    }))
    .map_err(|_| bad())?
}
