//! #728 explicit TriggerEditor -> runtime package boundary.

use std::collections::BTreeMap;

use litd_engine::EngineError;
use litd_engine::game_runtime::RuntimeDatasetsManifest;

use super::{
    attach_runtime_datasets_with_provenance, lower_error,
    lower_runtime_datasets_with_trigger_bindings,
};
use crate::history::EditorDocument;
use crate::quick_share::{
    QUICK_SHARE_TRIGGER_PROVENANCE_SCHEMA, QuickShareBuildRequest, QuickSharePackage,
    QuickShareTriggerProvenance, build_quick_share_package,
};
use crate::trigger_editor::{TriggerEditorProject, TriggerEditorRuntimeStateLowering};

pub struct TriggerRuntimePackagingInput<'a> {
    pub project: &'a TriggerEditorProject,
    pub lowering: &'a TriggerEditorRuntimeStateLowering,
    /// Symbolic TriggerEditor player id -> dense runtime player slot.
    pub player_bindings: &'a BTreeMap<String, u8>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TriggerRuntimePackageLowering {
    pub manifest: RuntimeDatasetsManifest,
    pub trigger_provenance: QuickShareTriggerProvenance,
}

pub fn lower_runtime_datasets_with_trigger_editor(
    document: &EditorDocument,
    input: &TriggerRuntimePackagingInput<'_>,
) -> Result<TriggerRuntimePackageLowering, EngineError> {
    input.lowering.validate_for_project(input.project)?;
    let manifest = lower_runtime_datasets_with_trigger_bindings(
        document,
        Some(&input.lowering.state),
        input.player_bindings,
    )?;
    let graph =
        manifest
            .triggers
            .as_ref()
            .ok_or_else(|| EngineError::GamePackageInvalidConfig {
                field: "litd_editor.runtime_datasets_lowering.trigger_editor.graph".to_string(),
                reason: "validated trigger input produced no lowered graph".to_string(),
            })?;
    let trigger_provenance = QuickShareTriggerProvenance {
        schema: QUICK_SHARE_TRIGGER_PROVENANCE_SCHEMA.to_string(),
        source_project_fingerprint: input.lowering.source_project_fingerprint.clone(),
        runtime_state_fingerprint: input.lowering.runtime_state_fingerprint.clone(),
        lowered_graph_fingerprint: graph.graph_fingerprint.clone(),
    };
    Ok(TriggerRuntimePackageLowering {
        manifest,
        trigger_provenance,
    })
}

pub fn build_runtime_litdgame_with_trigger_editor(
    document: &EditorDocument,
    request: &QuickShareBuildRequest,
    input: &TriggerRuntimePackagingInput<'_>,
) -> Result<QuickSharePackage, EngineError> {
    let lowered = lower_runtime_datasets_with_trigger_editor(document, input)?;
    let base = build_quick_share_package(document, request)?;
    attach_runtime_datasets_with_provenance(
        base,
        lowered.manifest,
        Some(lowered.trigger_provenance),
    )
}

#[cfg(test)]
#[path = "runtime_datasets_trigger_packaging_tests.rs"]
mod tests;

pub fn validate_trigger_runtime_package(
    package: &QuickSharePackage,
    expected: &TriggerEditorRuntimeStateLowering,
) -> Result<(), EngineError> {
    let provenance = package.trigger_provenance.as_ref().ok_or_else(|| {
        EngineError::GamePackageInvalidConfig {
            field: "litd_editor.runtime_datasets_lowering.trigger_provenance".to_string(),
            reason: "package carries no TriggerEditor provenance".to_string(),
        }
    })?;
    if provenance.source_project_fingerprint != expected.source_project_fingerprint
        || provenance.runtime_state_fingerprint != expected.runtime_state_fingerprint
    {
        return lower_error(
            "trigger_provenance",
            "package TriggerEditor fingerprints do not match the validated lowering",
        );
    }
    let graph = package
        .runtime
        .as_ref()
        .and_then(|runtime| runtime.triggers.as_ref())
        .ok_or_else(|| EngineError::GamePackageInvalidConfig {
            field: "litd_editor.runtime_datasets_lowering.trigger_graph".to_string(),
            reason: "package carries no lowered trigger graph".to_string(),
        })?;
    if provenance.lowered_graph_fingerprint != graph.graph_fingerprint {
        return lower_error(
            "trigger_provenance.lowered_graph_fingerprint",
            "package provenance does not match its lowered graph",
        );
    }
    Ok(())
}
