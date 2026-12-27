//! Compile a query once and share comparison rules across full rows and fast skips.
use super::{validate_pointer, Decimal};
use crate::error::{Fault, Result};
use serde_json::Value;

pub(super) const BAD_EXPONENT: &str =
    "Unsupported decimal exponent in numeric comparison. Use a signed 32-bit exponent.";

#[derive(Clone)]
pub(super) struct Field {
    pub name: String,
    pub pointer: bool,
    pub seen: bool,
}

impl Field {
    pub fn new(name: String, pointers: bool) -> Result<Self> {
        let pointer = pointers && name.starts_with('/');
        if pointer {
            validate_pointer(&name)?;
        }
        Ok(Self {
            name,
            pointer,
            seen: false,
        })
    }

    pub fn lookup<'a>(&mut self, row: &'a Value) -> Option<&'a Value> {
        let value = if self.pointer {
            row.pointer(&self.name)
        } else {
            row.get(&self.name)
        };
        self.seen |= value.is_some();
        value
    }

    pub fn missing(&self, scope: &str) -> Fault {
        let hint = if !self.pointer && self.name.contains(['.', '/']) {
            " For nested keys use --pointers (MCP pointers=true) with /parent/key."
        } else {
            ""
        };
        let label: String = self.name.chars().take(96).collect();
        Fault::new(
            "FIELD_NOT_FOUND",
            format!("No field {label:?} in {scope}.{hint}"),
            2,
        )
    }
}

#[derive(Clone)]
pub(super) struct Condition {
    pub field: Field,
    comparison: Comparison,
    integer: Option<i128>,
}

#[derive(Clone)]
enum Comparison {
    Text {
        expected: String,
        negated: bool,
    },
    Ordered {
        op: String,
        expected: Decimal<'static>,
    },
    Typed {
        expected: Value,
        number: Option<Decimal<'static>>,
        negated: bool,
    },
}

fn scalar(value: &Value) -> Option<&str> {
    match value {
        Value::String(s) => Some(s),
        Value::Number(n) => Some(n.as_str()),
        Value::Bool(true) => Some("true"),
        Value::Bool(false) => Some("false"),
        Value::Null => Some("null"),
        _ => None,
    }
}

fn ordered(op: &str, cmp: std::cmp::Ordering) -> bool {
    match op {
        ">" => cmp.is_gt(),
        ">=" => cmp.is_ge(),
        "<" => cmp.is_lt(),
        _ => cmp.is_le(),
    }
}

impl Condition {
    pub fn parse(v: &Value, pointers: bool, typed_values: bool) -> Result<Self> {
        let invalid =
            || Fault::arg("Expected FIELD OP VALUE with =, ==, !=, <, <=, >, >= or JSON ===, !==.");
        let typed_error = || Fault::arg("Use a JSON scalar with === or !==. Quote JSON strings.");
        let (field, op, rhs) = if let Some(s) = v.as_str() {
            let start = s.find(['=', '!', '<', '>']).ok_or_else(invalid)?;
            let tail = &s[start..];
            let op = ["===", "!==", "==", ">=", "<=", "!=", ">", "<", "="]
                .into_iter()
                .find(|op| tail.starts_with(op))
                .ok_or_else(invalid)?;
            let text = tail[op.len()..].trim();
            // Delimited tables reject typed operators regardless of the RHS.
            let value = if typed_values && matches!(op, "===" | "!==") {
                super::json_value(text.as_bytes(), "condition").map_err(|_| typed_error())?
            } else {
                Value::String(text.to_owned())
            };
            (s[..start].trim(), op, value)
        } else {
            let v = v.as_object().filter(|m| m.len() == 3).ok_or_else(invalid)?;
            (
                v.get("field").and_then(Value::as_str).ok_or_else(invalid)?,
                v.get("op").and_then(Value::as_str).ok_or_else(invalid)?,
                v.get("value").ok_or_else(invalid)?.clone(),
            )
        };
        if field.is_empty() {
            return Err(invalid());
        }
        let decimal = |s: &str| {
            Decimal::parse(s).map(Decimal::into_owned).ok_or_else(|| {
                Fault::arg("A numeric comparison needs a decimal with a 32-bit exponent.")
            })
        };
        // Keep exact integer operands once. Text equality requires the
        // literal spelling "1", while ordered comparisons also accept "+01".
        let integer = scalar(&rhs).and_then(|s| {
            let n = s.trim().parse::<i128>().ok()?;
            (!matches!(op, "=" | "==" | "!=") || s == n.to_string()).then_some(n)
        });
        let comparison = match op {
            "=" | "==" | "!=" => Comparison::Text {
                expected: scalar(&rhs).ok_or_else(invalid)?.to_owned(),
                negated: op == "!=",
            },
            ">" | ">=" | "<" | "<=" => Comparison::Ordered {
                op: op.into(),
                expected: decimal(scalar(&rhs).ok_or_else(invalid)?)?,
            },
            "===" | "!==" => {
                if !typed_values {
                    return Err(Fault::arg(
                        "CSV and TSV compare text. Use = or != instead of === or !==.",
                    ));
                }
                let s = scalar(&rhs).ok_or_else(typed_error)?;
                let number = if rhs.is_number() {
                    Some(decimal(s)?)
                } else {
                    None
                };
                Comparison::Typed {
                    expected: rhs,
                    number,
                    negated: op == "!==",
                }
            }
            _ => return Err(invalid()),
        };
        Ok(Self {
            field: Field::new(field.into(), pointers)?,
            comparison,
            integer,
        })
    }

    /// None means that a JSON number cannot be compared exactly. Propagate
    /// it before applying negation. Ordinary nonnumeric text is still a miss.
    pub fn matches_json(&self, value: &Value) -> Option<bool> {
        let Some(text) = scalar(value) else {
            return Some(false);
        };
        Some(match &self.comparison {
            Comparison::Typed {
                expected,
                number,
                negated,
            } => {
                let equal = match (value, number) {
                    (Value::Number(_), Some(target)) => {
                        Decimal::parse(text)?.compare(target).is_eq()
                    }
                    _ => value == expected,
                };
                equal != *negated
            }
            Comparison::Ordered { op, expected } if value.is_number() => {
                ordered(op, Decimal::parse(text)?.compare(expected))
            }
            _ => self.matches_text(text),
        })
    }

    pub(super) fn matches_integer(&self, value: i128) -> Option<bool> {
        Some(match (&self.comparison, self.integer) {
            (Comparison::Text { negated, .. }, n) => (Some(value) == n) != *negated,
            (Comparison::Ordered { op, .. }, Some(n)) => ordered(op, value.cmp(&n)),
            (
                Comparison::Typed {
                    number: None,
                    negated,
                    ..
                },
                _,
            ) => *negated,
            (Comparison::Typed { negated, .. }, Some(n)) => (value == n) != *negated,
            // Fractions, exponents and operands outside i128 keep exact
            // decimal semantics. No conversion goes through binary64.
            _ => return self.matches_json(&Value::from(value)),
        })
    }

    pub(super) fn matches_string(&self, value: &str) -> bool {
        match &self.comparison {
            Comparison::Typed {
                expected, negated, ..
            } => (expected.as_str() == Some(value)) != *negated,
            _ => self.matches_text(value),
        }
    }

    pub fn matches_text(&self, value: &str) -> bool {
        match &self.comparison {
            Comparison::Text { expected, negated } => (value == expected) != *negated,
            Comparison::Ordered { op, expected } => {
                let Some(actual) = Decimal::parse(value) else {
                    return false;
                };
                ordered(op, actual.compare(expected))
            }
            Comparison::Typed { .. } => false,
        }
    }
}
