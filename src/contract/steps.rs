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
