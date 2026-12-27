//! Explicit CLI continuation files. No server state, shell commands or
//! implicit writes. A saved request cannot choose the root or the next file.
use crate::{
    budget::{Budget, Payload},
    contract::{self, Op, Request},
    error::{Fault, Result},
    scope::{self, Scope},
    source::{Input, Scan},
    transfer,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use clap::{Arg, ArgMatches, Command};
use serde::Deserialize;
use serde_json::{json, Map, Value};

const MAX_BOOKMARK: usize = 64 * 1024;
const OVERRIDES: [&str; 5] = [
    "max_bytes",
    "max_tokens",
    "max_scan_bytes",
    "limit",
    "save_next",
];

pub fn command() -> Command {
    Command::new("next")
        .about("Continue from a trusted --save-next file under the same root")
        .after_help(crate::cli_help::NEXT)
        .defer(overrides)
}
fn overrides(cmd: Command) -> Command {
    let mut cmd = cmd.arg(Arg::new("bookmark").required(true).value_name("BOOKMARK"));
    for field in Op::Read.fields(false) {
        if OVERRIDES.contains(&field.key) {
            cmd = cmd.arg(Arg::new(field.key).long(field.long).help(field.help));
        }
    }
    cmd
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Bookmark {
    // Accept saved v1 selections from before the rename, but never two markers.
    #[serde(alias = "agentio_page")]
    spanpaw_page: u8,
    op: String,
    args: Map<String, Value>,
}

pub fn load(scope: &Scope, opts: &ArgMatches) -> Result<(Op, Map<String, Value>)> {
    let invalid = || Fault::arg("Expected a SpanPaw page file created with --save-next.");
    let file = opts
        .get_one::<String>("bookmark")
        .filter(|s| s.as_str() != "-")
        .ok_or_else(invalid)?;
    let mut input = Input::open(scope, file, Scan::new(None), None)?;
    let bytes = input.bytes(MAX_BOOKMARK + 1)?;
    if bytes.len() > MAX_BOOKMARK {
        return Err(Fault::limit("Page file exceeds 64 KiB."));
    }
    input.verify(scope)?;
    let Bookmark {
        spanpaw_page,
        op,
        mut args,
    } = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
    let op = Op::find(&op)
        .filter(|o| matches!(o, Op::Read | Op::Sample | Op::Query | Op::Search | Op::Diff))
        .ok_or_else(invalid)?;
    if spanpaw_page != 1
        || args.contains_key("save_next")
        || args
            .get("cursor")
            .and_then(Value::as_str)
            .is_none_or(str::is_empty)
    {
        return Err(invalid());
    }
    for key in OVERRIDES {
        if let Some(val) = opts.get_one::<String>(key) {
            let v = if key == "save_next" {
                Value::String(val.clone())
            } else {
                contract::natural(val)?.into()
            };
            args.insert(key.into(), v);
        }
    }
    Ok((op, args))
}

pub fn check_destination(scope: &Scope, req: &Request, name: &str) -> Result<()> {
    if name == "-" || req.resource() == "-" || req.s("other") == Some("-") {
        return Err(Fault::arg(
            "Page files require a seekable source and a new local destination.",
        ));
    }
    let dest = scope.resolve(name, true)?;
    if dest.try_exists()? {
        return Err(Fault::exists());
    }
    // Tree search checks the destination against its glob and local ignores.
    if req.s("glob").is_some() {
        return Ok(());
    }
    let source = scope.resolve(req.resource(), false)?;
    if source.is_dir() {
        let parent = dest.parent().ok_or_else(Fault::denied)?;
        if scope::identity(&scope.open_dir(&source)?)? == scope::identity(&scope.open_dir(parent)?)?
        {
            return Err(Fault::arg(
                "Save outside the listed directory to keep its version stable.",
            ));
        }
    }
    Ok(())
}

pub fn save(scope: &Scope, req: &Request, name: &str, page: &Payload) -> Result<()> {
    let Some(token) = page.next() else {
        return Ok(());
    };
    let mut args = req.args.clone();
    args.remove("save_next");
    args.insert("cursor".into(), token.into());
    let mut data = json!({"spanpaw_page":1,"op":req.op.name(),"args":args}).to_string();
    data.push('\n');
    if data.len() > MAX_BOOKMARK {
        return Err(Fault::limit("Page file exceeds 64 KiB."));
    }
    let file = Request::parse(
        Op::Write,
        Map::from_iter([
            ("resource".into(), name.into()),
            // The verbatim input path bypasses extension-based document
            // creation and compression. load() always reads plain JSON.
            ("base64".into(), STANDARD.encode(data).into()),
        ]),
        false,
    )?;
    // Reuse the ordinary scoped, create-only publication path.
    transfer::write(&file, scope, Budget::new(&Map::new()))?;
    Ok(())
}
