use crate::error::{Fault, Result};
use serde_json::{json, Map, Value};

pub const MAX_BYTES: usize = 16 * 1024 * 1024;

/// The exact serialization that passed both caps. Nothing can mutate the
/// value between pagination and transport or require counting it again.
#[derive(Clone)]
pub struct Payload {
    partial: bool,
    json: String,
}

impl Payload {
    pub fn as_json(&self) -> &str {
        &self.json
    }
    pub fn into_json(self) -> String {
        self.json
    }
}

pub type Reply = (Option<Payload>, u8);

#[derive(Clone, Copy)]
pub struct Budget {
    pub bytes: usize,
    pub(crate) tokens: Option<u64>,
}
impl Budget {
    pub fn new(args: &Map<String, Value>) -> Self {
        Self {
            bytes: args
                .get("max_bytes")
                .and_then(Value::as_u64)
                .unwrap_or(
                    if args.get("view").is_some_and(|v| v == "image")
                        || args.contains_key("max_edge")
                    {
                        4 * 1024 * 1024
                    } else if args.get("full").is_some_and(|v| v == true)
                        || args.get("resource").is_some_and(Value::is_array)
                    {
                        32 * 1024
                    } else {
                        8192
                    },
                )
                .try_into()
                .unwrap_or(usize::MAX),
            tokens: args.get("max_tokens").and_then(Value::as_u64),
        }
    }
    pub fn validate(&self) -> Result<()> {
        if self.bytes > MAX_BYTES {
            return Err(Fault::arg("max_bytes may not exceed 16 MiB."));
        }
        if self.bytes < 2 || self.tokens == Some(0) {
            return Err(Fault::budget());
        }
        Ok(())
    }
    /// Accept only JSON produced by the response serializer. The final LF
    /// counts against both limits but is emitted by the transport.
    pub fn pack_encoded(
        &self,
        mut json: String,
        partial: bool,
        prefix: Option<&mut crate::tokens::Prefix>,
    ) -> Option<Payload> {
        if json.len() >= self.encoded_limit() {
            return None;
        }
        if let Some(limit) = self.tokens {
            if json.len() as u64 >= limit {
                json.push('\n');
                let fits = match prefix {
                    Some(p) => p.fits(&json, limit as usize),
                    None => crate::tokens::fits(&json, limit as usize),
                };
                if !fits {
                    return None;
                }
                json.pop();
            }
        }
        Some(Payload { partial, json })
    }

    pub fn fits(&self, value: &Value) -> bool {
        self.pack_encoded(value.to_string(), false, None).is_some()
    }

    /// Recover an over-budget candidate for trimming without cloning it.
    pub fn try_pack(&self, value: Value) -> std::result::Result<Payload, Value> {
        self.pack_encoded(value.to_string(), value["state"] == "partial", None)
            .ok_or(value)
    }

    pub fn pack(&self, value: Value) -> Result<Payload> {
        self.try_pack(value).map_err(|_| Fault::budget())
    }

    pub fn token_limit(&self) -> Option<u64> {
        self.tokens
    }

    /// Hard upper bound including LF. Each token covers at most MAX_PIECE bytes.
    pub fn encoded_limit(&self) -> usize {
        self.tokens.map_or(self.bytes, |n| {
            let upper = n.saturating_mul(crate::tokens::MAX_PIECE as u64);
            upper.min(self.bytes as u64) as usize
        })
    }
    pub fn base64_input_limit(&self) -> usize {
        self.encoded_limit() / 4 * 3
    }

    pub fn finish(&self, op: &str, result: Result<Option<Payload>>) -> Reply {
        let err = match result {
            Ok(Some(body)) => {
                let code = if body.partial { 5 } else { 0 };
                return (Some(body), code);
            }
            Ok(None) => return (None, 0),
            Err(e) => e,
        };
        let mut v = match self.try_pack(err.response(op)) {
            Ok(body) => return (Some(body), err.exit),
            Err(v) => v,
        };
        if let Some(detail) = v["error"].as_object_mut() {
            detail.remove("message");
            detail.remove("retryable");
        }
        let mut v = match self.try_pack(v) {
            Ok(body) => return (Some(body), err.exit),
            Err(v) => v,
        };
        if matches!(err.exit, 5 | 6) {
            // Partial output and uncertain commits are unsafe to replay.
            // Preserve the exit code even if no JSON at all can fit.
            let fields = v.as_object_mut().expect("error object");
            fields.remove("op");
            fields.remove("next");
            if err.written.is_some() {
                fields.remove("committed"); // raw streams have no commit
            }
            let mut status = match self.try_pack(v) {
                Ok(body) => return (Some(body), err.exit),
                Err(v) => v,
            };
            status
                .as_object_mut()
                .expect("error object")
                .remove("error");
            return (self.try_pack(status).ok(), err.exit);
        }
        let small = json!({"v":1,"state":"error","error":{"code":"BUDGET_TOO_SMALL"}});
        (self.try_pack(small).ok(), 2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shrinking_a_commit_error_cannot_make_retry_look_safe() {
        for bytes in [90, 64, 2] {
            let (payload, exit) = Budget {
                bytes,
                tokens: None,
            }
            .finish("write", Err(Fault::unknown()));
            assert_eq!(exit, 6);
            if bytes > 2 {
                let body = payload.unwrap();
                assert!(body.as_json().len() < bytes);
                let value: Value = serde_json::from_str(body.as_json()).unwrap();
                assert_eq!(value["state"], "unknown");
                assert!(value.get("committed").is_some_and(Value::is_null));
            }
        }
    }
}
