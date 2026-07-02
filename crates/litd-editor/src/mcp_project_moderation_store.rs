use std::{fs, path::Path};

use litd_engine::EngineError;

use super::super::mcp_project_tools_store::sha256_hex;
use super::super::mcp_project_tools_validation::validate_path;
use super::mcp_project_moderation_types::{
    MODERATION_SAFETY_STATE_SCHEMA, ModerationSafetyState, ModerationSafetyStateReadback,
};
use super::mcp_project_moderation_validation::{moderation_error, validate_moderation_state};

pub fn load_or_create_moderation_state(
    path: impl AsRef<Path>,
    state_id: &str,
    social_state_path: &str,
    catalog_path: &str,
    multiplayer_state_path: &str,
) -> Result<ModerationSafetyState, EngineError> {
    let path = path.as_ref();
    validate_path("moderation_state_path", path)?;
    if path.exists() {
        let state = read_moderation_safety_state(path)?.state;
        if state.state_id != state_id
            || state.social_state_path != social_state_path
            || state.catalog_path != catalog_path
            || state.multiplayer_state_path != multiplayer_state_path
        {
            return Err(moderation_error(
                "state.identity",
                "moderation state identity or source path mismatch",
            ));
        }
        Ok(state)
    } else {
        let state = ModerationSafetyState {
            schema: MODERATION_SAFETY_STATE_SCHEMA.to_string(),
            issue: 1163,
            state_id: state_id.to_string(),
            source_of_truth: "Local reports, sanctions, appeals, and server-admin controls JSON"
                .to_string(),
            social_state_path: social_state_path.to_string(),
            catalog_path: catalog_path.to_string(),
            multiplayer_state_path: multiplayer_state_path.to_string(),
            report_count: 0,
            role_assignment_count: 0,
            admin_action_count: 0,
            appeal_count: 0,
            access_rule_count: 0,
            connection_decision_count: 0,
            host_control_count: 0,
            roleplay_policy_count: 0,
            roleplay_evaluation_count: 0,
            open_report_count: 0,
            active_restriction_count: 0,
            allow_rule_count: 0,
            ban_rule_count: 0,
            active_roleplay_policy_count: 0,
            reward_verdict_count: 0,
            punishment_verdict_count: 0,
            reports: Vec::new(),
            role_assignments: Vec::new(),
            admin_actions: Vec::new(),
            appeals: Vec::new(),
            access_rules: Vec::new(),
            connection_decisions: Vec::new(),
            host_controls: Vec::new(),
            roleplay_policies: Vec::new(),
            roleplay_evaluations: Vec::new(),
        };
        validate_moderation_state(&state)?;
        Ok(state)
    }
}

pub fn read_moderation_safety_state(
    path: impl AsRef<Path>,
) -> Result<ModerationSafetyStateReadback, EngineError> {
    let path = path.as_ref();
    validate_path("moderation_state_path", path)?;
    let bytes = fs::read(path).map_err(|error| {
        moderation_error("state.read", format!("read {}: {error}", path.display()))
    })?;
    let state: ModerationSafetyState =
        serde_json::from_slice(&bytes).map_err(|error| EngineError::SerializationFailed {
            format: "litd-moderation-safety-state-json",
            reason: format!("parse moderation safety state {}: {error}", path.display()),
        })?;
    validate_moderation_state(&state)?;
    Ok(ModerationSafetyStateReadback {
        path: path.display().to_string(),
        bytes: bytes.len() as u64,
        sha256: sha256_hex(&bytes),
        state,
    })
}

pub fn write_moderation_safety_state(
    path: impl AsRef<Path>,
    state: &ModerationSafetyState,
) -> Result<ModerationSafetyStateReadback, EngineError> {
    validate_moderation_state(state)?;
    let path = path.as_ref();
    validate_path("moderation_state_path", path)?;
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent).map_err(|error| {
            moderation_error(
                "state.parent",
                format!("create {}: {error}", parent.display()),
            )
        })?;
    }
    let bytes =
        serde_json::to_vec_pretty(state).map_err(|error| EngineError::SerializationFailed {
            format: "litd-moderation-safety-state-json",
            reason: format!("serialize moderation safety state: {error}"),
        })?;
    let tmp_path = path.with_extension("moderation-safety-state.json.tmp");
    fs::write(&tmp_path, &bytes).map_err(|error| {
        moderation_error(
            "state.write_tmp",
            format!("write {}: {error}", tmp_path.display()),
        )
    })?;
    let persisted = fs::read(&tmp_path).map_err(|error| {
        moderation_error(
            "state.temp_readback",
            format!("read {}: {error}", tmp_path.display()),
        )
    })?;
    if persisted != bytes {
        return Err(moderation_error(
            "state.temp_readback",
            "moderation state temp bytes changed",
        ));
    }
    if path.exists() {
        fs::remove_file(path).map_err(|error| {
            moderation_error(
                "state.replace",
                format!("remove {}: {error}", path.display()),
            )
        })?;
    }
    fs::rename(&tmp_path, path).map_err(|error| {
        moderation_error(
            "state.rename",
            format!(
                "rename {} -> {}: {error}",
                tmp_path.display(),
                path.display()
            ),
        )
    })?;
    let readback = read_moderation_safety_state(path)?;
    if readback.state != *state {
        return Err(moderation_error(
            "state.readback",
            "moderation state readback mismatch",
        ));
    }
    Ok(readback)
}
