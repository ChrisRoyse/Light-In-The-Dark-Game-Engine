//! Issue #703 FSV harness: live MCP bridge traffic, `/metrics` scrape readback,
//! structured `CALYX_*` logs, chain-verify break, and metrics-down edge.

use std::fs;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use calyx_core::{CxId, FixedClock};
use calyx_ledger::{
    ActorId, DirectoryLedgerStore, EntryKind, LedgerAppender, LedgerCfStore, SubjectId,
    VerifyResult, verify_chain,
};
use calyx_mcp::McpServer;
use calyxd::mcp_server::CalyxMcpServer;
use calyxd::metrics::{CalyxMetrics, ChainVerifyMetrics, VerifyOutcome};
use calyxd::server::MetricsServer;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio_util::sync::CancellationToken;

fn main() {
    if let Err(error) = run() {
        eprintln!("ISSUE703_FSV_ERROR: {error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let root = fsv_root()?;
    fs::create_dir_all(&root)?;

    let ledger_dir = root.join("ledger-cf");
    write_ledger(&ledger_dir, 3)?;
    let vault_label = ledger_dir.display().to_string();
    let labels = vec![vault_label.clone()];
    let chain = Arc::new(ChainVerifyMetrics::new(&labels));
    let intact = verify_outcome(&ledger_dir)?;
    chain.record(&vault_label, &intact, unix_now_secs());
    let surface = Arc::new(CalyxMetrics::new(Arc::clone(&chain), &labels));

    let metrics_server = MetricsServer::bind("127.0.0.1:0".parse()?, Arc::clone(&surface))?;
    let metrics_addr = metrics_server.local_addr()?;
    let metrics_token = CancellationToken::new();
    let metrics_stop = metrics_token.clone();
    let metrics_join = std::thread::spawn(move || metrics_server.run(metrics_token));

    let mcp_server = CalyxMcpServer::bind_loopback_plaintext_with_metrics(
        "127.0.0.1:0".parse()?,
        Arc::new(McpServer::new()),
        Some(Arc::clone(&surface)),
    )?;
    let mcp_addr = mcp_server.local_addr()?;
    let mcp_shutdown = mcp_server.shutdown_handle()?;
    let mcp_join = std::thread::spawn(move || mcp_server.run());

    let before = http_get(metrics_addr, "/metrics")?;
    let before_path = root.join("metrics-before.txt");
    fs::write(&before_path, &before)?;
    require_line(
        &before,
        &format!(
            "calyx_ledger_chain_verify_ok{{vault=\"{}\"}} 1",
            label_value(&vault_label)
        ),
    )?;

    let mut stream = TcpStream::connect(mcp_addr)?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    let listed = invoke_jsonrpc(
        &mut stream,
        json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}),
    )?;
    let unknown = invoke_jsonrpc(
        &mut stream,
        json!({
            "jsonrpc":"2.0",
            "id":2,
            "method":"tools/call",
            "params":{"name":"calyx.issue703.nope","arguments":{}}
        }),
    )?;
    drop(stream);

    flip_last_byte(&ledger_dir.join("0000000000000001.ledger"))?;
    let broken = verify_outcome(&ledger_dir)?;
    chain.record(&vault_label, &broken, unix_now_secs());

    let after = http_get(metrics_addr, "/metrics")?;
    let after_path = root.join("metrics-after.txt");
    fs::write(&after_path, &after)?;
    require_line(
        &after,
        "calyx_bridge_requests_total{operation=\"tools/list\",status=\"ok\"} 1",
    )?;
    require_line(
        &after,
        "calyx_bridge_requests_total{operation=\"calyx.issue703.nope\",status=\"err\"} 1",
    )?;
    require_line(
        &after,
        "calyx_bridge_errors_total{error_code=\"CALYX_DAEMON_MCP_METHOD_NOT_FOUND\",operation=\"calyx.issue703.nope\"} 1",
    )?;
    require_line(
        &after,
        "calyx_bridge_latency_seconds_count{operation=\"calyx.issue703.nope\",status=\"err\"} 1",
    )?;
    require_line(
        &after,
        &format!(
            "calyx_ledger_chain_verify_ok{{vault=\"{}\"}} 0",
            label_value(&vault_label)
        ),
    )?;
    require_line(
        &after,
        &format!(
            "calyx_ledger_chain_verify_runs_total{{outcome=\"broken\",vault=\"{}\"}} 1",
            label_value(&vault_label)
        ),
    )?;

    metrics_stop.cancel();
    metrics_join
        .join()
        .map_err(|_| "metrics server thread panicked")??;
    let metrics_down = http_get(metrics_addr, "/metrics")
        .err()
        .map(|error| error.to_string());

    mcp_shutdown.shutdown();
    mcp_join
        .join()
        .map_err(|_| "mcp server thread panicked")??;

    let report = json!({
        "issue": 703,
        "schema": "calyxd.issue703.bridge_observability_fsv.v1",
        "source_of_truth": "production MetricsServer and CalyxMcpServer loopback sockets, length-prefixed MCP TCP frames, Prometheus /metrics HTTP bytes, and real DirectoryLedgerStore bytes before and after tamper",
        "fsv_root": root,
        "metrics_bind": metrics_addr.to_string(),
        "mcp_bind": mcp_addr.to_string(),
        "ledger_dir": ledger_dir,
        "ledger_label": vault_label,
        "intact_outcome": format!("{intact:?}"),
        "broken_outcome": format!("{broken:?}"),
        "mcp": {
            "tools_list_response": listed,
            "unknown_tool_error": unknown,
        },
        "metrics": {
            "before_path": before_path,
            "before_sha256": sha256_file(&before_path)?,
            "after_path": after_path,
            "after_sha256": sha256_file(&after_path)?,
            "bridge_request_ok_line": "calyx_bridge_requests_total{operation=\"tools/list\",status=\"ok\"} 1",
            "bridge_request_error_line": "calyx_bridge_requests_total{operation=\"calyx.issue703.nope\",status=\"err\"} 1",
            "bridge_error_line": "calyx_bridge_errors_total{error_code=\"CALYX_DAEMON_MCP_METHOD_NOT_FOUND\",operation=\"calyx.issue703.nope\"} 1",
            "chain_ok_after_break": 0,
        },
        "edges": {
            "chain_break_ok_flipped_zero": true,
            "bridge_error_counter_incremented": true,
            "bridge_latency_count_incremented": true,
            "metrics_endpoint_down_refused": metrics_down.is_some(),
            "metrics_endpoint_down_error": metrics_down,
        },
        "structured_log_expectations": {
            "success_code": "CALYX_DAEMON_MCP_REQUEST_OK",
            "error_code": "CALYX_DAEMON_MCP_REQUEST_ERROR",
            "error_detail_code": "CALYX_DAEMON_MCP_METHOD_NOT_FOUND"
        }
    });
    let report_path = root.join("issue703-bridge-observability-fsv.json");
    fs::write(&report_path, serde_json::to_vec_pretty(&report)?)?;
    let sha = sha256_file(&report_path)?;
    println!(
        "ISSUE703_BRIDGE_OBSERVABILITY_FSV report={} sha256={} root={}",
        report_path.display(),
        sha,
        root.display()
    );
    Ok(())
}

fn fsv_root() -> Result<PathBuf, Box<dyn std::error::Error>> {
    if let Ok(root) = std::env::var("ISSUE703_FSV_ROOT") {
        return Ok(PathBuf::from(root));
    }
    Ok(PathBuf::from("target")
        .join("fsv")
        .join("issue703_calyx_observability")
        .join(unix_now_secs().to_string()))
}

fn write_ledger(dir: &Path, count: usize) -> Result<(), Box<dyn std::error::Error>> {
    let store = DirectoryLedgerStore::open(dir)?;
    let mut appender = LedgerAppender::open(store, FixedClock::new(10))?;
    for seq in 0..count {
        appender.append(
            EntryKind::Ingest,
            SubjectId::Cx(CxId::from_bytes([seq as u8; 16])),
            format!("issue703-payload-{seq}").into_bytes(),
            ActorId::Service("issue703-fsv".to_string()),
        )?;
    }
    Ok(())
}

fn verify_outcome(dir: &Path) -> Result<VerifyOutcome, Box<dyn std::error::Error>> {
    let store = DirectoryLedgerStore::open(dir)?;
    let head = store
        .scan()?
        .iter()
        .map(|row| row.seq)
        .max()
        .map_or(0, |max_seq| max_seq.saturating_add(1));
    Ok(match verify_chain(&store, 0..head)? {
        VerifyResult::Intact { count } => VerifyOutcome::Intact { entries: count },
        VerifyResult::Broken { at_seq, .. } => VerifyOutcome::Broken { at_seq },
        VerifyResult::Corrupt { at_seq, reason } => VerifyOutcome::Corrupt { at_seq, reason },
    })
}

fn invoke_jsonrpc(
    stream: &mut TcpStream,
    request: Value,
) -> Result<Value, Box<dyn std::error::Error>> {
    let body = serde_json::to_vec(&request)?;
    stream.write_all(&(body.len() as u32).to_be_bytes())?;
    stream.write_all(&body)?;
    stream.flush()?;

    let mut len = [0_u8; 4];
    stream.read_exact(&mut len)?;
    let len = u32::from_be_bytes(len);
    if len == 0 || len > 4 * 1024 * 1024 {
        return Err(format!("invalid response frame length {len}").into());
    }
    let mut body = vec![0_u8; len as usize];
    stream.read_exact(&mut body)?;
    Ok(serde_json::from_slice(&body)?)
}

fn http_get(addr: SocketAddr, path: &str) -> Result<String, Box<dyn std::error::Error>> {
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(1))?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    write!(stream, "GET {path} HTTP/1.1\r\nHost: {addr}\r\n\r\n")?;
    let mut response = String::new();
    stream.read_to_string(&mut response)?;
    Ok(response)
}

fn require_line(text: &str, expected: &str) -> Result<(), Box<dyn std::error::Error>> {
    text.lines()
        .any(|line| line == expected)
        .then_some(())
        .ok_or_else(|| format!("missing expected metric line {expected:?}").into())
}

fn flip_last_byte(path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let mut bytes = fs::read(path)?;
    let last = bytes
        .len()
        .checked_sub(1)
        .ok_or_else(|| format!("cannot tamper empty ledger row {}", path.display()))?;
    bytes[last] ^= 1;
    fs::write(path, bytes)?;
    Ok(())
}

fn label_value(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

fn sha256_file(path: &Path) -> Result<String, Box<dyn std::error::Error>> {
    let bytes = fs::read(path)?;
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    Ok(format!("{:x}", hasher.finalize()))
}

fn unix_now_secs() -> i64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(elapsed) => i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX),
        Err(_) => 0,
    }
}
