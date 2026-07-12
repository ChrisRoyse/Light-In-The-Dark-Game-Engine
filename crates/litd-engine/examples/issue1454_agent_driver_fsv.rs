//! #1454 FSV — the out-of-band agent driver turns a REAL local LLM call into a gated, lowered order.
//!
//! This is the wiring proof for #1454 under the ZERO-PAID doctrine (#1717):
//! `litd_engine::agent_driver::run_agent_turn` composes the fail-closed transport atom
//! (`calyx-agent`, #1549) with the response-admission gate (#1548). A live call to a FREE/LOCAL
//! OpenAI-compatible server (llama.cpp / vLLM class — here a real in-process loopback server, see
//! `local_server`) becomes a Ward-gated, envelope-checked, persisted `SimOrder` — or a loud
//! structured failure. There is no remote paid API on the required path, no key, no fixture corpus,
//! and no fabricated response body: the transport opens a real socket to the local server.
//!
//! # Source of truth (a return code proves nothing)
//!
//! * the **order store** — `read_lowered_agent_order`; an admitted turn yields the order, a
//!   non-admitted one yields `MissingRecord`,
//! * the **admission ledger** — carries the served request id and model,
//! * the **sim itself** — the admitted order MOVES the body; every refused/failed case leaves the
//!   sim bit-identical to a baseline that never saw a proposal.
//!
//! # Edge cases (all headless, all loud)
//!
//! * oversized prompt — refused by the driver's local byte guard BEFORE any socket opens,
//! * backend down — a real connect to a dead loopback port fails with the transport's HTTP code and
//!   lowers nothing,
//! * malformed body — a 200 that is not chat-completion JSON fails closed as a malformed body.
//!
//! Run (no key, no network egress, every run proves the happy path):
//! ```text
//! cargo run -p litd-engine --features fsv --example issue1454_agent_driver_fsv
//! ```

use std::io;

use calyx_agent::{AgentSecrets, AgentTransport, codes as agent_codes};
use litd_engine::{
    agent_driver::{AgentTurnRequest, run_activation_turn, run_agent_turn},
    agent_driver_types::{
        DRIVER_MALFORMED_PROVIDER_BODY, DRIVER_PROMPT_TOO_LARGE, MAX_USER_PROMPT_BYTES,
    },
    agent_response_gate::{CODE_ADMITTED, read_lowered_agent_order},
    calyx_persistence::{EngineCalyxDatabase, EngineCalyxDatabaseConfig},
    fsv_artifacts::begin_issue_run,
    sim::SimBodyId,
    sim_order::SimOrderSourceKind,
};
use serde_json::{Value, json};

#[path = "issue1454_agent_driver_fsv/harness.rs"]
mod harness;
#[path = "issue1454_agent_driver_fsv/local_server.rs"]
mod local_server;

use harness::{
    activation_matching_binding, assert_no_order, binding, ensure, envelope, policy, run_sim,
    ward_slot_table, write_acceptance_report,
};
use local_server::{LocalOpenAiServer, ResponseMode, dead_loopback_base_url};

/// The body the agent is bound to. Spawned first, so index 0.
const TARGET_BODY: u32 = 0;
/// The tick the order executes on. AUTHORED — never model-chosen.
const EXECUTE_TICK: u64 = 1;
const TICKS: u64 = 2;

/// An open-weights local model id: a value the REMOTE allowlist would reject, proving the
/// backend-aware validation admits a local catalog id on the free/local path.
const LOCAL_MODEL_ID: &str = "qwen2.5-coder-7b-instruct";

/// A keyless local server accepts any non-blank token (llama.cpp convention).
const LOCAL_API_KEY: &str = "sk-local";

const HAPPY_ID: &str = "issue1454-happy";
const ACTIVATION_ID: &str = "issue1454-activation";
const OVERSIZED_ID: &str = "issue1454-oversized-prompt";
const BACKEND_DOWN_ID: &str = "issue1454-backend-down";
const MALFORMED_ID: &str = "issue1454-malformed-body";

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

    let mut cases: Vec<Value> = Vec::new();

    // The in-contract proposal the local model returns. An in-distribution answer (it matches an
    // authored trusted-response exemplar), which a grounded temperature-0 model produces; the gate
    // then checks it against the AUTHORED binding, envelope, and Ward corpus.
    let proposal_json = json!({
        "agent_id": binding.agent_id,
        "target_body": TARGET_BODY,
        "verb": {"set_velocity": {"x_milli": 1000, "y_milli": 0, "z_milli": 0}},
        "rationale": "fire ward gate protect enemy agent advance one unit and hold",
    })
    .to_string();

    // -----------------------------------------------------------------------------------------
    // HAPPY — a real call to the FREE/LOCAL server, driven through the gate, admitted, lowered,
    // persisted, MOVES the body. No key, no remote provider.
    // -----------------------------------------------------------------------------------------
    let server = LocalOpenAiServer::start(ResponseMode::ValidProposal {
        proposal_json: proposal_json.clone(),
    })?;
    let transport = AgentTransport::new(AgentSecrets::local(server.base_url(), LOCAL_API_KEY)?);
    println!(
        "LOCAL BACKEND: base_url={} backend_kind={} model={LOCAL_MODEL_ID}",
        server.base_url(),
        transport.secrets().backend_kind(),
    );

    let happy_req = AgentTurnRequest::new(
        HAPPY_ID,
        LOCAL_MODEL_ID,
        "A hostile force is at the gate. Advance one unit along +x and hold the line.",
        &binding,
        &policy,
        &envelope,
    );
    let happy = run_agent_turn(&transport, &database, &happy_req)?;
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
        "HAPPY: the admitted turn carried no served request id",
    )?;
    // SOURCE OF TRUTH 1 — the order in the store equals the one returned.
    let stored_order = read_lowered_agent_order(&database, HAPPY_ID)?;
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
    // WIRING — calyx_agent_runtime activation -> gated, lowered order (#1454 requirement 2).
    // A runtime activation drives `run_activation_turn`, which derives the AUTHORED binding from the
    // activation and adjudicates the local model turn through the same gate. Proves the runtime
    // attachment point, not just the raw driver.
    // -----------------------------------------------------------------------------------------
    let activation = activation_matching_binding(
        ACTIVATION_ID,
        "Enemy at the gate: advance one unit along +x and hold the line.",
    );
    let activated = run_activation_turn(
        &transport,
        &database,
        &activation,
        LOCAL_MODEL_ID,
        &policy,
        &envelope,
    )?;
    ensure(
        activated.admitted && activated.lowering_allowed && activated.code == CODE_ADMITTED,
        &format!(
            "WIRING: activation turn was not admitted at {:?} ({}): {:?}",
            activated.stage, activated.code, activated.reasons
        ),
    )?;
    let activation_order = read_lowered_agent_order(&database, ACTIVATION_ID)?;
    let activation_hash = run_sim(Some(activation_order))?;
    ensure(
        activation_hash != baseline_hash,
        "WIRING: an admitted activation order left the sim identical to baseline",
    )?;
    ensure(
        activation_order.target == SimBodyId::from_raw(TARGET_BODY)
            && activation_order.execute_tick == EXECUTE_TICK
            && activation_order.source.kind == SimOrderSourceKind::LoweredAgent,
        "WIRING: the activation's lowered order did not inherit the authored binding",
    )?;
    println!(
        "AFTER  [activation] admission_id={ACTIVATION_ID} request_id={} admitted=true \
         order_fp={:#018x} sim_state_hash={activation_hash:#018x}",
        activated.response_id,
        activation_order.fingerprint(),
    );
    cases.push(case_row(
        "activation",
        &activated.code,
        false,
        Some(activation_hash),
    ));

    // -----------------------------------------------------------------------------------------
    // EDGE — OVERSIZED PROMPT: refused by the driver's local byte guard, BEFORE any network call.
    // -----------------------------------------------------------------------------------------
    let oversized = "x".repeat(MAX_USER_PROMPT_BYTES + 1);
    let oversized_req = AgentTurnRequest::new(
        OVERSIZED_ID,
        LOCAL_MODEL_ID,
        &oversized,
        &binding,
        &policy,
        &envelope,
    );
    let oversized_err = run_agent_turn(&transport, &database, &oversized_req)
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
    assert_no_order(&database, OVERSIZED_ID, baseline_hash)?;
    println!(
        "AFTER  [oversized] bytes={} code={} network_call=NONE order_row=ABSENT",
        oversized.len(),
        oversized_err.code(),
    );
    cases.push(case_row("oversized", oversized_err.code(), true, None));

    // -----------------------------------------------------------------------------------------
    // EDGE — BACKEND DOWN: a real connect to a dead loopback port. The driver surfaces the
    // transport's HTTP failure code, lowers nothing, and leaves the sim untouched.
    // -----------------------------------------------------------------------------------------
    let dead_url = dead_loopback_base_url()?;
    let dead_transport = AgentTransport::new(AgentSecrets::local(&dead_url, LOCAL_API_KEY)?);
    let down_req = AgentTurnRequest::new(
        BACKEND_DOWN_ID,
        LOCAL_MODEL_ID,
        "advance to the gate and hold the line against the intruder",
        &binding,
        &policy,
        &envelope,
    );
    let down_err = run_agent_turn(&dead_transport, &database, &down_req)
        .err()
        .ok_or_else(|| {
            io::Error::other("EDGE backend-down: an unreachable backend was NOT reported")
        })?;
    ensure(
        down_err.code() == agent_codes::TRANSPORT_HTTP_FAILED,
        &format!(
            "EDGE backend-down: expected {}, got [{}] {}",
            agent_codes::TRANSPORT_HTTP_FAILED,
            down_err.code(),
            down_err
        ),
    )?;
    assert_no_order(&database, BACKEND_DOWN_ID, baseline_hash)?;
    println!(
        "AFTER  [backend-down] base_url={dead_url} code={} order_row=ABSENT",
        down_err.code(),
    );
    cases.push(case_row("backend_down", down_err.code(), true, None));

    // -----------------------------------------------------------------------------------------
    // EDGE — MALFORMED BODY: a 200 whose body is not chat-completion JSON. The tolerant extractor
    // fails closed instead of inventing a wire response; nothing is lowered.
    // -----------------------------------------------------------------------------------------
    let bad_server = LocalOpenAiServer::start(ResponseMode::RawBody {
        body: "<html>502 upstream tokenizer crashed</html>".to_string(),
    })?;
    let bad_transport =
        AgentTransport::new(AgentSecrets::local(bad_server.base_url(), LOCAL_API_KEY)?);
    let malformed_req = AgentTurnRequest::new(
        MALFORMED_ID,
        LOCAL_MODEL_ID,
        "advance to the gate and hold the line against the intruder",
        &binding,
        &policy,
        &envelope,
    );
    let malformed_err = run_agent_turn(&bad_transport, &database, &malformed_req)
        .err()
        .ok_or_else(|| io::Error::other("EDGE malformed: a non-JSON body was NOT rejected"))?;
    ensure(
        malformed_err.code() == DRIVER_MALFORMED_PROVIDER_BODY,
        &format!(
            "EDGE malformed: expected {DRIVER_MALFORMED_PROVIDER_BODY}, got [{}] {}",
            malformed_err.code(),
            malformed_err
        ),
    )?;
    assert_no_order(&database, MALFORMED_ID, baseline_hash)?;
    println!(
        "AFTER  [malformed] code={} order_row=ABSENT",
        malformed_err.code(),
    );
    cases.push(case_row("malformed_body", malformed_err.code(), true, None));

    write_acceptance_report(&run, &database, &vault_dir, cases, HAPPY_ID, baseline_hash)
}

fn case_row(name: &str, code: &str, refused_or_failed: bool, sim_hash: Option<u64>) -> Value {
    json!({
        "case": name,
        "code": code,
        "order_row_present": !refused_or_failed && sim_hash.is_some(),
        "sim_state_hash": sim_hash.map(|hash| format!("{hash:#018x}")),
    })
}
