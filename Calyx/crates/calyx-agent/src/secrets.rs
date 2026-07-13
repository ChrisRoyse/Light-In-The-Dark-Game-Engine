//! Generic, Infisical-bound secret contract for LLM providers.
//!
//! The Infisical coordinates (project / environment / path / secret name) are **parameters**,
//! not constants: this atom is domain-neutral and any project can bind its own vault. A
//! [`AgentSecrets::gameeditor`] constructor binds the GameEditor coordinates.
//!
//! Secrets are only ever read from the **process environment**, which is expected to have been
//! populated by:
//!
//! ```text
//! infisical run --projectId=<id> --env=<env> --path=<path> -- <command>
//! ```
//!
//! The key is held in [`Zeroizing`] and is never returned, logged, serialized, or `Debug`-printed.
//! [`AgentSecrets::metadata`] exposes only non-secret evidence.

use std::env;
use std::fmt;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::error::{AgentError, Result, codes};
use crate::model::{AgentBackendKind, AgentModel};

/// The DeepSeek remote provider's OpenAI-compatible API origin. Not a secret; a constant.
///
/// This is the OPT-IN remote path. It is never the ZERO-PAID *required* path (doctrine #1717) --
/// the required/default backend is a free/local OpenAI-compatible server, see
/// [`AgentSecrets::local`] and [`LOCAL_DEFAULT_BASE_URL`].
pub const DEEPSEEK_BASE_URL: &str = "https://api.deepseek.com";

/// Default loopback origin for a free/local OpenAI-compatible server.
///
/// `http://127.0.0.1:8080` is llama.cpp's default server bind. This is the ZERO-PAID required
/// path: a model served locally on this machine, no remote paid API, no egress.
pub const LOCAL_DEFAULT_BASE_URL: &str = "http://127.0.0.1:8080";

/// Placeholder bearer for a keyless local server. llama.cpp / vLLM ignore the value unless
/// launched with `--api-key`, so any non-blank token satisfies a local backend's auth.
pub const LOCAL_DEFAULT_API_KEY: &str = "sk-local";

/// Environment variable naming the (optional) local-backend API key.
pub const LOCAL_API_KEY_NAME: &str = "LITD_AGENT_API_KEY";

/// GameEditor Infisical project id.
pub const GAMEEDITOR_PROJECT_ID: &str = "c2d7e44c-d7d1-4b27-aa23-2ed5a97fa0b5";
/// GameEditor Infisical environment slug.
pub const GAMEEDITOR_ENVIRONMENT: &str = "prod";
/// GameEditor Infisical secret path.
pub const GAMEEDITOR_SECRET_PATH: &str = "/gameeditor";
/// GameEditor Infisical secret name, injected as an environment variable of the same name.
pub const GAMEEDITOR_API_KEY_NAME: &str = "GAMEEDITOR_DEEPSEEK_API_KEY";

/// Non-secret Infisical coordinates identifying WHERE a key comes from.
///
/// Recorded verbatim in [`AgentSecretMetadata`] so FSV evidence can prove which vault path the
/// running process was actually bound to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InfisicalSource {
    /// Infisical project id.
    pub project_id: String,
    /// Infisical environment slug (e.g. `prod`).
    pub environment: String,
    /// Infisical secret path (e.g. `/gameeditor`).
    pub secret_path: String,
    /// The secret's name, which is also the injected environment-variable name.
    pub api_key_name: String,
}

impl InfisicalSource {
    /// Bind an arbitrary project's coordinates.
    pub fn new(
        project_id: impl Into<String>,
        environment: impl Into<String>,
        secret_path: impl Into<String>,
        api_key_name: impl Into<String>,
    ) -> Self {
        Self {
            project_id: project_id.into(),
            environment: environment.into(),
            secret_path: secret_path.into(),
            api_key_name: api_key_name.into(),
        }
    }

    /// The GameEditor coordinates.
    pub fn gameeditor() -> Self {
        Self::new(
            GAMEEDITOR_PROJECT_ID,
            GAMEEDITOR_ENVIRONMENT,
            GAMEEDITOR_SECRET_PATH,
            GAMEEDITOR_API_KEY_NAME,
        )
    }

    /// Coordinates for a free/local server. The key (if any) comes from [`LOCAL_API_KEY_NAME`];
    /// a keyless local server needs none. Not an Infisical vault -- these are sentinel coordinates
    /// so [`AgentSecretMetadata`] stays coherent for a local backend.
    pub fn local() -> Self {
        Self::new("local", "local", "/local", LOCAL_API_KEY_NAME)
    }

    /// The injection command a human/agent must run to populate the environment.
    ///
    /// Non-secret: it names coordinates only. Emitted as remediation in FSV evidence.
    pub fn injection_command(&self) -> String {
        format!(
            "infisical run --projectId={} --env={} --path={} -- <command>",
            self.project_id, self.environment, self.secret_path
        )
    }

    fn validate(&self) -> Result<()> {
        let fields = [
            ("project_id", &self.project_id),
            ("environment", &self.environment),
            ("secret_path", &self.secret_path),
            ("api_key_name", &self.api_key_name),
        ];
        for (label, value) in fields {
            if value.trim().is_empty() || value.trim() != value.as_str() {
                return Err(AgentError::secret(
                    codes::SECRET_SOURCE_INVALID,
                    format!(
                        "Infisical source field {label} must be non-empty and free of \
                         leading/trailing whitespace"
                    ),
                ));
            }
        }
        if !self.secret_path.starts_with('/') {
            return Err(AgentError::secret(
                codes::SECRET_SOURCE_INVALID,
                format!(
                    "Infisical secret_path must be absolute (start with '/'), got {:?}",
                    self.secret_path
                ),
            ));
        }
        Ok(())
    }
}

/// Non-secret readback, safe for FSV artifacts, logs, and GitHub issue evidence.
///
/// Carries the key's *shape* (present / length / sha256 prefix) and never the key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentSecretMetadata {
    /// Infisical project id the key came from.
    pub project_id: String,
    /// Infisical environment slug.
    pub environment: String,
    /// Infisical secret path.
    pub secret_path: String,
    /// The injected environment-variable name.
    pub api_key_name: String,
    /// Always `true` when metadata exists — an [`AgentSecrets`] cannot be built without a key.
    pub key_present: bool,
    /// Byte length of the key.
    pub key_length: usize,
    /// Whether the key carries the `sk-` bearer prefix (always `true` post-validation).
    pub key_has_sk_prefix: bool,
    /// First 12 hex chars of SHA-256(key). Identifies the key without disclosing it.
    pub key_sha256_prefix: String,
    /// The provider origin.
    pub base_url: String,
    /// The model the caller selected for this call.
    pub model: String,
    /// The exact endpoint the transport will POST to.
    pub chat_completions_url: String,
}

/// Validated provider credentials. `Debug` intentionally omits the key.
pub struct AgentSecrets {
    source: InfisicalSource,
    api_key: Zeroizing<String>,
    base_url: String,
}

impl fmt::Debug for AgentSecrets {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AgentSecrets")
            .field("source", &self.source)
            .field("api_key", &"<redacted>")
            .field("base_url", &self.base_url)
            .finish()
    }
}

impl AgentSecrets {
    /// Load the GameEditor DeepSeek key from the Infisical-injected process environment.
    pub fn gameeditor() -> Result<Self> {
        Self::from_infisical_env(InfisicalSource::gameeditor())
    }

    /// Load a key named by arbitrary Infisical coordinates from the process environment.
    pub fn from_infisical_env(source: InfisicalSource) -> Result<Self> {
        source.validate()?;
        let api_key = read_required_env(&source)?;
        Self::from_values(source, api_key, DEEPSEEK_BASE_URL)
    }

    /// Bind a transport to a free/local OpenAI-compatible server (the ZERO-PAID required path).
    ///
    /// `base_url` MUST be a loopback origin (localhost / 127.0.0.1 / [::1]); anything else is a
    /// remote provider and must go through [`from_values`] with a real key, so a paid API can never
    /// slip in as "the local path". `api_key` may be any non-blank token -- a local server does not
    /// authenticate by default; pass [`LOCAL_DEFAULT_API_KEY`] for a keyless server.
    pub fn local(base_url: impl Into<String>, api_key: impl Into<String>) -> Result<Self> {
        let base_url = base_url.into();
        if backend_kind_for_base_url(&base_url) != AgentBackendKind::Local {
            return Err(AgentError::secret(
                codes::SECRET_BASE_URL_INVALID,
                format!(
                    "AgentSecrets::local requires a loopback origin \
                     (localhost/127.0.0.1/[::1]), got {base_url:?}"
                ),
            ));
        }
        Self::from_values(InfisicalSource::local(), api_key, base_url)
    }

    /// Validate explicit values. Used by env loading and by FSV edge cases.
    ///
    /// The `sk-` bearer prefix is a DeepSeek convention, so it is enforced only for a
    /// [`AgentBackendKind::Remote`] backend. A local backend accepts any non-blank, whitespace-clean
    /// token because an arbitrary local server (llama.cpp `--api-key`, vLLM, ...) sets its own.
    pub fn from_values(
        source: InfisicalSource,
        api_key: impl Into<String>,
        base_url: impl Into<String>,
    ) -> Result<Self> {
        source.validate()?;
        let api_key = api_key.into();
        let base_url = base_url.into();

        validate_base_url(&base_url)?;
        let kind = backend_kind_for_base_url(&base_url);

        if api_key.is_empty() {
            return Err(AgentError::secret(
                codes::SECRET_EMPTY,
                format!("{} was empty", source.api_key_name),
            ));
        }
        if api_key.trim() != api_key.as_str() {
            return Err(AgentError::secret(
                codes::SECRET_HAS_WHITESPACE,
                format!("{} has leading or trailing whitespace", source.api_key_name),
            ));
        }
        if kind == AgentBackendKind::Remote && !api_key.starts_with("sk-") {
            return Err(AgentError::secret(
                codes::SECRET_INVALID_PREFIX,
                format!("{} must start with sk-", source.api_key_name),
            ));
        }

        Ok(Self {
            source,
            api_key: Zeroizing::new(api_key),
            base_url,
        })
    }

    /// Whether this transport targets a free/local server or a remote paid provider, derived
    /// purely from the base URL.
    pub fn backend_kind(&self) -> AgentBackendKind {
        backend_kind_for_base_url(&self.base_url)
    }

    /// The Infisical coordinates this key was bound to.
    pub fn source(&self) -> &InfisicalSource {
        &self.source
    }

    /// The provider origin.
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// The chat-completions endpoint.
    pub fn chat_completions_url(&self) -> String {
        format!("{}/chat/completions", self.base_url)
    }

    /// Build the `Authorization` header value without leaving the key in ordinary drop memory.
    pub fn bearer_authorization(&self) -> Zeroizing<String> {
        Zeroizing::new(format!("Bearer {}", self.api_key.as_str()))
    }

    /// Non-secret evidence for FSV artifacts, for a given caller-selected model tier.
    pub fn metadata(&self, model: AgentModel) -> AgentSecretMetadata {
        AgentSecretMetadata {
            project_id: self.source.project_id.clone(),
            environment: self.source.environment.clone(),
            secret_path: self.source.secret_path.clone(),
            api_key_name: self.source.api_key_name.clone(),
            key_present: true,
            key_length: self.api_key.len(),
            key_has_sk_prefix: self.api_key.starts_with("sk-"),
            key_sha256_prefix: sha256_prefix(self.api_key.as_str(), 12),
            base_url: self.base_url.clone(),
            model: model.as_str().to_string(),
            chat_completions_url: self.chat_completions_url(),
        }
    }
}

fn read_required_env(source: &InfisicalSource) -> Result<String> {
    let name = source.api_key_name.as_str();
    match env::var(name) {
        Ok(value) => Ok(value),
        Err(env::VarError::NotPresent) => Err(AgentError::secret(
            codes::SECRET_ENV_MISSING,
            format!(
                "{name} was not injected into the process environment; run: {}",
                source.injection_command()
            ),
        )),
        Err(env::VarError::NotUnicode(_)) => Err(AgentError::secret(
            codes::SECRET_ENV_NON_UNICODE,
            format!("{name} was not valid UTF-8"),
        )),
    }
}

/// Classify a backend from its base URL alone: a loopback origin is [`AgentBackendKind::Local`],
/// everything else is [`AgentBackendKind::Remote`].
pub fn backend_kind_for_base_url(base_url: &str) -> AgentBackendKind {
    if is_loopback_base_url(base_url) {
        AgentBackendKind::Local
    } else {
        AgentBackendKind::Remote
    }
}

/// The `host[:port]` authority of a base URL, after stripping the scheme and before any path.
fn base_url_authority(base_url: &str) -> &str {
    let without_scheme = base_url
        .strip_prefix("https://")
        .or_else(|| base_url.strip_prefix("http://"))
        .unwrap_or(base_url);
    match without_scheme.find('/') {
        Some(index) => &without_scheme[..index],
        None => without_scheme,
    }
}

/// The host of an authority, dropping any `:port` and IPv6 brackets.
fn host_of_authority(authority: &str) -> &str {
    // IPv6 literal `[::1]:port` -> `::1` (everything between the brackets).
    if let Some(rest) = authority.strip_prefix('[') {
        return rest.split(']').next().unwrap_or(rest);
    }
    match authority.rfind(':') {
        Some(index) => &authority[..index],
        None => authority,
    }
}

/// Whether a base URL points at this machine's loopback interface.
fn is_loopback_base_url(base_url: &str) -> bool {
    matches!(
        host_of_authority(base_url_authority(base_url)),
        "localhost" | "127.0.0.1" | "::1"
    )
}

/// Validate a provider base URL.
///
/// The origin must be absolute, carry no trailing slash, and use `https://`. The one exception is
/// a loopback origin (localhost / 127.0.0.1 / [::1]), which may use plain `http://`: a free/local
/// server on this machine needs no TLS, and requiring it would make the ZERO-PAID path impossible.
fn validate_base_url(base_url: &str) -> Result<()> {
    let loopback = is_loopback_base_url(base_url);
    let scheme = if base_url.starts_with("https://") {
        Some("https://")
    } else if loopback && base_url.starts_with("http://") {
        Some("http://")
    } else {
        None
    };
    let invalid = base_url.is_empty()
        || base_url.trim() != base_url
        || base_url.ends_with('/')
        || match scheme {
            None => true,
            Some(prefix) => base_url.len() <= prefix.len(),
        };
    if invalid {
        return Err(AgentError::secret(
            codes::SECRET_BASE_URL_INVALID,
            format!(
                "provider base URL must be an absolute origin with no trailing slash (https, or \
                 http only for a loopback server), got {base_url:?}"
            ),
        ));
    }
    Ok(())
}

fn sha256_prefix(value: &str, len: usize) -> String {
    let mut hasher = Sha256::new();
    hasher.update(value.as_bytes());
    let digest = hasher.finalize();
    let hex = digest
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    hex[..len].to_string()
}

#[cfg(test)]
impl AgentSecrets {
    /// Test-only: bind a synthetic bearer key to a loopback listener origin, bypassing the
    /// production https-origin requirement.
    ///
    /// This exists solely so the REAL transport HTTP path can be exercised end-to-end against a
    /// local `TcpListener` serving captured provider JSON (see `transport_http_tests`). It is
    /// `#[cfg(test)]`, so it is NEVER compiled into a release build and cannot become a runtime
    /// escape hatch. It constructs the struct directly rather than relaxing
    /// [`validate_base_url`], so the production origin contract is untouched.
    pub(crate) fn for_local_listener(base_url: impl Into<String>) -> Self {
        Self {
            source: InfisicalSource::gameeditor(),
            api_key: Zeroizing::new("sk-localtestkey00000000000000000000".to_string()),
            base_url: base_url.into(),
        }
    }
}

#[cfg(test)]
#[path = "secrets_tests.rs"]
mod tests;
