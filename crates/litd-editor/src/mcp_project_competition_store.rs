use std::{fs, path::Path};

use litd_engine::EngineError;

use super::super::mcp_project_tools_store::sha256_hex;
use super::super::mcp_project_tools_validation::validate_path;
use super::mcp_project_competition_types::{
    RANKINGS_REVIEWS_STATE_SCHEMA, RankingsReviewsState, RankingsReviewsStateReadback,
};
use super::mcp_project_competition_validation::{rankings_error, validate_rankings_state};

pub fn load_or_create_rankings_reviews_state(
    path: impl AsRef<Path>,
    state_id: &str,
    catalog_path: &str,
    install_manifest_path: &str,
    social_state_path: &str,
) -> Result<RankingsReviewsState, EngineError> {
    let path = path.as_ref();
    validate_path("rankings_state_path", path)?;
    if path.exists() {
        let state = read_rankings_reviews_state(path)?.state;
        if state.state_id != state_id
            || state.catalog_path != catalog_path
            || state.install_manifest_path != install_manifest_path
            || state.social_state_path != social_state_path
        {
            return Err(rankings_error(
                "state.identity",
                "rankings state identity or source path mismatch",
            ));
        }
        Ok(state)
    } else {
        let state = RankingsReviewsState {
            schema: RANKINGS_REVIEWS_STATE_SCHEMA.to_string(),
            issue: 1161,
            state_id: state_id.to_string(),
            source_of_truth:
                "Local leaderboards, score proofs, ratings, reviews, and review votes JSON"
                    .to_string(),
            catalog_path: catalog_path.to_string(),
            install_manifest_path: install_manifest_path.to_string(),
            social_state_path: social_state_path.to_string(),
            leaderboard_count: 0,
            entry_count: 0,
            review_count: 0,
            vote_count: 0,
            summary_count: 0,
            leaderboards: Vec::new(),
            entries: Vec::new(),
            reviews: Vec::new(),
            votes: Vec::new(),
            summaries: Vec::new(),
        };
        validate_rankings_state(&state)?;
        Ok(state)
    }
}

pub fn read_rankings_reviews_state(
    path: impl AsRef<Path>,
) -> Result<RankingsReviewsStateReadback, EngineError> {
    let path = path.as_ref();
    validate_path("rankings_state_path", path)?;
    let bytes = fs::read(path).map_err(|error| {
        rankings_error("state.read", format!("read {}: {error}", path.display()))
    })?;
    let state: RankingsReviewsState =
        serde_json::from_slice(&bytes).map_err(|error| EngineError::SerializationFailed {
            format: "litd-rankings-reviews-state-json",
            reason: format!("parse rankings reviews state {}: {error}", path.display()),
        })?;
    validate_rankings_state(&state)?;
    Ok(RankingsReviewsStateReadback {
        path: path.display().to_string(),
        bytes: bytes.len() as u64,
        sha256: sha256_hex(&bytes),
        state,
    })
}

pub fn write_rankings_reviews_state(
    path: impl AsRef<Path>,
    state: &RankingsReviewsState,
) -> Result<RankingsReviewsStateReadback, EngineError> {
    validate_rankings_state(state)?;
    let path = path.as_ref();
    validate_path("rankings_state_path", path)?;
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent).map_err(|error| {
            rankings_error(
                "state.parent",
                format!("create {}: {error}", parent.display()),
            )
        })?;
    }
    let bytes =
        serde_json::to_vec_pretty(state).map_err(|error| EngineError::SerializationFailed {
            format: "litd-rankings-reviews-state-json",
            reason: format!("serialize rankings reviews state: {error}"),
        })?;
    let tmp_path = path.with_extension("rankings-reviews-state.json.tmp");
    fs::write(&tmp_path, &bytes).map_err(|error| {
        rankings_error(
            "state.write_tmp",
            format!("write {}: {error}", tmp_path.display()),
        )
    })?;
    let persisted = fs::read(&tmp_path).map_err(|error| {
        rankings_error(
            "state.temp_readback",
            format!("read {}: {error}", tmp_path.display()),
        )
    })?;
    if persisted != bytes {
        return Err(rankings_error(
            "state.temp_readback",
            "rankings state temp bytes changed",
        ));
    }
    if path.exists() {
        fs::remove_file(path).map_err(|error| {
            rankings_error(
                "state.replace",
                format!("remove {}: {error}", path.display()),
            )
        })?;
    }
    fs::rename(&tmp_path, path).map_err(|error| {
        rankings_error(
            "state.rename",
            format!(
                "rename {} -> {}: {error}",
                tmp_path.display(),
                path.display()
            ),
        )
    })?;
    let readback = read_rankings_reviews_state(path)?;
    if readback.state != *state {
        return Err(rankings_error(
            "state.readback",
            "rankings state readback mismatch",
        ));
    }
    Ok(readback)
}
