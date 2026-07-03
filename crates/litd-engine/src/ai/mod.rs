//! Deterministic lowered AI runtime.
//!
//! Editor/Calyx author behavior data. This module executes the frozen,
//! fixed-point/hashable data consumed inside the sim boundary.

mod behavior_tree;
mod behavior_tree_hash;
mod behavior_tree_store;
mod behavior_tree_validate;

pub use behavior_tree::{
    BEHAVIOR_TREE_RUN_SCHEMA, BEHAVIOR_TREE_SCHEMA, BEHAVIOR_TREE_TICK_SCHEMA, BehaviorDecorator,
    BehaviorLeafState, BehaviorNode, BehaviorNodeKind, BehaviorRunReport, BehaviorStatus,
    BehaviorTickReport, BehaviorTraceEntry, BehaviorTree, tick_behavior_tree,
    verify_behavior_run_integrity, verify_behavior_tick_integrity,
};
pub use behavior_tree_hash::{
    compute_behavior_run_fnv1a64, compute_behavior_tick_fnv1a64, compute_behavior_tree_fnv1a64,
};
pub use behavior_tree_store::{
    BehaviorTreeRunFileReadback, load_behavior_run_json, write_behavior_run_json,
};

#[cfg(test)]
mod behavior_tree_tests;
