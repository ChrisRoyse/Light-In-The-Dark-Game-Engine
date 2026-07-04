use std::collections::BTreeMap;

use calyx_core::{StructuredRecord, StructuredValue};
use calyx_registry::{
    PanelTemplate, game_ability_default, game_economy_default, game_event_default,
    game_item_default, game_quest_default, game_terrain_default, game_unit_default,
};

#[derive(Clone, Copy)]
pub struct GameDomainFixture {
    pub domain: &'static str,
    pub template: fn() -> PanelTemplate,
    pub records: fn() -> Vec<StructuredRecord>,
}

pub fn game_domain_fixtures() -> Vec<GameDomainFixture> {
    vec![
        GameDomainFixture {
            domain: "game-unit-default",
            template: game_unit_default,
            records: unit_records,
        },
        GameDomainFixture {
            domain: "game-item-default",
            template: game_item_default,
            records: item_records,
        },
        GameDomainFixture {
            domain: "game-ability-default",
            template: game_ability_default,
            records: ability_records,
        },
        GameDomainFixture {
            domain: "game-terrain-default",
            template: game_terrain_default,
            records: terrain_records,
        },
        GameDomainFixture {
            domain: "game-event-default",
            template: game_event_default,
            records: event_records,
        },
        GameDomainFixture {
            domain: "game-quest-default",
            template: game_quest_default,
            records: quest_records,
        },
        GameDomainFixture {
            domain: "game-economy-default",
            template: game_economy_default,
            records: economy_records,
        },
    ]
}

fn unit_records() -> Vec<StructuredRecord> {
    vec![record(
        "gameplay.unit",
        [
            text("unit_id", "unit_worker_01"),
            text("faction_id", "faction_dawn"),
            text("unit_type", "worker"),
            text("tech_tier", "tier1"),
            u64v("hit_points", 80),
            u64v("attack_damage", 8),
            u64v("armor", 2),
            f64v("move_speed", 5.5),
            u64v("supply_cost", 1),
            boolv("is_flying", false),
            text("role_tags", "worker|support"),
            i64v("spawn_time", 1_385_010),
        ],
    )]
}

fn item_records() -> Vec<StructuredRecord> {
    vec![record(
        "gameplay.item",
        [
            text("item_id", "item_sun_blade"),
            text("set_id", "set_solar"),
            text("item_type", "weapon"),
            text("rarity", "rare"),
            text("equip_slot", "main_hand"),
            u64v("item_level", 12),
            u64v("sell_value", 250),
            u64v("max_stack", 1),
            f64v("weight", 3.0),
            u64v("attack_power", 42),
            u64v("defense", 5),
            boolv("stackable", false),
            text("tags", "weapon|fire|crafted"),
            i64v("acquired_time", 1_385_110),
        ],
    )]
}

fn ability_records() -> Vec<StructuredRecord> {
    vec![record(
        "gameplay.ability",
        [
            text("ability_id", "ability_flame_lance"),
            text("caster_archetype_id", "unit_pyromancer"),
            text("effect_id", "effect_burn"),
            text("school", "fire"),
            text("target_type", "enemy"),
            text("delivery_type", "projectile"),
            text("ability_tier", "skill"),
            u64v("damage", 180),
            f64v("cooldown", 8.0),
            f64v("cast_time", 1.2),
            f64v("range", 24.0),
            f64v("radius", 2.5),
            u64v("resource_cost", 35),
            boolv("requires_line_of_sight", true),
            text("tags", "damage|projectile|aoe|debuff"),
            i64v("activated_time", 1_385_210),
        ],
    )]
}

fn terrain_records() -> Vec<StructuredRecord> {
    vec![record(
        "gameplay.terrain",
        [
            text("tile_id", "tile_forest_hill"),
            text("chunk_id", "chunk_north"),
            text("doodad_id", "doodad_oak"),
            text("prefab_id", "prefab_tree_oak"),
            text("biome", "forest"),
            text("terrain_type", "forest"),
            text("pathing_class", "difficult"),
            text("surface_material", "soil"),
            f64v("height", 18.0),
            f64v("slope", 12.0),
            f64v("traversal_cost", 4.0),
            f64v("cover_value", 0.6),
            f64v("resource_density", 0.35),
            f64v("moisture", 0.7),
            boolv("blocks_movement", false),
            text("tags", "walkable|cover|resource|forest|doodad"),
            i64v("updated_time", 1_385_310),
        ],
    )]
}

fn event_records() -> Vec<StructuredRecord> {
    vec![record(
        "gameplay.event",
        [
            text("event_id", "event_unit_death_reward"),
            text("trigger_id", "trigger_boss_reward"),
            text("subject_id", "unit_boss_ember"),
            text("action_id", "action_grant_sun_blade"),
            text("event_type", "unit_death"),
            text("condition_type", "threshold"),
            text("action_type", "grant_item"),
            text("scope", "encounter"),
            f64v("priority", 80.0),
            f64v("cooldown_ms", 30_000.0),
            f64v("condition_count", 3.0),
            f64v("action_count", 2.0),
            f64v("delay_ms", 500.0),
            f64v("success_probability", 0.95),
            boolv("requires_authority", true),
            text("tags", "combat|quest|one_shot|balance"),
            i64v("event_time", 1_385_410),
        ],
    )]
}

fn quest_records() -> Vec<StructuredRecord> {
    vec![record(
        "gameplay.story",
        [
            text("entity_id", "quest_gate_signal"),
            text("quest_id", "quest_gate_signal"),
            text("faction_id", "faction_dawnward"),
            text("dialogue_id", "dlg_gate_intro"),
            text("primary_ref", "dlg_gate_intro"),
            text("title", "Open the Gate"),
            text("dialogue_line", "The gate opens when the signal fire rises"),
            text("story_entity_type", "quest"),
            text("quest_stage", "active"),
            text("faction_standing", "friendly"),
            text("dialogue_role", "quest_giver"),
            f64v("objective_count", 2.0),
            f64v("reward_count", 2.0),
            f64v("dialogue_node_count", 3.0),
            f64v("choice_count", 2.0),
            f64v("reputation_delta", 25.0),
            boolv("has_branching", true),
            boolv("is_main_arc", true),
            text("story_tags", "main|faction|dialogue|exploration|diplomacy"),
            i64v("updated_time", 1_385_510),
        ],
    )]
}

fn economy_records() -> Vec<StructuredRecord> {
    vec![record(
        "gameplay.economy",
        [
            text("economy_id", "eco_boss_relic"),
            text("item_id", "item_relic_sun"),
            text("loot_table_id", "lt_boss_frost"),
            text("source_id", "boss_frost_titan"),
            text("currency_id", "gold"),
            text("economy_entity_type", "loot_drop"),
            text("rarity", "legendary"),
            text("source_type", "enemy"),
            text("sink_type", "none"),
            f64v("quantity", 1_000.0),
            f64v("min_quantity", 250.0),
            f64v("max_quantity", 1_000.0),
            f64v("unit_value", 50_000.0),
            f64v("drop_rate", 0.025),
            f64v("drop_weight", 25.0),
            f64v("stock_limit", 1.0),
            f64v("respawn_seconds", 86_400.0),
            f64v("decay_half_life_seconds", 0.0),
            boolv("source_bound", true),
            boolv("tradeable", false),
            boolv("unique_drop", true),
            text(
                "economy_tags",
                "loot|reward|equipment|rare|player_bound|economy",
            ),
            i64v("updated_time", 1_385_610),
        ],
    )]
}

fn record<const N: usize>(
    entity_type: &str,
    fields: [(String, StructuredValue); N],
) -> StructuredRecord {
    StructuredRecord::new(entity_type, BTreeMap::from(fields)).unwrap()
}

fn text(name: &str, value: &str) -> (String, StructuredValue) {
    (name.to_string(), StructuredValue::Text(value.to_string()))
}

fn u64v(name: &str, value: u64) -> (String, StructuredValue) {
    (name.to_string(), StructuredValue::U64(value))
}

fn i64v(name: &str, value: i64) -> (String, StructuredValue) {
    (name.to_string(), StructuredValue::I64(value))
}

fn f64v(name: &str, value: f64) -> (String, StructuredValue) {
    (name.to_string(), StructuredValue::F64(value))
}

fn boolv(name: &str, value: bool) -> (String, StructuredValue) {
    (name.to_string(), StructuredValue::Bool(value))
}
