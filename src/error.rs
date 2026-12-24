use serde_json::{json, Value};
use std::io;

pub type Result<T> = std::result::Result<T, Fault>;

#[derive(Debug)]
pub struct Fault {
    pub code: &'static str,
    pub message: String,
    pub exit: u8,
    pub written: Option<u64>,
    pub backup: Option<String>,
    edit_index: Option<usize>,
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
    pub fn response(&self, op: &str) -> Value {
        let state = match self.exit {
            5 => "partial",
            6 => "unknown",
            _ => "error",
        };
        let mut v = json!({"v":1,"op":op,"state":state,"error":{"code":self.code,"message":self.message,"retryable":false}});
        if self.exit == 5 {
            v["next"] = Value::Null;
        }
        if matches!(op, "write" | "edit") {
            v["committed"] = if self.exit >= 5 && self.code != "SCAN_LIMIT" {
                Value::Null
            } else {
                Value::Bool(false)
            };
        }
        if self.code == "VERIFY_FAILED" {
            v["committed"] = true.into();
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
