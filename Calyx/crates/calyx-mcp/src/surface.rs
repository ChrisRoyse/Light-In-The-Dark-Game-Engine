//! Lightweight descriptor surface for built-in Calyx MCP tools.
//!
//! This module intentionally avoids importing the runtime tool implementations.
//! Consumers that only need `tools/list` metadata can compile this crate with
//! `default-features = false` and still receive the authoritative built-in
//! descriptor set.

mod authoring;
mod catalog;
mod support;

pub use catalog::{
    BUILTIN_TOOL_NAMES, MUTATING_TOOL_NAMES, builtin_tool_def, builtin_tool_defs, requires_authn,
};

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn builtin_surface_is_complete_and_unique() {
        let names = BUILTIN_TOOL_NAMES.into_iter().collect::<BTreeSet<_>>();
        assert_eq!(names.len(), BUILTIN_TOOL_NAMES.len());
        assert_eq!(builtin_tool_defs().len(), BUILTIN_TOOL_NAMES.len());
        assert_eq!(MUTATING_TOOL_NAMES.len(), 19);
        for name in MUTATING_TOOL_NAMES {
            assert!(
                names.contains(name),
                "mutating tool {name} missing from surface"
            );
            assert_eq!(requires_authn(name), Some(true));
        }
    }
}
