#![deny(warnings)]

//! calyx-web-api — the thin, read-only HTTP surface in front of `calyxd`.
//!
//! Binds `127.0.0.1:8121` (loopback ONLY; external exposure is the reverse
//! proxy's job, never this process's) and exposes only the website's read
//! endpoints. No write or mutating route is compiled in: `measure`/`search`/
//! `guard` are idempotent query POSTs (a body-carrying read), `kernel`/
//! `provenance`/`health` are GETs.
//!
//! ## Closed error envelope
//! EVERY non-success response — a scaffolded route, an unknown path (404), a
//! wrong method (405), an oversized body (413), a rate-limited caller (429), a
//! timed-out upstream (504), or any unhandled panic (500) — is the closed
//! `{code,message,remediation}` JSON envelope (mirrors the `calyxd` `CALYX_*`
//! taxonomy). The `code` is drawn from [`ErrorCode`], a CLOSED enum, so the
//! edge client branches on a stable wire string and never parses prose. A panic
//! payload, stack trace, or internal path is NEVER surfaced in a body. Messages
//! carry only static text or the echoed request shape (method + path, never the
//! query string), so no secret/PII can leak into an error.
//!
//! ## Resource guardrails (so a slow GPU call cannot pile up)
//! A single [`guardrails`] middleware enforces, per request: a body-size cap
//! (a TIGHTER cap on the GPU-backed routes — this bounds the panel/input size
//! handed to `calyxd`), a per-route token-bucket rate limit (tighter buckets
//! on the GPU routes), and a hard [`REQUEST_TIMEOUT`] that aborts a slow call
//! with a structured `CALYX_WEB_API_TIMEOUT` 504 rather than holding the
//! connection open. All rejections are the same closed envelope.

use std::sync::Arc;

use axum::{
    Router,
    extract::Path,
    middleware,
    routing::{get, post},
};

mod auth;
mod error;
mod guardrails;
mod provenance;
mod vault_routes;

pub use auth::{AuthCtx, require_bearer};
pub use error::{ApiError, ErrorCode, panic_catch_layer};
pub use guardrails::{Guardrails, MAX_BODY_BYTES, MAX_GPU_BODY_BYTES, REQUEST_TIMEOUT, guardrails};
pub use provenance::ProvenanceCtx;
pub use vault_routes::MeasureCtx;

use error::{fallback_404, fallback_405};
use provenance::provenance_wired;
use vault_routes::{guard_handler, health, health_full, kernel_handler, measure, search};

/// Loopback bind address. Loopback by construction; asserted by the binary.
pub const BIND_ADDR: &str = "127.0.0.1:8121";

/// Build the application with the production guardrails.
pub fn app() -> Router {
    build_app(Arc::new(Guardrails::production()))
}

/// Build the application with explicit guardrails (testable injection). Wires
/// the route surface, the enveloped 404 + 405 fallbacks, the resource
/// [guardrails] (body cap + rate limit + timeout), and the panic-catch layer.
pub fn build_app(limiter: Arc<Guardrails>) -> Router {
    routes()
        .fallback(fallback_404)
        .method_not_allowed_fallback(fallback_405)
        .layer(middleware::from_fn_with_state(limiter, guardrails))
        .layer(panic_catch_layer())
}

/// The read-only route surface fully scaffolded (measure + provenance to
/// 501). The wired variants are [build_app_with_provenance] and
/// [build_app_with_measure_and_provenance].
fn routes() -> Router {
    routes_base()
        .route("/v1/health", get(health))
        .route("/v1/measure", post(not_implemented))
        .route("/v1/search", post(not_implemented))
        .route("/v1/guard", post(not_implemented))
        .route("/v1/kernel", get(not_implemented))
        .route("/v1/provenance/{id}", get(provenance_stub))
}

/// The shared base with NO route attached — every endpoint (including the now
/// stateful /v1/health) is added by the scaffolded or wired builder, so each
/// can choose its handler without a route-overlap panic. The deployed origin
/// uses the stateful [health_full] (real gpu/vault/panelVersion for the edge
/// circuit breaker); the scaffold uses the stateless [health].
fn routes_base() -> Router {
    Router::new()
}

/// Build the app with /v1/provenance/{id} wired to a real Ledger but
/// /v1/measure still scaffolded (501). Used by the provenance FSV tests so a
/// real on-disk ledger can be exercised over HTTP without a loaded vault.
pub fn build_app_with_provenance(limiter: Arc<Guardrails>, prov: Arc<ProvenanceCtx>) -> Router {
    let prov_route = Router::new()
        .route("/v1/provenance/{id}", get(provenance_wired))
        .with_state(prov);
    routes_base()
        .route("/v1/health", get(health))
        .route("/v1/measure", post(not_implemented))
        .route("/v1/search", post(not_implemented))
        .route("/v1/guard", post(not_implemented))
        .route("/v1/kernel", get(not_implemented))
        .merge(prov_route)
        .fallback(fallback_404)
        .method_not_allowed_fallback(fallback_405)
        .layer(middleware::from_fn_with_state(limiter, guardrails))
        .layer(panic_catch_layer())
}

/// Build the app with the vault-backed routes (/v1/health full, /v1/measure,
/// /v1/search, /v1/guard, /v1/kernel) wired (provenance still scaffolded).
/// Used by the vault-endpoint FSV tests so the real Sextant + Ward + Lodestar
/// paths are exercised over HTTP without needing a ledger.
pub fn build_app_with_search(
    limiter: Arc<Guardrails>,
    measure_ctx: Arc<MeasureCtx>,
    auth: Arc<AuthCtx>,
) -> Router {
    let vault_route = Router::new()
        .route("/v1/health", get(health_full))
        .route("/v1/measure", post(measure))
        .route("/v1/search", post(search))
        .route("/v1/guard", post(guard_handler))
        .route("/v1/kernel", get(kernel_handler))
        .with_state(measure_ctx);
    routes_base()
        .route("/v1/provenance/{id}", get(provenance_stub))
        .merge(vault_route)
        .fallback(fallback_404)
        .method_not_allowed_fallback(fallback_405)
        .layer(middleware::from_fn_with_state(limiter, guardrails))
        .layer(middleware::from_fn_with_state(auth, require_bearer))
        .layer(panic_catch_layer())
}

/// Build the production app with BOTH /v1/measure (vault) and
/// /v1/provenance/{id} (ledger) wired. Each stateful route is its own
/// with_state sub-router merged onto the shared base, avoiding route overlap.
pub fn build_app_with_measure_and_provenance(
    limiter: Arc<Guardrails>,
    measure_ctx: Arc<MeasureCtx>,
    prov: Arc<ProvenanceCtx>,
    auth: Arc<AuthCtx>,
) -> Router {
    let measure_route = Router::new()
        .route("/v1/health", get(health_full))
        .route("/v1/measure", post(measure))
        .route("/v1/search", post(search))
        .route("/v1/guard", post(guard_handler))
        .route("/v1/kernel", get(kernel_handler))
        .with_state(measure_ctx);
    let prov_route = Router::new()
        .route("/v1/provenance/{id}", get(provenance_wired))
        .with_state(prov);
    routes_base()
        .merge(measure_route)
        .merge(prov_route)
        .fallback(fallback_404)
        .method_not_allowed_fallback(fallback_405)
        .layer(middleware::from_fn_with_state(limiter, guardrails))
        .layer(middleware::from_fn_with_state(auth, require_bearer))
        .layer(panic_catch_layer())
}

/// Production app with measure + provenance + bearer auth wired (used by the binary).
pub fn app_with_measure_and_provenance(
    measure_ctx: Arc<MeasureCtx>,
    prov: Arc<ProvenanceCtx>,
    auth: Arc<AuthCtx>,
) -> Router {
    build_app_with_measure_and_provenance(
        Arc::new(Guardrails::production()),
        measure_ctx,
        prov,
        auth,
    )
}

/// Fail-loud placeholder for a scaffolded-but-unwired endpoint.
async fn not_implemented() -> ApiError {
    ApiError::of(ErrorCode::NotImplemented)
}

/// /v1/provenance/{id} scaffold (used by [build_app]/[app]): echoes the
/// requested id into the fail-loud 501 so the unwired route is unambiguous in
/// logs.
async fn provenance_stub(Path(id): Path<String>) -> ApiError {
    ApiError::new(
        ErrorCode::NotImplemented,
        format!("/v1/provenance/{id} is scaffolded but not yet wired to calyxd"),
    )
}
