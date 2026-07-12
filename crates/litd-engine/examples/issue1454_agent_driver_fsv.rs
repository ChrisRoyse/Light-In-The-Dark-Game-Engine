//! #1454 FSV — the out-of-band agent driver turns a REAL DeepSeek call into a gated, lowered order.
//!
//! This is the wiring proof for #1454: `litd_engine::agent_driver::run_agent_turn` composes the
//! fail-closed transport atom (`calyx-agent`, #1549) with the response-admission gate (#1548). A
//! live provider call becomes a Ward-gated, envelope-checked, persisted `SimOrder` — or a loud
//! structured failure. There is no fixture corpus and no fabricated body anywhere in this file.
//!
//! # Source of truth (a return code proves nothing)
//!
//! * the **order store** — `read_lowered_agent_order`; an admitted turn yields the order, a
//!   non-admitted one yields `MissingRecord`,
//! * the **admission ledger** — carries the provider's real `response_id`,
//! * the **sim itself** — the admitted order MOVES the body; every refused/failed case leaves the
//!   sim bit-identical to a baseline that never saw a proposal.
//!
//! # Two modes, and why the split is honest
//!
//! Run **with** the Infisical-injected key, this exercises the full path: a live admitted turn plus
//! the fail-closed edges. Run **without** injection, the live happy path is impossible by design —
//! so this reports it as DEFERRED (never as passed) and proves only the fail-closed contract that
//! needs no key. It never prints a green it did not earn.
//!
//! Run (PowerShell — Git Bash mangles `--path=/gameeditor`, see #1546):
//! ```text
//! infisical run --projectId=c2d7e44c-d7d1-4b27-aa23-2ed5a97fa0b5 --env=prod --path=/gameeditor -- `
//!   cargo run -p litd-engine --features fsv --example issue1454_agent_driver_fsv
//! ```

use std::io;

use calyx_agent::{
    AgentModel, AgentSecrets, AgentTransport, DEEPSEEK_BASE_URL, GAMEEDITOR_ENVIRONMENT,
    GAMEEDITOR_PROJECT_ID, GAMEEDITOR_SECRET_PATH, InfisicalSource, codes as agent_codes,
};
use litd_engine::{
    agent_driver::{AgentTurnRequest, run_agent_turn},
    agent_driver_types::{DRIVER_PROMPT_TOO_LARGE, MAX_USER_PROMPT_BYTES},
    agent_response_gate::{
        CODE_ADMITTED, EngineAgentBinding, EngineAgentOrderEnvelope, read_lowered_agent_order,
    },
    calyx_persistence::{EngineCalyxDatabase, EngineCalyxDatabaseConfig},
    calyx_ward_gate::EngineCalyxWardPolicy,
    fsv_artifacts::{FsvRun, begin_issue_run},
    sim::SimBodyId,
    sim_order::SimOrderSourceKind,
};
use serde_json::{Value, json};

#[path = "issue1454_agent_driver_fsv/harness.rs"]
mod harness;

use harness::{
    assert_no_order, binding, ensure, envelope, policy, run_sim, ward_slot_table,
    write_acceptance_report,
};

/// The body the agent is bound to. Spawned first, so index 0.
const TARGET_BODY: u32 = 0;
/// The tick the order executes on. AUTHORED — never model-chosen.
const EXECUTE_TICK: u64 = 1;
const TICKS: u64 = 2;

const HAPPY_ID: &str = "issue1454-happy";
const OVERSIZED_ID: &str = "issue1454-oversized-prompt";
const PROVIDER_REJECT_ID: &str = "issue1454-provider-reject";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    litd_engine::init_logging();
    let run = begin_issue_run("issue1454_agent_driver")?;
    let vault_dir = run.run_dir().join("aster-vault");
    let database = EngineCalyxDatabase::open(EngineCalyxDatabaseConfig::for_vault(&vault_dir))?;

    let binding = binding();
    let policy = policy();
    let envelope = envelope();

    // BEFORE-state: a sim that never sees a proposal. Everything non-admitted must match this.
    let baseline_hash = run_sim(None)?;
    println!("BEFORE: baseline sim state_hash={baseline_hash:#018x} (no agent order applied)");

    match AgentSecrets::gameeditor() {
        Ok(secrets) => run_keyed(
            &run,
            &database,
            &vault_dir,
            &binding,
            &policy,
            &envelope,
            baseline_hash,
            secrets,
        ),
        Err(error) if error.code() == agent_codes::SECRET_ENV_MISSING => run_failclosed_only(
            &run,
            &database,
            &binding,
            &policy,
            &envelope,
            baseline_hash,
            &error.to_string(),
        ),
        Err(error) => Err(io::Error::other(format!(
            "unexpected secret error (not a plain absent-key): [{}] {}",
            error.code(),
            error
        ))
        .into()),
    }
}

/// The full FSV: one live admitted turn plus the fail-closed edges that a key makes reachable.
#[allow(clippy::too_many_arguments)]
fn run_keyed(
    run: &FsvRun,
    database: &EngineCalyxDatabase,
    vault_dir: &std::path::Path,
    binding: &EngineAgentBinding,
    policy: &EngineCalyxWardPolicy,
    envelope: &EngineAgentOrderEnvelope,
    baseline_hash: u64,
    secrets: AgentSecrets,
) -> Result<(), Box<dyn std::error::Error>> {
    let transport = AgentTransport::new(secrets);
    let mut cases: Vec<Value> = Vec::new();

    // -----------------------------------------------------------------------------------------
    // HAPPY — a real provider call, driven through the gate, admitted, lowered, persisted, MOVES.
    // -----------------------------------------------------------------------------------------
    let happy_req = AgentTurnRequest::new(
        HAPPY_ID,
        AgentModel::Flash,
        "A hostile force is at the gate. Advance one unit along +x and hold the line.",
        binding,
        policy,
        envelope,
    );
    let happy = run_agent_turn(&transport, database, &happy_req)?;
    ensure(
        happy.admitted,
        &format!(
            "HAPPY: a real in-contract response was refused at {:?} ({}): {:?}\nWard: {}",
            happy.stage,
            happy.code,
            happy.reasons,
            ward_slot_table(&happy)
        ),
    )?;
    ensure(
        happy.code == CODE_ADMITTED && happy.lowering_allowed,
        "HAPPY: admitted but lowering not allowed — the choke point is broken",
    )?;
    let order = happy
        .order
        .ok_or_else(|| io::Error::other("HAPPY: admitted response lowered no order"))?;
    ensure(
        order.source.kind == SimOrderSourceKind::LoweredAgent
            && order.execute_tick == EXECUTE_TICK
            && order.target == SimBodyId::from_raw(TARGET_BODY),
        "HAPPY: the lowered order did not inherit the AUTHORED binding",
    )?;
    ensure(
        !happy.response_id.trim().is_empty(),
        "HAPPY: the admitted turn carried no provider request id",
    )?;
    // SOURCE OF TRUTH 1 — the order in the store equals the one returned.
    let stored_order = read_lowered_agent_order(database, HAPPY_ID)?;
    ensure(
        stored_order == order,
        "HAPPY: the order in the store differs from the one returned",
    )?;
    // SOURCE OF TRUTH 3 — the order actually moves the body.
    let admitted_hash = run_sim(Some(order))?;
    ensure(
        admitted_hash != baseline_hash,
        "HAPPY: an admitted order left the sim bit-identical to baseline — it did nothing",
    )?;
    println!(
        "AFTER  [happy] request_id={} model={} finish_reason={} admitted=true code={} \
         order_fp={:#018x} sim_state_hash={admitted_hash:#018x}",
        happy.response_id,
        happy.model,
        happy.finish_reason,
        happy.code,
        order.fingerprint(),
    );
    cases.push(case_row("happy", &happy.code, false, Some(admitted_hash)));

    // -----------------------------------------------------------------------------------------
    // EDGE — OVERSIZED PROMPT: refused by the driver's local byte guard, BEFORE any network call.
    // -----------------------------------------------------------------------------------------
    let oversized = "x".repeat(MAX_USER_PROMPT_BYTES + 1);
    let oversized_req = AgentTurnRequest::new(
        OVERSIZED_ID,
        AgentModel::Flash,
        &oversized,
        binding,
        policy,
        envelope,
    );
    let oversized_err = run_agent_turn(&transport, database, &oversized_req)
        .err()
        .ok_or_else(|| io::Error::other("EDGE oversized: an oversized prompt was NOT refused"))?;
    ensure(
        oversized_err.code() == DRIVER_PROMPT_TOO_LARGE,
        &format!(
            "EDGE oversized: expected {DRIVER_PROMPT_TOO_LARGE}, got [{}] {}",
            oversized_err.code(),
            oversized_err
        ),
    )?;
    assert_no_order(database, OVERSIZED_ID, baseline_hash)?;
    println!(
        "AFTER  [oversized] bytes={} code={} network_call=NONE order_row=ABSENT",
        oversized.len(),
        oversized_err.code(),
    );
    cases.push(case_row("oversized", oversized_err.code(), true, None));

    // -----------------------------------------------------------------------------------------
    // EDGE — PROVIDER REJECTS: a well-formed but WRONG key forces a real non-2xx from the real
    // endpoint. The driver surfaces the provider's status verbatim, lowers nothing, and the key
    // material never appears in the error.
    // -----------------------------------------------------------------------------------------
    let wrong_key = AgentSecrets::from_values(
        InfisicalSource::gameeditor(),
        "sk-0000000000000000000000000000",
        DEEPSEEK_BASE_URL,
    )?;
    let wrong_transport = AgentTransport::new(wrong_key);
    let reject_req = AgentTurnRequest::new(
        PROVIDER_REJECT_ID,
        AgentModel::Flash,
        "advance to the gate and hold the line against the intruder",
        binding,
        policy,
        envelope,
    );
    let reject_err = run_agent_turn(&wrong_transport, database, &reject_req)
        .err()
        .ok_or_else(|| io::Error::other("EDGE provider-reject: a wrong key was NOT rejected"))?;
    ensure(
        reject_err.code().starts_with("CALYX_AGENT_TRANSPORT"),
        &format!(
            "EDGE provider-reject: expected a transport error, got [{}] {}",
            reject_err.code(),
            reject_err
        ),
    )?;
    ensure(
        !reject_err.to_string().contains("sk-0000"),
        "EDGE provider-reject: key material leaked into the error message",
    )?;
    assert_no_order(database, PROVIDER_REJECT_ID, baseline_hash)?;
    println!(
        "AFTER  [provider-reject] code={} key_material_leaked=NO order_row=ABSENT",
        reject_err.code(),
    );
    cases.push(case_row("provider_reject", reject_err.code(), true, None));

    // -----------------------------------------------------------------------------------------
    // EDGE — KEY ABSENT: prove the fail-closed-on-absent-key contract in-process WITHOUT disturbing
    // the real key, by binding a deliberately-absent env var. Loud code + injection remediation.
    // -----------------------------------------------------------------------------------------
    let absent = AgentSecrets::from_infisical_env(InfisicalSource::new(
        GAMEEDITOR_PROJECT_ID,
        GAMEEDITOR_ENVIRONMENT,
        GAMEEDITOR_SECRET_PATH,
        "GAMEEDITOR_DEEPSEEK_API_KEY_DEFINITELY_ABSENT_FOR_ISSUE1454_FSV",
    ))
    .err()
    .ok_or_else(|| io::Error::other("EDGE key-absent: an absent env var somehow yielded a key"))?;
    ensure(
        absent.code() == agent_codes::SECRET_ENV_MISSING
            && absent.message().contains("infisical run"),
        &format!(
            "EDGE key-absent: expected {} with remediation, got [{}] {}",
            agent_codes::SECRET_ENV_MISSING,
            absent.code(),
            absent
        ),
    )?;
    println!(
        "AFTER  [key-absent] code={} remediation_present=YES transport_built=NO",
        absent.code()
    );
    cases.push(case_row("key_absent", absent.code(), true, None));

    write_acceptance_report(run, database, vault_dir, cases, HAPPY_ID, baseline_hash)
}

/// No injection: the live happy path is impossible by design. Prove ONLY the key-free fail-closed
/// contract, and report the live path as DEFERRED — never as passed.
fn run_failclosed_only(
    run: &FsvRun,
    database: &EngineCalyxDatabase,
    binding: &EngineAgentBinding,
    policy: &EngineCalyxWardPolicy,
    envelope: &EngineAgentOrderEnvelope,
    baseline_hash: u64,
    absent_error: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    println!(
        "LIVE HAPPY PATH DEFERRED: GAMEEDITOR_DEEPSEEK_API_KEY is not injected. \
         Key-absent fail-closed proven live: {absent_error}"
    );

    // A synthetic transport that will NEVER dial: the oversized guard returns before the socket.
    let synthetic = AgentSecrets::from_values(
        InfisicalSource::gameeditor(),
        "sk-unused-oversized-guard-fires-first",
        DEEPSEEK_BASE_URL,
    )?;
    let transport = AgentTransport::new(synthetic);
    let oversized = "x".repeat(MAX_USER_PROMPT_BYTES + 1);
    let oversized_req = AgentTurnRequest::new(
        OVERSIZED_ID,
        AgentModel::Flash,
        &oversized,
        binding,
        policy,
        envelope,
    );
    let oversized_err = run_agent_turn(&transport, database, &oversized_req)
        .err()
        .ok_or_else(|| io::Error::other("EDGE oversized: an oversized prompt was NOT refused"))?;
    ensure(
        oversized_err.code() == DRIVER_PROMPT_TOO_LARGE,
        &format!(
            "EDGE oversized: expected {DRIVER_PROMPT_TOO_LARGE}, got [{}] {}",
            oversized_err.code(),
            oversized_err
        ),
    )?;
    assert_no_order(database, OVERSIZED_ID, baseline_hash)?;
    println!(
        "AFTER  [oversized] bytes={} code={} network_call=NONE order_row=ABSENT",
        oversized.len(),
        oversized_err.code(),
    );

    let report = json!({
        "schema": "litd.engine.issue1454.agent_driver_fsv.v1",
        "schema_version": 1,
        "issue": 1454,
        "happy_path_verified": false,
        "reason": "GAMEEDITOR_DEEPSEEK_API_KEY not injected; live provider FSV deferred",
        "key_absent_failclosed": absent_error,
        "oversized_prompt_code": oversized_err.code(),
        "recipe":
            "infisical run --projectId=c2d7e44c-d7d1-4b27-aa23-2ed5a97fa0b5 --env=prod \
             --path=/gameeditor -- cargo run -p litd-engine --features fsv --example \
             issue1454_agent_driver_fsv",
    });
    let readback = run.write_report(&report)?;
    println!(
        "ISSUE1454_AGENT_DRIVER_FSV_FAILCLOSED_ONLY report={} sha256={} happy_path_verified=false \
         key_absent_code={} oversized_code={}",
        readback.path.display(),
        readback.sha256,
        agent_codes::SECRET_ENV_MISSING,
        oversized_err.code(),
    );
    Ok(())
}

fn case_row(name: &str, code: &str, refused_or_failed: bool, sim_hash: Option<u64>) -> Value {
    json!({
        "case": name,
        "code": code,
        "order_row_present": !refused_or_failed && sim_hash.is_some(),
        "sim_state_hash": sim_hash.map(|hash| format!("{hash:#018x}")),
    })
}
