//! Plan steps reuse operation arguments and add only dependency controls.
//! Permissions, path checks, assertions and publication stay in the planner.
use super::{
    Op::{self, *},
    Type, OPS,
};
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StepKind {
    Argument(Type),
    Ref,
    SourceId,
    CountOrId,
}

pub(crate) type StepField = (&'static str, StepKind);

impl Op {
    pub(crate) fn step_fields(self) -> &'static [StepField] {
        static FIELDS: [OnceLock<Vec<StepField>>; OPS.len()] =
            [const { OnceLock::new() }; OPS.len()];
        FIELDS[self as usize].get_or_init(|| self.build_step_fields())
    }

    pub(crate) fn accepts_step_field(self, key: &str) -> bool {
        self.step_fields().iter().any(|(name, _)| *name == key)
    }

    /// Only name operations enabled in this session. The CLI also has
    /// sample, which is never a pipeline step.
    pub(crate) fn step_owners(ops: &[Op], key: &str) -> Vec<&'static str> {
        ops.iter()
            .copied()
            .filter(|op| *op != Sample && op.accepts_step_field(key))
            .map(Op::name)
            .collect()
    }

    /// Suggest only public keys and enabled operations. Never interpolate
    /// arbitrary arguments, values or a request to expand tool grants.
    pub(crate) fn step_hint(self, id: &str, key: &str, tools: &[Op], mcp: bool) -> Option<String> {
        if key.len() > 64 {
            return None;
        }
        let flag = key.strip_prefix("--").unwrap_or(key);
        // Step-only keys such as from_ref have no standalone CLI field.
        let canonical = flag.replace('-', "_");
        if self.accepts_step_field(&canonical) {
            return Some(format!("Use {canonical} in step {id}."));
        }
        let name = self.name();
        if let Some(field) = self
            .fields(mcp)
            .iter()
            .find(|f| f.key == flag || f.long == flag)
        {
            return Some(if self.accepts_step_field(field.key) {
                format!("Use {} in step {id}.", field.key)
            } else {
                format!(
                    "Step {id}: {} is available on a standalone {name}, outside a plan.",
                    field.key
                )
            });
        }

        if self == Write && canonical == "verify" {
            let mut message = format!("The write step {id} cannot use verify.");
            if tools.contains(&Diff) {
                message.push_str(" Check the output with diff, the same from_ref and header choice, and expect_equal:true.");
            }
            return Some(message);
        }
        let owners = Self::step_owners(tools, &canonical);
        let mut message = if self == Read && canonical == "count" {
            format!("The read step {id} requires return:\"ref\". Remove count.")
        } else if !owners.is_empty() {
            format!("Remove {canonical} from {name} step {id}.")
        } else {
            return None;
        };
        if !owners.is_empty() {
            message.push_str(&format!(" Use {canonical} with {}.", owners.join(" or ")));
        }
        Some(message)
    }

    fn build_step_fields(self) -> Vec<StepField> {
        use StepKind::*;
        let mut keys: Vec<_> = self
            .fields(true)
            .iter()
            .filter(|f| f.in_steps)
            .map(|f| (f.key, Argument(f.ty)))
            .collect();
        if matches!(self, Inspect | Read | Search | Query | Diff) {
            keys.extend([
                ("if_version", Argument(Type::String)),
                ("if_version_ref", SourceId),
            ]);
        }
        if self == Edit {
            // A literal version pins the inspected original. It never
            // authorizes a commit or consumes a preceding step as a grant.
            keys.push(("if_version", Argument(Type::String)));
        }
        if matches!(self, Read | Search | Query) {
            keys.extend([
                ("return", Ref),
                ("expect_count", CountOrId),
                ("expect_same_ranges", SourceId),
            ]);
        }
        if matches!(self, Diff | Write) {
            keys.push(("from_ref", SourceId));
        }
        if self == Diff {
            keys.extend([
                ("other", Argument(Type::String)),
                ("include_header", Argument(Type::Switch)),
                ("expect_equal", Argument(Type::Switch)),
            ]);
        }
        keys
    }
}
