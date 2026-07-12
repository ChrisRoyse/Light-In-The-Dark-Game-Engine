//! Unit tests for the Infisical-bound secret contract and the free/local backend seam.
//!
//! Split out of `secrets.rs` to keep that module cohesive as the local-backend surface grew.

use super::*;

fn ok_secrets() -> AgentSecrets {
    AgentSecrets::from_values(
        InfisicalSource::gameeditor(),
        "sk-0123456789abcdef",
        DEEPSEEK_BASE_URL,
    )
    .expect("valid synthetic secrets")
}

#[test]
fn gameeditor_source_carries_the_real_coordinates() {
    let source = InfisicalSource::gameeditor();
    assert_eq!(source.project_id, GAMEEDITOR_PROJECT_ID);
    assert_eq!(source.environment, GAMEEDITOR_ENVIRONMENT);
    assert_eq!(source.secret_path, GAMEEDITOR_SECRET_PATH);
    assert_eq!(source.api_key_name, GAMEEDITOR_API_KEY_NAME);
    assert!(source.injection_command().contains("--path=/gameeditor"));
}

#[test]
fn debug_never_leaks_the_key() {
    let debug = format!("{:?}", ok_secrets());
    assert!(!debug.contains("sk-"));
    assert!(debug.contains("<redacted>"));
}

#[test]
fn metadata_is_non_secret_and_identifies_the_key() {
    let metadata = ok_secrets().metadata(AgentModel::Flash);
    assert!(metadata.key_present);
    assert!(metadata.key_has_sk_prefix);
    assert_eq!(metadata.key_length, 19);
    assert_eq!(metadata.key_sha256_prefix.len(), 12);
    assert_eq!(
        metadata.chat_completions_url,
        "https://api.deepseek.com/chat/completions"
    );
    let json = serde_json::to_string(&metadata).expect("metadata serializes");
    assert!(!json.contains("sk-0123456789abcdef"));
}

#[test]
fn empty_key_fails_closed() {
    let err = AgentSecrets::from_values(InfisicalSource::gameeditor(), "", DEEPSEEK_BASE_URL)
        .unwrap_err();
    assert_eq!(err.code(), codes::SECRET_EMPTY);
}

#[test]
fn whitespace_padded_key_fails_closed() {
    let err = AgentSecrets::from_values(
        InfisicalSource::gameeditor(),
        " sk-abc\n",
        DEEPSEEK_BASE_URL,
    )
    .unwrap_err();
    assert_eq!(err.code(), codes::SECRET_HAS_WHITESPACE);
}

#[test]
fn key_without_sk_prefix_fails_closed() {
    let err = AgentSecrets::from_values(
        InfisicalSource::gameeditor(),
        "not-a-bearer-key",
        DEEPSEEK_BASE_URL,
    )
    .unwrap_err();
    assert_eq!(err.code(), codes::SECRET_INVALID_PREFIX);
}

#[test]
fn non_https_or_trailing_slash_base_url_fails_closed() {
    for bad in [
        "http://api.deepseek.com",
        "https://api.deepseek.com/",
        "",
        "api.deepseek.com",
    ] {
        let err =
            AgentSecrets::from_values(InfisicalSource::gameeditor(), "sk-abc", bad).unwrap_err();
        assert_eq!(err.code(), codes::SECRET_BASE_URL_INVALID, "base_url={bad}");
    }
}

#[test]
fn blank_source_coordinates_fail_closed() {
    let err = AgentSecrets::from_values(
        InfisicalSource::new("", "prod", "/gameeditor", "K"),
        "sk-abc",
        DEEPSEEK_BASE_URL,
    )
    .unwrap_err();
    assert_eq!(err.code(), codes::SECRET_SOURCE_INVALID);
}

#[test]
fn loopback_http_origins_are_local_backends() {
    for url in [
        "http://127.0.0.1:8080",
        "http://localhost:11434",
        "http://[::1]:8000",
        LOCAL_DEFAULT_BASE_URL,
    ] {
        assert_eq!(
            backend_kind_for_base_url(url),
            AgentBackendKind::Local,
            "url={url}"
        );
    }
    for url in [DEEPSEEK_BASE_URL, "https://api.example.com"] {
        assert_eq!(
            backend_kind_for_base_url(url),
            AgentBackendKind::Remote,
            "url={url}"
        );
    }
}

#[test]
fn local_constructor_accepts_a_keyless_loopback_server() {
    let secrets = AgentSecrets::local(LOCAL_DEFAULT_BASE_URL, LOCAL_DEFAULT_API_KEY)
        .expect("loopback origin + placeholder key is a valid local backend");
    assert_eq!(secrets.backend_kind(), AgentBackendKind::Local);
    assert_eq!(
        secrets.chat_completions_url(),
        "http://127.0.0.1:8080/chat/completions"
    );
    // A local server accepts a non-`sk-` key -- llama.cpp's own convention, not DeepSeek's.
    assert!(AgentSecrets::local("http://localhost:8080", "any-local-token").is_ok());
}

#[test]
fn local_constructor_rejects_a_non_loopback_url() {
    let err = AgentSecrets::local(DEEPSEEK_BASE_URL, "sk-abc").unwrap_err();
    assert_eq!(err.code(), codes::SECRET_BASE_URL_INVALID);
}

#[test]
fn remote_backend_still_requires_the_sk_prefix() {
    let err = AgentSecrets::from_values(
        InfisicalSource::gameeditor(),
        "no-prefix",
        DEEPSEEK_BASE_URL,
    )
    .unwrap_err();
    assert_eq!(err.code(), codes::SECRET_INVALID_PREFIX);
}

#[test]
fn plain_http_to_a_non_loopback_host_still_fails_closed() {
    // A remote provider over plain http is a downgrade and must never be accepted.
    let err = AgentSecrets::from_values(
        InfisicalSource::gameeditor(),
        "sk-abc",
        "http://api.deepseek.com",
    )
    .unwrap_err();
    assert_eq!(err.code(), codes::SECRET_BASE_URL_INVALID);
}

#[test]
fn local_backend_empty_key_still_fails_closed() {
    let err = AgentSecrets::local(LOCAL_DEFAULT_BASE_URL, "").unwrap_err();
    assert_eq!(err.code(), codes::SECRET_EMPTY);
}

#[test]
fn missing_env_var_fails_closed_with_remediation() {
    let source = InfisicalSource::new(
        GAMEEDITOR_PROJECT_ID,
        GAMEEDITOR_ENVIRONMENT,
        GAMEEDITOR_SECRET_PATH,
        "CALYX_AGENT_DEFINITELY_ABSENT_ENV_VAR_FOR_TESTS",
    );
    let err = AgentSecrets::from_infisical_env(source).unwrap_err();
    assert_eq!(err.code(), codes::SECRET_ENV_MISSING);
    assert!(err.message().contains("infisical run"));
}
