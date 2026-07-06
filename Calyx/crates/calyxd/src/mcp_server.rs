//! Loopback-only MCP-over-socket transport for `calyxd` (PH65 · T05).
//!
//! This module is *transport*, not protocol: it owns the length-prefixed
//! framing on a loopback TCP socket, then hands each decoded JSON-RPC request to
//! a shared [`calyx_mcp::McpServer`] with a concrete caller identity. Production
//! ingress uses mTLS and [`calyx_core::AuthN::MtlsToken`]. Explicit local-only
//! loopback plaintext uses [`calyx_core::AuthN::InProcess`] so mutating tools
//! still pass through the no-anonymous-write gate.
//!
//! ## Why std threads, not tokio
//! The whole workspace is synchronous — there is no tokio dependency anywhere.
//! The existing `/metrics` [`crate::server::MetricsServer`] is already a
//! thread-per-connection `std::net::TcpListener`; this transport follows the
//! same grain rather than dragging in an async runtime for one accept loop.
//!
//! ## Wire format
//! After the transport handshake, if any, each message is a 4-byte big-endian
//! `u32` length prefix followed by exactly that many bytes of UTF-8 JSON. A length over
//! [`MAX_FRAME_BYTES`] is refused before allocation and closes the connection.
//!
//! ## Fail-closed posture
//! - Non-loopback bind → [`DaemonError::bind_failed`] (`CALYX_DAEMON_BIND_FAILED`);
//!   the server never starts.
//! - Missing/ambiguous MCP transport config → `CALYX_DAEMON_CONFIG_INVALID` or
//!   [`CALYX_TLS_CONFIG_INVALID`] before bind.
//! - Missing/invalid `mcp_mtls` config or absent client cert on the mTLS
//!   transport → [`CALYX_TLS_CONFIG_INVALID`] / TLS handshake failure before dispatch.
//! - Oversized/garbage frame prefix → [`CALYX_DAEMON_FRAME_INVALID`], connection
//!   closed (the byte stream can no longer be trusted).
//! - Malformed JSON inside a valid frame → a JSON-RPC error response is written
//!   back (carrying the `CALYX_MCP_JSONRPC_INVALID` code) and the connection
//!   stays open for the next frame.
//! - A panicking connection handler → caught, logged as
//!   [`CALYX_DAEMON_CONN_PANIC`], and the accept loop survives.

use std::io::{ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use calyx_core::{AuthN, MtlsConfig};
use calyx_mcp::{
    JSONRPC_CALYX_ERROR, JSONRPC_INTERNAL_ERROR, JSONRPC_INVALID_PARAMS, JSONRPC_METHOD_NOT_FOUND,
    JsonRpcError, JsonRpcRequest, JsonRpcResponse, McpServer, decode_jsonrpc_request,
};
use rustls::ServerConfig;

use crate::config::CalyxConfig;
use crate::error::DaemonError;
use crate::metrics::CalyxMetrics;

mod tls;

/// Daemon-local code for an unrecoverable framing error (oversized length prefix
/// or a truncated/garbage frame). Kept MCP-local rather than widening the closed
/// `calyx-core` catalog, mirroring `calyx-mcp`'s own local codes.
pub const CALYX_DAEMON_FRAME_INVALID: &str = "CALYX_DAEMON_FRAME_INVALID";

/// Daemon-local code logged when a connection handler panics. The accept loop
/// isolates it; the connection is dropped, the server keeps serving.
pub const CALYX_DAEMON_CONN_PANIC: &str = "CALYX_DAEMON_CONN_PANIC";

/// Structured request log code for successful bridge dispatch.
pub const CALYX_DAEMON_MCP_REQUEST_OK: &str = "CALYX_DAEMON_MCP_REQUEST_OK";

/// Structured request log code for failed bridge dispatch.
pub const CALYX_DAEMON_MCP_REQUEST_ERROR: &str = "CALYX_DAEMON_MCP_REQUEST_ERROR";

/// Error-label code for JSON-RPC method/tool misses.
pub const CALYX_DAEMON_MCP_METHOD_NOT_FOUND: &str = "CALYX_DAEMON_MCP_METHOD_NOT_FOUND";

/// Error-label code for structurally invalid MCP parameters.
pub const CALYX_DAEMON_MCP_INVALID_PARAMS: &str = "CALYX_DAEMON_MCP_INVALID_PARAMS";

/// Error-label code for caught bridge/tool internals.
pub const CALYX_DAEMON_MCP_INTERNAL_ERROR: &str = "CALYX_DAEMON_MCP_INTERNAL_ERROR";

/// Error-label code for any unmapped JSON-RPC failure.
pub const CALYX_DAEMON_MCP_JSONRPC_ERROR: &str = "CALYX_DAEMON_MCP_JSONRPC_ERROR";

/// Hard ceiling on a single inbound frame, in bytes. A length prefix larger than
/// this is refused before allocating — the mandatory "sanity check" that stops a
/// hostile or buggy peer from requesting a multi-gigabyte buffer (OOM/DoS).
pub const MAX_FRAME_BYTES: u32 = 4 * 1024 * 1024;

/// Per-connection read/write timeout; a stuck peer cannot pin a handler thread.
const IO_TIMEOUT: Duration = Duration::from_secs(5);

/// On shutdown, in-flight connections are given this long to drain before the
/// accept thread returns and the process proceeds to exit.
const DRAIN_TIMEOUT: Duration = Duration::from_secs(5);

const LOCAL_LOOPBACK_HOST_APP_ID: &str = "calyxd-loopback-plaintext";

/// One decoded frame, or a clean end-of-stream at a frame boundary.
#[derive(Debug)]
enum FrameRead {
    /// A complete message payload (the bytes between the length prefix and the
    /// next frame).
    Payload(Vec<u8>),
    /// The peer closed the connection cleanly at a frame boundary.
    Eof,
}

/// Loopback MCP dispatch server.
///
/// Construct with [`CalyxMcpServer::bind`] (or [`CalyxMcpServer::from_config`]),
/// take a [`ShutdownHandle`] *before* calling [`CalyxMcpServer::run`] (which
/// consumes the server and blocks on the accept loop), then signal shutdown from
/// any thread via the handle.
pub struct CalyxMcpServer {
    listener: TcpListener,
    dispatcher: Arc<McpServer>,
    transport: McpTransport,
    metrics: Option<Arc<CalyxMetrics>>,
    shutdown: Arc<AtomicBool>,
    active: Arc<AtomicUsize>,
}

#[derive(Clone)]
enum McpTransport {
    Mtls(Arc<ServerConfig>),
    LoopbackPlaintext { authn: AuthN },
}

impl CalyxMcpServer {
    /// Binds `addr`, refusing any non-loopback IP before touching the OS so a
    /// misconfiguration can never expose the daemon off-host (A16/A17). Cloudflare
    /// Tunnel + Caddy are the sole external ingress.
    pub fn bind(
        addr: SocketAddr,
        dispatcher: Arc<McpServer>,
        mtls: MtlsConfig,
    ) -> Result<Self, DaemonError> {
        Self::bind_with_metrics(addr, dispatcher, mtls, None)
    }

    /// Binds the mTLS transport with bridge observability attached to the shared
    /// daemon `/metrics` surface.
    pub fn bind_with_metrics(
        addr: SocketAddr,
        dispatcher: Arc<McpServer>,
        mtls: MtlsConfig,
        metrics: Option<Arc<CalyxMetrics>>,
    ) -> Result<Self, DaemonError> {
        let tls_config = tls::build_server_config(&mtls)?;
        let listener = bind_loopback_listener(addr)?;
        Ok(Self {
            listener,
            dispatcher,
            transport: McpTransport::Mtls(tls_config),
            metrics,
            shutdown: Arc::new(AtomicBool::new(false)),
            active: Arc::new(AtomicUsize::new(0)),
        })
    }

    /// Binds a trusted local-only plaintext MCP socket. This is only valid for
    /// loopback addresses and attaches an in-process daemon identity to every
    /// request; it is not anonymous MCP.
    pub fn bind_loopback_plaintext(
        addr: SocketAddr,
        dispatcher: Arc<McpServer>,
    ) -> Result<Self, DaemonError> {
        Self::bind_loopback_plaintext_with_metrics(addr, dispatcher, None)
    }

    /// Binds the trusted loopback plaintext transport with bridge observability.
    pub fn bind_loopback_plaintext_with_metrics(
        addr: SocketAddr,
        dispatcher: Arc<McpServer>,
        metrics: Option<Arc<CalyxMetrics>>,
    ) -> Result<Self, DaemonError> {
        let listener = bind_loopback_listener(addr)?;
        Ok(Self {
            listener,
            dispatcher,
            transport: McpTransport::LoopbackPlaintext {
                authn: AuthN::InProcess {
                    host_app_id: LOCAL_LOOPBACK_HOST_APP_ID.to_string(),
                },
            },
            metrics,
            shutdown: Arc::new(AtomicBool::new(false)),
            active: Arc::new(AtomicUsize::new(0)),
        })
    }

    /// Binds the configured `cfg.mcp_bind_addr` (validated loopback at config
    /// parse — this re-asserts it at the OS boundary per the card).
    pub fn from_config(cfg: &CalyxConfig, dispatcher: Arc<McpServer>) -> Result<Self, DaemonError> {
        Self::from_config_with_metrics(cfg, dispatcher, None)
    }

    /// Binds from config with bridge observability attached.
    pub fn from_config_with_metrics(
        cfg: &CalyxConfig,
        dispatcher: Arc<McpServer>,
        metrics: Option<Arc<CalyxMetrics>>,
    ) -> Result<Self, DaemonError> {
        let addr = cfg.mcp_bind_addr.ok_or_else(|| {
            DaemonError::config_invalid(
                "mcp_bind_addr is required before calyxd MCP can accept network connections",
            )
        })?;
        match (cfg.mcp_mtls.clone(), cfg.mcp_loopback_plaintext) {
            (Some(_), true) => Err(DaemonError::config_invalid(
                "mcp_loopback_plaintext and mcp_mtls are mutually exclusive; choose exactly one MCP transport",
            )),
            (Some(mtls), false) => Self::bind_with_metrics(addr, dispatcher, mtls, metrics),
            (None, true) => Self::bind_loopback_plaintext_with_metrics(addr, dispatcher, metrics),
            (None, false) => Err(DaemonError::tls_config_invalid(
                "mcp_mtls or mcp_loopback_plaintext is required before calyxd MCP can accept network connections",
            )),
        }
    }

    /// The actually-bound address (resolves an OS-assigned port when `:0`).
    pub fn local_addr(&self) -> Result<SocketAddr, DaemonError> {
        self.listener
            .local_addr()
            .map_err(|error| DaemonError::bind_failed(format!("local_addr: {error}")))
    }

    /// A cloneable handle to stop the server and observe live connection count.
    /// Obtain it before [`run`](Self::run), which consumes `self`.
    pub fn shutdown_handle(&self) -> Result<ShutdownHandle, DaemonError> {
        Ok(ShutdownHandle {
            shutdown: Arc::clone(&self.shutdown),
            active: Arc::clone(&self.active),
            addr: self.local_addr()?,
        })
    }

    /// Accept loop. Each connection is served on its own thread, with panics
    /// isolated so one bad client cannot crash the daemon. Blocks until a
    /// [`ShutdownHandle::shutdown`] fires, then drains in-flight connections for
    /// up to [`DRAIN_TIMEOUT`] before returning.
    pub fn run(self) -> Result<(), DaemonError> {
        loop {
            match self.listener.accept() {
                Ok((stream, peer)) => {
                    // The accept may have been woken by the shutdown self-connect;
                    // do not serve that throwaway connection.
                    if self.shutdown.load(Ordering::SeqCst) {
                        break;
                    }
                    self.active.fetch_add(1, Ordering::SeqCst);
                    let dispatcher = Arc::clone(&self.dispatcher);
                    let transport = self.transport.clone();
                    let metrics = self.metrics.as_ref().map(Arc::clone);
                    let active = Arc::clone(&self.active);
                    std::thread::spawn(move || {
                        let outcome = catch_unwind(AssertUnwindSafe(|| match transport {
                            McpTransport::Mtls(tls_config) => tls::serve_connection(
                                stream,
                                &dispatcher,
                                tls_config,
                                metrics.as_deref(),
                            ),
                            McpTransport::LoopbackPlaintext { authn } => {
                                serve_loopback_plaintext_connection(
                                    stream,
                                    &dispatcher,
                                    authn,
                                    metrics.as_deref(),
                                )
                            }
                        }));
                        active.fetch_sub(1, Ordering::SeqCst);
                        match outcome {
                            Ok(Ok(())) => {}
                            Ok(Err(detail)) => {
                                eprintln!("calyxd: mcp connection from {peer}: {detail}");
                            }
                            Err(_panic) => {
                                eprintln!(
                                    "calyxd: {CALYX_DAEMON_CONN_PANIC}: mcp connection from \
                                     {peer} panicked; connection dropped, server continues"
                                );
                            }
                        }
                    });
                }
                Err(error) => {
                    if self.shutdown.load(Ordering::SeqCst) {
                        break;
                    }
                    eprintln!("calyxd: accept on mcp listener failed: {error}");
                }
            }
        }

        let deadline = Instant::now() + DRAIN_TIMEOUT;
        while self.active.load(Ordering::SeqCst) > 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        Ok(())
    }
}

fn bind_loopback_listener(addr: SocketAddr) -> Result<TcpListener, DaemonError> {
    if !addr.ip().is_loopback() {
        return Err(DaemonError::bind_failed(format!(
            "refused non-loopback bind address {addr}; calyxd MCP serves loopback only"
        )));
    }
    TcpListener::bind(addr)
        .map_err(|error| DaemonError::bind_failed(format!("bind {addr}: {error}")))
}

/// Stops a running [`CalyxMcpServer`] and reports live connection count.
///
/// [`shutdown`](Self::shutdown) sets the stop flag, then opens a throwaway
/// loopback connection to the bound address to wake the blocked `accept()` — the
/// standard std-thread idiom for unblocking a synchronous listener without
/// busy-polling.
#[derive(Clone)]
pub struct ShutdownHandle {
    shutdown: Arc<AtomicBool>,
    active: Arc<AtomicUsize>,
    addr: SocketAddr,
}

impl ShutdownHandle {
    /// Signals the accept loop to stop and wakes it so `run` returns promptly.
    pub fn shutdown(&self) {
        self.shutdown.store(true, Ordering::SeqCst);
        // Wake the blocked accept(); the loop sees the flag and breaks. A failed
        // connect is harmless — the listener may already be draining/closed.
        let _ = TcpStream::connect(self.addr);
    }

    /// Number of connection handlers currently in flight (0 once all drain).
    pub fn active_connections(&self) -> usize {
        self.active.load(Ordering::SeqCst)
    }
}

/// Serves length-prefixed JSON-RPC requests on an already-authenticated stream
/// until EOF or an unrecoverable framing error. Each decoded request is
/// dispatched through the shared [`McpServer`] with the caller identity derived
/// by the transport; notifications (no `id`) get no reply, per JSON-RPC 2.0.
fn serve_stream(
    stream: &mut impl ReadWrite,
    dispatcher: &McpServer,
    authn: Option<&AuthN>,
    metrics: Option<&CalyxMetrics>,
) -> Result<(), String> {
    loop {
        let started = Instant::now();
        let payload = match read_frame(stream)? {
            FrameRead::Payload(bytes) => bytes,
            FrameRead::Eof => return Ok(()),
        };

        match decode_jsonrpc_request(&payload) {
            Ok(request) => {
                let is_notification = request.id.is_none();
                let response = dispatch_observed(dispatcher, request, authn, metrics, started);
                if is_notification {
                    continue;
                }
                write_response(stream, &response)?;
            }
            Err(calyx) => {
                // Malformed JSON in an otherwise valid frame is a per-message
                // error, not a stream error: answer with a structured JSON-RPC
                // error (id unknown → null) and keep serving the next frame.
                let error = JsonRpcError::from_calyx(&calyx);
                let response = JsonRpcResponse::error(None, error.clone());
                record_bridge_outcome(
                    metrics,
                    "decode_jsonrpc_request",
                    started.elapsed(),
                    Some(&error),
                );
                write_response(stream, &response)?;
            }
        }
    }
}

fn dispatch_observed(
    dispatcher: &McpServer,
    request: JsonRpcRequest,
    authn: Option<&AuthN>,
    metrics: Option<&CalyxMetrics>,
    started: Instant,
) -> JsonRpcResponse {
    let operation = bridge_operation(&request);
    let response = dispatcher.dispatch_with_authn(request, authn);
    record_bridge_outcome(
        metrics,
        &operation,
        started.elapsed(),
        response.error.as_ref(),
    );
    response
}

fn bridge_operation(request: &JsonRpcRequest) -> String {
    if request.method == "tools/call"
        && let Some(name) = request
            .params
            .as_ref()
            .and_then(|params| params.get("name"))
            .and_then(serde_json::Value::as_str)
        && !name.trim().is_empty()
    {
        return name.to_string();
    }
    request.method.clone()
}

fn record_bridge_outcome(
    metrics: Option<&CalyxMetrics>,
    operation: &str,
    elapsed: Duration,
    error: Option<&JsonRpcError>,
) {
    let ok = error.is_none();
    let duration_secs = elapsed.as_secs_f64();
    let error_code = error.map(structured_error_code);
    if let Some(metrics) = metrics {
        metrics.observe_bridge_request(operation, duration_secs, ok);
        if let Some(error_code) = error_code.as_deref() {
            metrics.observe_bridge_error(operation, error_code);
        }
    }
    log_bridge_outcome(operation, elapsed, error, error_code.as_deref());
}

fn structured_error_code(error: &JsonRpcError) -> String {
    if error.code == JSONRPC_CALYX_ERROR
        && let Some(code) = error
            .data
            .as_ref()
            .and_then(|data| data.get("calyx_code"))
            .and_then(serde_json::Value::as_str)
        && code.starts_with("CALYX_")
    {
        return code.to_string();
    }
    match error.code {
        JSONRPC_METHOD_NOT_FOUND => CALYX_DAEMON_MCP_METHOD_NOT_FOUND.to_string(),
        JSONRPC_INVALID_PARAMS => CALYX_DAEMON_MCP_INVALID_PARAMS.to_string(),
        JSONRPC_INTERNAL_ERROR => CALYX_DAEMON_MCP_INTERNAL_ERROR.to_string(),
        _ => CALYX_DAEMON_MCP_JSONRPC_ERROR.to_string(),
    }
}

fn log_bridge_outcome(
    operation: &str,
    elapsed: Duration,
    error: Option<&JsonRpcError>,
    error_code: Option<&str>,
) {
    let operation = log_value(operation);
    let latency_ms = elapsed.as_millis();
    match error {
        None => println!(
            "INFO calyxd code={CALYX_DAEMON_MCP_REQUEST_OK} component=mcp_bridge \
             operation=\"{operation}\" status=ok latency_ms={latency_ms}"
        ),
        Some(error) => {
            let error_code = log_value(error_code.unwrap_or(CALYX_DAEMON_MCP_JSONRPC_ERROR));
            eprintln!(
                "WARN calyxd code={CALYX_DAEMON_MCP_REQUEST_ERROR} component=mcp_bridge \
                 operation=\"{operation}\" status=err error_code=\"{error_code}\" \
                 jsonrpc_code={} latency_ms={latency_ms}",
                error.code
            );
        }
    }
}

fn log_value(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

fn serve_loopback_plaintext_connection(
    mut stream: TcpStream,
    dispatcher: &McpServer,
    authn: AuthN,
    metrics: Option<&CalyxMetrics>,
) -> Result<(), String> {
    stream
        .set_read_timeout(Some(IO_TIMEOUT))
        .map_err(|error| format!("set read timeout: {error}"))?;
    stream
        .set_write_timeout(Some(IO_TIMEOUT))
        .map_err(|error| format!("set write timeout: {error}"))?;
    serve_stream(&mut stream, dispatcher, Some(&authn), metrics)
}

trait ReadWrite: Read + Write {}

impl<T: Read + Write> ReadWrite for T {}

/// Serializes `response` and writes it as one length-prefixed frame.
fn write_response(stream: &mut impl Write, response: &JsonRpcResponse) -> Result<(), String> {
    let body = serde_json::to_vec(response)
        .map_err(|error| format!("serialize JSON-RPC response: {error}"))?;
    write_frame(stream, &body)
}

/// Reads one length-prefixed frame. Returns [`FrameRead::Eof`] only when the peer
/// closes exactly at a frame boundary (no partial prefix). A length over
/// [`MAX_FRAME_BYTES`] or a truncated frame is an `Err` that closes the stream.
fn read_frame(reader: &mut impl Read) -> Result<FrameRead, String> {
    let mut len_prefix = [0_u8; 4];
    match read_full_or_eof(reader, &mut len_prefix)? {
        ReadState::Eof => return Ok(FrameRead::Eof),
        ReadState::Filled => {}
    }
    let len = u32::from_be_bytes(len_prefix);
    if len == 0 {
        return Err(format!(
            "{CALYX_DAEMON_FRAME_INVALID}: zero-length frame is not a valid MCP message"
        ));
    }
    if len > MAX_FRAME_BYTES {
        return Err(format!(
            "{CALYX_DAEMON_FRAME_INVALID}: frame length {len} exceeds maximum {MAX_FRAME_BYTES} \
             bytes; refusing allocation and closing connection"
        ));
    }
    let mut payload = vec![0_u8; len as usize];
    reader
        .read_exact(&mut payload)
        .map_err(|error| format!("read {len}-byte frame body: {error}"))?;
    Ok(FrameRead::Payload(payload))
}

/// Writes a 4-byte big-endian length prefix followed by `payload`.
fn write_frame(writer: &mut impl Write, payload: &[u8]) -> Result<(), String> {
    let len = u32::try_from(payload.len()).map_err(|_| {
        format!(
            "response of {} bytes exceeds u32 frame prefix",
            payload.len()
        )
    })?;
    writer
        .write_all(&len.to_be_bytes())
        .map_err(|error| format!("write frame prefix: {error}"))?;
    writer
        .write_all(payload)
        .map_err(|error| format!("write frame body: {error}"))?;
    writer
        .flush()
        .map_err(|error| format!("flush frame: {error}"))
}

/// Outcome of trying to fill a fixed buffer: fully read, or a clean EOF before
/// any byte arrived.
enum ReadState {
    Filled,
    Eof,
}

/// Fills `buf` completely, transparently retrying short/`Interrupted` reads. A
/// zero-byte read on the *first* attempt is a clean EOF; a zero-byte read after
/// partial data is a truncated frame (error), never silently accepted.
fn read_full_or_eof(reader: &mut impl Read, buf: &mut [u8]) -> Result<ReadState, String> {
    let mut filled = 0;
    while filled < buf.len() {
        match reader.read(&mut buf[filled..]) {
            Ok(0) => {
                if filled == 0 {
                    return Ok(ReadState::Eof);
                }
                return Err(format!(
                    "{CALYX_DAEMON_FRAME_INVALID}: truncated frame prefix ({filled} of {} bytes)",
                    buf.len()
                ));
            }
            Ok(n) => filled += n,
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            Err(error) => return Err(format!("read frame prefix: {error}")),
        }
    }
    Ok(ReadState::Filled)
}

#[cfg(test)]
mod tests;
