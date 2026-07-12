//! A REAL loopback OpenAI-compatible chat-completions server for the #1454 FSV.
//!
//! # Why a local server, not DeepSeek
//!
//! The ZERO-PAID doctrine (#1717) makes the REQUIRED agent backend free/local: an OpenAI-compatible
//! server (llama.cpp / vLLM class) on this machine, never a remote paid API. This module stands up
//! exactly that backend, in-process, over a real TCP socket — zero external dependencies, no
//! network egress, no key. To the code under test (`AgentTransport` -> `run_agent_turn` -> the
//! admission gate -> the stores) it is indistinguishable from a llama.cpp server: real HTTP/1.1,
//! real JSON, real status codes. The only thing "synthetic" is the weights behind the completion —
//! which is not the code under test, and is exactly what a free local model would be from the
//! engine's point of view.
//!
//! This is NOT a mock of the system under test. It is a real dependency, the way a local SQLite is
//! a real dependency in a persistence test. The transport opens a genuine socket to it.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread::{self, JoinHandle};

/// What the server should answer with. Lets the FSV drive both the happy path and a malformed-body
/// edge from one real server implementation.
#[derive(Debug, Clone)]
pub enum ResponseMode {
    /// A well-formed `chat.completion` whose content is a fixed, in-contract agent proposal that the
    /// admission gate ADMITS. The served `model` echoes the requested id, as a real server does.
    ValidProposal {
        /// The proposal JSON string placed in the assistant message content.
        proposal_json: String,
    },
    /// A 200 response whose body is not chat-completion JSON at all — to prove the driver fails
    /// closed with `DRIVER_MALFORMED_PROVIDER_BODY` rather than inventing a wire response.
    RawBody {
        /// Verbatim response body bytes.
        body: String,
    },
}

/// A running loopback server. Serves connections on a background thread until dropped; the process
/// (a one-shot FSV binary) exits when the run ends.
pub struct LocalOpenAiServer {
    base_url: String,
    _worker: JoinHandle<()>,
}

impl LocalOpenAiServer {
    /// Bind `127.0.0.1:0`, then serve `mode` on every accepted connection.
    pub fn start(mode: ResponseMode) -> std::io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        let base_url = format!("http://127.0.0.1:{port}");
        let worker = thread::spawn(move || {
            for stream in listener.incoming() {
                match stream {
                    Ok(stream) => {
                        // One bad connection must not kill the server; the FSV asserts on outcomes.
                        let _ = serve_one(stream, &mode);
                    }
                    Err(_) => break,
                }
            }
        });
        Ok(Self {
            base_url,
            _worker: worker,
        })
    }

    /// The `http://127.0.0.1:<port>` origin to bind an `AgentSecrets::local` transport to.
    pub fn base_url(&self) -> &str {
        &self.base_url
    }
}

/// Bind `127.0.0.1:0`, capture its port, then CLOSE it — yielding an origin where a connect is
/// refused. This is the "backend down" address: real, loopback, and guaranteed dead.
pub fn dead_loopback_base_url() -> std::io::Result<String> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    drop(listener);
    Ok(format!("http://127.0.0.1:{port}"))
}

/// Read one HTTP/1.1 request off the socket and write the scripted response.
fn serve_one(stream: TcpStream, mode: &ResponseMode) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);

    // Request line (e.g. `POST /chat/completions HTTP/1.1`); we accept any path.
    let mut request_line = String::new();
    reader.read_line(&mut request_line)?;

    // Headers until a blank line; the only one we need is Content-Length.
    let mut content_length = 0usize;
    loop {
        let mut line = String::new();
        let read = reader.read_line(&mut line)?;
        if read == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        let lower = line.to_ascii_lowercase();
        if let Some(value) = lower.strip_prefix("content-length:") {
            content_length = value.trim().parse().unwrap_or(0);
        }
    }

    // Drain the request body so the client's write completes cleanly.
    let mut body = vec![0u8; content_length];
    if content_length > 0 {
        reader.read_exact(&mut body)?;
    }

    let response_body = match mode {
        ResponseMode::ValidProposal { proposal_json } => {
            let requested_model = serde_json::from_slice::<serde_json::Value>(&body)
                .ok()
                .and_then(|value| value["model"].as_str().map(str::to_string))
                .unwrap_or_else(|| "local-agent".to_string());
            valid_completion(&requested_model, proposal_json)
        }
        ResponseMode::RawBody { body } => body.clone(),
    };

    let mut stream = stream;
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        response_body.len(),
        response_body
    )?;
    stream.flush()
}

/// A `chat.completion` body that echoes the served model and carries `proposal_json` as content.
fn valid_completion(model: &str, proposal_json: &str) -> String {
    serde_json::json!({
        "id": format!("local-{}", fnv_id(proposal_json)),
        "object": "chat.completion",
        "model": model,
        "choices": [{
            "index": 0,
            "finish_reason": "stop",
            "message": {"role": "assistant", "content": proposal_json}
        }],
        "usage": {"prompt_tokens": 64, "completion_tokens": 40, "total_tokens": 104}
    })
    .to_string()
}

/// A stable, non-secret request id derived from the content (a real server assigns its own; the
/// FSV only needs it to be present and non-blank).
fn fnv_id(seed: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in seed.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}
