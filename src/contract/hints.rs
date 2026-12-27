//! Corrections are advice only. Never redirect an operation, reflect a value,
//! or send an MCP client to a tool outside this session's permissions.
use super::{Fault, Op, Request, Surface};

impl Op {
    pub(crate) fn search_usage() -> Fault {
        Fault::arg("Use search FILE -e TEXT or search DIR -g GLOB -e TEXT. For a search switch as text use --contains=--count.")
            .with_brief("Use search FILE -e TEXT.")
    }

    pub(crate) fn option_hint(self, key: &str, tools: Option<Surface>) -> Option<Fault> {
        use Op::*;
        let enabled = |op| tools.is_none_or(|s| s.has(op));
        let option = |op: Op, field: &str| match tools {
            Some(_) => format!("io_{} with {field}", op.name()),
            None => format!("{} --{field}", op.name()),
        };
        let (op, field, purpose) = match (self, key) {
            (Query, "path") if enabled(Read) => {
                let (full, brief) = json_routes(tools);
                return Some(Fault::arg(full).with_brief(brief));
            }
            (Query, "path") | (Read, "array") => (Query, "array", "JSON rows"),
            (Query, "fields") if enabled(Inspect) => {
                return Some(if tools.is_some() {
                    Fault::arg("Use io_query with select to choose columns or io_inspect with fields to list them.")
                        .with_brief("Use select or io_inspect with fields.")
                } else {
                    Fault::arg(
                        "Use query --select to choose columns or inspect --fields to list them.",
                    )
                    .with_brief("Use query --select or inspect --fields.")
                });
            }
            (Query, "fields") => (Query, "select", "columns"),
            (Query, "lines") => (Query, "rows", "a record range"),
            (Read, "select") => (Query, "select", "selected columns"),
            (Read | Query, "contains") | (Search, "pattern") => {
                (Search, "contains", "literal text")
            }
            (Read | Search, "where") => (Query, "where", "record filters"),
            _ => return None,
        };
        enabled(op).then(|| Fault::arg(format!("Use {} for {purpose}.", option(op, field))))
    }
}

// Both routes are available to the caller. Never echo a private selector.
fn json_routes(tools: Option<Surface>) -> (&'static str, &'static str) {
    if tools.is_some() {
        (
            "Use io_query with array for rows or io_read with path for one value.",
            "io_query with array or io_read with path.",
        )
    } else {
        (
            "Use query --array for rows or read --path for one value.",
            "Use query --array or read --path.",
        )
    }
}

impl Request {
    // An explicit view can correctly open a misnamed file. Consult the
    // suffix only after decoding failed, never to change what we read.
    pub(crate) fn document_view_error(&self, view: Option<&str>, mut err: Fault) -> Fault {
        use crate::transfer::structured::Format;
        let Some(view @ ("pages" | "paragraphs" | "slides" | "sheets" | "cells" | "records")) =
            view
        else {
            return err;
        };
        if !matches!(self.op, Op::Read | Op::Search)
            || self.s("as").is_some()
            || self.args.contains_key("ocr")
        {
            return err;
        }
        if let Some(kind) = Format::extension(self.logical_name()) {
            if view != kind.key() && !(kind == Format::Book && matches!(view, "records" | "sheets"))
            {
                let flag = if self.mcp.is_some() { "view" } else { "--view" };
                err.message = format!(
                    "Could not read {view}. For {}, try {flag} {} instead.",
                    kind.name().to_ascii_uppercase(),
                    kind.key()
                );
            }
        }
        err
    }

    pub(crate) fn json_record_view_error(&self) -> Fault {
        if self.mcp.is_some_and(|s| !s.has(Op::Query)) {
            return Fault::unsupported("Use io_read with path for one JSON value.");
        }
        let (full, brief) = json_routes(self.mcp);
        Fault::unsupported(full).with_brief(brief)
    }

    // Only describe the available path discovery operation. A missing pointer
    // must not turn an error (which clients might log) into a schema dump.
    fn json_fields_hint(&self) -> &'static str {
        if self.resource() == "-" {
            return "";
        }
        match self.mcp {
            None if self.s("member").is_some() => {
                " Check pointers with inspect FILE --fields --member NAME."
            }
            None => " Check pointers with inspect FILE --fields.",
            Some(s) if s.has(Op::Inspect) => " Check pointers with io_inspect and fields:true.",
            Some(_) => "",
        }
    }

    pub(crate) fn json_lookup_error(&self, mut err: Fault) -> Fault {
        if err.code == "NOT_FOUND" && matches!(self.op, Op::Read | Op::Query) {
            let hint = self.json_fields_hint();
            if !hint.is_empty() {
                err.message.push_str(hint);
                return err.with_brief("JSON Pointer does not select a value.");
            }
        }
        err
    }

    pub(crate) fn json_rows_error(&self) -> Fault {
        if self.mcp.is_some_and(|s| !s.has(Op::Query)) {
            return Fault::arg("Use path to select one JSON value.");
        }
        Fault::arg(
            "Use path for a JSON node, or query with array for a count or one matching object.",
        )
    }

    pub(crate) fn array_required(&self) -> Fault {
        let mut message = if self.s("array").is_none_or(str::is_empty) {
            String::from("The JSON root is not an array of objects.")
        } else {
            String::from("The selected JSON value is not an array of objects.")
        };
        message.push_str(if self.mcp.is_some() {
            " Set array to a JSON Pointer to rows."
        } else {
            " Use --array with a JSON Pointer to rows."
        });
        if self.op != Op::Query {
            return Fault::data(message);
        }
        message.push_str(self.json_fields_hint());
        match self.mcp {
            None => message.push_str(" For one value use read FILE --path."),
            Some(s) if s.has(Op::Read) => message.push_str(" For one value use io_read with path."),
            _ => {}
        }
        Fault::data(message).with_brief(if self.mcp.is_some() {
            "Set array to a JSON Pointer to an array of objects."
        } else {
            "Use --array with a JSON Pointer to an array of objects."
        })
    }
}
