# Synapse Log And Tool Surface Audit

Created: 2026-06-30

## Executive Summary

I fully read `C:\code\GameEditor\docs2\SYNAPSE_COMPLETE_TOOL_INTELLIGENCE.md` and audited the live Synapse daemon, persisted RocksDB storage, daemon lifecycle files, local log folders, and source paths that define where activity is recorded.

Current state from the live daemon:

- Visible MCP tools: 152
- Implementation tools: 209
- Current tool surface hash: `1dc99b9af725a46364c855867c4911ace65e4bccf044f41a52170960e7f5dab5`
- Daemon PID during audit: `63632`
- Daemon bind: `127.0.0.1:7700`
- Daemon database: `C:\Users\hotra\AppData\Local\synapse\db-daemon`
- Main lifecycle event file: `C:\Users\hotra\AppData\Local\synapse\db-daemon\daemon-tool-events.jsonl`

The important finding is that Synapse already has a good internal capability model, but the exposed MCP surface is too wide. Most real usage clusters around a much smaller set of workflows:

- Health/session/profile/status inspection
- Targeted perception and action
- Browser automation
- Durable shell execution
- Agent coordination
- Workspace key/value exchange
- Timeline and storage inspection
- Approval/escalation handling

The right optimization is not to delete internal capability first. The right optimization is to hide internal/specialized tools behind a smaller set of fail-closed facade tools and stricter profiles. This preserves function, reduces model confusion, and makes error logging more coherent.

Recommended target: reduce the default visible tool surface from 152 tools to about 20-30 facade tools, while keeping the 209 implementation routes internal or profile-gated.

## Evidence Sources

### Documents Read

- `C:\code\GameEditor\docs2\SYNAPSE_COMPLETE_TOOL_INTELLIGENCE.md`
- `C:\code\Synapse\AGENTS.md`
- `C:\Users\hotra\Downloads\AICodingAgentSuperPrompt.md`
- `C:\code\Synapse\docs\compressionprompt.md`
- `C:\code\Synapse\docs\tool-surface-audit-1348.md`

### Live MCP Evidence

The audit used the real running `synapse-mcp` daemon through the wired MCP client, not a helper-only substitute.

Live daemon state:

- `health`: ok
- PID: `63632`
- Build: `dev`
- Version: `0.1.0`
- HTTP bind: `127.0.0.1:7700`
- Database: `C:\Users\hotra\AppData\Local\synapse\db-daemon`
- Visible tool count: 152
- Tool profile: `normal_agent`
- Profile source of truth: `CF_SESSIONS mcp/tool-profile/v1/<session_id>`

### Local Filesystem Evidence

Important paths found during the audit:

- `C:\Users\hotra\AppData\Local\synapse\db-daemon\daemon-run-current.json`
- `C:\Users\hotra\AppData\Local\synapse\db-daemon\daemon-tool-last.json`
- `C:\Users\hotra\AppData\Local\synapse\db-daemon\daemon-tool-events.jsonl`
- `C:\Users\hotra\AppData\Local\synapse\db-daemon\daemon-exit.jsonl`
- `C:\Users\hotra\AppData\Local\synapse\logs`
- `C:\Users\hotra\AppData\Local\synapse\shell-jobs`
- `C:\Users\hotra\AppData\Local\synapse\shell-sessions`
- `C:\Users\hotra\AppData\Local\synapse\agent-spawns`

Filesystem aggregate:

- `shell-jobs`: 676 directories, 2,736 files, about 6.3 MB
- `shell-sessions`: 478 directories, 17 files, about 1.8 MB
- `agent-spawns`: 607 directories, 5,799 files, about 235.8 MB

## Where Synapse Stores Activity

### 1. Daemon Lifecycle JSONL

Source code:

- `crates/synapse-mcp/src/daemon_lifecycle.rs`

Physical files:

- `daemon-run-current.json`
- `daemon-tool-last.json`
- `daemon-tool-events.jsonl`
- `daemon-exit.jsonl`

What it records:

- Tool call start events
- Tool call finish events
- Tool status: `started`, `ok`, `error`, `panic`, `skipped`, etc.
- MCP session id
- Foreground process/window context
- Active target context
- Duration
- Error payloads
- Panic payloads
- Previous unclean daemon runs

This is the best global source of truth for "what MCP tools were actually called."

Audit aggregate from `daemon-tool-events.jsonl`:

- Total events: 64,545
- Bad JSONL lines: 0
- First event seen: 2026-06-07 21:36:28 local
- Last event seen during audit: 2026-06-30 00:12:28 local
- Distinct daemon runs: 596
- Distinct sessions: 1,776

Status distribution:

| Status | Count |
| --- | ---: |
| started | 31,907 |
| ok | 29,392 |
| error | 2,501 |
| already_current | 700 |
| skipped_human_moved | 39 |
| skipped | 6 |

### 2. RocksDB Column Families

Source code:

- `crates/synapse-storage/src/cf.rs`

Column families:

| Column family | Purpose |
| --- | --- |
| `CF_ACTION_LOG` | Emitted action/tool audit log |
| `CF_AGENT_EVENTS` | Durable agent lifecycle and telemetry events |
| `CF_AGENT_TRANSCRIPTS` | Normalized spawned-agent transcripts |
| `CF_EPISODES` | Derived episodes from timeline |
| `CF_EVENTS` | Replay event log |
| `CF_KV` | Generic bounded key/value state |
| `CF_MODEL_CACHE` | Downloaded ONNX model cache |
| `CF_OBSERVATIONS` | Observation snapshots |
| `CF_OCR_CACHE` | OCR memoization |
| `CF_PROCESS_HISTORY` | Process start/exit history |
| `CF_PROFILES` | Cached profile loads |
| `CF_REFLEX_AUDIT` | Reflex audit trail |
| `CF_ROUTINES` | Derived routines |
| `CF_ROUTINE_STATE` | Operator-owned routine lifecycle state |
| `CF_SESSIONS` | MCP session continuity and profile state |
| `CF_TELEMETRY` | Local metric ring buffer |
| `CF_TIMELINE` | Operator activity timeline |

Live storage counts from `storage_inspect`:

| Column family | Rows |
| --- | ---: |
| `CF_AGENT_TRANSCRIPTS` | 366,868 |
| `CF_TIMELINE` | 118,158 |
| `CF_AGENT_EVENTS` | 47,029 |
| `CF_ACTION_LOG` | 24,829 |
| `CF_KV` | 14,306 |
| `CF_EPISODES` | 3,638 |
| `CF_EVENTS` | 2,282 |
| `CF_SESSIONS` | 1,716 |
| `CF_PROCESS_HISTORY` | 958 |
| `CF_REFLEX_AUDIT` | 623 |
| `CF_OBSERVATIONS` | 299 |
| `CF_OCR_CACHE` | 201 |
| `CF_ROUTINE_STATE` | 179 |
| `CF_PROFILES` | 2 |
| `CF_ROUTINES` | 0 |

Largest stores by estimated size:

| Column family | Estimated bytes |
| --- | ---: |
| `CF_AGENT_TRANSCRIPTS` | 350,480,578 |
| `CF_ACTION_LOG` | 127,138,933 |
| `CF_TIMELINE` | 53,225,475 |
| `CF_AGENT_EVENTS` | 22,277,313 |
| `CF_KV` | 11,934,460 |
| `CF_PROCESS_HISTORY` | 10,107,396 |

### 3. Always-On Timeline Recorder

Source code:

- `crates/synapse-mcp/src/m3/activity_recorder.rs`

What it records:

- Foreground application changes
- Foreground window title changes
- Idle/active transitions
- Browser navigation events
- Interaction summaries
- Session start/end
- Some file and clipboard activity when enabled

Important design detail: WinEvents are triggers, not truth. The recorder re-reads `GetForegroundWindow` as the source of truth before writing rows. This matches the user's Full State Verification doctrine: the event is not accepted as reality until the physical state is read.

Recent complete `timeline_stats` window:

- Rows scanned: 18,174
- Range included rows from 2026-06-28 through 2026-06-30
- Recorder paused: false
- Clipboard feed enabled: true
- File activity feed enabled: true

Recent rows by kind:

| Timeline kind | Rows |
| --- | ---: |
| `title_change` | 11,052 |
| `interaction_summary` | 4,122 |
| `focus_change` | 1,838 |
| `browser_nav` | 949 |
| `idle_start` | 95 |
| `idle_end` | 83 |
| `session_start` | 30 |
| `session_end` | 5 |

### 4. Durable Shell Logs

Source code:

- `crates/synapse-mcp/src/m4.rs`

Physical paths:

- `%LOCALAPPDATA%\Synapse\shell-jobs`
- `%LOCALAPPDATA%\Synapse\shell-sessions`

What it records:

- Durable shell job directories
- Shell session directories
- Command status/stdout/stderr artifacts
- Start/status/cancel state for shell jobs

This is the source of truth for long-running `act_run_shell*` behavior.

### 5. Agent Spawns

Physical path:

- `C:\Users\hotra\AppData\Local\synapse\agent-spawns`

RocksDB source of truth:

- `CF_AGENT_EVENTS`
- `CF_AGENT_TRANSCRIPTS`

What it records:

- Spawn lifecycle
- Turn start/finish
- Tool call start/finish
- Message send/receive
- Token usage
- Model/tool errors
- Exit/killed/interrupted states

Live `agent_stats` summary:

- Agent events total: 47,029
- Agents total: 2,597
- Tool calls started: 22,378
- Tool calls finished: 3,790
- State changes: 12,147
- Error rate: 0.107
- Total token count observed in events: 5,709,653

Important issue: `agent_cost` failed closed with `AGENT_COST_SCAN_BUDGET_EXHAUSTED after 200000 CF_AGENT_TRANSCRIPTS rows`. This is the right failure mode because a truncated cost rollup would under-report. The code already documents the root issue: `CF_AGENT_TRANSCRIPTS` is spawn-keyed, not time-keyed, so a `since_ns` filter cannot prune the scan unless the caller first scopes by active spawn ids or uses a separate indexed cost source of truth.

## What Is Actually Getting Used

The logs show the system is not evenly using 152 tools. Usage concentrates around a smaller operational core.

### Top Successful Tool Calls

| Tool | Successful calls | Meaning |
| --- | ---: | --- |
| `health` | 2,055 | Daemon readiness checks |
| `agent_inbox` | 1,912 | Agent mailbox polling |
| `session_list` | 1,768 | Session discovery |
| `act_run_shell` | 1,589 | Shell command execution |
| `target_act` | 1,334 | Main action router |
| `window_list` | 1,114 | Window discovery |
| `observe` | 1,000 | Perception snapshot |
| `capture_screenshot` | 924 | Visual proof/screenshot |
| `storage_inspect` | 801 | Storage audit/readback |
| `approval_list` | 721 | Approval queue reads |
| `set_target` | 705 | Target selection |
| `find` | 664 | UI/text/object locating |
| `target_claim_status` | 615 | Target ownership readback |
| `cdp_open_tab` | 573 | Browser tab creation |
| `browser_locate` | 553 | Browser DOM locating |
| `act_run_shell_status` | 545 | Shell status readback |
| `browser_batch` | 485 | Browser multi-step automation |
| `local_model_list` | 473 | Model registry reads |
| `tool_profile_status` | 420 | Tool profile readback |
| `get_target` | 406 | Target readback |
| `browser_tabs` | 386 | Browser tab management |
| `control_lease_status` | 386 | Foreground/control ownership readback |
| `agent_query` | 386 | Agent queries |
| `cdp_target_info` | 385 | Browser target metadata |
| `target_claim` | 369 | Target ownership claim |
| `browser_inspect` | 358 | Browser DOM inspection |
| `act_spawn_agent` | 358 | Agent spawn |
| `act_launch` | 326 | Process launch |
| `workspace_put` | 314 | Workspace state write |
| `control_lease_acquire` | 312 | Control lease acquire |

### High-Use Tool Families

#### Core daemon/session/admin

Frequently used:

- `health`
- `session_list`
- `session_status`
- `session_end`
- `tool_profile_status`
- `tool_profile_set`
- `storage_inspect`

How used:

- Daemon readiness
- MCP session continuity
- Tool profile visibility
- Storage readback

Recommendation:

- Keep `health`.
- Keep profile readback available.
- Condense session CRUD into one `session` tool.
- Hide `storage_gc_once` and write/probe storage tools from default profile.

#### Perception and target control

Frequently used:

- `observe`
- `find`
- `read_text`
- `capture_screenshot`
- `window_list`
- `set_target`
- `get_target`
- `clear_target`
- `target_claim`
- `target_claim_status`
- `target_release`
- `target_act`

How used:

- Locate windows/UI state.
- Set or claim the intended action target.
- Act through a target instead of raw foreground input.
- Verify state with screenshots/text/window reads.

Recommendation:

- Keep `observe` or fold `find/read_text/capture_screenshot` into an `observe` mode field.
- Replace the separate target CRUD surface with one `target` facade.
- Keep `target_act` as the internal action router, but expose it as `act`.

#### Browser automation

Frequently used:

- `browser_locate`
- `browser_batch`
- `browser_tabs`
- `browser_inspect`
- `browser_set_value`
- `browser_content`
- `browser_screenshot`
- `browser_downloads`
- `browser_aria_snapshot`
- `browser_wait_for`
- CDP wrappers: `cdp_open_tab`, `cdp_navigate_tab`, `cdp_target_info`, `cdp_close_tab`, `cdp_activate_tab`, `cdp_bridge_reload`

How used:

- Tab creation/navigation/activation/close
- DOM locate/inspect/content reads
- Form/value changes
- Screenshots and downloads
- Wait/assert style synchronization
- Bridge reload/debug maintenance

Recommendation:

- Collapse most visible browser tools into one `browser` facade:
  - `op: tabs`
  - `op: navigate`
  - `op: locate`
  - `op: inspect`
  - `op: content`
  - `op: set_value`
  - `op: fill_form`
  - `op: wait_for`
  - `op: assert`
  - `op: screenshot`
  - `op: storage`
  - `op: downloads`
  - `op: batch`
- Hide CDP wrappers behind `browser`.
- Keep `cdp_bridge_reload` as maintenance/debug only.
- Keep raw debugger/evaluate/network/file-upload/pdf/route APIs behind an explicit `browser_debugger` or advanced profile.

#### Shell/process

Frequently used:

- `act_run_shell`
- `act_run_shell_start`
- `act_run_shell_status`
- `act_run_shell_cancel`
- `act_launch`

How used:

- Inline shell commands
- Durable/background shell jobs
- Process launches
- Status/cancel readback

Recommendation:

- Collapse into one `shell` facade:
  - `op: run`
  - `op: start`
  - `op: status`
  - `op: cancel`
- Keep `act_launch` either under `shell op: launch` or `process op: launch`.
- Preserve current fail-closed behavior when `%LOCALAPPDATA%` or durable job paths are missing.

#### Agents and tasks

Frequently used:

- `act_spawn_agent`
- `agent_query`
- `agent_wait`
- `agent_send`
- `agent_kill`
- `agent_inbox`
- `agent_stats`
- `agent_template_list`
- `task_create`
- `task_list`

How used:

- Spawn agents.
- Query/steer agents.
- Poll inbox.
- Wait for completion.
- Track fleet state.
- Track task state.

Recommendation:

- Collapse into one `agent` facade:
  - `op: spawn`
  - `op: query`
  - `op: send`
  - `op: inbox`
  - `op: wait`
  - `op: kill`
  - `op: stats`
  - `op: templates`
- Collapse task CRUD into one `task` facade.
- Keep transcript/cost internals behind read-only analytics APIs, not default agent control.

#### Workspace

Frequently used:

- `workspace_put`
- `workspace_get`
- `workspace_list`
- `workspace_subscribe`

How used:

- Shared key/value state between agents.
- Coordination state.
- Readback/proof payload exchange.

Important anomaly:

- `workspace_get` has the highest error count in the daemon tool-event file: 491 errors.

Interpretation:

- This probably means agents frequently read absent keys.
- That might be acceptable fail-closed behavior, but the model-facing API is causing noise.

Recommendation:

- Collapse workspace APIs into one `workspace` facade with `op: get/put/list/subscribe/delete`.
- Add an explicit `exists` or `get_optional` operation only if it still fails closed with clear `found:false` semantics and does not mask storage failures.
- Keep missing-key and storage-error as different error codes.

#### Approvals and escalations

Frequently used:

- `approval_list`
- `approval_gate`
- `approval_decide`
- `escalation_list`

How used:

- Human approval queues.
- Gate decision records.
- Escalation tracking.

Recommendation:

- Collapse into one `approval` facade and one `escalation` facade.
- Do not remove approval logging.
- Do not make approval failures look like success.

#### Timeline/episodes/routines

Frequently used:

- `timeline_search`
- `timeline_stats`
- Some episode/routine/profile tools are present but lower-use.

How used:

- Audit activity.
- Search historical timeline.
- Derive episodes/routines.
- Mine/refine automation suggestions.

Recommendation:

- Default profile should keep a single `timeline` read/search/stats facade.
- Move `timeline_pause`, `timeline_resume`, `timeline_exclusions`, `timeline_redact`, and `timeline_purge` to a privacy/maintenance profile.
- Hide scheduler tick tools such as `intent_detect_tick`, `suggestion_tick`, and `armed_routine_tick` from normal agents.

## Error Hotspots

Top tools by recorded error/panic events:

| Tool | Error count | Recommendation |
| --- | ---: | --- |
| `workspace_get` | 491 | Distinguish expected missing-key reads from storage failures. Consider `workspace op: exists` or typed `found:false` read. |
| `set_target` | 113 | Improve target validation diagnostics in facade. |
| `target_act` | 113 | Keep fail-closed, but ensure postcondition errors name the failed action and target. |
| `act_type` | 110 | Already hidden in normal profile; keep raw input out of default. |
| `act_press` | 99 | Already hidden in normal profile; keep raw input out of default. |
| `cdp_open_tab` | 98 | Fold into `browser op: tabs/open` with bridge-specific errors. |
| `act_launch` | 87 | Keep path/env/process failures explicit. |
| `act_spawn_agent` | 84 | Agent spawn failures need exact command/config/log path in errors. |
| `capture_screenshot` | 74 | Expose under `observe`/`screenshot` with target details. |
| `read_text` | 73 | Keep OCR/text read failures explicit. |

The current profile is already hiding many raw tools:

- `act_click`
- `act_type`
- `act_press`
- `act_scroll`
- `act_focus_window`
- `act_clipboard`
- `act_set_value`
- `act_set_field_text`
- `release_all`
- `hidden_desktop_pip_frame`

That is directionally correct. The next step is to apply the same hiding/condensation strategy to browser, session, storage, workflow, and analytics tools.

## What Can Be Removed From The Default Visible Surface

This section means "remove from the default MCP profile," not necessarily delete implementation code.

### Remove Or Hide Immediately

| Tool/group | Reason |
| --- | --- |
| `storage_put_probe_rows` | Diagnostic mutator. It should not be visible to normal agents. |
| `storage_gc_once` | Maintenance operation. Keep behind maintenance profile. |
| `intent_detect_tick` | Scheduler/internal tick. |
| `suggestion_tick` | Scheduler/internal tick. |
| `armed_routine_tick` | Scheduler/internal tick. |
| `demo_record_start` / `demo_record_stop` | Demo/recording controls, not default task tools. |
| `audit_intelligence_query` | Analysis/debug surface; expose through a narrower audit facade if needed. |
| `profile_authoring_*` | Authoring tools should be advanced/profile-maintenance only. |
| `routine_mine` / low-level routine mutation tools | Keep behind learning/routine profile, not normal agent profile. |
| `local_model_register` / `local_model_update` / `local_model_remove` | Model registry mutation should be maintenance only. |
| Raw `cdp_*` tools | Browser implementation seam. Fold into `browser`. |
| Raw/browser debugger tools | Keep behind explicit `browser_debugger` profile. |

### Do Not Delete Yet, But Hide Behind Profiles

| Tool/group | Why |
| --- | --- |
| Timeline pause/redact/purge/exclusions | Important privacy/admin function, dangerous as normal action surface. |
| Verification bind/query/close tools | Useful for doctrine, but should be a `verification` facade. |
| Approval/escalation internals | Keep function, reduce visible count. |
| Agent transcript/cost internals | Analytics should be read-only facade until indexed. |
| Local model probe/register/update/remove | Keep probe/list in normal; hide mutation. |

## Condense Multiple Tools Into Facades

### Recommended Default Facade Surface

Target default tool set:

| Facade tool | Internal capabilities |
| --- | --- |
| `health` | Daemon health, build, DB, tool surface hash |
| `profile` | Tool profile status/set for current session |
| `observe` | Screen/window perception, screenshots, OCR/text, find |
| `target` | list/get/set/clear/claim/status/release/adopt |
| `act` | Targeted actions through `target_act`; explicit foreground break-glass only by parameter/profile |
| `browser` | tabs, navigate, locate, inspect, set value, fill form, wait, assert, content, screenshot, storage, downloads, batch |
| `shell` | run/start/status/cancel/launch |
| `process` | process history and launch state, if not folded into `shell` |
| `workspace` | put/get/list/subscribe/delete/exists |
| `agent` | spawn/query/send/inbox/wait/kill/stats/templates |
| `task` | create/list/get/update/close |
| `approval` | list/gate/decide |
| `escalation` | list/create/update/resolve |
| `timeline` | search/stats/get; privacy mutations only when profiled |
| `storage` | inspect/read-only report; maintenance ops profiled |
| `verification` | bind/query/close evidence records |
| `model` | list/probe/status; mutation profiled |
| `hygiene` | report/flags/cleanup plan, not broad destructive action |
| `reality` | baseline/delta/audit |
| `subscribe` | event stream subscription |

This yields roughly 20 visible tools and preserves the important capabilities. It also makes model prompting easier: the model chooses a domain tool, then an operation, rather than choosing from dozens of near-duplicates.

### Specific Consolidations

| Current tools | Proposed tool |
| --- | --- |
| `get_target`, `set_target`, `clear_target`, `window_list`, `target_claim`, `target_claim_status`, `target_claim_adopt`, `target_release` | `target` |
| `target_act`, `act_foreground`, raw hidden action tools | `act` |
| `act_run_shell`, `act_run_shell_start`, `act_run_shell_status`, `act_run_shell_cancel`, `act_launch` | `shell` |
| `browser_tabs`, `browser_locate`, `browser_inspect`, `browser_content`, `browser_set_value`, `browser_fill_form`, `browser_wait_for`, `browser_assert`, `browser_screenshot`, `browser_downloads`, `browser_storage`, `browser_cookies`, `browser_batch` | `browser` |
| `cdp_open_tab`, `cdp_navigate_tab`, `cdp_activate_tab`, `cdp_target_info`, `cdp_close_tab` | `browser op: tabs/navigate` |
| `workspace_put`, `workspace_get`, `workspace_list`, `workspace_subscribe` | `workspace` |
| `agent_inbox`, `agent_query`, `agent_wait`, `agent_send`, `agent_kill`, `act_spawn_agent`, `agent_stats`, `agent_template_list` | `agent` |
| `task_create`, `task_list`, task CRUD tools | `task` |
| `approval_list`, `approval_gate`, `approval_decide` | `approval` |
| `escalation_list`, escalation config/update tools | `escalation` |
| `local_model_list`, `local_model_probe`, model registry tools | `model` |
| `timeline_get`, `timeline_search`, `timeline_stats` | `timeline` |
| `hygiene_flags`, `hygiene_report` | `hygiene` |
| `reality_baseline`, `observe_delta`, `reality_audit` | `reality` |

## Suggested Tool Profiles

### `normal_agent`

Expose only the facade tools. This is the profile most agents should see.

Goal:

- 20-30 tools
- No raw input tools
- No scheduler ticks
- No storage mutators
- No CDP implementation seams
- No browser debugger/evaluate/network/route by default

### `browser_debugger`

Expose advanced browser/CDP operations only when explicitly requested.

Includes:

- evaluate
- network
- HAR
- route/overrides
- PDF
- file upload
- dialog handling
- init/script/style injection

### `maintenance`

Expose storage, GC, profile authoring, model registry mutation, timeline purge/redact, setup repair, and daemon maintenance.

### `privacy_admin`

Expose timeline pause/resume/exclusions/redaction/purge.

### `developer_full`

Expose full implementation tools for maintainers, not normal coding agents.

## Functionality That Should Not Be Lost

Do not remove these capabilities:

- Real target-scoped action through `target_act`
- Full browser automation
- Full shell jobs with status/cancel/readback
- Agent spawn/query/wait/kill/stats
- RocksDB storage inspection
- Timeline search/stats
- Approval gates
- Reality baseline/delta/audit
- Tool profile status/readback
- Structured error logging

Instead, move them behind fewer visible tools with explicit operation enums and fail-closed validation.

## Functionality That Can Increase With Fewer Tools

Fewer tools can improve capability if the new facade tools enforce better contracts:

- Every facade response should include the source of truth that was read or written.
- Every mutating operation should include a separate readback field when possible.
- Every error should include an error code, operation, target id, source-of-truth path/key, and remediation hint.
- Operation enums should reject unknown values instead of falling back.
- Browser operations should reject stale bridge/session/tab state with a clear code.
- Shell operations should always name the durable job path.
- Workspace operations should distinguish absent keys from storage failures.
- Agent analytics should not scan until budget exhaustion for normal dashboard views; use indexed or spawn-scoped read paths.

## Specific Findings

### Finding 1: Default Surface Is Still Too Large

`normal_agent` exposes 152 tools while the implementation surface has 209 tools. Some dangerous raw tools are hidden, which is good, but normal agents still see too many implementation seams.

Action:

- Make `normal_agent` facade-only.
- Move specialized tools into explicit profiles.

### Finding 2: Browser Surface Is The Biggest Condensation Opportunity

The browser system is important and actively used, but the visible shape is too fragmented. Browser operations account for a large part of the audit log through both `browser_*` and `cdp_*` tools.

Action:

- Collapse browser and CDP wrappers into `browser`.
- Keep `browser_debugger` as the opt-in advanced escape hatch.

### Finding 3: Shell And Process Tools Should Be One Surface

`act_run_shell`, durable shell jobs, status, cancel, and process launch are one workflow.

Action:

- Collapse into `shell`.
- Preserve durable job path logging and fail-closed environment/path errors.

### Finding 4: Workspace Missing-Key Reads Are Noisy

`workspace_get` is the top error-producing tool.

Action:

- Keep fail-closed storage errors.
- Add clearer semantics for absent user keys through `workspace op: exists` or `workspace op: get` with a typed absent-key response.
- Do not convert storage failures into empty success.

### Finding 5: `agent_cost` Fails Closed Correctly But Is Not Operationally Useful At Full Scope

The full `agent_cost` rollup hits `AGENT_COST_SCAN_BUDGET_EXHAUSTED` because it scans `CF_AGENT_TRANSCRIPTS`, which has 366,868 rows and is keyed by spawn id rather than time.

Action:

- Keep the current failure for unbounded full rollups.
- Add or finish an indexed cost source of truth, or require spawn-scoped/window-active spawn rollups for normal dashboard calls.
- If this is already tracked by issue #1328, reopen or file a follow-up if the dashboard still calls the unbounded path.

### Finding 6: Logs Capture Broad Computer Activity

The system does keep records of activity across the computer:

- Foreground app/window changes
- Browser navigation events
- MCP tool calls
- Shell commands and outputs
- Agent transcripts
- Process launches
- Target/action state
- Approval/escalation state

The audit intentionally avoided dumping raw titles, URLs, command outputs, or transcript text into this document. The aggregate evidence is enough to decide simplification without exposing sensitive log contents.

## Recommended Migration Plan

### Phase 1: Profile-Only Reduction

No implementation deletion.

1. Add facade tools or mark existing facades as preferred.
2. Update `normal_agent` to expose only facades.
3. Move raw and specialized tools to advanced profiles.
4. Keep `tool_profile_status` as the readback source of truth.
5. Verify with real MCP `tools/list` through the production client.

Expected result:

- Visible normal-agent tools drop from 152 to about 20-30.
- Existing functionality remains available through advanced profiles.

### Phase 2: Tool Description And Schema Tightening

1. Use operation enums, not free-form operation strings.
2. Keep schemas strict and client-validating.
3. Put common readback fields in facade responses.
4. Add operation-specific error codes.
5. Ensure no facade falls back to fake success.

Expected result:

- Less model ambiguity.
- Better error logs.
- Fewer invalid tool calls.

### Phase 3: Internal Cleanup

Only after profile reduction proves stable:

1. Delete obsolete tools that have no profile and no internal caller.
2. Merge duplicate implementations.
3. Remove historical aliases after a deprecation window.
4. Keep migration notes in GitHub issues.

Expected result:

- Smaller implementation surface.
- Less code maintenance.
- Same or better operator capability.

## Recommended Default Tool List

If the system wants maximum model effectiveness, start here:

1. `health`
2. `profile`
3. `observe`
4. `target`
5. `act`
6. `browser`
7. `shell`
8. `workspace`
9. `agent`
10. `task`
11. `approval`
12. `escalation`
13. `timeline`
14. `storage`
15. `verification`
16. `model`
17. `hygiene`
18. `reality`
19. `subscribe`
20. `session`

Optional if still needed as separate tools:

- `screenshot` if splitting visual capture out of `observe` improves usage.
- `process` if process launch/history should not live under `shell`.
- `browser_debugger` only for explicit advanced sessions.

## Bottom Line

Synapse is logging a lot of real activity, and that logging is useful. The problem is not that the system lacks capability; the problem is that too much internal capability is visible as separate MCP tools.

The strongest simplification is:

- Keep the internal implementation.
- Hide low-level tools from `normal_agent`.
- Expose about 20 facade tools.
- Preserve strict schemas and fail-closed errors.
- Require each facade to name the physical source of truth it used.

That gives the model fewer decisions, better contracts, and stronger verification without losing the computer-control functionality Synapse was built to provide.
