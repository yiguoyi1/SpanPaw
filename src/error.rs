use serde_json::{json, Value};
use std::io;

pub type Result<T> = std::result::Result<T, Fault>;

// Only explicitly optional guidance may shrink. Never infer a safe shorter
// message by truncating free-form text, especially for uncertain writes.
#[derive(Debug)]
enum Guidance {
    Choices(Value),
    TreeFile(String),
    Brief(&'static str),
}

#[derive(Debug)]
pub struct Fault {
    pub code: &'static str,
    pub message: String,
    pub exit: u8,
    pub written: Option<u64>,
    pub backup: Option<String>,
    edit_index: Option<usize>,
    guidance: Option<Box<Guidance>>,
}

impl Fault {
    pub fn new(code: &'static str, message: impl Into<String>, exit: u8) -> Self {
        Self {
            code,
            message: message.into(),
            exit,
            written: None,
            backup: None,
            edit_index: None,
            guidance: None,
        }
    }
    pub fn arg(message: impl Into<String>) -> Self {
        Self::new("INVALID_ARGUMENT", message, 2)
    }
    pub fn data(message: impl Into<String>) -> Self {
        Self::new("INVALID_DATA", message, 3)
    }
    pub fn denied() -> Self {
        Self::new(
            "ACCESS_DENIED",
            "Path or operation outside the permitted scope.",
            3,
        )
    }
    pub fn limit(message: impl Into<String>) -> Self {
        Self::new("INPUT_LIMIT", message, 3)
    }
    pub fn unsupported(message: impl Into<String>) -> Self {
        Self::new("UNSUPPORTED", message, 3)
    }
    pub fn budget() -> Self {
        Self::new("BUDGET_TOO_SMALL", "Increase the output budget.", 2)
    }
    pub fn conflict() -> Self {
        Self::new(
            "VERSION_CONFLICT",
            "Resource changed. Inspect the current version.",
            4,
        )
    }
    pub fn exists() -> Self {
        Self::new("EXISTS", "Destination exists. Choose a new name.", 4)
    }
    pub fn stale() -> Self {
        Self::new(
            "STALE_CURSOR",
            "Inspect the resource and restart with the original selection.",
            4,
        )
    }
    pub fn scan() -> Self {
        Self::new("SCAN_LIMIT", "Scan limit reached before completion.", 5)
    }
    pub fn unknown() -> Self {
        Self::new(
            "COMMIT_UNKNOWN",
            "Inspect the destination before retrying.",
            6,
        )
    }
    pub fn verification(backup: Option<&str>) -> Self {
        let mut e = Self::new(
            "VERIFY_FAILED",
            "Published but could not verify the result. Inspect it before retrying.",
            6,
        );
        e.backup = backup.map(str::to_owned);
        e
    }
    pub fn at_edit(mut self, index: usize) -> Self {
        self.edit_index = Some(index);
        self
    }
    pub fn after_output(mut self, count: u64) -> Self {
        self.exit = 5;
        self.written = Some(count);
        self
    }
    // Keep resource-provided names out of instructions and never build
    // a command line from them. Clients can copy a value as one argument.
    pub(crate) fn choices<'a>(
        mut self,
        field: &'static str,
        names: impl Iterator<Item = &'a str>,
    ) -> Self {
        let mut values = Vec::new();
        let mut total = 0;
        for name in names {
            total += 1;
            if values.len() < 4 && name.len() <= 256 && !name.chars().any(char::is_control) {
                values.push(name);
            }
        }
        if !values.is_empty() {
            self.guidance = Some(Box::new(Guidance::Choices(
                json!({"field":field,"values":values,"total":total}),
            )));
        }
        self
    }

    // Only attach a scope-relative name from an authorized tree scan.
    // Keep untrusted filenames out of the diagnostic text.
    pub(crate) fn at_tree_file(mut self, relative: &str) -> Self {
        if self.code == "INVALID_DATA" {
            self.guidance = Some(Box::new(Guidance::TreeFile(relative.to_owned())));
        }
        self
    }

    pub(crate) fn with_brief(mut self, brief: &'static str) -> Self {
        self.guidance = Some(Box::new(Guidance::Brief(brief)));
        self
    }

    pub(crate) fn shorten(&self, reply: &mut Value) -> bool {
        match self.guidance.as_deref() {
            Some(Guidance::Choices(_)) => {
                reply["error"]
                    .as_object_mut()
                    .expect("error response")
                    .remove("choices");
            }
            Some(Guidance::TreeFile(_)) => {
                reply["error"]
                    .as_object_mut()
                    .expect("error response")
                    .remove("path");
                reply["error"]["message"] = self.message.clone().into();
            }
            Some(Guidance::Brief(brief)) => reply["error"]["message"] = (*brief).into(),
            None => return false,
        }
        true
    }

    pub(crate) fn state(exit: u8) -> &'static str {
        match exit {
            0 => "done",
            5 => "partial",
            6 => "unknown",
            _ => "error",
        }
    }

    /// For a file mutation, a failed readback is a known publication. A
    /// missing acknowledgement cannot be interpreted as permission to retry.
    pub(crate) fn file_commit(&self) -> Option<bool> {
        match self.code {
            "VERIFY_FAILED" => Some(true),
            "SCAN_LIMIT" => Some(false),
            _ if self.exit >= 5 => None,
            _ => Some(false),
        }
    }

    pub fn response(&self, op: &str) -> Value {
        let state = Self::state(self.exit);
        let mut v = json!({"v":1,"op":op,"state":state,"error":{"code":self.code,"message":self.message,"retryable":false}});
        match self.guidance.as_deref() {
            Some(Guidance::Choices(choices)) => v["error"]["choices"] = choices.clone(),
            Some(Guidance::TreeFile(path)) => {
                v["error"]["path"] = path.clone().into();
                v["error"]["message"] =
                    format!("Check this file separately. {}", self.message).into();
            }
            _ => {}
        }
        if self.exit == 5 {
            v["next"] = Value::Null;
        }
        if matches!(op, "write" | "edit") || self.code == "VERIFY_FAILED" {
            v["committed"] = self.file_commit().into();
        }
        if self.code == "VERIFY_FAILED" {
            v["verified"] = false.into();
        }
        if let Some(index) = self.edit_index {
            v["error"]["edit_index"] = index.into();
        }
        if let Some(name) = &self.backup {
            v["backup"] = name.clone().into();
        }
        if let Some(n) = self.written {
            v["bytes_written"] = n.into();
        }
        v
    }
}

impl From<io::Error> for Fault {
    fn from(e: io::Error) -> Self {
        use io::ErrorKind::*;
        match e.kind() {
            PermissionDenied => Self::denied(),
            NotFound => Self::new("NOT_FOUND", "The resource or its parent does not exist.", 3),
            AlreadyExists => Self::exists(),
            BrokenPipe | ConnectionReset => {
                Self::new("STREAM_CLOSED", "Consumer closed the stream.", 3)
            }
            _ => Self::new(
                "IO_ERROR",
                format!("I/O operation failed ({:?}).", e.kind()),
                3,
            ),
        }
    }
}
