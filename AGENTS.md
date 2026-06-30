# AGENTS.md

## First Rules

- State lives in GitHub issues, not Codex goal state. Start with #780, follow
  #800, and keep the active issue updated.
- Treat Codex goal objective/resume state as context only. Do not call Codex
  goal tools (`get_goal`, `create_goal`, `update_goal`) for this repo unless
  the operator explicitly asks for that Codex feature. The raw
  `{"detail":"Bad Request"}` interruption is tracked in #1268.
- If that banner appears, do bounded read-only diagnostics against
  `C:\Users\hotra\.codex\logs_2.sqlite`, `goals_1.sqlite`, and current Codex
  feature/config state, then update #1268 and continue through GitHub issue
  state. Do not directly edit Codex runtime SQLite.
- Never terminate, restart, close, or otherwise control user programs,
  terminal tabs, VS Code sessions, browsers, other Codex sessions, or unrelated
  processes while handling #1268 unless the operator gives that explicit
  process-control instruction in the current conversation. Record suspected
  stale process state as evidence only.
- Keep diagnostics bounded: exact literals, targeted row IDs, count-first
  queries, short substrings, and limited output. Avoid broad recursive scans or
  giant diffs that can create large Codex protocol frames.

## Verification

- Full State Verification must be manual against reality via Synapse/computer
  control. Tests, logs, return values, generated screenshots, and scripts are
  supporting evidence only.
- For editor/window/visual work, bind to the exact live HWND, capture that
  target, manually inspect the saved bitmap, and separately read stats/logs and
  any persisted runtime state that can affect the UI.
- Review relevant `docs/readme/*.png` references before visual/editor/gameplay
  work; those images are the quality and layout floor.

## Engineering

- No mocks, no silent fallbacks, no workaround behavior. Fail loud with enough
  structured logging to identify the failing source of truth.
- Keep the worktree clean. Commit and push verified slices, then update the
  related issue with evidence paths, hashes, and source-of-truth readback.
- Use `scripts/check-format.ps1` as the repo format gate on Windows. Do not use
  root `cargo fmt --all -- --check` as the gate; it includes local Calyx path
  dependencies in one oversized rustfmt invocation and can fail with Windows
  `os error 206` before formatting is checked.
