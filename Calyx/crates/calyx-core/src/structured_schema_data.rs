use crate::structured_schema::{
    StructuredEntitySchema, StructuredFieldSchema, StructuredFieldTag, entity, field,
};
use crate::structured_schema_sources::*;

pub const ENGINE_STRUCTURED_SCHEMA_CATALOG_VERSION: u64 = 1;

pub const ENGINE_STRUCTURED_SCHEMA_REQUIRED_DOMAINS: &[&str] = &[
    "object",
    "terrain_world",
    "triggers_logic",
    "story_quest",
    "ai",
    "assets",
    "project_social",
    "editor_state",
    "players_economy",
];

pub(crate) fn engine_entities() -> Vec<StructuredEntitySchema> {
    vec![
        entity("object", "game_object", OBJECT_SOURCES, GAME_OBJECT_FIELDS),
        entity("assets", "asset", ASSET_SOURCES, ASSET_FIELDS),
        entity("terrain_world", "world_region", WORLD_SOURCES, WORLD_FIELDS),
        entity("terrain_world", "navigation", NAV_SOURCES, NAV_FIELDS),
        entity("triggers_logic", "trigger", TRIGGER_SOURCES, TRIGGER_FIELDS),
        entity("story_quest", "story_content", STORY_SOURCES, STORY_FIELDS),
        entity(
            "story_quest",
            "vfx_sound",
            VFX_SOUND_SOURCES,
            VFX_SOUND_FIELDS,
        ),
        entity("ai", "agent_runtime", AGENT_SOURCES, AGENT_FIELDS),
        entity("ai", "ai_behavior", AI_BEHAVIOR_SOURCES, AI_BEHAVIOR_FIELDS),
        entity(
            "project_social",
            "project_surface",
            PROJECT_SOURCES,
            PROJECT_FIELDS,
        ),
        entity(
            "players_economy",
            "player_economy",
            PLAYER_ECONOMY_SOURCES,
            PLAYER_ECONOMY_FIELDS,
        ),
        entity(
            "editor_state",
            "editor_session",
            EDITOR_SESSION_SOURCES,
            EDITOR_SESSION_FIELDS,
        ),
        entity(
            "editor_state",
            "authoring_feedback",
            AUTHORING_FEEDBACK_SOURCES,
            AUTHORING_FEEDBACK_FIELDS,
        ),
        entity(
            "assets",
            "semantic_authoring",
            SEMANTIC_AUTHORING_SOURCES,
            SEMANTIC_AUTHORING_FIELDS,
        ),
    ]
}

pub(crate) fn required_tags() -> &'static [StructuredFieldTag] {
    &[
        StructuredFieldTag::Numeric,
        StructuredFieldTag::Ordinal,
        StructuredFieldTag::Categorical,
        StructuredFieldTag::Bool,
        StructuredFieldTag::IdRef,
        StructuredFieldTag::Text,
        StructuredFieldTag::Vector,
        StructuredFieldTag::Temporal,
        StructuredFieldTag::Set,
        StructuredFieldTag::Hierarchical,
    ]
}

const GAME_OBJECT_FIELDS: &[StructuredFieldSchema] = &[
    field(
        "object_id",
        StructuredFieldTag::IdRef,
        true,
        "stable object id",
    ),
    field(
        "kind",
        StructuredFieldTag::Categorical,
        true,
        "unit item ability upgrade kind",
    ),
    field(
        "display_name",
        StructuredFieldTag::Text,
        true,
        "author visible name",
    ),
    field(
        "stats",
        StructuredFieldTag::Vector,
        true,
        "numeric gameplay stat vector",
    ),
    field(
        "cost",
        StructuredFieldTag::Numeric,
        false,
        "resource or shop cost",
    ),
    field(
        "tech_tree_refs",
        StructuredFieldTag::Set,
        false,
        "tech dependencies",
    ),
    field(
        "spawn_time",
        StructuredFieldTag::Temporal,
        false,
        "unit item ability spawn timestamp",
    ),
];
const ASSET_FIELDS: &[StructuredFieldSchema] = &[
    field(
        "asset_id",
        StructuredFieldTag::IdRef,
        true,
        "content addressed asset id",
    ),
    field(
        "source_uri",
        StructuredFieldTag::Text,
        true,
        "import source pointer",
    ),
    field(
        "modality",
        StructuredFieldTag::Categorical,
        true,
        "asset modality",
    ),
    field(
        "lod_level",
        StructuredFieldTag::Ordinal,
        false,
        "level of detail",
    ),
    field(
        "placement_refs",
        StructuredFieldTag::Set,
        false,
        "scene placements using asset",
    ),
    field(
        "metadata",
        StructuredFieldTag::Hierarchical,
        false,
        "asset metadata tree",
    ),
];
const WORLD_FIELDS: &[StructuredFieldSchema] = &[
    field(
        "region_id",
        StructuredFieldTag::IdRef,
        true,
        "world region id",
    ),
    field(
        "tile",
        StructuredFieldTag::Categorical,
        true,
        "tile or terrain category",
    ),
    field(
        "height",
        StructuredFieldTag::Numeric,
        false,
        "terrain height",
    ),
    field(
        "pathing_flags",
        StructuredFieldTag::Set,
        false,
        "walk build fly flags",
    ),
    field(
        "chunk_key",
        StructuredFieldTag::Hierarchical,
        true,
        "world chunk key",
    ),
    field(
        "weather_time",
        StructuredFieldTag::Temporal,
        false,
        "weather event time",
    ),
];
const NAV_FIELDS: &[StructuredFieldSchema] = &[
    field("navmesh_id", StructuredFieldTag::IdRef, true, "navmesh id"),
    field(
        "cell",
        StructuredFieldTag::Hierarchical,
        true,
        "grid cell coordinate",
    ),
    field(
        "cost",
        StructuredFieldTag::Numeric,
        true,
        "fixed point traversal cost",
    ),
    field(
        "blocked",
        StructuredFieldTag::Bool,
        true,
        "pathing blocked flag",
    ),
    field(
        "path_nodes",
        StructuredFieldTag::Vector,
        false,
        "ordered path nodes",
    ),
];
const TRIGGER_FIELDS: &[StructuredFieldSchema] = &[
    field("trigger_id", StructuredFieldTag::IdRef, true, "trigger id"),
    field("event", StructuredFieldTag::Categorical, true, "ECA event"),
    field(
        "condition_refs",
        StructuredFieldTag::Set,
        false,
        "condition ids",
    ),
    field("action_refs", StructuredFieldTag::Set, false, "action ids"),
    field(
        "variable_scope",
        StructuredFieldTag::Hierarchical,
        false,
        "variable namespace",
    ),
    field(
        "event_time",
        StructuredFieldTag::Temporal,
        false,
        "trigger event timestamp",
    ),
];
const STORY_FIELDS: &[StructuredFieldSchema] = &[
    field(
        "story_id",
        StructuredFieldTag::IdRef,
        true,
        "quest dialogue faction id",
    ),
    field("title", StructuredFieldTag::Text, true, "story title"),
    field(
        "branch_refs",
        StructuredFieldTag::Set,
        false,
        "dialogue branches",
    ),
    field(
        "faction_ref",
        StructuredFieldTag::IdRef,
        false,
        "faction link",
    ),
    field(
        "timeline",
        StructuredFieldTag::Temporal,
        false,
        "story event timing",
    ),
];
const VFX_SOUND_FIELDS: &[StructuredFieldSchema] = &[
    field(
        "effect_id",
        StructuredFieldTag::IdRef,
        true,
        "VFX or sound id",
    ),
    field("cue", StructuredFieldTag::Categorical, true, "cue category"),
    field(
        "duration_ms",
        StructuredFieldTag::Numeric,
        false,
        "effect duration",
    ),
    field(
        "parameters",
        StructuredFieldTag::Vector,
        false,
        "effect parameter vector",
    ),
    field(
        "taxonomy",
        StructuredFieldTag::Hierarchical,
        false,
        "effect taxonomy",
    ),
];
const AGENT_FIELDS: &[StructuredFieldSchema] = &[
    field("agent_id", StructuredFieldTag::IdRef, true, "agent id"),
    field(
        "skill_refs",
        StructuredFieldTag::Set,
        false,
        "available skills",
    ),
    field(
        "latency_budget_ms",
        StructuredFieldTag::Numeric,
        false,
        "latency budget",
    ),
    field(
        "coauthor_mode",
        StructuredFieldTag::Categorical,
        false,
        "coauthor mode",
    ),
    field(
        "enabled",
        StructuredFieldTag::Bool,
        true,
        "agent enabled flag",
    ),
];
const AI_BEHAVIOR_FIELDS: &[StructuredFieldSchema] = &[
    field(
        "behavior_id",
        StructuredFieldTag::IdRef,
        true,
        "behavior tree id",
    ),
    field("state", StructuredFieldTag::Categorical, true, "BT status"),
    field(
        "blackboard_refs",
        StructuredFieldTag::Set,
        false,
        "blackboard keys",
    ),
    field(
        "perception_radius",
        StructuredFieldTag::Numeric,
        false,
        "sensing radius",
    ),
    field(
        "controller_hash",
        StructuredFieldTag::Text,
        true,
        "deterministic controller hash",
    ),
];
const PROJECT_FIELDS: &[StructuredFieldSchema] = &[
    field("project_id", StructuredFieldTag::IdRef, true, "project id"),
    field(
        "visibility",
        StructuredFieldTag::Categorical,
        true,
        "sharing visibility",
    ),
    field(
        "moderation_state",
        StructuredFieldTag::Ordinal,
        false,
        "moderation lifecycle",
    ),
    field(
        "trust_policy",
        StructuredFieldTag::Hierarchical,
        false,
        "content trust policy",
    ),
    field(
        "update_time",
        StructuredFieldTag::Temporal,
        false,
        "publish update time",
    ),
];
const PLAYER_ECONOMY_FIELDS: &[StructuredFieldSchema] = &[
    field("player_id", StructuredFieldTag::IdRef, true, "player id"),
    field(
        "inventory_refs",
        StructuredFieldTag::Set,
        false,
        "inventory and loot ids",
    ),
    field(
        "ladder_score",
        StructuredFieldTag::Numeric,
        false,
        "rank score",
    ),
    field(
        "server_ref",
        StructuredFieldTag::IdRef,
        false,
        "server browser id",
    ),
    field(
        "scarcity_tier",
        StructuredFieldTag::Ordinal,
        false,
        "rarity tier",
    ),
];
const EDITOR_SESSION_FIELDS: &[StructuredFieldSchema] = &[
    field(
        "session_id",
        StructuredFieldTag::IdRef,
        true,
        "editor session id",
    ),
    field(
        "camera",
        StructuredFieldTag::Vector,
        false,
        "camera pose vector",
    ),
    field(
        "preferences",
        StructuredFieldTag::Hierarchical,
        false,
        "editor preferences",
    ),
    field(
        "undo_history",
        StructuredFieldTag::Set,
        false,
        "history events",
    ),
    field(
        "last_saved_at",
        StructuredFieldTag::Temporal,
        false,
        "last save time",
    ),
];
const AUTHORING_FEEDBACK_FIELDS: &[StructuredFieldSchema] = &[
    field(
        "feedback_id",
        StructuredFieldTag::IdRef,
        true,
        "feedback id",
    ),
    field(
        "play_mode",
        StructuredFieldTag::Categorical,
        true,
        "instant immersive edit mode",
    ),
    field(
        "responsiveness_ms",
        StructuredFieldTag::Numeric,
        false,
        "response timing",
    ),
    field(
        "human_loop_state",
        StructuredFieldTag::Ordinal,
        false,
        "human loop state",
    ),
    field("note", StructuredFieldTag::Text, false, "feedback note"),
];
const SEMANTIC_AUTHORING_FIELDS: &[StructuredFieldSchema] = &[
    field(
        "operation_id",
        StructuredFieldTag::IdRef,
        true,
        "semantic op id",
    ),
    field(
        "query_text",
        StructuredFieldTag::Text,
        true,
        "authoring query",
    ),
    field(
        "neighbor_refs",
        StructuredFieldTag::Set,
        false,
        "semantic neighbors",
    ),
    field(
        "agreement",
        StructuredFieldTag::Numeric,
        false,
        "agreement score",
    ),
    field(
        "render_target",
        StructuredFieldTag::Categorical,
        false,
        "render target",
    ),
];
