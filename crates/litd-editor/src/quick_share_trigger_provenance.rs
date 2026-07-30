//! TriggerEditor provenance binding for QuickShare runtime packages (#728).

use litd_engine::EngineError;
use litd_engine::game_runtime::RuntimeDatasetsManifest;

use super::quick_share_types::{
    QUICK_SHARE_TRIGGER_PROVENANCE_SCHEMA, QuickShareTriggerProvenance,
};
use super::quick_share_validation::{invalid_quick_share, validate_stable_fingerprint};
use crate::history::stable_fingerprint;

pub(crate) fn runtime_binding_fingerprint(
    runtime: Option<&RuntimeDatasetsManifest>,
    provenance: Option<&QuickShareTriggerProvenance>,
) -> Result<Option<String>, EngineError> {
    match (runtime, provenance) {
        (None, None) => Ok(None),
        (Some(runtime), None) => Ok(Some(runtime.datasets_fingerprint.clone())),
        (None, Some(_)) => invalid_quick_share(
            "package.trigger_provenance",
            "trigger provenance requires runtime datasets",
        ),
        (Some(runtime), Some(provenance)) => {
            validate_provenance(runtime, provenance)?;
            Ok(Some(stable_fingerprint(&(
                runtime.datasets_fingerprint.as_str(),
                provenance,
            ))?))
        }
    }
}

fn validate_provenance(
    runtime: &RuntimeDatasetsManifest,
    provenance: &QuickShareTriggerProvenance,
) -> Result<(), EngineError> {
    if provenance.schema != QUICK_SHARE_TRIGGER_PROVENANCE_SCHEMA {
        return invalid_quick_share(
            "package.trigger_provenance.schema",
            "unexpected trigger provenance schema",
        );
    }
    for (field, value) in [
        (
            "source_project_fingerprint",
            provenance.source_project_fingerprint.as_str(),
        ),
        (
            "runtime_state_fingerprint",
            provenance.runtime_state_fingerprint.as_str(),
        ),
        (
            "lowered_graph_fingerprint",
            provenance.lowered_graph_fingerprint.as_str(),
        ),
    ] {
        validate_stable_fingerprint(
            &format!("package.trigger_provenance.{field}"),
            value,
        )?;
    }
    let Some(graph) = runtime.triggers.as_ref() else {
        return invalid_quick_share(
            "package.trigger_provenance",
            "trigger provenance requires a lowered trigger graph",
        );
    };
    if provenance.lowered_graph_fingerprint != graph.graph_fingerprint {
        return invalid_quick_share(
            "package.trigger_provenance.lowered_graph_fingerprint",
            "does not match the packaged lowered graph",
        );
    }
    Ok(())
}
