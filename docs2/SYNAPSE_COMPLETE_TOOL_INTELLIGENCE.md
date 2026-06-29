# Synapse — Complete Tool Intelligence

> **Deep-dive reference for `ChrisRoyse/Synapse`** — the local, Windows-native MCP
> server that gives an AI agent a real *body* on your PC: structured perception,
> precise action, sub-millisecond reflexes, durable memory, and multi-agent
> orchestration.
>
> **Source repo:** https://github.com/ChrisRoyse/Synapse
> **Documented build:** live installed daemon `synapse-mcp.exe` **v0.1.0**,
> **152 MCP tools** (verified via the `health` tool on this machine).
> **Authored:** 2026-06-29.

---

## 0. How this document was produced (and a ground-truth warning)

This document is **not** a paraphrase of the public README. It is built from the
**actual JSON Schemas of every tool the live daemon exposes**, read directly off
the running server, cross-checked against the repository's README and design docs.

> ⚠️ **The public README is stale relative to the shipping binary.** The README
> advertises **"80 live MCP tools"** with names like `act_click`, `act_type`,
> `act_press`, `act_pad`, `reflex_register`, and an `everquest_*` game pack. The
> **live v0.1.0 daemon exposes 152 tools** and **none of those names exist** on it.
> The repository self-describes as evolving "every 15–30 minutes," so the README's
> tool table lags the binary badly. **Where this document and the README disagree,
> this document (read from the live tool surface) is correct.**

Notable surface changes between the README's model and the live binary:

| README (80-tool model) | Live v0.1.0 (152-tool model) |
|---|---|
| `act_click` / `act_type` / `act_press` / `act_stroke` / `act_scroll` / `act_pad` | Collapsed into one capability-routing verb tool **`target_act`** (`verb=click\|type\|navigate\|set_field\|…`), plus **`act_foreground`** for audited foreground escalation |
| `reflex_register` / `reflex_list` / `reflex_history` / `reflex_cancel` | Not present on this build (reflex runtime still reported by `health`, but no reflex MCP tools are exposed) |
| `everquest_*` game pack | Not present on this build |
| `audio_tail` / `audio_transcribe` | Not present (audio subsystem present but disabled: "start with `--enable-audio`") |
| — | Large new families: **multi-agent** (`agent_*`, 21 tools), **durable tasks** (`task_*`), **timeline** (`timeline_*`), **verification** (`verification_*`), **routines/intent/suggestions**, **local model registry**, **approvals/escalations**, **hygiene**, **Chrome bridge** (`browser_*`, 20 tools) |

---

## 1. What Synapse is

> **Your AI model is the brain. Synapse is the body.**

Large language models can reason but cannot natively *see* a screen, *move* a
mouse, *press* a key, or *react* in time. Synapse is a fast, local **Rust** daemon
that speaks the **Model Context Protocol (MCP)** and plugs into **Claude Code,
Codex, and Claude Desktop**, giving the connected model a low-latency, stateful
interface to a Windows machine. Crucially, **a whole team of agents can share one
PC** through a single Synapse daemon, each in its own isolated session, while the
human keeps their mouse.

Everything runs **on the machine** — no cloud screen-scraper, no remote agent, no
data leaving the PC. It is Windows-native to the metal.

### Technology stack (from README + live `health`)

| Layer | Technology |
|---|---|
| Language / runtime | **Rust** (edition 2024), `tokio` |
| Protocol | **MCP** via `rmcp` — stdio **and** streamable HTTP/SSE; one shared daemon, per-session state. Live bind: `127.0.0.1:7700` |
| Perception | Windows **UI Automation**, **Windows Graphics Capture / DXGI** duplication, **WinRT OCR** (+ optional CRNN OCR backend) |
| Browser | **Chrome DevTools Protocol** — DOM/AX-tree perception, background tabs, page input; bundled MV3 extension bridge for normal Chrome profiles |
| Action | Win32 **`SendInput`** (`enigo`), UIA control patterns, CDP input, ViGEmBus virtual controllers |
| Audio | WASAPI loopback + Whisper-tiny STT (disabled unless `--enable-audio`) |
| Storage | **RocksDB** — many column families (LZ4 + ZSTD), durable audit trail |
| Models | ONNX Runtime (`ort`) for optional detection; pluggable local-model registry |

### Live subsystems (read from `health` on this machine)

`action` (input emitter, shell-job runner), `audio` (disabled), `chrome_bridge`
(MV3 extension `leoocgnkjnplbfdbklajepahofecgfbk`, build
`synapse-chrome-bridge-2026-06-28-html5realdrag-v5`), `daemon_lifecycle`,
`http` (`127.0.0.1:7700`), `perception` (mode `hybrid`), `profiles`
(**29 bundled profiles**), `reflex` (1 ms tick scheduler, present but no MCP
surface on this build), and `storage` (RocksDB at
`%LOCALAPPDATA%\synapse\db-daemon`).

Observed RocksDB column families on this machine include: `CF_ACTION_LOG`,
`CF_AGENT_EVENTS`, `CF_AGENT_TRANSCRIPTS`, `CF_EPISODES`, `CF_EVENTS`, `CF_KV`,
`CF_MODEL_CACHE`, `CF_OBSERVATIONS`, `CF_OCR_CACHE`, `CF_PROCESS_HISTORY`,
`CF_PROFILES`, `CF_REFLEX_AUDIT`, `CF_ROUTINES`, `CF_ROUTINE_STATE`,
`CF_SESSIONS`, `CF_TELEMETRY`, `CF_TIMELINE`.

---

## 2. The mental model: perceive → decide → act → verify

Synapse is designed around a tight closed loop:

1. **Perceive** — get the screen as **clean, low-token structured data**, not a
   giant screenshot: the focused window, the full UI Automation element tree
   (every button/field/menu with its on-screen box), detected entities, HUD, and
   optionally clipboard/filesystem/event slots. OCR fills gaps where the
   accessibility API can't reach (games, canvases, custom UIs).
2. **Track change cheaply** — take a **reality baseline**, then stream only
   **field-level deltas** since a cursor instead of re-sending the whole screen.
3. **Decide** — the model stays the planner.
4. **Act** — emit real input through the correct *tier* (see §2.1), preferring
   background-capable routes so the human's foreground is never stolen.
5. **Verify (Full-State Verification)** — read the result back from an
   **independent source of truth** (UIA state, CDP DOM, OCR pixels, file bytes,
   the verification inbox) before declaring success. *A return value is not proof.*

### 2.1 Action tiers (least-invasive first)

Synapse deliberately routes every action to the **least-invasive tier that still
achieves correct semantics**, and **never silently falls back to stealing the
human OS foreground**:

| Tier | Mechanism | Needs input lease? | Steals human focus? |
|---|---|---|---|
| **Browser DOM (CDP / Chrome bridge)** | Chrome DevTools Protocol against a bound tab | No | No |
| **UIA control patterns** | UI Automation invoke/value/selection patterns by element id | No | No |
| **PostMessage / target-scoped** | Window-scoped synthetic messages | No | No |
| **Logical/foreground-equivalent lane** | Target-scoped foreground-semantics without global activation | Sometimes | No |
| **Real OS foreground (`SendInput`)** | Win32 `SendInput` after activating the window | **Yes** (`control_lease_*`) | Yes — explicit, audited, via `act_foreground` |

The high-level router **`target_act`** picks the tier automatically; **`act_foreground`**
is the explicit, fully-audited "break glass" path for actions that genuinely
require the hardware foreground tier (e.g. Shift-selection, app accelerators).

### 2.2 Multi-agent coordination primitives

- **Sessions** — every MCP client connection is an isolated session with its own
  active target, clipboard, and state.
- **Targets** (`set_target` / `get_target` / `clear_target`) — bind a session to a
  specific **window HWND** or **CDP tab** so `observe`/`find`/`read_text`/
  `capture_screenshot` perceive *that* surface **without foregrounding it**. This
  is what lets many agents observe different windows concurrently.
- **Target claims** (`target_claim*`) — advisory ownership leases. A live claim
  makes other sessions' *mutating* actions against the same target fail closed
  with `TARGET_CO_OWNED`, while read-only `observe` stays allowed.
- **Input lease** (`control_lease_*`) — a single process-global lease that
  serializes *real foreground/cursor/keyboard/clipboard* actions across all
  agents. **Refuse-not-block:** if another session holds it, you get
  `ACTION_FOREGROUND_LEASE_BUSY` with the holder + retry hint, never a deadlock.
  **The human always wins** (operator panic hotkey, short safety-floor TTLs).

---

## 3. Perception

Tools that let an agent *see* and *hear* the machine. All perception is **passive
and non-interfering** by contract: enumerating/observing a window does **not**
activate, foreground, or attach a debugger to it.

### `observe`
Returns structured state of the session's active target window (set via
`set_target`) or the foreground window when no target is set, plus surrounding
context. The workhorse perception call.

**Parameters:**
- `include` (array of slots) — which slices to return. Slots: `focused`,
  `elements`, `entities`, `hud`, `audio`, `events`, `clipboard`, `fs`,
  `diagnostics`, plus the special `interactable` (only edits/buttons/links/form
  widgets, skips the structural depth cut and raises gather depth — the lean shape
  for form-filling). Omitting `include` returns everything incl. diagnostics.
- `depth` (int, null) — element-tree depth cap.
- `max_elements` (int, null) — cap on returned elements.
- `element_offset` (int, null) — paging offset into the element list.
- `subtree_root` (ElementId, null) — observe only a subtree.
- `since_event_seq` (int, null) — only events after this sequence.
- `window_hwnd` (int, null) — per-call window override (takes precedence over the
  session target; falls back to global foreground if both absent).

**Returns / source of truth:** focused-window info, the UIA element tree (each
element with role, name, automation_id, and on-screen bounds), detected entities,
HUD, and the diagnostic blocks. **Prompt-injection guard:** if perceived text
matches local injection heuristics, the response adds `perceived_text_notice` and
`suspected_injection` annotations (with `source_path`, `span`, `score`,
`heuristics`, `evidence`); clean responses omit them.

**How to apply:** primary "what's on screen" call; use `include:["interactable"]`
before filling a form; use `subtree_root` + paging on huge trees; pass
`window_hwnd` to peek at a specific background window in one shot.

**Notes:** diagnostics only emit when requested (or when `include` is omitted).
Pairs with `find` (targeted search) and the delta tools (cheap change tracking).

### `find`
Search visible accessibility nodes and detected entities by name/role/text —
targeted lookup instead of dumping the whole tree.

**Parameters:** `query` (free text), `name_substring`, `role`, `automation_id`,
`scope` (`elements` | `entities` | `both`), `in_window` (ElementId), `window_hwnd`
(int), `limit` (int). All optional.

**Returns / source of truth:** matching elements/entities (with bounds + ids).
Same prompt-injection annotation behavior as `observe`.

**How to apply:** locate the "Save" button by name; find an edit field by role;
resolve an element id to feed into `target_act`/`read_text`/`set_capture_target`.

**Notes:** cheaper and more legible than scanning a full `observe` dump.

### `read_text`
OCR text from a screen region, a visible element, or the whole target window.
Reads **pixels directly**, so it works where the accessibility API can't reach
(games, canvases, custom-drawn UIs).

**Parameters:**
- `region` (Rect {x,y,w,h}, null) — with a window target this is
  **window-client-relative**; with no target it's an **absolute screen** region.
- `element_id` (ElementId, null) — OCR a specific element.
- `window_hwnd` (int, null) — per-call window override (client-relative region).
- `backend` (`winrt` | `crnn` | `auto`, default `auto`) — OCR engine.
- `lang_hint` (string, null) — language hint.

**Returns / source of truth:** recognized text (cached in `CF_OCR_CACHE`). Same
injection-annotation behavior. With a window target and no region/element it OCRs
the whole window from a passive WGC BGRA frame at native size.

**How to apply:** read a game HUD number; read a custom toolbar label UIA can't
see; confirm rendered text after an action (a verification source of truth).

**Notes:** `PrintWindow` is disabled for normal targets (it would run the target
process's `WM_PRINT` handlers); session-owned hidden-desktop targets use an
explicit per-desktop worker `PrintWindow` path instead.

### `capture_screenshot`
Capture a PNG/JPEG of a tab, window, or screen region — with vision-model-aware
downscaling.

**Parameters:**
- `path` (string, **required**) — output file.
- `region` (Rect, null) — client-relative with a window target, else absolute.
- `window_hwnd` (int, null) — per-call window override (region becomes
  client-relative).
- `max_long_edge` (int, null) — downscale so the longest edge ≤ N px (e.g. 1568
  for the Claude 4.6 family, 2576 for Opus 4.7).
- `max_pixels` (int, null) — downscale so total pixels ≤ N (e.g. 1_150_000 /
  3_750_000). The more restrictive of the two wins; both are no-ops if the native
  capture already fits.
- `overwrite` (bool, default false).

**Returns / source of truth:** the written image plus `native_width`/
`native_height` and the applied `scale` (so a coordinate read off the written
image maps back to native pixels via `1.0/scale`).

**How to apply:** give a vision model a budget-fitted screenshot; **zoom** into a
dense UI region by passing a tight client-relative `region` and omitting the
pixel budget (full native resolution); capture a background window via
`window_hwnd` without foregrounding it.

**Notes:** with a raw-CDP target it uses `Page.captureScreenshot`; the **normal
authenticated Chrome bridge refuses `Page.captureScreenshot`** because Chrome's
debugger infobar shifts viewport/layout and breaks coordinate truth — use raw CDP
on a dedicated silent automation profile or passive window capture instead.

### `capture_gif`
Record the bound window as an animated GIF (parity with Claude's gif_creator).
Captures periodic passive per-window WGC frames over a duration and encodes a GIF.

**Parameters:** `path` (abs `.gif`, **required**), `duration_ms` (default 3000,
cap 60000), `interval_ms` (default 500, min 100; also the per-frame playback
delay), `max_long_edge` (default 800; 0 disables downscale), `window_hwnd` (default
= session target), `overwrite` (default false).

**Returns / source of truth:** the GIF plus `frames_captured` vs
`frames_requested` (frame drops are never silent; fails loud on zero frames or
encode failure).

**How to apply:** record a multi-step interaction for a human to review; capture a
short animation/transition; document a repro. WGC captures occluded/background
windows, so **no foreground is needed**.

**Notes:** single synchronous call (no recording state machine). Use
`capture_screenshot` for a single still.

### `set_capture_target`
Set the active **capture** target (what screenshot/GIF/pixel capture reads),
independent of the perception/action target.

**Parameters:** `target` (**required**) — one of `{kind:"primary"}`,
`{kind:"monitor", monitor_index}`, `{kind:"window", window_hwnd}`,
`{kind:"element_window", element_id}`. Plus capture tuning: `cursor_visible`
(bool), `dirty_region_only` (bool), `min_update_interval_ms` (int).

**Returns / source of truth:** the updated capture config (echoed by `health`'s
perception block).

**How to apply:** capture a specific monitor in a multi-monitor rig; capture the
window owning a known element; toggle dirty-region-only capture for efficiency.

### `set_perception_mode`
Switch the sensing strategy on demand.

**Parameters:** `mode` (string, **required**) — e.g. accessibility, raw-pixel, or
`hybrid` (the live default).

**How to apply:** force raw-pixel mode for a game that exposes no UIA tree; return
to hybrid for normal apps.

### `set_target` / `get_target` / `clear_target`
Bind / read / clear **this session's** active perception+action target so the
session operates on one window or tab **without foregrounding it** — the
foundation of concurrent multi-agent operation.

**`set_target` parameters:** `target` (**required**) — either
`{kind:"window", window_hwnd:<int>}` or
`{kind:"cdp", window_hwnd:<int>, cdp_target_id:"<id>"}`. Legacy `{hwnd:…}` is
intentionally unsupported. Validates the window is live + snapshottable and echoes
its title/process; errors `TARGET_WINDOW_NOT_FOUND` for a dead/invalid HWND.
**`get_target`:** no params; returns the active target or null.
**`clear_target`:** no params; reverts to the global foreground.

**How to apply:** bind to a background Notepad HWND, then `observe`/`target_act`
on it while the human works in another window; bind a specific Chrome tab via its
`cdp_target_id`.

### `window_list`
Enumerate visible top-level windows as a **passive snapshot** — no activation, no
foregrounding, no debugger attach (same non-interference contract as `observe`).

**Parameters:** `title_contains` (string, null), `process_name_contains` (string,
null), `exclude_minimized` (bool, default false — minimized windows are valid
background targets so they're included by default).

**Returns / source of truth:** per window: `hwnd`, `pid`, `process_name`,
`process_path`, `window_title`, `bounds`, `monitor`, `minimized`/`foreground`/
`fullscreen` flags, a Chromium hint, any target-claim owner, and a ready-made
`target` object that round-trips straight into `set_target`. `is_foreground` /
`human_os_foreground_hwnd` mark the **human's** window so agents can avoid it.

**How to apply:** discover the HWND to bind; find all Chrome windows; avoid the
human's active window when picking a target.

**Notes:** to enumerate Chrome *tabs*, bind the browser window then use the Chrome
bridge / `cdp_target_info`.

### `subscribe` / `subscribe_cancel`
Subscribe to a filtered live event stream (then cancel by id). Events come from
sources like `a11y_uia`, `a11y_win_event`, `a11y_cdp`, `perception`,
`perception_detection`, `perception_hud`, `perception_audio`, `filesystem`,
`process`, `clipboard`, `action_emitter`, `reflex`, `system`.

**`subscribe` parameters:** `kinds` (array of strings), `filter` (a rich boolean
filter tree: `all`/`none`/`kind`/`source`/`and`/`or`/`not`/`data` with per-field
predicates `eq`/`ne`/`lt`/`le`/`gt`/`ge`/`regex`/`in_set`/`exists`), `buffer_size`
(default 4096), `snapshot_first` (bool, default false). **`subscribe_cancel`:**
`subscription_id` (**required**).

**How to apply:** react to window-focus changes; watch a filesystem path for a
download to land; stream clipboard changes; build an event-driven workflow.

**Notes:** the `data` predicate path lets you filter on nested event fields (e.g.
only `process` events where `data.name` matches a regex).

---

## 4. Delta-First Reality

Re-sending the whole screen every step is slow and token-expensive. Synapse takes
a **baseline**, streams only **what changed**, and audits its own assumptions
against physical reality. These deliberately stay **separate** from plain
`observe` (design note in `docs/delta-reality.md`).

### `reality_baseline`
Capture (or read) a compact, redacted reality baseline (~hundreds of tokens) and
persist `CF_KV` reality rows, opening a delta "epoch."

**Parameters:** `include` (ObserveSlot array), `depth` (1–6, default 2),
`max_elements` (1–500, default 60), `profile_id` (string, null), `epoch_id`
(string, null), `force_new_epoch` (bool, default false).

**Returns / source of truth:** the baseline snapshot + epoch id; rows in `CF_KV`.

**How to apply:** snapshot before an operation, then track only the change;
`force_new_epoch` to discard a stale model and start fresh.

### `observe_delta`
Return ordered, **field-level changes** since a cursor (epoch + sequence),
persisting them in order.

**Parameters:** `include` (slots), `depth` (1–6, default 2), `max_elements`
(1–500, default 60), `max_deltas` (1–256, default 64), `profile_id` (string,
null), `since_epoch` (string, null), `since_seq` (int, null).

**Returns / source of truth:** an ordered delta list since the cursor (e.g. "this
clipboard / window / value changed") — just the delta, not the whole screen.

**How to apply:** the cheap inner-loop perception call after a baseline; advance
`since_seq` each step to get only newer changes.

### `reality_audit`
Re-read the real machine and report **drift** vs the agent's delta-guided
assumption, forcing a rebase when the mental model has gone stale — a built-in
Full-State-Verification primitive.

**Parameters:** `include` (slots), `depth` (1–6, default 2), `max_elements`
(1–500, default 60), `assumption_hash` (string, null), `epoch_id` (string, null),
`profile_id` (string, null).

**Returns / source of truth:** drift findings (persisted) comparing the assumed
state to a fresh physical read.

**How to apply:** periodically confirm the agent's model still matches reality;
detect that a dialog popped up or a value changed out-of-band before acting on a
stale assumption.

---

## 5. Action

Real input synthesized through the correct tier. The live build collapses the
old per-gesture tools into **one capability-routing verb tool (`target_act`)**
plus an audited **foreground escalation (`act_foreground`)**, with separate
durable **shell-job** tools and **agent spawning**.

### `target_act`
The high-level, capability-preserving **computer-use router**: one tool, one
`verb`, routed to the correct session-targeted primitive — background/target-scoped
when sufficient, a foreground-equivalent lane when foreground semantics are
required, and **never an implicit fallback to the human OS foreground**.

**Supported `verb` values (from the schema):**
- **Perception-ish:** `read` (observe the target), `screenshot` (capture it).
- **Browser navigation:** `navigate` (drive the owned browser target via Chrome
  bridge/CDP).
- **Text editing:** `set_field` (replace a web/UIA field's text by element id, by
  role/name/automation_id resolved at action time, or by CSS selector via the safe
  normal-Chrome bridge), `insert_text` (replace selection/caret text on a native
  editable, or type at caret after optional focus/click), `append_text` (append to
  a native editable, or Ctrl+End then type), `set_selection` (exact start/end
  selection), `clear` (empty a matched editable and fire input/change).
- **Pointer:** `click` (by element id, selector/role/name DOM action, or x/y
  coordinate fallback), `dblclick`, `tap` (touch `touchStart`/`touchEnd` via CDP —
  never falls back to mouse), `set_window_bounds` (move/resize).
- **Keyboard:** `key` / `press` (raw key or chord like `Ctrl+End`).
- **DOM-level:** `dispatch_event` (dispatch a caller-specified DOM event with
  `event_init`, bypassing actionability; reports `default_allowed`), `focus` /
  `blur` (DOM.focus/blur + verify activeElement), `select_text`/`selectText`,
  `check`/`uncheck`, `select` (option by value/label/index).
- **Process/file:** `run_shell` (allowlisted child process), `save` (save a
  document then read back the file bytes as the Source of Truth),
  `cleanup_notepad_tabs`.

**Key parameters (all optional except `verb`):** `verb` (**required**),
`element_id`, `selector`, `role`, `name`, `automation_id` (element resolution);
`text`, `value`, `option`/`option_index`/`option_label`/`options` (content);
`key`/`keys`, `modifiers` (keyboard); `x`/`y`, `position`/`position_x`/`position_y`,
`coordinate_space` (`screen`|`window`|`viewport`), `button`, `clicks`
(pointer); `url` (navigate); `command`/`args`/`working_dir`/`timeout_ms`
(run_shell); `path` (screenshot/save); `selection_start`/`selection_end`;
`event_type`/`event_init` (dispatch_event); `width`/`height` (set_window_bounds);
`auto_wait` + `auto_wait_timeout_ms` (poll actionability before dispatch);
`wait_timeout_ms` (readback budget).

**Returns / source of truth:** verb-specific result, typically with a **readback**
(e.g. `save` reads file bytes; `focus`/`blur` verify `activeElement`;
`set_field` confirms the value). Logged to `CF_ACTION_LOG`.

**How to apply:** the default way to *do* anything to a bound target — click a
button by name, fill a field by selector, navigate a tab, save a document and
prove the bytes landed. Prefer it over `act_foreground` for any
background-capable work.

**Notes:** picks the least-invasive tier automatically; `auto_wait` opts into
Playwright-style actionability polling. CSS-selector routes go through the **safe
normal-Chrome bridge** (background, no foreground, no debugger attach).

### `act_foreground`
Run **one** `target_act` action under a single, fully-audited **real-OS-foreground
escalation** — the explicit "break glass" path.

**Parameters:** `reason` (string, **required**, non-empty, audited), `action` (a
full `target_act` params object incl. its `verb`, **required**), `ttl_ms` (int,
default 30000 — foreground input-lease TTL while the action runs).

**Behavior / source of truth:** atomically acquires the foreground input lease,
sets profile `break_glass`, runs the action via `target_act`, then **restores the
prior profile and releases the lease** (if it newly acquired it) — even if the
action fails. Returns the action result plus an escalation readback
(`acquired_lease`, `released_lease`, prior/restored profile).

**How to apply:** Shift-selection, app accelerators, or anything that genuinely
needs the hardware foreground tier — without hand-stitching
`control_lease_acquire` + `tool_profile_set` + action + restore and guessing the
ordering.

**Notes:** prefer plain `target_act` for background-capable work; this one *does*
take the human's foreground for the duration.

### `act_launch`
Launch an allowlisted local process, optionally on a **session-owned hidden
desktop**, optionally waiting for a visible-desktop window.

**Parameters:** `target` (string, **required** — program), `args` (array), `env`
(map), `working_dir` (string, null), `timeout_ms` (default 10000),
`wait_for_window_title_regex` (string, null), `desktop` (string, null —
`agent:session`, `agent:<session-id>`, or `existing:<name>`), `cdp_debug`
(bool/null — auto-inject isolated `--remote-debugging-port=0` + dedicated
`--user-data-dir` + `--silent-debugger-extension-api` + `--disable-extensions` for
Chromium so `observe`/`find` can read DOM without surfacing debugger UI),
`force_renderer_accessibility` (bool/null), `windows_console_window_state`
(`normal`|`hidden`; defaults to `CREATE_NO_WINDOW` so helper shells don't flash),
`idempotency_key` (string, null).

**How to apply:** launch Notepad and wait for its window; launch an isolated
Chromium with CDP for DOM perception; run an app on a hidden desktop so it never
appears on the human's screen.

### `act_run_shell`
Run an allowlisted **executable** child process. `command` is an executable
path/name only — **flags and shell snippets go in `args`** (use an explicit shell
exe like `powershell.exe`/`cmd.exe` when shell syntax is required).

**Parameters:** `command` (**required**, executable only), `args` (array), `env`
(map), `working_dir` (string, null), `timeout_ms` (default 30000 — inline wait
budget), `execution_mode` (`auto`|`inline`|`durable`, default `auto`),
`durable_timeout_ms` (int, null — durable job lifetime cap), `idempotency_key`.

**Routing:** `auto` backgrounds when `timeout_ms` exceeds the inline-await limit;
`inline` waits only while `timeout_ms` fits the MCP client-call budget, else
returns a durable handle; `durable` returns a job handle immediately. Poll with
`act_run_shell_status`, cancel with `act_run_shell_cancel`.

**Notes:** **refuses** direct/shell-wrapped headed Playwright/Chromium
remote-debugging launches (they surface debugger/automation banners that shift
browser layout) — use `cdp_*`/`target_act`/`browser_*` or `act_launch` with
Synapse-injected isolated CDP flags instead.

### `act_run_shell_start`
Start an allowlisted executable as a **durable background shell job**; returns
immediately with a job id plus status/stdout/stderr file paths.

**Parameters:** `command` (**required**), `args`, `env`, `working_dir`, `job_id`
(string, null — caller-supplied id), `timeout_ms` (int, null — omit for an
unbounded job that ends only on normal exit / cancel / session cleanup).

**How to apply:** kick off a long build or a long-running server that must outlive
the current tool call / agent turn.

### `act_run_shell_status`
Read a durable job's status, no-output/stall diagnostics, process-tree summary,
SSH/SCP/SFTP transfer hints, and **tails of persisted stdout/stderr** by job id.
A separate source-of-truth readback that does **not** wait for completion.

**Parameters:** `job_id` (**required**), `tail_bytes` (default 65536, max
1048576).

**How to apply:** poll a background build; tail logs; detect a stalled job.

### `act_run_shell_cancel`
Cancel a durable job by exact id, terminating the recorded local job-owned process
tree and returning status/log/process readback.

**Parameters:** `job_id` (**required**).

**Notes:** direct SSH jobs with a tracked remote pid/process-group attempt bounded
remote cleanup and report whether it was **verified**; untracked SSH modes fail
closed with the remote cleanup handle marked **unverified**.

### `act_spawn_agent`
Spawn a **fully capable primary** Codex / Claude / local-model agent as a hidden
background process, wire it to the Synapse HTTP MCP daemon, require real MCP
session registration, optionally bind a per-session target, and return **only
after `session_list` readback + a validated task-start readiness artifact prove
the spawned prompt actually began executing**.

**Parameters:** Direct spawn — `cli`/`kind` (`codex`|`claude`|`local_model`),
`prompt` (non-empty), `model`, `model_ref` (local-model row), `working_dir`,
`target` (window/cdp). Template spawn — `template_id` (mutually exclusive with the
direct fields; renders from a durable `agent_template` and records the exact
template id/version/config_hash). Runtime knobs — `mcp_url` (default
`http://127.0.0.1:7700/mcp`), `require_approval_gate` (default true — routes the
spawned agent's risky calls through the human Approvals inbox; Claude only),
`hold_open_ms` (default 60000), `wait_timeout_ms` (default 120000).

**How to apply:** fan out a sub-agent to drive a second app concurrently; build a
fleet where agents spawn agents. The readiness gate means a successful return is
**proof the child is really running**, not a fire-and-forget.

**Notes:** this is the root of Synapse's multi-agent fan-out; combine with the
`agent_*` family (§6) to message, steer, wait on, and kill the children.

---

## 6. Multi-Agent Orchestration & Fleet Control

This family governs the full lifecycle of *spawned agents* — independent
Claude/Codex/local-model processes the daemon launches (via `act_spawn_agent`),
tracks in a live session registry, and journals to durable stores
(`CF_AGENT_EVENTS`, `CF_AGENT_TRANSCRIPTS`, `CF_KV`). Every tool here **fails
closed and reads back the source of truth** (process tables, OS thread tables,
journal/KV rows). A spawned agent is addressable by **either** its MCP session id
**or** its `agent-spawn-*` id; once a `spawn_ready` row links them, both resolve to
the same agent.

### `agent_spawn_task_started`
A cooperative readiness handshake a newly spawned agent calls **on itself** after
verifying its environment (e.g. via `health`/`session_list` and confirming its
capture target). The daemon uses the real MCP request session id to atomically
write `task-started.json`, marking the spawn live and bound.
**Parameters:** `spawn_id` (string, required) — the spawn id from
`act_spawn_agent`. The session id is taken from the request's `Mcp-Session-Id`
header and cannot be spoofed.
**Returns / source of truth:** persists `task-started.json` keyed to the real
session id, atomically linking spawn id ↔ session id.
**How to apply:** the first step of a freshly spawned worker's task; lets an
orchestrator know a child moved from "launched" to "actually working."
**Notes:** spoof-proof; the cooperative counterpart to the orchestrator-side
lifecycle tools below. Until it fires, the spawn is not fully bound.

The next cluster is the **inspect → influence → stop** lifecycle, least to most
forceful.

### `agent_query`
Answers "what is this agent doing right now and why" with **zero cooperation**
required: lifecycle state/reason, current/last tool call, recent journal events,
tokens this turn, a context-window estimate, and a one-line activity summary —
each field naming its source of truth.
**Parameters:** `session_id` (string, required); `deep` (bool, default false —
also send a cooperative `status_request` and wait; absent answers reported
`not_answered`, never fabricated); `deep_timeout_ms` (default 2000, 1–60000);
`lookback_ms` (default 86400000, max 604800000); `max_events` (default 20, max 200).
**Returns / source of truth:** non-cooperative lifecycle/journal snapshot from the
registry and `CF_AGENT_EVENTS`; optionally the agent's own cooperative status.
**How to apply:** triage a quiet agent; confirm it's mid-turn before steering or
killing; estimate context pressure before sending more work.
**Notes:** read-only and cooperation-free by default; `deep=true` is the only mode
that touches the agent and degrades gracefully to `not_answered`.

### `agent_steer`
Injects a new **instruction** into one running agent mid-flight via ranked clean
channels. Codex app-server spawns get real `turn/steer` guarded by the active
`expectedTurnId`; others fall back to the durable cooperative steering-inbox.
**Parameters:** `session_id` (required); `instruction` (required, non-empty, ≤16k
chars); `request_receipt` (bool, default true — arm a provable read receipt for
the mailbox fallback).
**Returns / source of truth:** each channel's real outcome plus a process-table
readback; errors if no channel can deliver.
**How to apply:** add a missed constraint to a running coding agent; course-correct
without losing accumulated context; push a priority change.
**Notes:** distinct from `agent_send` — targets the active turn/steering contract.
Confirm mailbox-fallback application via `agent_receipts`.

### `agent_interrupt`
Gracefully interrupts one running agent (Codex `turn/interrupt`; cooperative
mailbox always available; Claude stream-json cancel / PTY ESC only if real).
**Parameters:** `session_id` (required).
**Returns / source of truth:** each channel's real outcome + process-table readback;
errors if no channel can deliver.
**How to apply:** halt an agent about to act wrongly, then re-steer; cancel a
long turn; the gentle step before `agent_kill`.
**Notes:** does **not** terminate the process. Errors loudly if no channel exists.

### `agent_pause` / `agent_resume`
A matched freeze/thaw pair. `agent_pause` suspends every process in the agent's
owned tree (`ntdll NtSuspendProcess`) then **reads the OS thread table back to
prove** all threads are suspended; `agent_resume` does the inverse with
`NtResumeProcess`.
**Parameters (both):** `session_id` (required).
**Returns / source of truth:** the OS thread table, re-read after the operation.
**How to apply:** pause a costly agent while it waits on a dependency, then resume
exactly where it left off; free resources for a higher-priority agent.
**Notes:** idempotent (suspend counts never stack); errors if the tree can't be
*fully* suspended/resumed. Unlike `agent_kill`, no state is lost.

### `agent_kill`
Force-stops one spawned agent: graceful interrupt, wait `grace_ms`, then terminate
the recorded process tree (Windows job-close → force kill), reuse per-session
teardown to release leases/claims/desktops, and journal a durable killed event.
**Parameters:** `session_id` (required); `grace_ms` (default 3000, 0–120000);
`interrupt_first` (bool, default true; false = force immediately).
**Returns / source of truth:** the OS process table before/after; `killed` is true
only when **zero orphan processes remain**.
**How to apply:** terminate a runaway/hung agent; reclaim its leases/desktops.
**Notes:** idempotent (double-kill → `already_dead`); for the whole fleet use
`fleet_stop`.

### `agent_respawn`
Kills the prior instance (if live) and launches a fresh one that **reuses** the
prior kind/model/model_ref and journaled working_dir/target, prepending a
continuity packet (prior ids + final message).
**Parameters:** `session_id` (required); `prompt` (required — the original prompt
is **not** persisted, so respawn never fabricates it; you must supply the continued
task); `carry_context` (bool, default true); `grace_ms` (default 3000, 0–120000).
**Returns / source of truth:** both prior and new spawn ids; writes a
`StateChanged` lineage row (`respawned_into`). Errors loudly if the prior manifest
can't be read.
**How to apply:** recover a crashed agent mid-task; restart a context-bloated agent
carrying forward its last result.
**Notes:** the required `prompt` is a deliberate anti-fabrication safeguard.

The **messaging cluster** moves durable JSON between live MCP peers
(orchestrator ↔ workers), persisted under `CF_KV` keyed to the recipient with a TTL.

### `agent_send`
Sends one bounded, durable JSON message to a single live MCP peer.
**Parameters:** `to_session` (required — exact live id, the `orchestrator` alias,
or a resolvable stale id); `kind` (required — caller-defined, e.g. `handoff`/
`ready`/`finding`); `payload` (any JSON, ≤64 KiB); `request_receipt` (bool, default
false); `artifact_handle` (string|null); `ttl_ms` (default 300000, 1–86400000).
**Returns / source of truth:** the persisted `CF_KV` row, with an exact readback.
**How to apply:** a worker reports a finding to `orchestrator`; an orchestrator
hands a sub-task to a child; pass an artifact handle + metadata between agents.
**Notes:** **fails closed with `RECIPIENT_UNKNOWN`** when no live recipient can be
proven — never queues to nowhere. Reserve `kind="steer"` for the steering contract.

### `agent_send_broadcast`
Fans out one durable message to many live sessions, one `CF_KV` row per recipient,
always excluding the sender.
**Parameters:** `to` (BroadcastTarget — exactly one of `all:true`,
`agent_kinds:[..]`, or `sessions:[..]`; unknown/stale ids reported skipped);
`kind` (required); `payload` (≤64 KiB/recipient); `request_receipt`;
`artifact_handle`; `ttl_ms` (default 300000).
**Returns / source of truth:** per-recipient delivered/skipped table; durable rows.
**How to apply:** broadcast a `stop`/pause to all `codex` agents via `agent_kinds`;
push a shared finding fleet-wide.
**Notes:** skipped recipients reported loudly, never silently dropped.

### `agent_inbox`
Reads **this** session's durable mailbox in enqueue order, by default draining rows.
**Parameters:** `drain` (bool, default true — false to peek); `kinds` (string[],
default [] — server-side filter, e.g. `["steer"]` drains only that channel);
`max_messages` (default 100, 1–1000).
**Returns / source of truth:** the session's `CF_KV` mailbox rows in enqueue order.
**How to apply:** a worker drains incoming handoffs at the top of its loop; peek to
inspect without consuming; selectively drain `steer`.
**Notes:** draining is destructive — peek first if unsure. Pairs with `agent_wait`.

### `agent_wait`
Blocks up to `timeout_ms` for this session's mailbox to receive a message, then
returns the same shape as `agent_inbox`.
**Parameters:** `timeout_ms` (default 1000, 0–60000); `drain` (default true);
`kinds`; `max_messages`.
**Returns / source of truth:** the session's `CF_KV` mailbox rows.
**How to apply:** a worker waits for its next dispatched sub-task; an orchestrator
awaits a `ready`/`finding` reply.
**Notes:** hard-capped at 60s and always returns (empty inbox on timeout) — never
hangs. Use instead of looping `agent_inbox`.

### `agent_receipts`
Reads this session's durable **read-receipt** box: proof recipients actually
drained messages sent with `request_receipt=true`.
**Parameters:** `drain` (default true); `max_receipts` (default 100, 1–1000).
**Returns / source of truth:** receipt rows in `CF_KV`.
**How to apply:** confirm a steered instruction was applied; verify a critical
handoff was consumed before proceeding.
**Notes:** delivery (`agent_send` readback) ≠ consumption (this receipt). Only
meaningful for receipt-armed messages.

### `agent_ask_operator`
Asks the **human operator** a clarifying question and **blocks until they answer**
through the shared approvals inbox (durable `agent_question` row, `allow.respond`).
**Parameters:** `question` (required, non-empty); `context` (string|null);
`notify` (default true); `suppress_popup` (default false); `spawn_id` (string|null);
`timeout_ms` (null → approval-gate default).
**Returns / source of truth:** `{"answered":true,"operator_response":"..."}` on
accept; `{"answered":false,...}` on decline/ignore/timeout. Backed by the durable
`agent_question` row.
**How to apply:** an agent hits an ambiguous requirement and asks the human to
choose; request go/no-go before a sensitive action.
**Notes:** use **only** when truly blocked — it blocks. A non-answer is reported as
`answered:false`, never fabricated.

The **observability rollups** derive counters from durable journals via
budget-guarded scans, so every number reconciles with physical rows (each returns
`scanned_rows`).

### `agent_cost`
Rolls up token usage/cost from durable transcripts: per-spawn, per-model, and fleet
totals from `CF_AGENT_TRANSCRIPTS`.
**Parameters:** `spawn_id` (null = fleet-wide); `group_by` (array of `template`|
`task`); `include_per_turn` (bool, default false); `since_ns`/`until_ns` (unix ns
ingestion-time bounds).
**Returns / source of truth:** `CF_AGENT_TRANSCRIPTS`, budget-guarded; `scanned_rows`
returned. Unpriced models surface as `unpriced`; Claude's own `total_cost` surfaced
for cross-check.
**How to apply:** attribute fleet spend to templates/tasks; audit one spawn's
per-turn trajectory; compare cost across models over a window.
**Notes:** the **priced/cost** authority (transcript-backed); `agent_stats` covers
throughput/latency. Watch the Claude per-turn streaming-output caveat.

### `agent_stats`
Fleet metrics over `CF_AGENT_EVENTS`: per-agent/fleet actions/min, tool-call
latency P50/P95/P99, error rates by `error.type`, time-in-state, lease contention,
end-state distribution.
**Parameters:** `group_by` (`agent`|`fleet`, default fleet); `session_id`;
`spawn_id`; `since_ns`/`until_ns`.
**Returns / source of truth:** `CF_AGENT_EVENTS`, budget-guarded; `scanned_rows`.
**How to apply:** spot latency regressions/error spikes; compare per-agent action
rates; diagnose lease contention.
**Notes:** throughput/latency authority; for **priced cost** use `agent_cost`.

The **template registry** stores reusable spawn definitions so `act_spawn_agent`
can launch from a stable id using the prompt verbatim.

### `agent_template_put`
Creates or edits a reusable spawn template (reusing a `template_id` edits in place).
**Parameters:** `template_id` (required, `[a-z0-9._-]`); `name` (required); `model`
(required — `claude`, `codex`, or a registered local/API model); `prompt` (required,
used **verbatim**); `description` (default ""); `directory` (string|null).
**Returns / source of truth:** the persisted template row.
**How to apply:** define a "code-reviewer"/"browser-scout" role once and spawn it
repeatedly; pin a model + working dir for a recurring job.
**Notes:** no `${slot}` substitution — prompt is verbatim. Consumed by
`act_spawn_agent`'s `template_id`.

### `agent_template_get`
Reads one template by id. **Parameters:** `template_id` (required). **Returns:** the
stored row; errors `AGENT_TEMPLATE_NOT_FOUND` if absent. **How to apply:** inspect a
template before spawning; verify an edit took effect.

### `agent_template_list`
Lists all templates, id-sorted. **Parameters:** `max` (default 1000, 1–1000).
**How to apply:** discover available roles; build a spawnable-role menu for an
orchestrator.

### `agent_template_delete`
Deletes a template by id so future spawns from it fail loudly. **Parameters:**
`template_id` (required). **Notes:** hard removal, not a soft disable.

### `fleet_stop`
The fleet-wide kill switch: interrupts or kills **every** live spawned agent
(optionally filtered) in one call.
**Parameters:** `mode` (required — `kill` force-terminates trees and releases
leases/claims/desktops; `interrupt` delivers a graceful interrupt); `confirm`
(required — must equal exactly `STOP-FLEET`); `agent_kinds` (default [] = all);
`grace_ms` (default 3000, 0–120000).
**Returns / source of truth:** per-agent outcome table from process state; any agent
that couldn't be stopped is listed with its reason and surviving pids. Writes a
`fleet_stop` command-audit pair.
**How to apply:** emergency halt during an incident; gracefully `interrupt` the
whole fleet to pause; `kill` only `codex` agents via `agent_kinds`.
**Notes:** requires the literal `confirm="STOP-FLEET"` token. Survivors surfaced
explicitly with pids/reasons. For a single agent use `agent_kill`/`agent_interrupt`.

---

## 7. Human Approvals & Escalations · Local Models · Storage/Hygiene · Workspace · Tool Profiles & Health

### Human Approvals & Escalations

#### `approval_request`
Enqueues a durable human-decision request into `CF_KV` so a person can accept,
decline, or snooze a proposed action before an agent proceeds. Timeout defaults can
only ignore or decline — they can **never** silently accept, so the queue fails
closed.
**Parameters:** `kind` (`suggestion`|`agent_escalation`|`armed_run_review`|
`agent_permission`|`agent_question`); `title`; `body`; `allow` (ApprovalAllow:
`accept`/`edit`/`respond`/`ignore` affordances, stored at request time, never
widened later); `payload_json` (string|null); `dedupe_key` (string|null);
`destructive` (bool, default false); `timeout_ms` (int|null); `timeout_decision`
(`ignored`|`declined`, default `ignored` — `accepted` is intentionally not
representable); `notify` (default true); `suppress_popup` (default false).
**Returns / source of truth:** a durable approval row in `CF_KV`.
**How to apply:** gate a destructive shell command on a human verdict; park an
`armed_run_review` for sign-off; `dedupe_key`+`timeout_ms` to raise exactly one
auto-declining item.
**Notes:** fail-closed — no risky action is auto-approved by timeout. Pairs with
`approval_list`/`approval_decide`.

#### `approval_gate`
The permission-prompt tool Claude's permission system calls automatically (via
`--permission-prompt-tool`) when a spawned agent wants a tool outside its static
allow rules. Read-only/low-consequence calls auto-allow; risky calls create a
Pending `agent_permission` item and **block** the agent until a human allows/denies.
**Parameters:** `tool_name` (string|null); `input` (any); `tool_use_id`
(string|null — dedupe retries); `spawn_id` (string|null — attribution fallback).
**Returns / source of truth:** `{"behavior":"allow"|"deny"}`; risky calls persist a
Pending `agent_permission` row.
**How to apply:** wired as the permission-prompt tool for spawned agents (you
configure it, not call it); resolve resulting items with `approval_decide`.
**Notes:** not for direct invocation. Block-until-verdict is the core safety
property.

#### `approval_list`
Lists durable approval/suggestion rows from `CF_KV`, filterable by kind/status with
cursor paging. As a side effect of reading, it materializes expired pending/snoozed
rows to their timeout default and audit-logs the transition.
**Parameters:** `kinds` (ApprovalKind[]|null); `statuses` (`pending`/`accepted`/
`declined`/`snoozed`/`ignored`); `include_terminal` (default false); `limit`;
`cursor` (hex item key).
**Returns / source of truth:** `CF_KV` approval rows; expired items materialized +
audit-logged before return.
**How to apply:** render the dashboard inbox of `pending` items; poll for an
`agent_permission` disposition; audit history with `include_terminal:true`.
**Notes:** read-with-side-effect (finalizes overdue items, fail-closed).

#### `approval_decide`
Resolves a single item as `accept`/`decline`/`snooze`, then reads back both the
`CF_KV` row and the transition audit row so resolution is provably persisted.
**Parameters:** `approval_id`; `decision` (`accept`|`decline`|`snooze`); `snooze_ms`
(default 15 min); `note` (string|null); `edited_args` (string|null — approve-with-
edits; **replaces** the agent's tool input, honored only with `accept` when
`allow.edit` set); `response` (string|null — answer to an `agent_question`, honored
only with `accept` when `allow.respond` set; the underlying tool is **not** run).
**Returns / source of truth:** the decision + audit transition in `CF_KV`, read back.
**How to apply:** approve a blocked destructive action; fix a command via
`edited_args` before approving; answer an `agent_question` via `response`.
**Notes:** `accept` is the only path that lets a risky action run, and it's never
reachable by timeout. Affordances are never widened by the decision.

#### `escalation_list`
Lists durable attention escalations from `CF_KV` with full ladder state: severity,
attention state, minimum context package, on-PC toast delivery, **every off-machine
channel attempt (each ok or failed-with-reason, never summarized away)**,
acknowledgment, and TTL.
**Parameters:** `status` (`pending`|`acked`|`resolved`|`expired`|null); `anchor`
(spawn/session id); `limit` (default 50, max 500).
**Returns / source of truth:** escalation rows in `CF_KV` incl. the per-channel
delivery log.
**How to apply:** drive the attention panel; filter by `anchor`; audit `expired`
escalations.
**Notes:** the honesty guarantee (failed channels recorded with reasons) is what
lets you trust escalation actually reached you. Pairs with `escalation_ack`.

#### `escalation_ack`
Acknowledges an escalation, immediately stopping its off-machine no-ack ladder. It
stays `acked` until the agent leaves its attention state (auto-resolves). The ack is
written to the audit log; idempotent.
**Parameters:** `escalation_id`; `note` (string|null).
**Returns / source of truth:** ack in the escalation audit log + resulting state.
**How to apply:** silence the off-machine ladder while you handle the item; re-ack
safely.
**Notes:** ack stops escalation but doesn't close it — only the underlying condition
clearing resolves it.

### Local Model Registry

#### `local_model_register`
Registers one operator-supplied, OpenAI-compatible local model endpoint into
`CF_KV` — but only after a **forced structured tool-call probe** succeeds, so a model
that can't emit tool calls is never registered. Stores **no plaintext key**:
`api_key_env_var` is only a variable *name*, and any `api_key` is DPAPI-encrypted at
rest and never echoed.
**Parameters:** `name`; `base_url`; `model_id`; `api_shape`
(`open_ai_chat_completions`); `runtime_preset` (`open_ai_compatible`|
`deepseek_v4_flash_non_thinking`|`deepseek_v4_reasoning`|`internalized_no_catalog` —
the last injects **no** tool catalog, for models with the tool surface in-weights,
avoiding ~48k-token context poison); `api_key` (string|null, DPAPI-encrypted);
`api_key_env_var`; `context_length`; `max_tools`; `enabled` (default true);
`allow_non_loopback` (default false); `probe_timeout_ms` (max 120000); `notes`.
**Returns / source of truth:** the registry row in `CF_KV` (no secret value); the
probe gates acceptance.
**How to apply:** register a local DeepSeek endpoint as an agent runtime; register a
tool-internalized model with `internalized_no_catalog`.
**Notes:** secrets are env-var names or DPAPI blobs only, never plaintext at rest.

#### `local_model_list`
Lists local model registry rows. **Parameters:** `name` (filter); `include_disabled`
(default true); `limit` (default 100, max 1000). **Returns:** rows from `CF_KV`
(never secret values). **How to apply:** enumerate models + enabled state.

#### `local_model_probe`
Re-probes one row with a forced structured tool-call request, persisting
healthy/unhealthy latency + token-rate metadata. **Parameters:** `name`;
`timeout_ms` (1–120000). **How to apply:** keep health current; confirm a restarted
inference server is back and tool-call-capable. **Notes:** same probe as
registration — "passes probe" means "can actually do tool calls."

#### `local_model_update`
Updates one row; endpoint/model-id/key changes commit **only after** the tool-call
probe passes. **Parameters:** `name`, `new_name`, `base_url`, `model_id`,
`api_shape`, `runtime_preset`, `api_key`/`clear_api_key`, `api_key_env_var`/
`clear_api_key_env_var`, `context_length`/`clear_context_length`, `max_tools`/
`clear_max_tools`, `notes`/`clear_notes`, `enabled`, `allow_non_loopback`,
`probe_timeout_ms`. **How to apply:** repoint at a new endpoint (only commits if it
probes clean); rotate/clear a key; disable a flaky model without deleting it.
**Notes:** probe-gating means a typo can't silently disable a runtime; use explicit
`clear_*` flags.

#### `local_model_remove`
Removes one row (and its DPAPI secret) from `CF_KV`. **Parameters:** `name`. **Notes:**
to merely pause, prefer `local_model_update` with `enabled:false`.

### Storage & Data Hygiene

#### `storage_inspect`
Read-only diagnostic of storage sizes, row counts, and pressure across column
families. **Parameters:** none. **How to apply:** check storage health; find a CF
growing toward its cap; confirm a GC pass reduced counts.

#### `storage_gc_once`
Runs a single row-cap GC pass against one CF (diagnostics). **Parameters:** `cf_name`;
`soft_cap_rows`/`hard_cap_rows` (1–1000000); `max_age_ns`; `dedupe_window_ns`;
`now_ns` (deterministic override); `profile_id`; `run_id`. **Notes:** mutates
storage — pick caps deliberately; pair with `storage_inspect` before/after.

#### `storage_put_probe_rows`
Writes bounded synthetic probe rows into a CF (load/diagnostic generator).
**Parameters:** `cf_name`; `key_prefix`; `rows` (0–10000); `value_bytes` (0–65536);
`key_mode` (`prefix_index` default | `timeline_ts` binary codec keys, needs
`ts_ns_start`); `ts_ns_start`; `ts_ns_step`; `value_json`. **How to apply:** fill a CF
past its cap then GC; test timeline codec/paging. **Notes:** writes real synthetic
data — use a test CF.

#### `hygiene_scan_text`
Scores a single text blob against prompt-injection heuristics and optionally
persists source-linked flag rows. **Parameters:** `text`; `min_score` (default 50,
max 100); `persist` (default false — requires `source_cf`+`source_key_hex`+
`source_field` so flags link to a physical row); `source_cf`; `source_key_hex`;
`source_field`. **How to apply:** score freshly OCR'd/scraped text before an agent
acts on it; record a durable flag tied to its exact source row. **Notes:** persisting
requires full source linkage — no orphan flags.

#### `hygiene_scan_storage`
Batch-scans `CF_OBSERVATIONS`/`CF_TIMELINE` text fields and persists source-linked
flags. **Parameters:** `source_cfs` (default both); `min_score` (default 50);
`limit_rows` (default 1000, max 10000); `flag_limit` (default 200, max 1000);
`cursor` (`source_cf:key_hex`). **How to apply:** periodic sweep over captured data;
page a large backlog. **Notes:** bounded per call so a sweep can't blow up.

#### `hygiene_flags`
Reads persisted hygiene flag rows from `CF_KV`. **Parameters:** `source_cf`;
`source_key_hex`; `min_score` (default 0 on readback); `limit` (default 100, max
1000); `cursor`. **How to apply:** triage detected flags; check whether a specific
row was flagged. **Notes:** for downstream-impact analysis use `hygiene_report`.

#### `hygiene_report`
Reports hygiene flags with **downstream-impact tracing**: follows each flagged
`CF_TIMELINE`/`CF_OBSERVATIONS` row's lineage to the `CF_EPISODES` it fed, the
`CF_ROUTINES` mined from those, and the profile-authoring candidates referencing
them (with lifecycle/taint status). Answers "did poisoned input actually contaminate
learned state?"
**Parameters:** `source_cf`; `source_key_hex` (needs `source_cf`); `min_score`
(default 0); `time_range` ({start_ns inclusive, end_ns exclusive}); `limit` (default
100, max 1000); `cursor`.
**Returns / source of truth:** flags + derived episode/routine/authoring lineage,
with scanned counts to prove completeness (honest-empty when clean).
**How to apply:** determine whether flagged input fed mined routines/installed
profiles; scope a `time_range` to assess blast radius.
**Notes:** the lineage-aware companion to `hygiene_flags`. Remediate via
`timeline_redact` (mask) or `timeline_purge` (delete).

### Shared Workspace Blackboard

#### `workspace_put`
Publishes one run-scoped blackboard entry into durable `CF_KV`, with optional inline
JSON and a large-artifact handle. **Create fails closed** if the key exists unless
`expected_version` matches (optimistic concurrency); `artifact.path` is hash/size-
verified before acceptance; the write is accepted only after an exact row readback,
then a `workspace.put` SSE event is published.
**Parameters:** `key` (e.g. `findings/page-1/text`); `value` (any JSON, optional);
`artifact` (WorkspaceArtifactRef: `handle` required, optional `path`/`sha256`/
`bytes_len`/`media_type`/`kind`); `expected_version` (int|null — required to
replace); `run_id` (defaults to current run); `ttl_ms` (default 24h, max 7d).
**Returns / source of truth:** the verified `CF_KV` entry + a `workspace.put` SSE
event.
**How to apply:** one agent writes a finding for siblings on the same run; publish a
hash-verified screenshot/file; safely update with `expected_version`.
**Notes:** fail-closed create + optimistic replace prevents silent overwrites.

#### `workspace_get`
Point read of one entry by key; missing/expired/corrupt rows fail closed with
structured error data; returns a row-hash readback for integrity. **Parameters:**
`key`; `run_id`. **How to apply:** a consumer fetches a producer's finding; verify an
artifact's integrity. **Notes:** fail-closed — readers get a clear error, not silent
emptiness.

#### `workspace_list`
Lists run-scoped entries, optionally by prefix; a single corrupt row is reported and
skipped (isolation). **Parameters:** `prefix` (empty = whole run); `include_values`
(default true); `run_id`; `limit` (default 100, max 1000). **How to apply:** gather
everything under `findings/`; cheap metadata-only scan with `include_values:false`.

#### `workspace_subscribe`
Creates a per-session SSE subscription for `workspace.put` events within one run +
key prefix, read out-of-band over the HTTP SSE endpoint. **Parameters:** `prefix`
(non-empty); `run_id`; `snapshot_first` (default false). **How to apply:** a
coordinator subscribes to `findings/` and processes each peer's result as it lands —
fan workers into a blackboard with a watcher reacting live.

### Tool Profiles & Health

#### `tool_profile_set`
Sets this session's durable tool profile (capability lane). `normal_agent` /
`browser_control` expose debugger-free already-open-Chrome routes and **hide** raw-
CDP/`chrome.debugger` browser tools. `browser_debugger` exposes the browser-only raw-
CDP lane only with `confirm_break_glass=true` + non-empty `reason`. `break_glass`
exposes the full raw surface only with `confirm_break_glass=true`, a `reason`, **and**
the session currently owning the foreground input lease.
**Parameters:** `profile` (`normal_agent`|`browser_control`|`break_glass`|
`browser_debugger`|`full_capability` — the last auto-assigned to the trusted
Synapse-spawned local-model harness); `confirm_break_glass` (default false);
`reason` (string|null).
**Returns / source of truth:** the session's `CF_SESSIONS` policy row; changes
tools/list visibility.
**How to apply:** keep a normal agent on `normal_agent`; use `browser_control` for
already-open-Chrome automation; escalate to `break_glass` only when raw OS foreground
is genuinely required.
**Notes:** least-privilege by construction — the full raw surface can't be silently
grabbed.

#### `tool_profile_status`
Reads this session's effective profile, the visible tools/list, the durable
`CF_SESSIONS` policy row, and the capability-preserving routes to any hidden raw
primitives. Distinguishes `human_os_foreground` from `agent_logical_foreground`.
**Parameters:** none. **How to apply:** confirm a session is on `normal_agent` before
trusting it; discover the route to a hidden primitive without breaking glass; audit
human-vs-agent foreground.

#### `health`
Returns full server health: `ok`, version, build, pid, uptime, `tool_count`/
`tool_names`, a `tool_surface_sha256`, and a detailed per-subsystem block (action,
audio, chrome_bridge, daemon, http, perception, profiles, reflex, storage incl.
per-CF sizes). **Parameters:** none. **How to apply:** confirm the daemon is up before
issuing calls; lightweight monitoring ping; read the live tool surface + subsystem
diagnostics. **Notes:** read-only; the canonical ground-truth probe for the running
build.

---

## 8. Browser Automation (Chrome Bridge / CDP)

Synapse drives Chromium through two distinct lanes that share one mental model. The
**normal Chrome bridge** operates a bundled extension over `chrome.scripting` /
`chrome.tabs` / `chrome.cookies` / `chrome.webNavigation` against the user's
*already-open, authenticated* profile — no debugger attach, no second profile, no
`nativeMessaging`. The **raw-CDP lane** attaches the DevTools protocol for richer
primitives (full AX tree, `Page.*` lifecycle, backend-node element ids). Most tools
auto-select the lane based on the bound target: `chrome-tab:<id>` targets use the
debugger-free bridge; raw-CDP target ids use CDP.

The defining property across every tool here is **background-safety**: actions run
against a *session-owned* tab without activating it, without stealing OS foreground,
and without ever silently falling back to the human's foreground tab. You bind a
target once (via `set_target` / `cdp_open_tab` / `browser_tabs` select /
`browser_adopt_active_tab`); thereafter tools default to it. Element ids returned by
locate/inspect/observe carry their own target identity and must belong to the calling
session. The lone documented exceptions that may touch foreground are
`browser_screenshot` (Chrome's `captureVisibleTab` requires the tab active and may
need to focus the window on Windows) and explicit *discovery* sources for
`list`/`select`-style operations when no session target is bound yet.

### `browser_adopt_active_tab`
Explicitly adopts the active tab of an already-open Chromium window as this session's
CDP target — the consented hand-off path for taking over the user's existing
authenticated foreground tab. It lists tabs, picks the one active tab in the chosen
window, and binds it with `set_target` semantics; it never creates, closes,
navigates, activates, foregrounds, or debugger-attaches.
**Parameters:** `window_hwnd` (int|null) — HWND whose active tab to adopt; omitted
uses the active session target's window, else passively the current human
OS-foreground Chromium window.
**Returns / source of truth:** binds and reports the adopted `chrome-tab:<id>` target.
**How to apply:** take over a logged-in dashboard the user already has open; resume
control after manual operator steps; bootstrap a session without opening a fresh tab.
**Notes:** adopted user tabs are *drivable but not owned* — `cdp_close_tab` won't
close them. Contrast `browser_tabs operation=new` (opens an owned, closable tab).

### `browser_aria_snapshot`
Emits a Playwright-style ARIA snapshot (stable role/name/value tree + structured node
entries) for the owned tab. Raw-CDP uses `Accessibility.getFullAXTree`; the normal
bridge uses debugger-free `chrome.scripting` readback.
**Parameters:** `cdp_target_id` (null = active target); `root_element_id` (scope to a
subtree); `max_depth` (default 32, max 128); `max_nodes` (default 500, max 5000);
`window_hwnd` (only with explicit target + no active target).
**Returns / source of truth:** the accessibility tree + per-node entries (element ids
for `browser_inspect`/`target_act`).
**How to apply:** get a compact screenshot-free page map; scope to a panel/dialog;
harvest element ids. **Notes:** background-safe; cheaper/more reliable than
screenshots for structured navigation.

### `browser_assert`
Asserts a Playwright-style locator against the owned tab with **bounded retry**
(polls until pass or timeout), returning pass/fail + actual-vs-expected diagnostics.
The verification primitive — confirm post-conditions instead of assuming success.
**Parameters:** `locator` (full spec: `query` + `engine` css|xpath|text|role|label|
placeholder|alttext|title|testid|layout + options); `matcher` (`to_be_visible`|
`to_have_text`|`to_have_value`|`to_be_checked`|`to_be_enabled`|`to_have_attribute`|
`to_have_count`); `expected_bool` (default true); `expected_text` + `text_match`
(exact|contains|regex) + `normalize_whitespace`; `expected_value`; `attribute_name`
+ `expected_attribute_value`; `expected_count`; `negate`; `timeout_ms` (default 5000,
max 30000); `interval_ms` (default 100, 10–5000); `cdp_target_id`/`window_hwnd`.
**Returns / source of truth:** pass/fail with observed actual vs expectation after
polling.
**How to apply:** confirm a success banner after submit; verify a field's value; gate
on an element count. **Notes:** `strict` defaults true for element-scoped matchers;
relaxed for `to_have_count`. Background-safe.

### `browser_batch`
Executes an ordered list of browser sub-actions in one MCP call against the bound
target — pure orchestration; each step routes to the exact same code path as its
standalone tool.
**Parameters:** `steps` (non-empty array of `{action, params}` where `action` ∈
`navigate`→`cdp_navigate_tab`, `wait_for_selector`/`wait_for_url`/`wait_for_load_state`
→`browser_wait_for`, `click`→`target_act` verb=click, `set_value`→`browser_set_value`,
`fill_form`→`browser_fill_form`, `scroll_into_view`→`browser_scroll_into_view`,
`evaluate`→`browser_evaluate`, `screenshot`→`browser_screenshot`; `params` shaped like
that tool); `stop_on_error` (default true).
**Returns / source of truth:** per-step `[{index, action, status (ok|error|skipped),
ok, result|error}]`.
**How to apply:** navigate→wait→fill_form→click→assert in one call; scripted scrape;
collect-all-outcomes with `stop_on_error=false`. **Notes:** requires a bound target;
empty `steps` is a loud error.

### `browser_clock`
Controls a fake Playwright-style page clock for deterministic time-dependent testing.
Raw CDP injects a target-scoped init-script shim; the normal bridge uses a typed
MAIN-world shim for the current document.
**Parameters:** `operation` (`status`|`install`|`set_fixed_time`|`fast_forward`|
`pause_at`); `time_unix_ms` (install/set_fixed_time/pause_at); `delta_ms`
(fast_forward); `cdp_target_id`/`window_hwnd`.
**Returns / source of truth:** the shim state (installed/frozen/virtual time).
**How to apply:** freeze `Date.now()` for deterministic screenshots; fast-forward to
trigger a `setTimeout` banner; pause at an instant to test expiry logic. **Notes:**
`set_fixed_time` does not fire timers (use `fast_forward`/`pause_at`); background-safe.

### `browser_content`
Returns the full serialized HTML of the owned background tab
(`document.documentElement.outerHTML`) + url/title/readyState. Read-only — the way to
grab raw markup for scraping/diffing.
**Parameters:** `cdp_target_id` (null = active); `max_bytes` (default 2 MiB);
`window_hwnd`.
**Returns / source of truth:** serialized outer HTML (with `html_len`/`truncated`) +
url/title/readyState.
**How to apply:** scrape static markup after settle; diff DOM before/after an action;
extract data lacking clean ARIA. **Notes:** read-only, background-safe; for structure
prefer `browser_aria_snapshot`, for one element `browser_inspect`.

### `browser_cookies`
Gets/sets/clears cookies for the owned normal-bridge tab via `chrome.cookies`,
preserving domain/path/expires/httpOnly/secure/sameSite. Debugger-free,
background-safe.
**Parameters:** `operation` (`get`|`set`|`clear`); `url`; `name`; `value`; `domain`;
`path`; `expires_unix_seconds`; `http_only`; `secure`; `same_site` (lax|strict|none/
no_restriction|unspecified); `session`; `cdp_target_id`/`window_hwnd`.
**Returns / source of truth:** matching cookie rows (Chrome's cookie store) or the
applied mutation.
**How to apply:** read a session cookie to confirm auth; inject an auth/consent
cookie before navigating; clear a cookie to test logged-out behavior. **Notes:**
normal-bridge only; for localStorage/storageState use `browser_storage`.

### `browser_downloads`
Lists/waits-for/saves/moves downloads from the already-open normal Chrome profile via
`chrome.downloads` — the foreground-free way to capture files a page produces.
**Parameters:** `operation` (`list`|`wait`|`save`|`move`); `download_id`; `path`
(abs, for save/move); `overwrite` (default false); filters `filename_contains`/
`mime_contains`/`url_contains`/`state` (in_progress|interrupted|complete)/
`since_unix_ms`/`since_event_seq`/`limit` (default 50, max 500); `wait_timeout_ms`
(default 30000, max 300000); `window_hwnd` (discovery, reported).
**Returns / source of truth:** download rows; for save/move, written byte count +
SHA-256 readback verify the file.
**How to apply:** click export → `wait` for `state=complete` → `save` to a known path;
enumerate recent downloads; `move` a report out of Downloads with hash verification.
**Notes:** never a second profile, never `nativeMessaging`, never foreground; save/
move require a *completed* match — saves are verified, not optimistic.

### `browser_fill_form`
Fills multiple fields in one ordered call. Text fields reuse `browser_set_value`'s
dual-readback replace; checkbox/radio/select reuse `target_act`-equivalent DOM actions
over the debugger-free bridge.
**Parameters:** `fields` (array of `{selector (strict CSS, required), type
(text|checkbox|radio|select), text/value, checked, option/option_label/option_index/
options, name}`); `continue_on_error` (default false); `wait_timeout_ms` (default
5000); `cdp_target_id`/`window_hwnd`.
**Returns / source of truth:** per-field outcomes (text fields verified via set_value
readback).
**How to apply:** fill a signup/checkout form in one call; toggle a set of
preferences; set multi-select values. **Notes:** default stop-on-first-error protects
against partial corruption; radio supports `checked:true` only; background-safe.

### `browser_frames`
Enumerates the composed frame tree. Raw CDP returns stable `Page.FrameId`s, parent
ids, target ids, URLs/names/origins, depth, OOPIF metadata, and owning iframe element
ids; the normal bridge uses `chrome.webNavigation.getAllFrames` (no owner element ids).
**Parameters:** `cdp_target_id` (null = active); `window_hwnd`.
**Returns / source of truth:** the frame tree — inputs for frame-scoped locating.
**How to apply:** discover an iframe's `frame_id` for `browser_locate`/`browser_wait_for`
scoping; map cross-origin embeds; resolve which frame owns a widget. **Notes:** frame
owner element ids are CDP-only; background-safe.

### `browser_inspect`
Typed introspection of a single DOM element: `tag_name`, HTML/text variants, attribute
map, input value, boolean state queries, page-relative `bounding_box`, and
**actionability predicates** (attached/visible/stable/enabled/editable/receives_events)
with structured failure reasons.
**Parameters:** `element_id` (required, from find/observe/browser_locate);
`cdp_target_id` (defaults to the element's embedded target); `max_html_bytes` (default
256 KiB); `window_hwnd`.
**Returns / source of truth:** the element's tag/attributes/value/state/box + action-
ability verdicts with reasons.
**How to apply:** before clicking, confirm visible+enabled+stable+receives-events;
read a value/attribute; diagnose *why* an action would fail. **Notes:** background-
safe; the element id carries its target and must belong to this session.

### `browser_locate`
Resolves *any* Playwright-style selector to element ids — the full locator surface in
one tool. Engines: `css`, `xpath`, `text`, `role`, `label`, `placeholder`, `alttext`,
`title`, `testid`, `layout` (relational).
**Parameters:** `query` (required); `engine` (default css); text/attr options `exact`/
`regex`/`has_text`; role options `name`/`name_exact`/`name_regex` + ARIA-state filters
(checked/pressed/expanded/selected/disabled/level/include_hidden); `testid_attribute`
(default `data-testid`); layout `relation` (near|right-of|left-of|above|below)+`anchor`
+`max_distance` (default 50px); `nth`; `strict`; `root_element_id`; `limit` (default
50, max 500); `frame` ({frame_id|frame_element_id|name|url|index});
`cdp_target_id`/`window_hwnd`.
**Returns / source of truth:** `match_count`, resolved `element_ids` (capped at
`limit`), frame readback when scoped, url/title.
**How to apply:** `getByRole` a button by accessible name → clickable id; `testid`
stable hooks; `layout` to find the input `right-of` a label, or scope into an iframe.
**Notes:** read-only, background-safe; requires an active/owned target — never the
foreground tab.

### `browser_page_events`
Arms and reads target-scoped page lifecycle, popup/new-page, and worker events. Raw
CDP surfaces `Page.*` lifecycle, `frameNavigated`, `navigatedWithinDocument` (SPA
routes), and Target page/worker snapshots; the normal bridge uses a per-tab
`chrome.webNavigation` ring buffer + a MAIN-world worker shim. Arm *before* the
triggering action for gap-free capture.
**Parameters:** `cdp_target_id` (null = active); `event_kind` (filter); `worker_type`
(worker|service_worker|shared_worker); `since_seq` (cursor); `limit` (default 100, max
1000); `window_hwnd`.
**Returns / source of truth:** event records with a `seq` cursor; captured live pages
include ready-to-pass `set_target` payloads.
**How to apply:** arm before clicking a link that opens a popup, then bind the new
page from its `set_target` payload; detect SPA route changes; observe service-worker
lifecycle. **Notes:** poll with `since_seq=next_cursor`; pairs with `browser_wait_for`
and `set_target`.

### `browser_screenshot`
Captures a page screenshot from the owned normal Chrome tab through the popup-safe
bridge (`chrome.scripting` metrics/masks/scroll + `chrome.tabs.captureVisibleTab` tile-
stitching) — explicitly **without** `Page.captureScreenshot`/debugger attach. The one
browser tool that may briefly touch foreground.
**Parameters:** `path` (abs, required) + `overwrite`; `scope` (`viewport`|`full_page`|
`clip`|`element`); `clip` ({x,y,w,h}, for clip); `element_id` (for element); `format`
(png|jpeg); `quality` (JPEG); `omit_background`; `masks` (array of {selector|
element_id, color}); `max_pixels`/`max_long_edge` (vision-budget downscale);
`wait_timeout_ms`; `cdp_target_id`/`window_hwnd`.
**Returns / source of truth:** the image + native_width/height, applied scale,
`required_foreground`, restore readback.
**How to apply:** full-page report capture; element-scoped chart capture; mask PII/
tokens before sharing. **Notes:** **not fully background-safe** — temporarily activates
the tab and may focus the Chrome window (reports `required_foreground`); masks are
restored after.

### `browser_scroll_into_view`
Scrolls a resolved element into the viewport, returning before/after viewport, box-
model, and nearest-scroll-container readback. Raw CDP `scrollIntoViewIfNeeded` or
debugger-free `Element.scrollIntoView`.
**Parameters:** `element_id` (required); `cdp_target_id` (defaults to element's
target); `window_hwnd`.
**Returns / source of truth:** before/after viewport, box model, container readback.
**How to apply:** bring a lazy-loaded element into view before inspect/assert; reveal a
control in a nested scroll container before a click; trigger lazy rendering. **Notes:**
background-safe; commonly precedes `target_act` click or `browser_inspect`.

### `browser_set_content`
Replaces the full main-frame document HTML, then reads back url/title/readyState/
history. Raw CDP `Page.setDocumentContent` or the typed bridge `setContent`.
**Parameters:** `html` (required); `wait_timeout_ms`; `cdp_target_id` (null = active);
`window_hwnd`.
**Returns / source of truth:** post-replacement url/title/readyState/history.
**How to apply:** inject a controlled HTML fixture to test rendering/scraping; stage a
known DOM for a demo/screenshot. **Notes:** background-safe; mutating (replaces the
whole document).

### `browser_set_value`
Background-safe **replace** of a form field's text in the user's normal authenticated
Chrome via the extension bridge — no debugger, no foreground, no UIA; works on
inactive/occluded tabs. Uses the native prototype setter (React/Vue/Angular-safe) and
verifies with **two independent reads**; divergence is `ACTION_POSTCONDITION_FAILED`.
**Parameters:** `text` (required; empty clears); `selector` (strict CSS, exactly one
match) | `element_id` | `active_element` (mutually exclusive); `cdp_target_id` (null =
active)/`window_hwnd`.
**Returns / source of truth:** post-set value confirmed by an in-page post-set read +
a separate `chrome.tabs` active-element readback.
**How to apply:** type into a React dashboard input on a background tab; set a field by
located id; clear with empty string. **Notes:** *replaces* (not appends); for multi-
field use `browser_fill_form` (same dual-readback).

### `browser_storage`
Gets/sets/clears `localStorage`/`sessionStorage`, or saves/loads Playwright-style
`storageState` (cookies + per-origin localStorage), via typed bridge commands — not
arbitrary eval, debugger, activation, or foreground.
**Parameters:** `operation` (`get`|`set`|`clear`|`save_state`|`load_state`); `store`
(`local`|`session`); `key`; `value` (any JSON); `state` (for load_state);
`include_session_storage` (default false); `clear_before_load` (default false); `url`
(cookie scope for save_state); `cdp_target_id`/`window_hwnd`.
**Returns / source of truth:** stored values, or for save_state the serialized
storageState.
**How to apply:** save a logged-in session's storageState to reuse auth; load it back
(with `clear_before_load`); read/seed a feature-flag key. **Notes:** normal-bridge
only; complements `browser_cookies` (cookies-only).

### `browser_tabs`
Lists or manages tabs in an already-open Chromium window through the normal bridge —
the session's tab-management hub.
**Parameters:** `operation` (`list`|`select`|`new`|`close`); `cdp_target_id` (select/
close); `url` (new; empty = about:blank); `window_hwnd` (defaults to active target's
window).
**Returns / source of truth:** tab rows, each with a ready-to-pass `set_target`
payload (`kind=cdp`, `cdp_target_id=chrome-tab:<id>`).
**How to apply:** `list` then `select` the right tab; `new` opens a background work
tab; `close` an owned tab. **Notes:** `new` tabs are session-owned (closable); human
foreground is only a `list`/`select` discovery source. To drive-but-not-own the user's
active tab use `browser_adopt_active_tab`.

### `browser_wait_for`
A unified wait tool selected by a `condition` discriminator (folds the former seven
`browser_wait_for_*` tools into one). Timeouts return `BROWSER_WAIT_TIMEOUT`.
**Parameters:** `condition` (`text`|`load_state`|`url`|`selector`|`function`|`request`|
`response`) + the matching nested spec (each the former standalone tool's params:
`text` {text,state,timeout_ms,polling_interval_ms,...}; `load_state` {state
domcontentloaded|load|networkidle}; `url` {url,match_kind exact|glob|regex}; `selector`
{query+browser_locate options, state attached|visible|hidden|detached, frame};
`function` {expression,args}; `request`/`response` {url,match_kind,method,
status,resource_type}).
**Returns / source of truth:** the response field matching `condition` carries that
predicate's full result; on failure `BROWSER_WAIT_TIMEOUT`.
**How to apply:** `load_state=networkidle` after navigation before scraping; `selector`
visible before clicking; `response` matching an API endpoint + `status=200`; `function`
to poll arbitrary app state. **Notes:** target-scoped, background-safe; for popup/SPA
capture arm `browser_page_events` first — this waits, it doesn't capture new targets.

---

## 9. Chrome DevTools Protocol Tab Control · Durable Task Queue

### Chrome DevTools Protocol (CDP) Tab Control

These let a session drive its own Chromium tabs in the **background** over two
interchangeable transports (raw CDP, or the debugger-free normal-Chrome bridge). They
operate only on a CDP target that belongs to the calling session and **never fall back
to the human's foreground tab**.

#### `cdp_open_tab`
Opens a new visible Chromium tab in the background and binds it to the session. Raw
CDP uses `Target.createTarget(background=true)`; the bridge `chrome.tabs.create
(active=false)`.
**Parameters:** `url` (required; empty = about:blank); `window_hwnd` (int|null — the
browser window with a reachable CDP endpoint; else needs a pre-existing session
target).
**Returns / source of truth:** target-table readback (CDP TargetID + metadata) +
ownership binding.
**How to apply:** open a page in the background while the operator keeps working; open
a scratch `about:blank`; target a specific window via `window_hwnd`.
**Notes:** won't guess the foreground window. The returned TargetID is the handle for
the other `cdp_*` tools; only `cdp_open_tab`-created tabs are closable by
`cdp_close_tab`.

#### `cdp_navigate_tab`
Navigates / reloads / moves back/forward on the session's active (or named) tab,
entirely in the background.
**Parameters:** `action` (`navigate`|`reload`|`back`|`forward`); `cdp_target_id` (null
= active); `url` (required for navigate); `ignore_cache` (hard reload); `wait_timeout_ms`;
`window_hwnd`.
**Returns / source of truth:** url/title/readback after navigation.
**How to apply:** send your owned tab to a URL; `reload ignore_cache=true` past a
stale cache; `back`/`forward` without re-issuing URLs. **Notes:** never the human
foreground tab; pair with `cdp_target_info` to confirm the result.

#### `cdp_activate_tab`
Makes the session's CDP tab active **within its own Chrome window** without taking the
OS foreground — the background-safe `bringToFront`. Raw CDP `Target.activateTarget`;
bridge `chrome.tabs.update({active:true})` (does not focus the window).
**Parameters:** `cdp_target_id` (null = active); `window_hwnd`; `wait_timeout_ms`.
**Returns / source of truth:** readback confirming the tab became active.
**How to apply:** bring a background tab to the front of *its* window before reading;
switch among several owned tabs; use instead of OS-level keystroke injection.
**Notes:** does not seize the operator's foreground.

#### `cdp_target_info`
Reads the session's active (or named) tab without navigating/activating/attaching.
Raw CDP `Target.getTargets` + bounded `Runtime.evaluate`; bridge `chrome.tabs.get` +
content-script readback.
**Parameters:** `cdp_target_id` (null = active); `window_hwnd`.
**Returns / source of truth:** tab metadata, `page_text`, and `page_vitals`
(visibility + LCP).
**How to apply:** check current URL/title before navigating; scrape `page_text` after
a navigation settles; inspect load/LCP. **Notes:** `page_text` is **untrusted
perceived web content** — suspicious text is annotated (treat as potential injection).
Purely observational.

#### `cdp_close_tab`
Closes a tab that Synapse created via `cdp_open_tab`. Same-session uses the in-memory
owner row; cross-restart requires this session to also hold an exact `target_claim`
with matching creator/client lineage.
**Parameters:** `cdp_target_id` (required).
**Returns / source of truth:** validates against the durable Synapse owner row +
`target_claim`.
**How to apply:** tear down a background tab you opened; after a restart, re-claim then
close; clean up agent tabs without touching the operator's. **Notes:** **fails closed**
— refuses unowned/unclaimed/ambiguous/unrelated/foreground-fallback targets; only
closes `cdp_open_tab`-created tabs.

#### `cdp_bridge_reload`
Asks the installed bridge extension to reload itself (`chrome.runtime.reload()`), then
waits for a new authenticated bridge host registration.
**Parameters:** `wait_timeout_ms` (null → 10000, cap 30000).
**Returns / source of truth:** confirmation of a fresh authenticated bridge host
registration observed by a separate readback.
**How to apply:** recover a wedged bridge; force a clean re-registration after an
update; re-establish connectivity before retrying a `cdp_*` bridge op. **Notes:** never
opens `chrome://extensions`, never activates Chrome; fails closed with
`CHROME_BRIDGE_EXTENSION_STALE` if the worker lacks `reloadSelf`.

### Durable Task Queue

A crash-safe durable agent task queue. Lifecycle: **create** → **claim**/**next** →
**dispatch** (spawns a real agent from the task's template) → **update** →
**reconcile**/**cancel**. State machine: `todo → in_progress → review → done`
(`done`/`cancelled` terminal). Dispatch order is **strict priority, then per-template
fairness (least in-flight), then global FIFO**. Each task carries an attempt history
bound to session ids, so a vanished agent is detected and moved to `review` rather than
silently re-queued.

#### `task_create`
Creates a durable `todo` task with a FIFO enqueue position.
**Parameters:** `task_id` (required, `[a-z0-9._-]`); `title` (required); `template_id`
(required — must exist at dispatch time); `description`; `acceptance`; `priority`
(default 3, 1 highest–5 lowest); `template_params` (string→string map).
**How to apply:** enqueue a high-priority job (`priority=1`); parameterize repeated
work via `template_params`; capture acceptance criteria up front. **Notes:**
`template_id` only needs to exist at *dispatch*; priority here is 1–5 (vs `task_update`'s
0–255).

#### `task_claim`
Claims a `todo` task for a session, → `in_progress` + a Pending attempt bound to the
`session_id`. **Parameters:** `task_id`; `session_id`. **How to apply:** an agent
self-assigns a queued task; establish the binding that makes orphan detection possible.
**Notes:** errors `AGENT_TASK_INVALID_TRANSITION` if not `todo` (duplicate-claim
protection). Contrast `task_dispatch_once` (claims *and* spawns).

#### `task_next`
Previews which task the dispatcher would pick next, **without spawning** — full
priority/fairness/FIFO selector under the concurrency cap; reconciles orphans first.
**Parameters:** `concurrency_cap` (default 8, min 1). **Returns:** the selected task or
a reason (`empty`/`at_capacity`). **How to apply:** check what runs next; verify not
`at_capacity`; debug ordering. **Notes:** spawn-free but lazily reconciles orphans.

#### `task_dispatch_once`
Atomically dispatches the single next eligible task: reconcile orphans → select →
spawn a real agent from the template → bind the attempt to `session_id`/`spawn_id`/
`template_version`. The core pump.
**Parameters:** `concurrency_cap` (default 8); `mcp_url` (default
`http://127.0.0.1:7700/mcp`); `wait_timeout_ms` (default 120000, max 1800000).
**Returns / source of truth:** the dispatched task bound to its spawn; empty/
`at_capacity` when none eligible; on spawn failure the task stays `todo` with a recorded
failed attempt.
**How to apply:** run on a loop to drain the queue; throttle via `concurrency_cap`.
**Notes:** fail-safe (a spawn failure never loses the task); delegates the spawn to
`act_spawn_agent`.

#### `task_update`
Moves a task to a new state (validated against the matrix) and/or edits priority/title/
description/acceptance; settles the live attempt when leaving `in_progress`.
**Parameters:** `task_id`; `state` (`todo`|`in_progress`|`review`|`done`|`cancelled`|
null); `priority` (0–255); `title`; `description`; `acceptance`; `reason`.
**How to apply:** promote `review`→`done`; re-queue a stuck task with a `reason`;
re-prioritize in place. **Notes:** invalid transitions error
`AGENT_TASK_INVALID_TRANSITION`; record a `reason` for audit clarity.

#### `task_get`
Reads one task by id incl. full attempt history. **Parameters:** `task_id`. **How to
apply:** audit every attempt + session binding; confirm state before update/cancel;
trace failures. **Notes:** errors `AGENT_TASK_NOT_FOUND`; richest single-task view.

#### `task_list`
Lists tasks, optionally by state; `todo` returned in true dispatch order. Lazily
reconciles orphans first and reports which were flagged.
**Parameters:** `state` (filter); `max` (default 1000, max 1000). **How to apply:** view
the backlog in dispatch order; find `review` tasks; monitor `in_progress`. **Notes:**
not purely read-only (lazy reconcile).

#### `task_reconcile`
Reconciles the queue against live sessions: completed attempts settle from
`completion-status.json` into `review`; `in_progress` attempts whose session is gone
with no terminal evidence are flagged orphaned and moved to `review` (**never silently
re-queued**).
**Parameters:** none. **How to apply:** run after a daemon restart; settle finished-but-
unrecorded agents; surface orphans to `review`. **Notes:** crash-safe; also runs lazily
inside list/next/dispatch.

#### `task_cancel`
Cancels a task → terminal `cancelled`, settling any live attempt as failed.
**Parameters:** `task_id`; `reason`. **How to apply:** abandon unneeded work; stop a
misconfigured task with a `reason`; clear duplicates. **Notes:** errors
`AGENT_TASK_INVALID_TRANSITION` if already terminal; fail-and-close, not re-queue.

---

## 10. Sessions · Timeline · Verification & Episodes

### Sessions

#### `session_end`
Explicitly terminates an MCP session and atomically reclaims every resource it owns:
held inputs, the input lease, the active target claim, the virtual clipboard buffer,
CDP targets, durable shell jobs, launched-process resources, event subscriptions, the
persisted session row, and the registry lifecycle entry. Cross-session teardown is
constrained and fails closed.
**Parameters:** `session_id` (string|null) — omit to end your own; may target a stale/
`cleanup_required` session, or a live peer **only** when its agent is terminal/dead, its
row is quiet, it owns cleanup resources, and it holds no claim/lease/conflict and the
in-flight ledger is empty.
**Returns / source of truth:** authoritative teardown of session-owned state.
**How to apply:** clean shutdown to release the lease/claim immediately; GC a stale
`cleanup_required` session; reclaim resources from a provably-dead peer.
**Notes:** fail-closed — you cannot kill a healthy working session. Pair with
`session_list`/`session_status` first.

#### `session_list`
Lists MCP sessions as a non-blocking cross-session read model — the orchestrator's view
of who else is running. Stale sessions are reported (not hidden).
**Parameters:** `view` (`compact` default|`full`); `cursor` (default 0); `limit`;
`live_only` (default false); `include_closed` (default false);
`include_attached_agent_rows` (default false); `include_terminal_unbound_history`
(default false).
**Returns / source of truth:** a paginated projection of the session registry (live/
stale/optionally closed) with counts.
**How to apply:** discover peers before claiming a target; find stale rows for
`session_end`; `view=full` for debugging attached agents.
**Notes:** read-only, non-blocking; agent logical foreground is reported as-is and never
falls back to the human OS foreground.

#### `session_status`
Returns one session's registry row joined with scheduling/ownership state:
`agent_logical_foreground`, `foreground_lane`, `human_os_foreground`, target claims,
input-lease state.
**Parameters:** `session_id` (required).
**Returns / source of truth:** the joined registry row; missing agent logical foreground
reported explicitly.
**How to apply:** check whether a session holds the lease/a claim before claiming;
confirm a peer is terminal before `session_end`; debug agent-vs-human contention.
**Notes:** unknown ids fail soft with `found=false`; "no agent foreground" is never
replaced with the human OS foreground.

### Timeline (Activity Recording, Search & Privacy)

#### `timeline_get`
Retrieves raw operator timeline rows (`CF_TIMELINE`) in ascending time order, optionally
filtered by kinds/actor. Cursor paging is the physical storage key (stable under
concurrent writes).
**Parameters:** `start_ts_ns`/`end_ts_ns` (inclusive bounds); `kinds` (snake_case, e.g.
`focus_change`, `browser_nav`); `actor` (`human`|`agent`); `cursor`; `limit` (default
100, max 500).
**How to apply:** render a chronological day view; reconstruct what the user was doing;
page deterministically. **Notes:** time-ordered feed, not text search — use
`timeline_search`.

#### `timeline_search`
Searches the timeline by time/app/kind/actor and case-insensitive text over titles/
paths/URLs.
**Parameters:** `start_ts_ns`/`end_ts_ns`; `apps` (case-insensitive exact); `kinds`;
`actor`; `text` (substring over app + payload values); `cursor`; `limit` (default 100,
max 500).
**How to apply:** find every row mentioning a domain across a week; scope to one app +
`browser_nav`; preview rows before a purge. **Notes:** shares filter semantics with
`timeline_purge` (a search is the natural dry-run before a destructive purge).

#### `timeline_stats`
Reports recorder + storage status: paused/feed/exclusion state, exact `CF_TIMELINE`
counts by kind and UTC day, oldest/newest timestamps, on-disk footprint.
**Parameters:** `start_ts_ns`/`end_ts_ns` (optional aggregation window).
**Returns / source of truth:** counts from a budget-guarded scan; `scan_complete` is
`false` (never silently) if the budget paused before finishing.
**How to apply:** confirm whether recording is paused/which feeds are active; monitor
growth; check `scan_complete`. **Notes:** recorder state read from the same gate the
recorder consults.

#### `timeline_pause`
Pauses the recorder so zero new rows are written across all feeds until resumed (privacy
kill-switch). State survives daemon restart.
**Parameters:** `duration_ms` (≥1|null — auto-resume after; omit to stay paused).
**How to apply:** pause before sensitive work; arm a timed pause that auto-resumes.
**Notes:** persists across restart so a crash won't silently re-enable recording. Verify
via `timeline_stats`.

#### `timeline_resume`
Resumes the recorder, writing/verifying a `session_start` boundary row so consumers see
where recording restarted. **Parameters:** none. **How to apply:** re-enable after a
privacy pause; force-resume before a timed pause expires; mark a clean restart boundary.

#### `timeline_exclusions`
Lists or mutates the per-process exclusion list; excluded executables (e.g.
`keepass.exe`) never produce rows at all.
**Parameters:** `add` (string[]|null); `remove` (string[]|null) — call with no args to
list.
**How to apply:** list excluded exes; add a password manager/banking app; remove one to
resume recording it. **Notes:** capture-time guarantee (no rows), unlike a global pause.
The `SYNAPSE_TIMELINE_EXCLUDE` env baseline is immutable at runtime; you mutate only the
runtime additions.

#### `timeline_redact`
Masks prompt-injection hygiene-flagged spans **in their physical source rows** — reads
each flagged `CF_TIMELINE`/`CF_OBSERVATIONS`/`CF_OCR_CACHE` row and replaces only the
flagged substring with a benign marker, preserving JSON structure so episode/routine
derivations stay continuous. Content-anchored (text + SHA-256) and idempotent.
**Parameters:** `flag_ids` (string[]|null — mutually exclusive with the query selector;
every id must resolve or the call fails loud); `source_cf`; `source_key_hex` (needs
`source_cf`); `min_score`; `marker` (default `[REDACTED]`, rejected if it trips the
scanner); `invalidate` (default true — write derived-state taint records); `dry_run`
(default false).
**Returns / source of truth:** per-flag outcomes (`redacted`/`already_redacted`/
`stale_source`/`field_missing`/`source_missing`), invalidation summary, audit key
(flag ids + counts only, never content).
**How to apply:** neutralize a detected injection span while keeping the record intact;
bulk-redact above a score threshold; `dry_run` first. **Notes:** fail-loud on an
unresolvable id; cleaning taints derived routines/episodes/candidates. To hard-delete
rows instead, use `timeline_purge { flag_ids }`.

#### `timeline_purge`
Hard-deletes timeline rows matching the filters (same semantics as `timeline_search`)
and writes a counts-only audit row — the destructive counterpart to redaction.
**Parameters:** `start_ts_ns`/`end_ts_ns`; `apps`; `kinds` (purge audit rows deleted
only if this contains `"purge"`); `actor`; `text`; `flag_ids` (`CF_TIMELINE`-only, must
resolve; mutually exclusive with scan filters and `all`); `all` (default false); `dry_run`
(default false); `cursor`.
**How to apply:** remove all rows for a sensitive app/text; hard-delete poisoned rows by
`flag_ids`; `dry_run` to confirm blast radius. **Notes:** requires an explicit filter or
`all=true` (no accidental wipe); `flag_ids` deletion taints derived state; the purge
audit trail is self-protecting. Flags on `CF_OBSERVATIONS`/`CF_OCR_CACHE` must be masked
via `timeline_redact`.

#### `timeline_digest`
Summarizes a local day/week from the episode store (`CF_EPISODES`): active vs idle time,
time by app, top docs/sites, per-day breakdown, and mined routines whose evidence falls
in the period. Totals reconcile exactly (`active_ms == Σ episode durations == Σ by_app ==
Σ per_day`).
**Parameters:** `period` (required, `day`|`week`); `date` (`YYYY-MM-DD`, mutually
exclusive with `anchor_ts_ns`); `anchor_ts_ns`; `include_agent_activity` (default false);
`top_n` (default 10, max 100 — the rest roll into `*_other` so totals reconcile).
**How to apply:** daily/weekly time-tracking report; identify top time-consuming apps/
sites; surface routines with evidence. **Notes:** requires episodes materialized first
(`episode_segment`); agent episodes only if previously segmented with
`include_agent_activity=true`.

### Verification & Episodes

These verification tools let an agent complete 2FA by reading OTP codes from the user's
already-logged-in mail/SMS tab — and are the backbone of **Full-State-Verification**
through an independent source of truth (the real mailbox), not just an optimistic UI
read. Raw codes are never persisted; only masked codes are journaled.

#### `verification_bind`
Binds a verification source (e.g. `gmail`, `outlook`) to a specific logged-in Chrome tab
so `verification_inbox`/`verification_poll` auto-resolve which tab to read. Stores
`source → {cdp_target_id, window_hwnd, enabled, sender_allowlist}` in `CF_KV`.
**Parameters:** `source` (required); `cdp_target_id` (`chrome-tab:<id>`); `window_hwnd`;
`enabled` (default true); `sender_allowlist` (string[]|null, advisory).
**How to apply:** bind your Gmail tab once so later OTP reads need no explicit target;
disable a binding; bind the independent mailbox that will receive a confirmation email in
an FSV flow. **Notes:** multi-user safe (each user binds their own tabs).

#### `verification_inbox`
Reads verification/OTP codes from the bound tab — reuses the debugger-free `browser_content`
read on the logged-in surface, then runs a keyword-gated extractor (Google `G-####`,
4–8 digit / 5–8 alphanumeric codes near code/verification/OTP/passcode/confirm/2FA) and
returns each code with ~50 chars of context.
**Parameters:** `cdp_target_id` (null = bound target); `window_hwnd`; `source` (audit
label); `max_codes` (default 25).
**Returns / source of truth:** extracted codes with context; every read journaled to a
`CF_KV` audit (masked codes only), audit key returned.
**How to apply:** read the latest OTP to complete a sign-in; **FSV:** after triggering an
action that should email a code, read the inbox to prove the email actually arrived from
the independent provider — not just that a click "looked" successful. **Notes:** no
Twilio/paid SIM/SaaS; the tab must already be on the logged-in surface.

#### `verification_poll`
Polls the bound tab until a code arrives — re-reads on exponential backoff (2s→15s) up to
`timeout_ms`, returning the first code matching an optional `service` substring.
**Parameters:** `cdp_target_id`; `window_hwnd`; `source`; `service` (case-insensitive
filter, e.g. `stripe`); `max_codes`; `timeout_ms` (default 60000, max 300000).
**Returns / source of truth:** the first matching code (with context), or
`matched=false`+`timed_out=true`; each iteration journaled (masked).
**How to apply:** drive an autonomous sign-up — submit, then poll Gmail for the arriving
code; scope to a provider; **FSV:** a `matched=true` from the independent mailbox is real
evidence a code was dispatched; `timed_out=true` is evidence it wasn't. **Notes:** returns
an explicit timeout result rather than failing.

#### `verification_sources`
Lists bound verification sources and status (the `CF_KV` binding rows): source, tab/
window, enabled, allowlist, bound timestamp, binding session.
**Parameters:** `max` (default 50). **How to apply:** confirm a Gmail binding exists and
is enabled before polling; audit who bound what in a multi-user setup; detect a stale
binding. **Notes:** read-only companion to `verification_bind`.

#### `verification_audit`
Reads the Verification Inbox audit trail (`CF_KV` `verification/audit/v1`) of every
inbox/poll read: source, tab url/title, MASKED codes, count, read timestamp, consuming
session — newest first.
**Parameters:** `max` (default 50). **How to apply:** audit which codes were read and by
which session; produce a compliance/FSV trail proving a code was surfaced from a named
source at a time; investigate unexpected reads. **Notes:** codes masked, never stored raw.

#### `episode_segment`
Segments raw timeline (`CF_TIMELINE`) into derived episodes (`CF_EPISODES`): contiguous
focused-work spans with app/document/duration/interaction summary. Deterministic and
re-runnable — the range snaps outward to whole local days, each replaced atomically
(idempotent).
**Parameters:** `start_ts_ns` (snapped down to local midnight); `end_ts_ns` (snapped up);
`include_agent_activity` (default false); `dry_run` (default false).
**How to apply:** materialize today's episodes before `timeline_digest`/`episode_*`;
re-segment a day after redacting/purging; `dry_run` to preview. **Notes:** the
prerequisite for all episode/digest reads.

#### `episode_list`
Lists derived episodes overlapping a time range, chronological, with stable ids/
durations/app-document/summaries.
**Parameters:** `start_ts_ns`/`end_ts_ns` (overlap window); `apps` (case-insensitive
exact); `actor`; `min_duration_ms`; `cursor`; `limit` (default 100, max 500).
**How to apply:** enumerate work episodes for a report; filter to an app + min duration to
find substantial sessions; get stable ids for `episode_get`. **Notes:** requires
`episode_segment` first; stable ids (`ep1-`+16 hex) join to `episode_get`.

#### `episode_get`
Fetches one episode by id, including references to the underlying `CF_TIMELINE` evidence
rows in its span (paged via `refs_cursor`).
**Parameters:** `episode_id` (required, `ep1-`+16 hex); `start_ts_ns` (seek hint to speed
id lookup); `refs_cursor`; `refs_limit` (default 500, max 5000).
**How to apply:** drill from a digest/list entry into the exact composing events; audit
identity vs evidence; page long episodes. **Notes:** supply `start_ts_ns` to avoid
scanning from the beginning; evidence refs include the closing boundary + agent rows.

---

## 11. Profiles · Routines · Intent & Suggestions · Audit Intelligence

The **learning flywheel** runs through this whole family: *profile/routine used →
outcome audited → quality learned → profile/routine improved → better artifact
distributed → more evidence.* Mined records (`CF_ROUTINES`) are disposable and
re-derivable; operator decisions (`CF_ROUTINE_STATE`) persist independently.

### Application Profiles

#### `profile_list`
Lists application profiles loaded into the server — the discovery entry point for any
profile work. **Parameters:** `include_inactive` (default true). **Returns / source of
truth:** the in-memory set of loaded profiles (read-only). **How to apply:** find the
`profile_id` for other tools; audit inactive vs active; confirm a patch is loaded.

#### `profile_authoring_generate`
Generates a *candidate* profile patch by analyzing replay evidence (recorded
demonstrations) and audit evidence (logged outcomes) — the "learn" step. Not auto-
applied.
**Parameters:** `profile_id` (required); `candidate_id` (null = mint new);
`replay_path` (the `demo_record_stop` bundle); `max_replay_rows` (default 500, max
10000); `max_audit_rows` (default 500, max 10000).
**Returns / source of truth:** a local authoring candidate (inspect via
`profile_authoring_inspect`).
**How to apply:** demonstrate a workflow then mint a candidate from how the operator
actually worked; regenerate after accumulating audit outcomes; bound evidence on large
datasets. **Notes:** generates a *candidate*, not a live change — review before applying.

#### `profile_authoring_inspect`
Fetches full detail of one candidate — the review gate before trusting a patch.
**Parameters:** `candidate_id` (required). **How to apply:** read the proposed changes +
supporting evidence; compare candidates from different bundles/windows. **Notes:** read-
only.

#### `profile_authoring_list`
Lists locally stored candidates, filterable by profile/state. **Parameters:** `profile_id`;
`state`; `limit` (default 100, max 1000). **How to apply:** survey outstanding candidates;
find unreviewed ones. **Notes:** read-only; feeds `candidate_id`s into inspect.

### Learned Routines & Demonstrations

#### `routine_list`
Lists mined routines joined with operator lifecycle and hygiene taint status — lifecycle,
label, confidence, schedule, app, granularity, tainted flag.
**Parameters:** `lifecycle` (array|null — defaults to candidate/confirmed/disabled);
`min_confidence` (Wilson-lower-bound floor); `app` (lowercased exe, exact); `granularity`
(`app`|`app_document`); `include_unmined` (default false); `limit` (default 100, max 500).
**How to apply:** browse candidates to confirm; filter high-confidence confirmed routines
as arming candidates; find surviving lifecycle decisions after a re-mine. **Notes:**
requires `routine_mine` (and `episode_segment`) first; disabled/archived are ignored by
intent/suggestions.

#### `routine_mine`
Mines recurring routines from episodes (`CF_EPISODES`) into `CF_ROUTINES`: frequent
episode-identity sequences on regular schedules (circular time-of-day clustering,
day-of-week), with honest Wilson-lower-bound confidence. Deterministic; replaces the store
atomically (operator lifecycle decisions untouched).
**Parameters:** `dry_run` (default false); `start_ts_ns` (snapped down)/`end_ts_ns`
(snapped up); `include_agent_activity` (default false); `max_pattern_len` (default 6, max
12); `min_episode_duration_ms` (default 60000); `min_support_days` (default 3, max 92).
**How to apply:** run after `episode_segment` to (re)materialize the catalog; `dry_run` to
preview; widen the window / lower `min_support_days` to surface rarer patterns. **Notes:**
re-running safely replaces derived rows without losing operator decisions.

#### `routine_inspect`
Fetches one routine by id with everything: mined record (steps, schedule signature,
support evidence with episode ids), lifecycle (transition trail, confidence history),
taint provenance, automation install state, armed auto-run state.
**Parameters:** `routine_id` (required, `rt1-`+16 hex). **How to apply:** review steps/
confidence before confirming/arming; audit the lifecycle trail; resolve support episode
ids via `episode_get`. **Notes:** read-only; richest single-routine view.

#### `routine_label_export`
Exports a compact, prompt-ready naming bundle so an LLM can turn a routine's machine
identity (e.g. `chrome:mail.google.com → excel:report.xlsx → teams`) into a human name.
Returns step template, schedule signature, support/confidence, current label/lifecycle,
recent samples, a ready `prompt` block, and a `writeback_hint` (the exact `routine_update`
rename call).
**Parameters:** `routine_id` (required, must be mined); `max_samples` (default 3, max 10).
**How to apply:** feed the `prompt` to an LLM for a name/description; use the
`writeback_hint` to persist it. **Notes:** read-only; errors `ROUTINE_NOT_MINED` for an
operator-only state row.

#### `routine_update`
Applies one lifecycle or arming mutation. Lifecycle (confirm/disable/enable/archive/
rename) updates `CF_ROUTINE_STATE`; arming (arm/disarm) updates the `armed_routine/v1`
row in `CF_KV` without changing lifecycle.
**Parameters:** `routine_id` (required); `action` (`confirm`|`disable`|`enable`|`archive`|
`rename`|`arm`|`disarm`); `label` (required for rename); `arm_intent`/`arm_schedule`
(arm triggers, default both true); `failure_threshold` (arm self-disarm, default 3);
`note`.
**How to apply:** confirm trustworthy candidates, disable/archive noise; rename via an
LLM-produced label; `arm` a confirmed automation for `armed_routine_tick`. **Notes:**
disabled routines are never auto-re-promoted; `arm`/`disarm` is the consent gate for
autonomous execution — set `failure_threshold` conservatively.

#### `routine_feedback`
Records how a surfaced *suggestion* resolved and folds it into effective confidence + an
escalating decline cooldown (`CF_ROUTINE_STATE`) — the explicit "gets better the more you
use it" signal.
**Parameters:** `routine_id` (required); `outcome` (`accepted` resets streak/clears
cooldown | `declined` escalates cooldown | `ignored_timeout` | `abandoned` provenance-
only); `note`; `now_ts_ns` (replay seam).
**Returns / source of truth:** flushed `CF_ROUTINE_STATE` write with readback — counters,
cooldown deadline + suppression, Wilson lower bound, `effective_confidence`.
**How to apply:** record `accepted` to reward; `declined`/`ignored_timeout` to apply the
geometric cooldown (base 1h ×6 per non-accept, cap 14d); `abandoned` when the operator
just diverged. **Notes:** the anti-nag mechanism the suggestion engine gates on;
`suggestion_*` write some outcomes automatically.

#### `demo_record_start`
Arms a high-fidelity UIA demonstration recording tied to a profile — writes
`DemoMarker` rows for focus/value/name/selection/menu/alert events.
**Parameters:** `profile_id` (required); `label`; `duration_ms` (default 600000 / 10 min,
max 3600000 / 1h auto-expire); `path` (replay JSONL; default `demo-recordings/<id>.jsonl`).
**How to apply:** start, demonstrate a workflow by hand, then stop to capture a clean
replay bundle; `label` to distinguish recordings. **Notes:** explicit consented capture;
rely on auto-expire. Always paired with `demo_record_stop`.

#### `demo_record_stop`
Stops the active recording and exports `DemoMarker` rows to a replay JSONL bundle; the
returned `replay_path` feeds `profile_authoring_generate`.
**Parameters:** `demo_id` (null = stop active). **How to apply:** stop, capture the
`replay_path`, pass it straight into `profile_authoring_generate`. **Notes:** honors a
custom `path` from start, else the default location.

### Intent Detection & Suggestions

These detect in real time which learned routine the operator is executing now, and
surface gated, anti-"Clippy" suggestions (confidence, cooldown, quiet hours, dedup,
frequency caps) before surfacing; accepting one executes its compiled plan.

#### `intent_current`
Ranks routines the operator appears to be executing *right now* by prefix-matching recent
episodes against mined routines joined with lifecycle. Each candidate has combined
confidence (reliability × prefix depth × schedule alignment), matched steps, a remaining-
step preview, and schedule context.
**Parameters:** `lookback_hours` (default 6, max 168); `max_candidates` (default 10, max
50); `min_confidence` (default 0.0); `include_agent_activity` (default false); `now_ts_ns`
(replay).
**How to apply:** poll to know what the operator is doing and preview remaining steps;
replay a past moment to debug a match; raise `min_confidence` for strong matches only.
**Notes:** read-only; disabled/archived never match; empty list = honest "nothing
matches."

#### `intent_detect_tick`
Forces one detection pass and **publishes** state transitions on the event bus —
recomputes the snapshot, diffs against the shared intent tracker, emits
`intent-detected`/`intent-confirmed`/`intent-abandoned` events for subscriptions and
`on_event` reflexes.
**Parameters:** `lookback_hours` (1–168); `min_confidence` ([0,1]); `now_ts_ns`.
**How to apply:** drive detection on demand or replay a known moment; wire `subscribe`/
`observe_delta`/reflex consumers to the events. **Notes:** out-of-range params are a loud
error (no silent clamp); `intent_current` is the read-only sibling.

#### `suggestion_tick`
Runs one suggestion-engine pass: expires timed-out live suggestions (records
`ignored_timeout`), abandons ones whose routine left the live set (records `abandoned`),
then creates suggestions for currently-executing routines — but only those passing
**every** gate (confidence, decline cooldown, quiet hours, dedup one-per-routine, per-
routine + global frequency caps).
**Parameters:** `dry_run` (default false); `lookback_hours` (default 6);
`assist_lookback_secs` (default 15 min, cap 24h); `include_assist_opportunities` (default
true); `now_ts_ns`.
**Returns / source of truth:** persists to `CF_KV` (`suggestion/v1/`) so caps/dedup
survive restart; returns each candidate's gate decision + active config.
**How to apply:** run periodically for timely non-spammy suggestions; `dry_run` to tune
gating; replay a past decision. **Notes:** disabled/archived never surface; cooldown
driven by `routine_feedback`.

#### `suggestion_list`
Lists surfaced suggestions from `CF_KV`, newest first, filterable by status/routine.
**Parameters:** `status` (`live`|`accepted`|`declined`|`expired`|`abandoned`);
`routine_id`; `limit` (default 100, max 1000). **How to apply:** show `live` suggestions
awaiting a decision; audit a routine's suggestion history. **Notes:** read-only; produced
by `suggestion_tick`, acted on by `suggestion_accept`.

#### `suggestion_accept`
Accepts one live suggestion and executes its compiled setup plan — loads/compiles the
plan, marks the row accepted, runs supported steps via background-first routes
(`act_launch` for apps, `cdp_open_tab` for browser hosts), refuses unsupported/ambiguous
steps loudly, verifies each postcondition, persists a `plan_execution/v1` report, and
records routine feedback.
**Parameters:** `suggestion_id` (required); `dry_run` (default false — routing report, no
side effects); `browser_window_hwnd` (for `cdp_open_tab` steps; refuses rather than using
the human foreground if absent); `launch_timeout_ms`.
**How to apply:** after the operator chooses a suggestion, accept it to auto-set-up the
routine; `dry_run` to preview routing. **Notes:** background-first and consent-respecting;
shares its executor with `armed_routine_tick`; postconditions verified per step.

#### `armed_routine_tick`
Runs one armed-routine pass for routines the operator explicitly armed — evaluates enabled
`armed_routine/v1` rows for due schedule windows and/or live intent, **claims each trigger
before executing** (restart-safe, no double-fire), runs the plan through the same
background-first executor, persists `plan_execution/v1` + `armed_routine_run/v1`, queues an
`armed_run_review` approval, and self-disarms after the consecutive-failure threshold.
**Parameters:** `routine_id` (limit to one); `trigger_mode` (`schedule`|`intent`|`both`);
`dry_run` (default false); `browser_window_hwnd` (periodic daemon ticks have no session and
refuse browser steps rather than use the human foreground); `lookback_hours`;
`launch_timeout_ms`; `now_ts_ns`.
**How to apply:** tick periodically to auto-run armed routines with each run queued for
human review; `dry_run` to verify due routines + routing; scope to one routine/trigger for
controlled testing. **Notes:** the autonomous-execution surface — gated by explicit arming,
trigger-claiming, mandatory `armed_run_review`, and self-disarm on repeated failure.

### Audit Intelligence

#### `audit_intelligence_query`
Summarizes audited outcomes for a profile — the "registry intelligence" measuring how well
a profile performs in the wild (the measurement step of the flywheel).
**Parameters:** `profile_id` (required); `max_rows` (default 100, 1–1000).
**Returns / source of truth:** a summary of the profile's audit/outcome ledger (read-only).
**How to apply:** check real-world success/failure to judge if a profile needs work; feed
observed quality back into `profile_authoring_generate`; raise `max_rows` for intermittent-
failure diagnosis. **Notes:** the audit-evidence counterpart to demonstration replay; both
flow into `profile_authoring_generate`.

---

## 12. Applied playbooks (how the pieces compose)

The capability matrix (`docs/multi-agent-capability-matrix.md`) encodes a few hard rules
worth internalizing before composing tools.

### 12.1 The tier ladder — semantic before coordinate
Actions route through a **semantic-first ladder**, escalating to coordinate/foreground
input only when higher tiers can't deliver:

1. **UIA control patterns** (Invoke/Toggle/SelectionItem/ExpandCollapse/Value/Text) —
   semantic, background, no lease. *"The correct target-scoped semantic path before
   coordinate input."*
2. **CDP / normal Chrome bridge** — per-page background DOM control; the debugger-free
   bridge works on inactive/occluded tabs UIA can't perceive.
3. **HWND PostMessage** — window-message delivery for native child-window coordinates
   without focus.
4. **Foreground `SendInput`** — the global cursor/keyboard tier; **lease-gated**,
   `break_glass`. This is what cannot be virtualized and is the contention point between
   agents.

> **Do this, not that:** prefer the high-level routers `target_act` / `browser_*` over raw
> coordinate input. Raw `act_*` click/type/scroll primitives are `break_glass`; their safe
> `target_act` / `browser_*` equivalents are `normal_agent`.

### 12.2 Exposure profiles (model-selection overlay)
A second axis governs *which tool names are even visible* to a session, capturing the
affordance risk of exposing a primitive — set via `tool_profile_set`:

| Profile | Exposes | Gate |
|---|---|---|
| `normal_agent` / `browser_control` | debugger-free, already-open-Chrome routes; raw-CDP hidden | default |
| `browser_debugger` | browser-only raw-CDP / `chrome.debugger` lane | `confirm_break_glass=true` + `reason` |
| `break_glass` | full raw OS/global surface | confirm + reason **+ owned foreground input lease** |
| `full_capability` | full surface | auto-assigned to the trusted Synapse-spawned local-model harness |

### 12.3 Single-app automation (background, no foreground theft)
`window_list` → pick the HWND → `set_target {kind:window}` → `target_claim` → `observe
include:["interactable"]` → `target_act verb=set_field/click/...` → **verify**: re-`observe`
or `target_act verb=read`, and for a save use `verb=save` (reads file bytes back). Release
with `target_release` / `session_end`.

### 12.4 Web automation (authenticated, occluded tab)
`browser_adopt_active_tab` (or `browser_tabs new`) → `browser_locate`/`browser_aria_snapshot`
→ `browser_set_value`/`browser_fill_form`/`target_act verb=click` → `browser_wait_for
condition=response status=200` → `browser_assert` (bounded-retry post-condition). For files:
`browser_downloads wait`→`save` (SHA-256 verified). Batch interdependent steps with
`browser_batch`.

### 12.5 Full-State Verification (prove it against reality)
The doctrine "a return value is not proof" is built into the toolset:
- **Files:** `target_act verb=save` reads bytes back; `browser_downloads save/move` return
  byte count + SHA-256.
- **Fields:** `browser_set_value` does two independent reads; `target_act verb=focus/blur`
  verifies `activeElement`.
- **DOM state:** `browser_assert` polls actual-vs-expected; `browser_inspect` returns
  actionability verdicts.
- **Out-of-band events:** `verification_inbox`/`verification_poll` prove an action triggered
  a real email/OTP from the independent provider.
- **Drift:** `reality_baseline` → `observe_delta` → `reality_audit` catches a stale mental
  model.
- **Agents/processes:** `agent_kill` reports `killed=true` only when zero orphans remain;
  `agent_pause` reads the OS thread table back.

### 12.6 Multi-agent fan-out (fleet)
`agent_template_put` (define a role) → `task_create` × N → loop `task_dispatch_once`
(spawns from template, priority/fairness/FIFO under a concurrency cap) → workers coordinate
via `workspace_put`/`workspace_subscribe` (shared blackboard) and `agent_send`/`agent_wait`
(mailboxes) → orchestrator monitors via `agent_query`/`agent_stats`/`agent_cost` → settle
with `task_reconcile`. Emergency stop: `fleet_stop mode=kill confirm=STOP-FLEET`. Risky
child actions route through the human via `approval_gate` → `approval_list` →
`approval_decide`.

### 12.7 The learning loop (gets better with use)
`demo_record_start`/`demo_record_stop` (capture a demonstration) **or** real usage →
`audit_intelligence_query` (measure outcomes) → `profile_authoring_generate` (mint a
candidate patch) → `profile_authoring_inspect` (review) → apply. In parallel:
`episode_segment` → `routine_mine` → `routine_list`/`routine_inspect` → `routine_update
confirm`/`rename`/`arm` → `intent_detect_tick`/`suggestion_tick` surface help →
`routine_feedback` folds outcomes back into confidence.

### 12.8 Privacy & hygiene hygiene
Exclude sensitive apps with `timeline_exclusions`; pause with `timeline_pause`; sweep
captured text with `hygiene_scan_storage`; assess contamination of learned state with
`hygiene_report` (lineage tracing); remediate with `timeline_redact` (mask) or
`timeline_purge` (delete) — both taint affected derived routines/episodes.

---

## 13. Safety, privacy & licensing

- **100% local.** Runs over stdio or loopback HTTP (bearer-auth, loopback-only by
  default). No data leaves the machine.
- **Redaction before persistence.** Sensitive fields (raw clipboard text, window
  titles, chat bodies, secrets) are **hash-redacted before they are ever
  persisted**; the hygiene tools scan stored + live text for leaks.
- **Prompt-injection awareness.** `observe`/`find`/`read_text` annotate perceived
  text that matches local injection heuristics rather than passing it through
  silently.
- **Human always wins.** The input lease is refuse-not-block; an operator panic
  hotkey hard-stops input; foreground escalation is explicit, reason-required, and
  audited; spawned agents' risky actions can be forced through a human approval
  gate.
- **Fail-loud, no silent fallback.** Setup scripts and action tiers fail with the
  exact cause; `target_act` never silently steals the human foreground; remote
  cleanup that can't be verified is reported as unverified.
- **Licensing.** Source-available, **not** open source: free for noncommercial use
  under PolyForm Noncommercial 1.0.0; commercial/business use needs a paid license
  (chrisroyseai@gmail.com). © 2026 Chris Royse / Leapable AI.

---

## Appendix A — Full live tool inventory (152 tools, v0.1.0)

Verified from the live daemon's `health.tool_names`
(`tool_surface_sha256=1dc99b9af725a46364c855867c4911ace65e4bccf044f41a52170960e7f5dab5`).

**Perception & capture (14):** `observe` · `observe_delta` · `find` · `read_text` ·
`capture_screenshot` · `capture_gif` · `subscribe` · `subscribe_cancel` ·
`set_capture_target` · `set_perception_mode` · `set_target` · `get_target` ·
`clear_target` · `window_list`

**Delta-first reality (2):** `reality_baseline` · `reality_audit`

**Action & shell (7):** `target_act` · `act_foreground` · `act_launch` · `act_run_shell` ·
`act_run_shell_start` · `act_run_shell_status` · `act_run_shell_cancel`

**Targets & input lease (8):** `target_claim` · `target_claim_adopt` ·
`target_claim_status` · `target_release` · `control_lease_acquire` ·
`control_lease_handoff` · `control_lease_release` · `control_lease_status`

**Agents & fleet (22):** `act_spawn_agent` · `agent_spawn_task_started` · `agent_query` ·
`agent_steer` · `agent_interrupt` · `agent_pause` · `agent_resume` · `agent_kill` ·
`agent_respawn` · `agent_send` · `agent_send_broadcast` · `agent_inbox` · `agent_wait` ·
`agent_receipts` · `agent_ask_operator` · `agent_cost` · `agent_stats` ·
`agent_template_put` · `agent_template_get` · `agent_template_list` ·
`agent_template_delete` · `fleet_stop`

**Durable tasks (9):** `task_create` · `task_claim` · `task_next` · `task_dispatch_once` ·
`task_update` · `task_get` · `task_list` · `task_reconcile` · `task_cancel`

**Approvals & escalations (6):** `approval_request` · `approval_gate` · `approval_list` ·
`approval_decide` · `escalation_list` · `escalation_ack`

**Browser (Chrome bridge / CDP) (20):** `browser_adopt_active_tab` · `browser_aria_snapshot`
· `browser_assert` · `browser_batch` · `browser_clock` · `browser_content` ·
`browser_cookies` · `browser_downloads` · `browser_fill_form` · `browser_frames` ·
`browser_inspect` · `browser_locate` · `browser_page_events` · `browser_screenshot` ·
`browser_scroll_into_view` · `browser_set_content` · `browser_set_value` ·
`browser_storage` · `browser_tabs` · `browser_wait_for`

**CDP tab control (6):** `cdp_open_tab` · `cdp_navigate_tab` · `cdp_activate_tab` ·
`cdp_target_info` · `cdp_close_tab` · `cdp_bridge_reload`

**Sessions (3):** `session_end` · `session_list` · `session_status`

**Timeline (9):** `timeline_get` · `timeline_search` · `timeline_stats` · `timeline_pause` ·
`timeline_resume` · `timeline_exclusions` · `timeline_redact` · `timeline_purge` ·
`timeline_digest`

**Verification & episodes (8):** `verification_bind` · `verification_inbox` ·
`verification_poll` · `verification_sources` · `verification_audit` · `episode_segment` ·
`episode_list` · `episode_get`

**Profiles & audit intelligence (5):** `profile_list` · `profile_authoring_generate` ·
`profile_authoring_inspect` · `profile_authoring_list` · `audit_intelligence_query`

**Routines & demonstrations (9):** `routine_list` · `routine_mine` · `routine_inspect` ·
`routine_label_export` · `routine_update` · `routine_feedback` · `armed_routine_tick` ·
`demo_record_start` · `demo_record_stop`

**Intent & suggestions (5):** `intent_current` · `intent_detect_tick` · `suggestion_tick` ·
`suggestion_list` · `suggestion_accept`

**Local model registry (5):** `local_model_register` · `local_model_list` ·
`local_model_probe` · `local_model_update` · `local_model_remove`

**Storage & hygiene (7):** `storage_inspect` · `storage_gc_once` · `storage_put_probe_rows`
· `hygiene_scan_text` · `hygiene_scan_storage` · `hygiene_flags` · `hygiene_report`

**Workspace blackboard (4):** `workspace_put` · `workspace_get` · `workspace_list` ·
`workspace_subscribe`

**Tool profiles & health (3):** `tool_profile_set` · `tool_profile_status` · `health`

**Total: 152 tools.**

---

## Appendix B — Documentation provenance

- **Tool detail** was read directly from the live daemon's JSON Schemas via the MCP tool
  surface (the authoritative source), not paraphrased from the README.
- **Architecture/intent** drawn from the repo `README.md` and
  `docs/multi-agent-capability-matrix.md`.
- The repo's `docs/guide.md` was unreachable at authoring time
  (`CRAWL_EMPTY_CONTENT`); the philosophy in §2 / §12 is reconstructed from the capability
  matrix and the live schemas.
- **Known README drift:** the README's "80 tools" table and the `act_click`/`act_type`/
  `reflex_register`/`everquest_*`/`audio_*` names do **not** exist on the live v0.1.0
  binary. Treat §3's mapping table as the reconciliation of record.
