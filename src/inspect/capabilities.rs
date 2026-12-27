//! Opt-in routing hints. Use the format and handle already inspected.
//! No sample values, content validation, OCR probes or write attempts.
use crate::{
    contract::{Op, Request},
    scope::Scope,
    source::Input,
};
use serde_json::{json, Value};

pub(super) fn directory(scope: &Scope, out: &mut Value) {
    let mut ops = json!({});
    if scope.surface.has(Op::Read) {
        ops["read"] = json!(["entries"]);
    }
    if scope.surface.has(Op::Search) {
        ops["search"] =
            json!({"glob":true,"recursive":true,"view":"lines","context":true,"count":true});
        out["packed_views"] = json!({"search":["lines"]});
    }
    if scope.surface.has(Op::Write)
        && out["capabilities"]
            .as_array()
            .is_some_and(|caps| caps.iter().any(|c| c == "create_child"))
    {
        ops["write"] = json!({"create":["file","directory"]});
    }
    out["operations"] = ops;
}

#[derive(Clone, Copy)]
struct Format<'a> {
    name: &'a str,
    kind: &'a str,
    member: bool,
    zip_workbook: bool,
    pipe: bool,
}

fn image(kind: &str) -> bool {
    matches!(kind, "png" | "jpeg" | "webp" | "bmp" | "gif")
}

pub(super) fn edit_selectors(req: &Request, kind: &str) -> &'static [&'static str] {
    use crate::transfer::structured::{non_native, Format as Document};
    let name = req.logical_name();
    if req.zip_workbook
        || req.args.contains_key("bom_as_data")
        || non_native(req.resource())
        || non_native(name)
    {
        return &[];
    }
    match kind {
        "xlsx" => &["cells", "sheet"],
        "pptx" => &["slides"],
        "docx" => &["paragraphs"],
        "pdf" if crate::document::is_pdf(name) => &["pages"],
        "pdf"
            if Document::extension(name).is_none()
                && !crate::archive::plain_zip(name)
                && crate::archive::gzip_name(name).is_none() =>
        {
            &["pages", "as"]
        }
        "zip" | "gzip" => &["member"],
        "csv" | "tsv" => &["where", "field", "lines", "replace"],
        "jsonl" => &["where", "path", "lines", "replace"],
        "json" => &["path", "where", "array"],
        "text" => &["lines", "replace", "bytes"],
        "binary" => &["bytes"],
        _ if image(kind) && crate::image::change::supported(name) => &["json"],
        _ => &[],
    }
}

impl Format<'_> {
    fn rows(self) -> bool {
        matches!(self.kind, "csv" | "tsv" | "jsonl")
    }
    fn table(self) -> bool {
        self.rows() || matches!(self.kind, "json" | "xlsx")
    }
    fn text(self) -> bool {
        self.rows() || matches!(self.kind, "json" | "text")
    }
    fn document_zip(self) -> bool {
        self.kind == "zip" && self.raw() && crate::archive::plain_zip(self.name)
    }
    fn document(self) -> bool {
        matches!(self.kind, "xlsx" | "pptx" | "docx" | "pdf")
    }
    fn searchable(self) -> bool {
        self.text() || self.document() || self.kind == "zip"
    }
    fn raw(self) -> bool {
        !self.member && !self.pipe
    }

    fn read(self, utf8: bool) -> Vec<&'static str> {
        let mut keys = vec!["bytes", "full"];
        if self.text() {
            keys.extend(["lines", "offsets"]);
            if self.raw() && utf8 {
                keys.push("since");
            }
        }
        if self.rows() {
            keys.push("rows");
        }
        match self.kind {
            "json" => keys.push("path"),
            "xlsx" => keys.extend(["sheets", "cells", "rows", "sheet"]),
            "pptx" => keys.push("slides"),
            "pdf" => keys.extend(["pages", "ocr"]),
            "docx" => keys.push("paragraphs"),
            "zip" => {
                keys.extend(["entries", "member"]);
                if self.document_zip() {
                    keys.extend(["sheet", "cells", "sheets", "pages", "paragraphs", "slides"]);
                }
            }
            "gzip" => keys.push("member"),
            _ if image(self.kind) => keys.extend(["image", "max_edge", "ocr"]),
            _ => {}
        }
        keys
    }

    fn refs(self) -> Vec<&'static str> {
        let mut keys = vec!["bytes"];
        if self.text() {
            keys.push("lines");
        }
        if self.rows() {
            keys.push("rows");
        }
        if self.kind == "json" {
            keys.push("path");
        }
        keys
    }

    // Packed is a layout of an explicit logical view. A plain XLSX read
    // selects cells, so advertising an unconditional packed flag is wrong.
    fn packed_views(self, scope: &Scope) -> Value {
        let has = |op| scope.surface.has(op);
        let mut packed = json!({});
        if self.text() || self.kind == "xlsx" {
            let views: &[&str] = if self.kind == "xlsx" {
                &["records"]
            } else if self.rows() {
                &["lines", "records"]
            } else {
                &["lines"]
            };
            for op in [Op::Read, Op::Search] {
                if has(op) {
                    packed[op.name()] = json!(views);
                }
            }
        }
        if has(Op::Query) && self.table() {
            packed["query"] = json!(["records"]);
        }
        if has(Op::Diff) && self.raw() {
            packed["diff"] = json!(["bytes"]);
        }
        packed
    }

    fn pipeline(self, scope: &Scope, can_edit: bool) -> Value {
        let has = |op| scope.surface.has(op);
        let mut plan = json!({});
        let refs = self.raw()
            && (has(Op::Read)
                || self.text() && (has(Op::Search) || self.table() && has(Op::Query)));
        if self.raw() {
            if has(Op::Inspect) {
                plan["inspect"] = json!(["version", "size_bytes"]);
            }
            if has(Op::Read) {
                plan["read"] = json!(self.refs());
            }
            if has(Op::Diff) {
                plan["diff"] = json!(["bytes"]);
            }
            if can_edit && (self.text() || self.kind == "binary") {
                plan["edit"] = json!(["dry_run", "if_plan", "verify", "if_version"]);
            }
            if refs && has(Op::Write) {
                plan["write"] = json!(["from_ref"]);
            }
        }
        // A workbook named .zip was recognized only for direct sheet reads.
        // The planner still treats that path as an archive.
        if self.zip_workbook {
            return plan;
        }
        let mut modes = vec!["count"];
        if self.raw() && self.text() {
            modes.push("ref");
        }
        if self.kind == "xlsx" {
            modes.push("sheet");
        }
        if self.member {
            modes.push("member");
        }
        if has(Op::Query) && self.table() {
            plan["query"] = json!(modes);
        }
        if has(Op::Search)
            && self.searchable()
            && (self.kind != "pdf" || crate::document::is_pdf(self.name))
        {
            plan["search"] = json!(modes);
        }
        plan
    }
}

pub(super) fn file(req: &Request, scope: &Scope, input: &Input, out: &mut Value) {
    let f = Format {
        name: req.logical_name(),
        kind: out["format"].as_str().unwrap_or("binary"),
        member: req.member().is_some(),
        zip_workbook: req.zip_workbook,
        pipe: input.is_pipe(),
    };
    let has = |op| scope.surface.has(op);
    let can_update = !f.pipe && scope.allow_edit && input.in_write_root(scope);
    let selectors = edit_selectors(req, f.kind);
    let editable = !f.pipe && has(Op::Edit) && scope.allow_edit && !selectors.is_empty();
    let mut ops = json!({});
    let mut limits = Vec::new();
    if f.member {
        limits.push("member_offsets");
    }
    if f.pipe {
        limits.push("no_resume");
    }
    let mut inspect = Vec::new();
    if f.table() {
        inspect.push("fields");
    }
    if matches!(f.kind, "zip" | "gzip") {
        inspect.push("member");
    }
    if f.zip_workbook {
        inspect.push("sheet");
        limits.push("fields_and_records_require_sheet");
    }
    if f.document_zip() {
        inspect.extend(["fields", "sheet"]);
        limits.push("fields_require_sheet_or_member");
    }
    if editable {
        inspect.push("edit_hints");
    }
    if !inspect.is_empty() {
        ops["inspect"] = json!(inspect);
    }
    if has(Op::Read) {
        ops["read"] = json!(f.read(out["encoding"] == "utf-8"));
    }
    if has(Op::Search) && f.searchable() {
        let mut fields = vec!["contains", "count", "locations"];
        if f.kind == "pdf" && !crate::document::is_pdf(f.name) {
            fields.push("view");
            limits.push("search_view_pages");
        }
        if f.kind == "xlsx" || f.document_zip() {
            fields.extend(["sheet", "cells"]);
        }
        if f.document_zip() {
            fields.extend(["member", "view"]);
        }
        if f.text() {
            fields.push("offsets");
            if !f.pipe {
                fields.push("context");
            }
            fields.push("snippet");
        }
        ops["search"] = json!(fields);
    }
    if has(Op::Query) && f.document_zip() {
        ops["query"] = json!(["member", "sheet", "where", "select", "count", "count_by"]);
        limits.push("query_requires_sheet_or_member");
    }
    if has(Op::Query) && f.table() {
        let mut keys = vec!["where", "select", "count", "count_by"];
        if f.kind == "xlsx" {
            keys.push("sheet");
        } else {
            keys.push("offsets");
        }
        if f.kind == "json" {
            keys.push("array");
        }
        if matches!(f.kind, "json" | "jsonl") {
            keys.push("pointers");
        }
        ops["query"] = json!(keys);
    }
    if has(Op::Diff) && f.raw() {
        ops["diff"] = if f.text() {
            json!(["lines", "bytes"])
        } else {
            json!(["bytes"])
        };
    }
    if has(Op::Write) && f.raw() {
        let mut from = f.refs();
        from.push("if_source_version");
        if f.rows() || f.kind == "json" {
            from.push("where");
        }
        ops["write"] = json!({"from":from});
        if can_update
            && (f.text() || f.kind == "binary")
            && !crate::transfer::structured::non_native(f.name)
        {
            ops["write"]["update"] = json!(["append", "replace"]);
            ops["write"]["guards"] = json!(["if_version", "if_plan"]);
        }
    }
    if editable {
        let target = if can_update {
            "original_or_output"
        } else {
            "output_only"
        };
        ops["edit"] = json!({"selectors":selectors,"target":target,
            "guards":["dry_run","if_plan","verify"]});
        if f.member && crate::archive::plain_zip(req.resource()) {
            limits.push("edit_requires_member");
        }
        if f.raw() && selectors.contains(&"replace") {
            ops["edit"]["literal_scope"] = json!(["lines", "expect_matches", "all_matches"]);
        }
    }
    if !f.pipe && scope.surface.pipeline {
        let pipeline = f.pipeline(scope, editable && can_update);
        if pipeline.get("edit").is_some() {
            ops["edit"]["group_review"] =
                json!({"max_files":crate::pipeline::MAX_REVIEW_FILES,"verify":true,"summary":true});
        }
        if pipeline.as_object().is_some_and(|o| !o.is_empty()) {
            ops["pipeline"] = pipeline;
        }
    }
    match f.kind {
        "xlsx" => limits.extend(["one_sheet", "cached_formulas"]),
        "pdf" | "pptx" | "docx" => limits.push("extracted_text"),
        "zip" if f.document_zip() => limits.push("unique_document_or_member"),
        "zip" => limits.push("select_member_for_content"),
        "gzip" => limits.push("inspect_member_for_content"),
        "json" if has(Op::Query) => limits.push("query_object_array"),
        _ => {}
    }
    if f.document() {
        limits.push("logical_positions");
    }
    if (image(f.kind) || f.kind == "pdf") && has(Op::Read) {
        limits.push("ocr_requires_backend");
    }
    if image(f.kind) && editable {
        limits.push("still_image_edit");
    }
    let packed = f.packed_views(scope);
    if packed.as_object().is_some_and(|v| !v.is_empty()) {
        out["packed_views"] = packed;
    }
    out["operations"] = ops;
    if !limits.is_empty() {
        out["limits"] = json!(limits);
    }
}
