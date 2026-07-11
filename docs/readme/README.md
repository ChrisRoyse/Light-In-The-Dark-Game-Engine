# README Visual Reference Index

This directory contains the image assets used by the repository root
[`README.md`](../../README.md). The root README remains the source of truth for
the full narrative, captions, and product vision. This file exists so agents can
quickly re-load the visual references after context compaction without guessing
which images matter for editor, game-view, renderer, MCP, and authoring work.

## Required Editor References

- [`ED11-world-view.png`](ED11-world-view.png) - primary bird-eye world view,
  mode tabs, hierarchy, inspector/tool panel, content browser, minimap, and AI
  co-author placement.
- [`ED01-editor-shell.png`](ED01-editor-shell.png) - dockable editor shell,
  real-time viewport, scene hierarchy, inspector, and content browser.
- [`ED09-test-in-editor.png`](ED09-test-in-editor.png) - play-in-editor loop,
  HUD, hot reload, and live debug expectations.
- [`ED12-play-topdown.png`](ED12-play-topdown.png) - top-down/ARPG play camera
  target when Playtest snaps from edit view into the game. BINDING (#1510):
  reference ONLY for render quality, top-down framing, scene readability, and HUD
  craft (health/mana orbs, action bar). The circular **Minimap**, the **Quest
  Tracker** panels, and the player **"Here"** marker visible in this artifact are
  OBSOLETE omniscient-navigation surfaces forbidden by the acquired-map doctrine
  (#944, #1510) and MUST NOT be implemented in packaged player runtime. A map UI
  is permitted only while a concrete acquired map artifact is being viewed.
- [`ED13-play-firstperson.png`](ED13-play-firstperson.png) - first-person play
  camera target for the same world and same playtest loop.

## Tool Surface References

- [`ED02-terrain-editor.png`](ED02-terrain-editor.png) - terrain sculpting,
  paint, doodads, regions, and brushes.
- [`ED03-object-editor.png`](ED03-object-editor.png) - WC3-style object and
  game-data editing.
- [`ED04-trigger-editor.png`](ED04-trigger-editor.png) - no-code
  Event/Condition/Action trigger authoring.
- [`ED05-ai-coauthor.png`](ED05-ai-coauthor.png) and
  [`03-mcp-agent.png`](03-mcp-agent.png) - shared human/AI capability layer and
  MCP-driven authoring.
- [`ED06-material-assets.png`](ED06-material-assets.png) - material, asset, and
  PBR look authoring.
- [`ED07-cinematic-director.png`](ED07-cinematic-director.png) - visual
  storytelling, staging, lighting, camera, and cinematic direction.
- [`ED08-vfx-editor.png`](ED08-vfx-editor.png) and [`09-vfx.png`](09-vfx.png) -
  particles, VFX curves, color ramps, and effect preview expectations.

## Game And System References

- [`07-asset-pipeline.png`](07-asset-pipeline.png) - text-to-playable asset
  generation pipeline.
- [`08-gameplay.png`](08-gameplay.png) - target game rendering and stylized
  real-time PBR direction.
- [`10-architecture.png`](10-architecture.png) - Calyx, engine, and editor
  separation.
- [`S17-agent-binding.png`](S17-agent-binding.png) - in-game agent binding
  surface.
- [`S16-quest-designer.png`](S16-quest-designer.png),
  [`GP10-dialogue.png`](GP10-dialogue.png), and [`GP11-quest.png`](GP11-quest.png)
  - story, dialogue, and quest authoring direction.

Gameplay screenshots that visually include a corner map, quest pin, route hint,
or marker are legacy composition references only. They are not permission to add
a default RPG map/minimap/GPS surface. Runtime RPG map access is governed by
#944 and must be source-gated through cartographer purchases, found/looted maps,
quest/archive/NPC/exploration knowledge, or equivalent authored state.

Concretely, `ED12-play-topdown.png` is the current worst offender: its pixels
carry a live circular minimap with markers, two quest-tracker panels, and a
player-position marker. Per the binding note on that entry (#1510), none of those
player-runtime elements may be reintroduced. The **editor-only** bird-eye world
overview (e.g. the minimap element described for `ED11-world-view.png`) is an
authoring affordance and is explicitly separate from — and must never leak into —
the packaged player runtime, where navigation is acquired-map-gated only.

### MUST-NOT list — packaged player runtime (BINDING, #944 / ADR-944 / #1510)

Regardless of what any legacy reference image in this directory depicts, the
packaged RPG player runtime MUST NOT implement:

- a built-in map, minimap, or world-map screen of any kind;
- a GPS-style live player-position dot/indicator ("Here" marker);
- quest pins, quest-tracker waypoint markers, or objective map markers;
- a route ribbon, path line, or turn-by-turn navigation overlay;
- automatic exploration-unlocked map coverage (free fog-of-war reveal into a
  player-facing map surface).

The ONLY permitted player-facing map UI is one shown while a concrete acquired
map artifact (cartographer purchase, found/looted map, quest/archive/NPC/
exploration knowledge) is actively being viewed, limited to that artifact's
authored scope and quality. Editor authoring overviews are creator tooling and
never ship as player HUD. Any reference image contradicting this list — ED12
foremost — is OBSOLETE on those elements and is a reference ONLY for render
quality, top-down framing, scene readability, and combat-HUD craft.

## Usage Rules For Agents

Before visual/editor/gameplay/render/MCP-surface work, inspect the relevant
images here and the corresponding root README section. These images are the
layout and quality floor, not proof that a new implementation works. Issue
closure still requires manual Synapse/computer-control FSV against the real
source of truth.

Operational state lives in GitHub issues. For this repo, agents must not use
Codex goal tools (`get_goal`, `create_goal`, `update_goal`) unless the operator
explicitly asks for that Codex feature. Treat Codex goal objective/resume state
as context only. If the raw `{"detail":"Bad Request"}` banner appears, follow
#1268 with bounded read-only diagnostics and continue through issue state; do
not directly edit Codex runtime SQLite. Agents must not terminate, restart,
close, or otherwise control user programs, terminal tabs, VS Code sessions,
browsers, other Codex sessions, or unrelated processes unless the operator
explicitly gives that process-control instruction in the current conversation.
