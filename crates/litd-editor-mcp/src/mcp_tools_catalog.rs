//! Default MCP domain tool catalog for issue #1145.

#[path = "mcp_tools_catalog_editor_session.rs"]
mod mcp_tools_catalog_editor_session;
#[path = "mcp_tools_catalog_harness.rs"]
mod mcp_tools_catalog_harness;
#[path = "mcp_tools_catalog_project.rs"]
mod mcp_tools_catalog_project;

use super::{
    McpToolDomainGroup,
    mcp_tools_builders::{domain, mut_tool, read_tool},
};

pub(super) fn default_domains() -> Vec<McpToolDomainGroup> {
    vec![
        domain(
            "terrain_world",
            "Terrain and world-building tools",
            918,
            &[801],
            &["editor.world"],
            "egui://editor.world",
            &["litd.editor.world"],
            "litd.editor.world.read_world",
            &[
                "docs/readme/04-editor.png",
                "docs/readme/ED02-terrain-editor.png",
                "docs/readme/ED11-world-view.png",
            ],
            vec![
                mut_tool(
                    "editor.world.paint_tiles",
                    "Paint tiles, cliffs, water, and pathing",
                    "egui://editor.world/paint_tiles",
                    "litd.editor.world.read_world",
                ),
                mut_tool(
                    "editor.world.bulk_edit_terrain",
                    "Run bulk terrain and world-object operations",
                    "egui://editor.world/bulk_edit_terrain",
                    "litd.editor.world.read_world",
                ),
                mut_tool(
                    "editor.world.place_actor_region_camera",
                    "Place doodads, destructibles, regions, and cameras",
                    "egui://editor.world/place_actor_region_camera",
                    "litd.editor.world.read_world",
                ),
                mut_tool(
                    "editor.world.set_start_locations",
                    "Configure player start locations",
                    "egui://editor.world/set_start_locations",
                    "litd.editor.world.read_world",
                ),
                read_tool(
                    "editor.world.read_world",
                    "Read lowered terrain, doodads, regions, cameras, and starts",
                    "egui://editor.world/read_world",
                ),
            ],
        ),
        domain(
            "object_game_data",
            "Object and gameplay-data tools",
            919,
            &[802, 933, 972],
            &["editor.objects", "editor.rpg", "editor.economy"],
            "egui://editor.objects",
            &[
                "litd.editor.objects",
                "litd.editor.rpg",
                "litd.editor.economy",
            ],
            "litd.editor.objects.read_object_data",
            &[
                "docs/readme/04-editor.png",
                "docs/readme/ED03-object-editor.png",
                "docs/readme/GP09-inventory.png",
            ],
            vec![
                mut_tool(
                    "editor.objects.copy_base_object",
                    "Copy units, abilities, heroes, items, buffs, and upgrades from base data",
                    "egui://editor.objects/copy_base_object",
                    "litd.editor.objects.read_object_data",
                ),
                mut_tool(
                    "editor.objects.apply_object_delta",
                    "Apply typed object-editor deltas",
                    "egui://editor.objects/apply_object_delta",
                    "litd.editor.objects.read_object_data",
                ),
                mut_tool(
                    "editor.rpg.upsert_gameplay_tables",
                    "Upsert RPG progression, scarcity, and full-loot gameplay tables",
                    "egui://editor.objects/upsert_gameplay_tables",
                    "litd.editor.objects.read_object_data",
                ),
                read_tool(
                    "editor.objects.read_object_data",
                    "Read object definitions, RPG tables, and economy rules",
                    "egui://editor.objects/read_object_data",
                ),
            ],
        ),
        domain(
            "trigger_runtime",
            "Trigger, ECA, and runtime-system tools",
            920,
            &[803, 804],
            &["editor.triggers", "editor.runtime"],
            "egui://editor.triggers",
            &["litd.editor.triggers", "litd.editor.runtime"],
            "litd.editor.triggers.read_trigger_runtime",
            &[
                "docs/readme/04-editor.png",
                "docs/readme/ED04-trigger-editor.png",
            ],
            vec![
                mut_tool(
                    "editor.triggers.upsert_variable",
                    "Create or update typed trigger variables",
                    "egui://editor.triggers/upsert_variable",
                    "litd.editor.triggers.read_trigger_runtime",
                ),
                mut_tool(
                    "editor.triggers.upsert_eca_graph",
                    "Author event, condition, and action graphs",
                    "egui://editor.triggers/upsert_eca_graph",
                    "litd.editor.triggers.read_trigger_runtime",
                ),
                mut_tool(
                    "editor.runtime.upsert_runtime_cue",
                    "Attach runtime timers, camera cues, fog, dialogs, and effects",
                    "egui://editor.triggers/upsert_runtime_cue",
                    "litd.editor.triggers.read_trigger_runtime",
                ),
                mut_tool(
                    "editor.runtime.import_sound",
                    "Import a decoded sound asset into the sound library",
                    "egui://editor.triggers/import_sound",
                    "litd.editor.runtime.read_sound_editor",
                ),
                mut_tool(
                    "editor.runtime.upsert_sound_variable",
                    "Create or update named sound variables and playback params",
                    "egui://editor.triggers/upsert_sound_variable",
                    "litd.editor.runtime.read_sound_editor",
                ),
                mut_tool(
                    "editor.runtime.preview_sound",
                    "Start, stop, or seek sound editor preview transport",
                    "egui://editor.triggers/preview_sound",
                    "litd.editor.runtime.read_sound_editor",
                ),
                read_tool(
                    "editor.triggers.read_trigger_runtime",
                    "Read trigger variables, ECA graphs, and runtime cues",
                    "egui://editor.triggers/read_trigger_runtime",
                ),
                read_tool(
                    "editor.runtime.read_sound_editor",
                    "Read sound library, named sound variables, trigger bindings, and preview transport",
                    "egui://editor.triggers/read_sound_editor",
                ),
            ],
        ),
        domain(
            "visual_story",
            "Visual-story and narrative tools",
            921,
            &[886, 1048, 1049, 1050, 1051, 1052, 1053, 1054],
            &["editor.story", "editor.lore"],
            "egui://editor.story",
            &["litd.editor.story", "litd.editor.lore"],
            "litd.editor.story.read_story",
            &[
                "docs/readme/02-storytelling.png",
                "docs/readme/ED07-cinematic-director.png",
                "docs/readme/GP10-dialogue.png",
                "docs/readme/GP11-quest.png",
                "docs/readme/S16-quest-designer.png",
            ],
            vec![
                mut_tool(
                    "editor.story.upsert_dialogue_quest",
                    "Author branching dialogue, quests, and character relationships",
                    "egui://editor.story/upsert_dialogue_quest",
                    "litd.editor.story.read_story",
                ),
                mut_tool(
                    "editor.story.stage_cinematic",
                    "Direct staging, mood, camera, and cinematic beats",
                    "egui://editor.story/stage_cinematic",
                    "litd.editor.story.read_story",
                ),
                mut_tool(
                    "editor.lore.upsert_lore_context",
                    "Ground lore constellations and surfaced story context",
                    "egui://editor.story/upsert_lore_context",
                    "litd.editor.story.read_story",
                ),
                mut_tool(
                    "editor.lore.upsert_lore_entry",
                    "Author structured world-bible entries with links, metadata, and timelines",
                    "egui://editor.story/upsert_lore_entry",
                    "litd.editor.story.read_story",
                ),
                mut_tool(
                    "editor.lore.build_relationship_graph",
                    "Build a navigable lore relationship graph from world-bible links",
                    "egui://editor.story/build_lore_relationship_graph",
                    "litd.editor.story.read_story",
                ),
                mut_tool(
                    "editor.lore.upsert_lore_surface",
                    "Surface lore through books, notes, inscriptions, dialogue, codex, regions, and props",
                    "egui://editor.story/upsert_lore_surface",
                    "litd.editor.story.read_story",
                ),
                mut_tool(
                    "editor.lore.query_canon",
                    "Search canon, flag contradictions, and answer grounded lore questions",
                    "egui://editor.story/query_lore_canon",
                    "litd.editor.story.read_story",
                ),
                mut_tool(
                    "editor.lore.co_write",
                    "Draft original lore grounded in canon, Ward-gated, and lowered to data",
                    "egui://editor.story/co_write_lore",
                    "litd.editor.story.read_story",
                ),
                mut_tool(
                    "editor.lore.generate_template",
                    "Generate original pantheon, cabal, myth, and fallen-empire lore templates",
                    "egui://editor.story/generate_lore_template",
                    "litd.editor.story.read_story",
                ),
                read_tool(
                    "editor.story.read_story",
                    "Read dialogue, quest, cinematic, lore, and world-bible state",
                    "egui://editor.story/read_story",
                ),
            ],
        ),
        domain(
            "vfx_particles",
            "VFX and particle-authoring tools",
            922,
            &[744, 1128],
            &["engine.vfx"],
            "egui://editor.vfx",
            &["litd.engine.vfx"],
            "litd.engine.vfx.read_vfx",
            &["docs/readme/09-vfx.png", "docs/readme/ED08-vfx-editor.png"],
            vec![
                mut_tool(
                    "engine.vfx.describe_effect_asset",
                    "Create an effect asset from a textual description",
                    "egui://editor.vfx/describe_effect_asset",
                    "litd.engine.vfx.read_vfx",
                ),
                mut_tool(
                    "engine.vfx.set_particle_stack",
                    "Set emitter stacks, curves, color ramps, and blend modes",
                    "egui://editor.vfx/set_particle_stack",
                    "litd.engine.vfx.read_vfx",
                ),
                mut_tool(
                    "engine.vfx.attach_effect",
                    "Attach effects to abilities, events, scene beats, or objects",
                    "egui://editor.vfx/attach_effect",
                    "litd.engine.vfx.read_vfx",
                ),
                read_tool(
                    "engine.vfx.read_vfx",
                    "Read effect assets, emitters, attachments, and budgets",
                    "egui://editor.vfx/read_vfx",
                ),
            ],
        ),
        domain(
            "render_materials",
            "Custom Rust renderer, material, animation, and scene tools",
            923,
            &[872, 1085, 1098, 1104],
            &["engine.render"],
            "egui://editor.render",
            &["litd.engine.render"],
            "litd.engine.render.read_render",
            &[
                "docs/readme/ED06-material-assets.png",
                "docs/readme/ED11-world-view.png",
                "docs/readme/ED12-play-topdown.png",
                "docs/readme/ED13-play-firstperson.png",
            ],
            vec![
                mut_tool(
                    "engine.render.set_pbr_material",
                    "Set stylized PBR material channels",
                    "egui://editor.render/set_pbr_material",
                    "litd.engine.render.read_render",
                ),
                mut_tool(
                    "engine.render.set_lighting_animation_post",
                    "Set lighting, animation blends, and post effects",
                    "egui://editor.render/set_lighting_animation_post",
                    "litd.engine.render.read_render",
                ),
                mut_tool(
                    "engine.render.compose_scene",
                    "Compose renderable scenes from lowered editor data",
                    "egui://editor.render/compose_scene",
                    "litd.engine.render.read_render",
                ),
                mut_tool(
                    "engine.render.set_shader_gallery",
                    "Pick curated stylized shaders and validate a WGSL escape",
                    "egui://editor.render/set_shader_gallery",
                    "litd.engine.render.read_render",
                ),
                mut_tool(
                    "engine.render.set_primitive_gallery",
                    "Build procedural blockout primitives with triangle, line, and point topology",
                    "egui://editor.render/set_primitive_gallery",
                    "litd.engine.render.read_render",
                ),
                mut_tool(
                    "engine.render.set_sprite_billboard_library",
                    "Set content-addressed sprite materials, sheets, and billboard placements",
                    "egui://editor.render/set_sprite_billboard_library",
                    "litd.engine.render.read_render",
                ),
                mut_tool(
                    "engine.render.set_hud_ui_builder",
                    "Set no-code HUD UI builder regions, widgets, labels, and policy-checked minimap markers",
                    "egui://editor.render/set_hud_ui_builder",
                    "litd.engine.render.read_render",
                ),
                read_tool(
                    "engine.render.read_render",
                    "Read render materials, lights, shaders, primitives, sprites, animation assignments, batches, and budgets",
                    "egui://editor.render/read_render",
                ),
            ],
        ),
        domain(
            "in_game_agents",
            "In-game agent binding tools",
            924,
            &[781, 860],
            &["editor.agents"],
            "egui://editor.agents",
            &["litd.editor.agents"],
            "litd.editor.agents.read_agents",
            &[
                "docs/readme/03-mcp-agent.png",
                "docs/readme/06-living-agents.png",
                "docs/readme/S17-agent-binding.png",
            ],
            vec![
                mut_tool(
                    "editor.agents.author_agent",
                    "No-code prompt, model, object, visual, and Ward authoring in one guarded action",
                    "egui://editor.agents/author_agent",
                    "litd.editor.agents.read_agents",
                ),
                mut_tool(
                    "editor.agents.bind_agent",
                    "Bind an AI agent brain to a world object",
                    "egui://editor.agents/bind_agent",
                    "litd.editor.agents.read_agents",
                ),
                mut_tool(
                    "editor.agents.set_prompt_model",
                    "Set prompt, model, personality, and activation policy",
                    "egui://editor.agents/set_prompt_model",
                    "litd.editor.agents.read_agents",
                ),
                mut_tool(
                    "editor.agents.set_ward_envelope",
                    "Configure Ward physics, visual, and behavior envelopes",
                    "egui://editor.agents/set_ward_envelope",
                    "litd.editor.agents.read_agents",
                ),
                read_tool(
                    "editor.agents.read_agents",
                    "Read agent bindings, prompts, models, and Ward envelopes",
                    "egui://editor.agents/read_agents",
                ),
            ],
        ),
        domain(
            "asset_pipeline",
            "AI asset-generation and ingest tools",
            925,
            &[782, 1098, 1104],
            &["editor.assets"],
            "egui://editor.assets",
            &["litd.editor.assets"],
            "litd.editor.assets.read_assets",
            &[
                "docs/readme/07-asset-pipeline.png",
                "docs/readme/ED06-material-assets.png",
            ],
            vec![
                mut_tool(
                    "editor.assets.generate_import_asset",
                    "Generate or import source art, models, textures, and rigs",
                    "egui://editor.assets/generate_import_asset",
                    "litd.editor.assets.read_assets",
                ),
                mut_tool(
                    "editor.assets.rig_texture_animate",
                    "Rig, texture, animate, and prepare gameplay-ready assets",
                    "egui://editor.assets/rig_texture_animate",
                    "litd.editor.assets.read_assets",
                ),
                mut_tool(
                    "editor.assets.conform_ingest_budget",
                    "Conform render budgets and ingest asset metadata to Calyx",
                    "egui://editor.assets/conform_ingest_budget",
                    "litd.editor.assets.read_assets",
                ),
                read_tool(
                    "editor.assets.read_assets",
                    "Read generated assets, import records, budgets, and Calyx ingest ids",
                    "egui://editor.assets/read_assets",
                ),
            ],
        ),
        mcp_tools_catalog_editor_session::editor_session_domain(),
        mcp_tools_catalog_project::project_playtest_domain(),
        mcp_tools_catalog_harness::fsv_introspection_domain(),
        mcp_tools_catalog_harness::agent_harness_domain(),
    ]
}
