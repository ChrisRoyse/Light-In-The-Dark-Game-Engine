use std::env;

use litd_engine::EngineError;
use litd_hash::sha256_hex;

pub(super) fn publish_id_for_revision(project_id: &str, revision_id: &str) -> String {
    format!(
        "publish.world.v1.{}",
        sha256_hex(format!("{project_id}:{revision_id}").as_bytes())
    )
}

pub(super) fn configured_host() -> Result<String, EngineError> {
    let host = env::var("LITD_EDITOR_MULTIPLAYER_HOST").unwrap_or_else(|_| "127.0.0.1".to_string());
    if host.trim().is_empty()
        || host
            .chars()
            .any(|ch| ch.is_whitespace() || matches!(ch, '/' | '?' | '#' | '&' | '='))
    {
        return Err(delivery_error(
            "host",
            "LITD_EDITOR_MULTIPLAYER_HOST must be a concrete host without URL delimiters",
        ));
    }
    Ok(host)
}

pub(super) fn is_loopback_host(host: &str) -> bool {
    matches!(host, "127.0.0.1" | "localhost" | "::1")
}

pub(super) fn title_for_hub(title: &str) -> String {
    if title.trim().is_empty() {
        "Untitled World".to_string()
    } else {
        title.to_string()
    }
}

pub(super) fn delivery_error(field: &str, reason: impl std::fmt::Display) -> EngineError {
    EngineError::UiRenderInvalidConfig {
        field: format!("editor.world.publish.{field}"),
        reason: reason.to_string(),
    }
}
