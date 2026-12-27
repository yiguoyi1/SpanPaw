use crate::error::{Fault, Result};
use serde_json::{json, Map, Value};

pub const MAX_BYTES: usize = 16 * 1024 * 1024;

/// The exact serialization that passed both caps. Nothing can mutate the
/// value between pagination and transport or require counting it again.
#[derive(Clone)]
pub struct Payload {
    state: State,
    json: String,
}

// Keep transport decisions out of the serialized user data. A bounded
// cursor is the only part a bookmark or later page needs to retain.
#[derive(Clone)]
enum State {
    Done,
    Image(std::ops::Range<usize>),
    More { cursor: String, item_limit: bool },
    Partial,
    Other,
}

impl Payload {
    pub fn is_done(&self) -> bool {
        matches!(self.state, State::Done | State::Image(_))
    }
    pub(crate) fn mark_item_limit(&mut self) {
        if let State::More { item_limit, .. } = &mut self.state {
            *item_limit = true;
        }
    }
    /// More room cannot add items after EOF or an explicit item limit.
    pub(crate) fn stable_page(&self) -> bool {
        matches!(
            self.state,
            State::Done
                | State::Image(_)
                | State::More {
                    item_limit: true,
                    ..
                }
        )
    }
    pub fn next(&self) -> Option<&str> {
        match &self.state {
            State::More { cursor, .. } => Some(cursor),
            _ => None,
        }
    }
    /// Decode only the small metadata object. The range is recorded when
    /// we generate the Base64, never inferred from user-supplied JSON.
    pub(crate) fn image_parts(&self) -> Option<(Value, &str)> {
        let State::Image(range) = &self.state else {
            return None;
        };
        let mut small = String::with_capacity(self.json.len() - range.len());
        small.push_str(&self.json[..range.start]);
        small.push_str(&self.json[range.end..]);
        let mut meta: Value = serde_json::from_str(&small).expect("serialized image header");
        meta.as_object_mut()
            .expect("image object")
            .remove("data_b64");
        Some((meta, &self.json[range.clone()]))
    }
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
    fn checked_json(
        &self,
        mut json: String,
        prefix: Option<&mut crate::tokens::Prefix>,
    ) -> Option<String> {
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
        Some(json)
    }

    /// Serialize the CLI representation once, including its exact Base64
    /// cost. MCP can borrow the same checked characters as an image block.
    pub(crate) fn pack_image(&self, meta: &Value, data: &[u8]) -> Option<Payload> {
        let mut fields = meta.clone();
        fields["data_b64"] = "".into();
        let (wire, range) = self.base64_json(&fields, data)?;
        Some(Payload {
            json: self.checked_json(wire, None)?,
            state: State::Image(range),
        })
    }

    pub(crate) fn pack_binary(
        &self,
        fields: &Value,
        data: &[u8],
        prefix: Option<&mut crate::tokens::Prefix>,
    ) -> Option<Payload> {
        let (wire, range) = self.base64_json(fields, data)?;
        if let Some(p) = prefix {
            // Start at the payload field on a real tokenizer boundary.
            p.start_at(range.start - r#""data_b64":""#.len());
            self.pack_encoded(wire, fields, Some(p))
        } else {
            self.pack_encoded(wire, fields, None)
        }
    }

    fn base64_json(&self, fields: &Value, data: &[u8]) -> Option<(String, std::ops::Range<usize>)> {
        use base64::{engine::general_purpose::STANDARD, Engine};
        if data.len() > self.base64_input_limit() {
            return None;
        }
        let mut wire = fields.to_string();
        let n = data.len().div_ceil(3) * 4;
        if wire.len() + n >= self.encoded_limit() {
            return None;
        }
        // The placeholder belongs to our serializer. Quotes inside metadata
        // are escaped, so a filename cannot match this literal field.
        // Nested location metadata ("at") precedes the payload, so use
        // the final slot in our canonical image, byte or fragment shape.
        const SLOT: &str = r#""data_b64":"""#;
        let start = wire.rfind(SLOT).expect("empty Base64 field") + SLOT.len() - 1;
        let suffix = wire.split_off(start);
        wire.reserve_exact(n + suffix.len() + 1);
        STANDARD.encode_string(data, &mut wire);
        let end = wire.len();
        wire.push_str(&suffix);
        Some((wire, start..end))
    }

    /// Pack a typed success envelope without rebuilding the result as a
    /// JSON tree. The same byte and token checks apply, including the LF.
    pub(crate) fn pack_done(&self, body: &impl serde::Serialize) -> Result<Payload> {
        let raw = serde_json::to_string(body).expect("serializable success envelope");
        let json = self.checked_json(raw, None).ok_or_else(Fault::budget)?;
        Ok(Payload {
            state: State::Done,
            json,
        })
    }

    pub fn pack_encoded(
        &self,
        json: String,
        envelope: &Value,
        prefix: Option<&mut crate::tokens::Prefix>,
    ) -> Option<Payload> {
        let json = self.checked_json(json, prefix)?;
        let state = match envelope["state"].as_str() {
            Some("done") => State::Done,
            Some("partial") => State::Partial,
            Some("more") => envelope["next"]
                .as_str()
                .map_or(State::Other, |s| State::More {
                    cursor: s.into(),
                    item_limit: false,
                }),
            _ => State::Other,
        };
        Some(Payload { state, json })
    }

    pub fn fits(&self, value: &Value) -> bool {
        self.pack_encoded(value.to_string(), value, None).is_some()
    }

    /// Recover an over-budget candidate for trimming without cloning it.
    pub fn try_pack(&self, value: Value) -> std::result::Result<Payload, Value> {
        self.pack_encoded(value.to_string(), &value, None)
            .ok_or(value)
    }

    // An optional hint must not displace the error or its step/commit context.
    pub(crate) fn try_pack_error(
        &self,
        value: Value,
        err: &Fault,
    ) -> std::result::Result<Payload, Value> {
        self.try_pack(value).or_else(|mut v| {
            if err.shorten(&mut v) {
                self.try_pack(v)
            } else {
                Err(v)
            }
        })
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
                let code = if matches!(body.state, State::Partial) {
                    5
                } else {
                    0
                };
                return (Some(body), code);
            }
            Ok(None) => return (None, 0),
            Err(e) => e,
        };
        let mut v = match self.try_pack_error(err.response(op), &err) {
            Ok(body) => return (Some(body), err.exit),
            Err(v) => v,
        };
        // Only read-side usage errors need the extra space for a correction.
        // Leave ordinary budget failures and write receipts on their original path.
        let correction = matches!(op, "read" | "query" | "search")
            && matches!(err.code, "INVALID_ARGUMENT" | "UNSUPPORTED");
        for key in ["retryable", "message"] {
            v["error"]
                .as_object_mut()
                .expect("error details")
                .remove(key);
            if key == "retryable" && !correction {
                continue;
            }
            v = match self.try_pack(v) {
                Ok(body) => return (Some(body), err.exit),
                Err(v) => v,
            };
        }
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
    fn image_bytes_stay_in_the_checked_payload_during_transport() {
        use base64::{engine::general_purpose::STANDARD, Engine};
        for n in [1, 2, 3, 8193] {
            let data: Vec<u8> = (0..n).map(|i| (i % 251) as u8).collect();
            let meta = json!({"resource":"图 \"data_b64\":\"\".png","state":"done","mime_type":"image/png","v":1});
            let encoded = STANDARD.encode(&data);
            let mut value = meta.clone();
            value["data_b64"] = encoded.clone().into();
            let expected = value.to_string();
            let budget = Budget {
                bytes: expected.len() + 1,
                tokens: None,
            };
            let body = budget.pack_image(&meta, &data).unwrap();
            assert!(body.is_done() && body.stable_page());
            assert_eq!(body.as_json(), expected);
            let (headers, raw) = body.image_parts().unwrap();
            assert_eq!(headers, meta);
            assert_eq!(raw, encoded);
            assert_eq!(
                raw.as_ptr(),
                body.as_json().as_bytes()[expected.find(&encoded).unwrap()..].as_ptr()
            );
            let too_small = Budget {
                bytes: expected.len(),
                tokens: None,
            };
            assert!(too_small.pack_image(&meta, &data).is_none());
            let tight = Budget {
                bytes: budget.bytes,
                tokens: Some(3),
            };
            assert!(tight.pack_image(&meta, &data).is_none());
            assert!(budget.pack(value).unwrap().image_parts().is_none());
        }
    }

    #[test]
    fn binary_pages_share_the_encoder_but_stay_json_on_the_wire() {
        use base64::{engine::general_purpose::STANDARD, Engine};
        let mut prefix = crate::tokens::Prefix::default();
        for n in [784, 475, 476, 477, 0, 8193, 511] {
            let bytes: Vec<u8> = (0..n).map(|i| (i % 251) as u8).collect();
            let mut expected = json!({
                "fragment":{"at":{"data_b64":""},"data_b64":""},
                "state":"more","next":format!("cursor-{n}"),
                "resource":"\"data_b64\":\"\""
            });
            let fields = expected.clone();
            expected["fragment"]["data_b64"] = STANDARD.encode(&bytes).into();
            let wire = expected.to_string();
            let tokens = crate::tokens::measure(&format!("{wire}\n")) as u64;
            for max in [tokens, tokens - 1] {
                let budget = Budget {
                    bytes: wire.len() + 1,
                    tokens: Some(max),
                };
                let reply = budget.pack_binary(&fields, &bytes, Some(&mut prefix));
                if max == tokens {
                    let body = reply.unwrap();
                    assert_eq!(body.as_json(), wire);
                    assert_eq!(body.next(), expected["next"].as_str());
                    assert!(body.image_parts().is_none());
                } else {
                    assert!(reply.is_none());
                }
            }
        }
    }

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
