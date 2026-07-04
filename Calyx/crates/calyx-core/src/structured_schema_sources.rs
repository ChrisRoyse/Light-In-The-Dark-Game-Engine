pub const ENGINE_STRUCTURED_SCHEMA_REQUIRED_SOURCE_PATHS: &[&str] = &[
    "crates/litd-editor/src/agent_latency_budget_store.rs",
    "crates/litd-editor/src/agent_skills_store.rs",
    "crates/litd-editor/src/asset_store.rs",
    "crates/litd-editor/src/asset_vault.rs",
    "crates/litd-editor/src/content_trust_store.rs",
    "crates/litd-editor/src/edit_from_play_store.rs",
    "crates/litd-editor/src/editor_preferences_store.rs",
    "crates/litd-editor/src/human_loop_store.rs",
    "crates/litd-editor/src/immersive_play_store.rs",
    "crates/litd-editor/src/in_context_feedback_store.rs",
    "crates/litd-editor/src/instant_play_store.rs",
    "crates/litd-editor/src/live_hot_reload_store.rs",
    "crates/litd-editor/src/main_editor_ai_coauthor_store.rs",
    "crates/litd-editor/src/main_editor_persistence.rs",
    "crates/litd-editor/src/mcp_agent_tools_store.rs",
    "crates/litd-editor/src/mcp_asset_tools_store.rs",
    "crates/litd-editor/src/mcp_harness_tools_store.rs",
    "crates/litd-editor/src/mcp_loopback_store.rs",
    "crates/litd-editor/src/mcp_object_tools_store.rs",
    "crates/litd-editor/src/mcp_project_competition_store.rs",
    "crates/litd-editor/src/mcp_project_delivery_store.rs",
    "crates/litd-editor/src/mcp_project_hub_store.rs",
    "crates/litd-editor/src/mcp_project_moderation_store.rs",
    "crates/litd-editor/src/mcp_project_multiplayer_store.rs",
    "crates/litd-editor/src/mcp_project_server_browser_store.rs",
    "crates/litd-editor/src/mcp_project_social_store.rs",
    "crates/litd-editor/src/mcp_project_tools_store.rs",
    "crates/litd-editor/src/mcp_project_updates_store.rs",
    "crates/litd-editor/src/mcp_render_tools_store.rs",
    "crates/litd-editor/src/mcp_story_tools_store.rs",
    "crates/litd-editor/src/mcp_trigger_tools_store.rs",
    "crates/litd-editor/src/mcp_vfx_tools_store.rs",
    "crates/litd-editor/src/mcp_world_tools_store.rs",
    "crates/litd-editor/src/play_responsiveness_store.rs",
    "crates/litd-editor/src/play_session_capture_store.rs",
    "crates/litd-editor/src/quick_share_store.rs",
    "crates/litd-editor/src/semantic_authoring_ops_store.rs",
    "crates/litd-editor/src/sound_editor_vault.rs",
    "crates/litd-editor/src/temporal_content_store.rs",
    "crates/litd-editor/src/vfx_library_store.rs",
    "crates/litd-editor/src/vfx_text_generation_store.rs",
    "crates/litd-editor/src/world_content_coverage_store.rs",
    "crates/litd-editor/src/world_creation_chunk_store.rs",
    "crates/litd-editor/src/world_creation_store.rs",
    "crates/litd-editor/src/world_graph_navigation_store.rs",
    "crates/litd-editor/src/world_memory_search_guard_store.rs",
    "crates/litd-editor/src/world_memory_store.rs",
    "crates/litd-engine/src/ai/behavior_tree_store.rs",
    "crates/litd-engine/src/ai/controller_store.rs",
    "crates/litd-engine/src/ai/perception_store.rs",
    "crates/litd-engine/src/nav/avoidance_store.rs",
    "crates/litd-engine/src/nav/path_store.rs",
    "crates/litd-engine/src/render/font_store.rs",
    "crates/litd-engine/src/render/text_shaping_store.rs",
    "crates/litd-engine/src/render/vfx/content_store.rs",
    "crates/litd-engine/src/stream/world_store.rs",
];

pub(crate) const OBJECT_SOURCES: &[&str] = &["crates/litd-editor/src/mcp_object_tools_store.rs"];
pub(crate) const ASSET_SOURCES: &[&str] = &[
    "crates/litd-editor/src/asset_store.rs",
    "crates/litd-editor/src/asset_vault.rs",
    "crates/litd-editor/src/mcp_asset_tools_store.rs",
];
pub(crate) const WORLD_SOURCES: &[&str] = &[
    "crates/litd-editor/src/mcp_world_tools_store.rs",
    "crates/litd-editor/src/world_content_coverage_store.rs",
    "crates/litd-editor/src/world_creation_chunk_store.rs",
    "crates/litd-editor/src/world_creation_store.rs",
    "crates/litd-editor/src/world_graph_navigation_store.rs",
    "crates/litd-editor/src/world_memory_search_guard_store.rs",
    "crates/litd-editor/src/world_memory_store.rs",
    "crates/litd-engine/src/stream/world_store.rs",
];
pub(crate) const NAV_SOURCES: &[&str] = &[
    "crates/litd-engine/src/nav/avoidance_store.rs",
    "crates/litd-engine/src/nav/path_store.rs",
];
pub(crate) const TRIGGER_SOURCES: &[&str] = &["crates/litd-editor/src/mcp_trigger_tools_store.rs"];
pub(crate) const STORY_SOURCES: &[&str] = &[
    "crates/litd-editor/src/mcp_story_tools_store.rs",
    "crates/litd-editor/src/temporal_content_store.rs",
];
pub(crate) const VFX_SOUND_SOURCES: &[&str] = &[
    "crates/litd-editor/src/mcp_vfx_tools_store.rs",
    "crates/litd-editor/src/sound_editor_vault.rs",
    "crates/litd-editor/src/vfx_library_store.rs",
    "crates/litd-editor/src/vfx_text_generation_store.rs",
    "crates/litd-engine/src/render/vfx/content_store.rs",
];
pub(crate) const AGENT_SOURCES: &[&str] = &[
    "crates/litd-editor/src/agent_latency_budget_store.rs",
    "crates/litd-editor/src/agent_skills_store.rs",
    "crates/litd-editor/src/main_editor_ai_coauthor_store.rs",
    "crates/litd-editor/src/mcp_agent_tools_store.rs",
];
pub(crate) const AI_BEHAVIOR_SOURCES: &[&str] = &[
    "crates/litd-engine/src/ai/behavior_tree_store.rs",
    "crates/litd-engine/src/ai/controller_store.rs",
    "crates/litd-engine/src/ai/perception_store.rs",
];
pub(crate) const PROJECT_SOURCES: &[&str] = &[
    "crates/litd-editor/src/content_trust_store.rs",
    "crates/litd-editor/src/mcp_loopback_store.rs",
    "crates/litd-editor/src/mcp_project_competition_store.rs",
    "crates/litd-editor/src/mcp_project_delivery_store.rs",
    "crates/litd-editor/src/mcp_project_hub_store.rs",
    "crates/litd-editor/src/mcp_project_moderation_store.rs",
    "crates/litd-editor/src/mcp_project_multiplayer_store.rs",
    "crates/litd-editor/src/mcp_project_server_browser_store.rs",
    "crates/litd-editor/src/mcp_project_social_store.rs",
    "crates/litd-editor/src/mcp_project_tools_store.rs",
    "crates/litd-editor/src/mcp_project_updates_store.rs",
    "crates/litd-editor/src/quick_share_store.rs",
];
pub(crate) const PLAYER_ECONOMY_SOURCES: &[&str] = &[
    "crates/litd-editor/src/mcp_project_competition_store.rs",
    "crates/litd-editor/src/mcp_project_multiplayer_store.rs",
    "crates/litd-editor/src/mcp_project_server_browser_store.rs",
    "crates/litd-editor/src/mcp_project_social_store.rs",
];
pub(crate) const EDITOR_SESSION_SOURCES: &[&str] = &[
    "crates/litd-editor/src/edit_from_play_store.rs",
    "crates/litd-editor/src/editor_preferences_store.rs",
    "crates/litd-editor/src/human_loop_store.rs",
    "crates/litd-editor/src/immersive_play_store.rs",
    "crates/litd-editor/src/instant_play_store.rs",
    "crates/litd-editor/src/live_hot_reload_store.rs",
    "crates/litd-editor/src/main_editor_persistence.rs",
    "crates/litd-editor/src/play_responsiveness_store.rs",
    "crates/litd-editor/src/play_session_capture_store.rs",
];
pub(crate) const AUTHORING_FEEDBACK_SOURCES: &[&str] = &[
    "crates/litd-editor/src/in_context_feedback_store.rs",
    "crates/litd-editor/src/mcp_harness_tools_store.rs",
    "crates/litd-editor/src/mcp_render_tools_store.rs",
    "crates/litd-engine/src/render/font_store.rs",
    "crates/litd-engine/src/render/text_shaping_store.rs",
];
pub(crate) const SEMANTIC_AUTHORING_SOURCES: &[&str] =
    &["crates/litd-editor/src/semantic_authoring_ops_store.rs"];
