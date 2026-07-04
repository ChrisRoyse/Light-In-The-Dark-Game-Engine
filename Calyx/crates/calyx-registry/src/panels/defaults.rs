use calyx_core::{Asymmetry, Modality, SlotId, SlotShape};

use crate::{
    DerivedFeatureFormula, DerivedFeatureTerm, RecordVectorField, ScalarFieldNormalization,
};

use super::{AlgorithmicPanelLens, PanelLensRuntime, PanelSlotSpec, PanelTemplate};

const TEI_GTE: &str = "http://127.0.0.1:8088";

pub fn text_default() -> PanelTemplate {
    let mut slots = vec![
        tei("E1_semantic", SlotShape::Dense(768), Modality::Text),
        alg(
            "keyword_splade",
            AlgorithmicPanelLens::SparseKeywords,
            SlotShape::Sparse(30_522),
            Modality::Text,
        ),
        tei("paraphrase", SlotShape::Dense(768), Modality::Text),
        tei("entity", SlotShape::Dense(768), Modality::Text),
        tei("causal_dual", SlotShape::Dense(768), Modality::Text).with_asymmetry(Asymmetry::Dual {
            a: SlotId::new(4),
            b: SlotId::new(4),
        }),
    ];
    append_temporal(&mut slots);
    PanelTemplate {
        name: "text-default".to_string(),
        slots,
    }
}

pub fn code_default() -> PanelTemplate {
    let mut slots = [
        "semantic",
        "ast",
        "cfg",
        "dataflow",
        "type_graph",
        "trace",
        "diff",
        "oracle_anchor",
        "static_analysis",
        "runtime",
        "reasoning",
        "scalars",
    ]
    .into_iter()
    .map(|name| {
        let lens = if name == "ast" {
            AlgorithmicPanelLens::AstStyle
        } else {
            AlgorithmicPanelLens::ByteFeatures
        };
        let output = if name == "ast" {
            SlotShape::Dense(8)
        } else {
            SlotShape::Dense(16)
        };
        alg(name, lens, output, Modality::Code)
    })
    .collect::<Vec<_>>();
    slots.push(alg(
        "lexical_sparse",
        AlgorithmicPanelLens::SparseKeywords,
        SlotShape::Sparse(30_522),
        Modality::Code,
    ));
    append_temporal(&mut slots);
    PanelTemplate {
        name: "code-default".to_string(),
        slots,
    }
}

pub fn civic_default() -> PanelTemplate {
    let mut slots = (1..=21)
        .map(|idx| {
            alg(
                format!("polis_axis_{idx:02}"),
                AlgorithmicPanelLens::Scalar,
                SlotShape::Dense(1),
                Modality::Text,
            )
        })
        .collect::<Vec<_>>();
    append_temporal(&mut slots);
    PanelTemplate {
        name: "civic-default".to_string(),
        slots,
    }
}

pub fn game_unit_default() -> PanelTemplate {
    let mut slots = vec![
        hashed("game_unit.unit_id.reference_hash", "unit_id", 4096),
        hashed("game_unit.faction_id.reference_hash", "faction_id", 4096),
        PanelSlotSpec::content(
            "game_unit.unit_type.categorical_one_hot",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::CategoricalOneHot {
                    field: "unit_type".to_string(),
                    buckets: vec![
                        "worker".to_string(),
                        "infantry".to_string(),
                        "ranged".to_string(),
                        "cavalry".to_string(),
                        "caster".to_string(),
                        "siege".to_string(),
                        "hero".to_string(),
                        "boss".to_string(),
                    ],
                },
            },
            SlotShape::Dense(8),
            Modality::Structured,
        ),
        PanelSlotSpec::content(
            "game_unit.tech_tier.ordinal_position",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::Ordinal {
                    field: "tech_tier".to_string(),
                    levels: vec![
                        "tier1".to_string(),
                        "tier2".to_string(),
                        "tier3".to_string(),
                        "tier4".to_string(),
                        "hero".to_string(),
                        "boss".to_string(),
                    ],
                },
            },
            SlotShape::Dense(1),
            Modality::Structured,
        ),
        scalar_minmax(
            "game_unit.hit_points.scalar_min_max",
            "hit_points",
            0.0,
            2000.0,
        ),
        scalar_minmax(
            "game_unit.attack_damage.scalar_min_max",
            "attack_damage",
            0.0,
            400.0,
        ),
        scalar_minmax("game_unit.armor.scalar_min_max", "armor", 0.0, 100.0),
        scalar_minmax(
            "game_unit.move_speed.scalar_min_max",
            "move_speed",
            0.0,
            20.0,
        ),
        scalar_raw("game_unit.supply_cost.scalar_raw", "supply_cost"),
        PanelSlotSpec::content(
            "game_unit.is_flying.boolean_scalar",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::Boolean {
                    field: "is_flying".to_string(),
                },
            },
            SlotShape::Dense(1),
            Modality::Structured,
        ),
        PanelSlotSpec::content(
            "game_unit.role_tags.set_bag",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::SetBag {
                    fields: vec!["role_tags".to_string()],
                    vocabulary: vec![
                        "frontline".to_string(),
                        "ranged".to_string(),
                        "support".to_string(),
                        "siege".to_string(),
                        "air".to_string(),
                        "detector".to_string(),
                        "stealth".to_string(),
                        "worker".to_string(),
                        "hero".to_string(),
                    ],
                    separator: "|".to_string(),
                },
            },
            SlotShape::Sparse(9),
            Modality::Structured,
        ),
        PanelSlotSpec::content(
            "game_unit.stat_vector.record_vector",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::RecordVector {
                    fields: vec![
                        record_field("hit_points", 0.0, 0.0005),
                        record_field("attack_damage", 0.0, 0.0025),
                        record_field("armor", 0.0, 0.01),
                        record_field("move_speed", 0.0, 0.05),
                        record_field("supply_cost", 0.0, 0.1),
                    ],
                },
            },
            SlotShape::Dense(5),
            Modality::Structured,
        ),
        PanelSlotSpec::content(
            "game_unit.durability.linear_feature",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::DerivedFeature {
                    formula: DerivedFeatureFormula::Linear {
                        terms: vec![
                            DerivedFeatureTerm {
                                field: "hit_points".to_string(),
                                coefficient: 0.01,
                            },
                            DerivedFeatureTerm {
                                field: "armor".to_string(),
                                coefficient: 0.25,
                            },
                        ],
                        intercept: 0.0,
                    },
                },
            },
            SlotShape::Dense(1),
            Modality::Structured,
        ),
        PanelSlotSpec::content(
            "game_unit.attack_per_supply.ratio_feature",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::DerivedFeature {
                    formula: DerivedFeatureFormula::Ratio {
                        numerator: "attack_damage".to_string(),
                        denominator: "supply_cost".to_string(),
                        scale: 1.0,
                        offset: 0.0,
                    },
                },
            },
            SlotShape::Dense(1),
            Modality::Structured,
        ),
    ];
    append_temporal_for_field(&mut slots, "game_unit.spawn_time");
    PanelTemplate {
        name: "game-unit-default".to_string(),
        slots,
    }
}

pub fn game_item_default() -> PanelTemplate {
    let mut slots = vec![
        item_hashed("game_item.item_id.reference_hash", "item_id", 4096),
        item_hashed("game_item.set_id.reference_hash", "set_id", 4096),
        PanelSlotSpec::content(
            "game_item.item_type.categorical_one_hot",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::CategoricalOneHot {
                    field: "item_type".to_string(),
                    buckets: vec![
                        "weapon".to_string(),
                        "armor".to_string(),
                        "consumable".to_string(),
                        "material".to_string(),
                        "quest".to_string(),
                        "currency".to_string(),
                        "cosmetic".to_string(),
                        "loot".to_string(),
                    ],
                },
            },
            SlotShape::Dense(8),
            Modality::Structured,
        ),
        PanelSlotSpec::content(
            "game_item.rarity.ordinal_position",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::Ordinal {
                    field: "rarity".to_string(),
                    levels: vec![
                        "common".to_string(),
                        "uncommon".to_string(),
                        "rare".to_string(),
                        "epic".to_string(),
                        "legendary".to_string(),
                        "mythic".to_string(),
                    ],
                },
            },
            SlotShape::Dense(1),
            Modality::Structured,
        ),
        PanelSlotSpec::content(
            "game_item.equip_slot.categorical_one_hot",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::CategoricalOneHot {
                    field: "equip_slot".to_string(),
                    buckets: vec![
                        "none".to_string(),
                        "head".to_string(),
                        "chest".to_string(),
                        "legs".to_string(),
                        "feet".to_string(),
                        "main_hand".to_string(),
                        "off_hand".to_string(),
                        "ring".to_string(),
                        "trinket".to_string(),
                        "consumable".to_string(),
                    ],
                },
            },
            SlotShape::Dense(10),
            Modality::Structured,
        ),
        scalar_minmax(
            "game_item.item_level.scalar_min_max",
            "item_level",
            1.0,
            100.0,
        ),
        scalar_minmax(
            "game_item.sell_value.scalar_min_max",
            "sell_value",
            0.0,
            10_000.0,
        ),
        scalar_minmax(
            "game_item.max_stack.scalar_min_max",
            "max_stack",
            1.0,
            999.0,
        ),
        scalar_minmax("game_item.weight.scalar_min_max", "weight", 0.0, 200.0),
        scalar_minmax(
            "game_item.attack_power.scalar_min_max",
            "attack_power",
            0.0,
            500.0,
        ),
        scalar_minmax("game_item.defense.scalar_min_max", "defense", 0.0, 500.0),
        PanelSlotSpec::content(
            "game_item.stackable.boolean_scalar",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::Boolean {
                    field: "stackable".to_string(),
                },
            },
            SlotShape::Dense(1),
            Modality::Structured,
        ),
        PanelSlotSpec::content(
            "game_item.tags.set_bag",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::SetBag {
                    fields: vec!["tags".to_string()],
                    vocabulary: vec![
                        "weapon".to_string(),
                        "armor".to_string(),
                        "consumable".to_string(),
                        "crafting".to_string(),
                        "alchemy".to_string(),
                        "healing".to_string(),
                        "fire".to_string(),
                        "ice".to_string(),
                        "crafted".to_string(),
                        "quest".to_string(),
                        "trade".to_string(),
                        "material".to_string(),
                    ],
                    separator: "|".to_string(),
                },
            },
            SlotShape::Sparse(12),
            Modality::Structured,
        ),
        PanelSlotSpec::content(
            "game_item.stat_vector.record_vector",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::RecordVector {
                    fields: vec![
                        record_field("item_level", 0.0, 0.01),
                        record_field("sell_value", 0.0, 0.0001),
                        record_field("max_stack", 0.0, 0.05),
                        record_field("weight", 0.0, 0.1),
                        record_field("attack_power", 0.0, 0.01),
                        record_field("defense", 0.0, 0.01),
                    ],
                },
            },
            SlotShape::Dense(6),
            Modality::Structured,
        ),
        PanelSlotSpec::content(
            "game_item.power_score.linear_feature",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::DerivedFeature {
                    formula: DerivedFeatureFormula::Linear {
                        terms: vec![
                            DerivedFeatureTerm {
                                field: "attack_power".to_string(),
                                coefficient: 1.0,
                            },
                            DerivedFeatureTerm {
                                field: "defense".to_string(),
                                coefficient: 0.75,
                            },
                            DerivedFeatureTerm {
                                field: "item_level".to_string(),
                                coefficient: 0.1,
                            },
                        ],
                        intercept: 0.0,
                    },
                },
            },
            SlotShape::Dense(1),
            Modality::Structured,
        ),
        PanelSlotSpec::content(
            "game_item.value_per_weight.ratio_feature",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::DerivedFeature {
                    formula: DerivedFeatureFormula::Ratio {
                        numerator: "sell_value".to_string(),
                        denominator: "weight".to_string(),
                        scale: 1.0,
                        offset: 0.0,
                    },
                },
            },
            SlotShape::Dense(1),
            Modality::Structured,
        ),
    ];
    append_temporal_for_field(&mut slots, "game_item.acquired_time");
    PanelTemplate {
        name: "game-item-default".to_string(),
        slots,
    }
}

pub fn game_ability_default() -> PanelTemplate {
    let mut slots = vec![
        ability_hashed("game_ability.ability_id.reference_hash", "ability_id", 4096),
        ability_hashed(
            "game_ability.caster_archetype_id.reference_hash",
            "caster_archetype_id",
            4096,
        ),
        ability_hashed("game_ability.effect_id.reference_hash", "effect_id", 4096),
        PanelSlotSpec::content(
            "game_ability.school.categorical_one_hot",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::CategoricalOneHot {
                    field: "school".to_string(),
                    buckets: vec![
                        "fire".to_string(),
                        "ice".to_string(),
                        "lightning".to_string(),
                        "arcane".to_string(),
                        "physical".to_string(),
                        "poison".to_string(),
                        "holy".to_string(),
                        "shadow".to_string(),
                    ],
                },
            },
            SlotShape::Dense(8),
            Modality::Structured,
        ),
        PanelSlotSpec::content(
            "game_ability.target_type.categorical_one_hot",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::CategoricalOneHot {
                    field: "target_type".to_string(),
                    buckets: vec![
                        "self".to_string(),
                        "ally".to_string(),
                        "enemy".to_string(),
                        "ground".to_string(),
                        "area".to_string(),
                        "cone".to_string(),
                        "projectile".to_string(),
                        "passive".to_string(),
                    ],
                },
            },
            SlotShape::Dense(8),
            Modality::Structured,
        ),
        PanelSlotSpec::content(
            "game_ability.delivery_type.categorical_one_hot",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::CategoricalOneHot {
                    field: "delivery_type".to_string(),
                    buckets: vec![
                        "instant".to_string(),
                        "projectile".to_string(),
                        "beam".to_string(),
                        "aura".to_string(),
                        "summon".to_string(),
                        "trap".to_string(),
                        "channel".to_string(),
                        "toggle".to_string(),
                    ],
                },
            },
            SlotShape::Dense(8),
            Modality::Structured,
        ),
        PanelSlotSpec::content(
            "game_ability.ability_tier.ordinal_position",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::Ordinal {
                    field: "ability_tier".to_string(),
                    levels: vec![
                        "basic".to_string(),
                        "skill".to_string(),
                        "elite".to_string(),
                        "ultimate".to_string(),
                        "passive".to_string(),
                    ],
                },
            },
            SlotShape::Dense(1),
            Modality::Structured,
        ),
        scalar_minmax("game_ability.damage.scalar_min_max", "damage", 0.0, 2000.0),
        scalar_minmax(
            "game_ability.cooldown.scalar_min_max",
            "cooldown",
            0.0,
            120.0,
        ),
        scalar_minmax(
            "game_ability.cast_time.scalar_min_max",
            "cast_time",
            0.0,
            10.0,
        ),
        scalar_minmax("game_ability.range.scalar_min_max", "range", 0.0, 100.0),
        scalar_minmax("game_ability.radius.scalar_min_max", "radius", 0.0, 50.0),
        scalar_minmax(
            "game_ability.resource_cost.scalar_min_max",
            "resource_cost",
            0.0,
            500.0,
        ),
        PanelSlotSpec::content(
            "game_ability.requires_line_of_sight.boolean_scalar",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::Boolean {
                    field: "requires_line_of_sight".to_string(),
                },
            },
            SlotShape::Dense(1),
            Modality::Structured,
        ),
        PanelSlotSpec::content(
            "game_ability.tags.set_bag",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::SetBag {
                    fields: vec!["tags".to_string()],
                    vocabulary: vec![
                        "damage".to_string(),
                        "healing".to_string(),
                        "shielding".to_string(),
                        "crowd_control".to_string(),
                        "movement".to_string(),
                        "summon".to_string(),
                        "projectile".to_string(),
                        "aoe".to_string(),
                        "interrupt".to_string(),
                        "buff".to_string(),
                        "debuff".to_string(),
                        "ultimate".to_string(),
                        "passive".to_string(),
                        "channeled".to_string(),
                    ],
                    separator: "|".to_string(),
                },
            },
            SlotShape::Sparse(14),
            Modality::Structured,
        ),
        PanelSlotSpec::content(
            "game_ability.stat_vector.record_vector",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::RecordVector {
                    fields: vec![
                        record_field("damage", 0.0, 0.001),
                        record_field("cooldown", 0.0, 0.01),
                        record_field("cast_time", 0.0, 0.1),
                        record_field("range", 0.0, 0.01),
                        record_field("radius", 0.0, 0.02),
                        record_field("resource_cost", 0.0, 0.01),
                    ],
                },
            },
            SlotShape::Dense(6),
            Modality::Structured,
        ),
        PanelSlotSpec::content(
            "game_ability.burst_score.linear_feature",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::DerivedFeature {
                    formula: DerivedFeatureFormula::Linear {
                        terms: vec![
                            DerivedFeatureTerm {
                                field: "damage".to_string(),
                                coefficient: 1.0,
                            },
                            DerivedFeatureTerm {
                                field: "radius".to_string(),
                                coefficient: 10.0,
                            },
                            DerivedFeatureTerm {
                                field: "cast_time".to_string(),
                                coefficient: -5.0,
                            },
                        ],
                        intercept: 0.0,
                    },
                },
            },
            SlotShape::Dense(1),
            Modality::Structured,
        ),
        PanelSlotSpec::content(
            "game_ability.tempo_pressure.linear_feature",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::DerivedFeature {
                    formula: DerivedFeatureFormula::Linear {
                        terms: vec![
                            DerivedFeatureTerm {
                                field: "range".to_string(),
                                coefficient: 1.0,
                            },
                            DerivedFeatureTerm {
                                field: "radius".to_string(),
                                coefficient: 3.0,
                            },
                            DerivedFeatureTerm {
                                field: "cooldown".to_string(),
                                coefficient: -0.5,
                            },
                        ],
                        intercept: 0.0,
                    },
                },
            },
            SlotShape::Dense(1),
            Modality::Structured,
        ),
    ];
    append_temporal_for_field(&mut slots, "game_ability.activated_time");
    PanelTemplate {
        name: "game-ability-default".to_string(),
        slots,
    }
}

pub fn game_terrain_default() -> PanelTemplate {
    let mut slots = vec![
        terrain_hashed("game_terrain.tile_id.reference_hash", "tile_id", 4096),
        terrain_hashed("game_terrain.chunk_id.reference_hash", "chunk_id", 4096),
        terrain_hashed("game_terrain.doodad_id.reference_hash", "doodad_id", 4096),
        terrain_hashed("game_terrain.prefab_id.reference_hash", "prefab_id", 4096),
        PanelSlotSpec::content(
            "game_terrain.biome.categorical_one_hot",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::CategoricalOneHot {
                    field: "biome".to_string(),
                    buckets: vec![
                        "grassland".to_string(),
                        "forest".to_string(),
                        "desert".to_string(),
                        "tundra".to_string(),
                        "swamp".to_string(),
                        "mountain".to_string(),
                        "urban".to_string(),
                        "water".to_string(),
                    ],
                },
            },
            SlotShape::Dense(8),
            Modality::Structured,
        ),
        PanelSlotSpec::content(
            "game_terrain.terrain_type.categorical_one_hot",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::CategoricalOneHot {
                    field: "terrain_type".to_string(),
                    buckets: vec![
                        "plain".to_string(),
                        "road".to_string(),
                        "water".to_string(),
                        "cliff".to_string(),
                        "forest".to_string(),
                        "ruin".to_string(),
                        "lava".to_string(),
                        "bridge".to_string(),
                    ],
                },
            },
            SlotShape::Dense(8),
            Modality::Structured,
        ),
        PanelSlotSpec::content(
            "game_terrain.pathing_class.categorical_one_hot",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::CategoricalOneHot {
                    field: "pathing_class".to_string(),
                    buckets: vec![
                        "walkable".to_string(),
                        "blocked".to_string(),
                        "flying_only".to_string(),
                        "swimming".to_string(),
                        "difficult".to_string(),
                        "jump_required".to_string(),
                        "buildable".to_string(),
                        "hazard".to_string(),
                    ],
                },
            },
            SlotShape::Dense(8),
            Modality::Structured,
        ),
        PanelSlotSpec::content(
            "game_terrain.surface_material.categorical_one_hot",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::CategoricalOneHot {
                    field: "surface_material".to_string(),
                    buckets: vec![
                        "soil".to_string(),
                        "stone".to_string(),
                        "sand".to_string(),
                        "snow".to_string(),
                        "mud".to_string(),
                        "wood".to_string(),
                        "metal".to_string(),
                        "water".to_string(),
                    ],
                },
            },
            SlotShape::Dense(8),
            Modality::Structured,
        ),
        scalar_minmax(
            "game_terrain.height.scalar_min_max",
            "height",
            -100.0,
            100.0,
        ),
        scalar_minmax("game_terrain.slope.scalar_min_max", "slope", 0.0, 90.0),
        scalar_minmax(
            "game_terrain.traversal_cost.scalar_min_max",
            "traversal_cost",
            0.0,
            100.0,
        ),
        scalar_minmax(
            "game_terrain.cover_value.scalar_min_max",
            "cover_value",
            0.0,
            1.0,
        ),
        scalar_minmax(
            "game_terrain.resource_density.scalar_min_max",
            "resource_density",
            0.0,
            1.0,
        ),
        scalar_minmax("game_terrain.moisture.scalar_min_max", "moisture", 0.0, 1.0),
        PanelSlotSpec::content(
            "game_terrain.blocks_movement.boolean_scalar",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::Boolean {
                    field: "blocks_movement".to_string(),
                },
            },
            SlotShape::Dense(1),
            Modality::Structured,
        ),
        PanelSlotSpec::content(
            "game_terrain.tags.set_bag",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::SetBag {
                    fields: vec!["tags".to_string()],
                    vocabulary: vec![
                        "walkable".to_string(),
                        "blocked".to_string(),
                        "cover".to_string(),
                        "resource".to_string(),
                        "water".to_string(),
                        "hazard".to_string(),
                        "buildable".to_string(),
                        "road".to_string(),
                        "forest".to_string(),
                        "high_ground".to_string(),
                        "low_ground".to_string(),
                        "doodad".to_string(),
                        "destructible".to_string(),
                        "spawn".to_string(),
                    ],
                    separator: "|".to_string(),
                },
            },
            SlotShape::Sparse(14),
            Modality::Structured,
        ),
        PanelSlotSpec::content(
            "game_terrain.stat_vector.record_vector",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::RecordVector {
                    fields: vec![
                        record_field("height", 0.0, 0.01),
                        record_field("slope", 0.0, 0.01),
                        record_field("traversal_cost", 0.0, 0.01),
                        record_field("cover_value", 0.0, 1.0),
                        record_field("resource_density", 0.0, 1.0),
                        record_field("moisture", 0.0, 1.0),
                    ],
                },
            },
            SlotShape::Dense(6),
            Modality::Structured,
        ),
        PanelSlotSpec::content(
            "game_terrain.pathing_pressure.linear_feature",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::DerivedFeature {
                    formula: DerivedFeatureFormula::Linear {
                        terms: vec![
                            DerivedFeatureTerm {
                                field: "traversal_cost".to_string(),
                                coefficient: 1.0,
                            },
                            DerivedFeatureTerm {
                                field: "slope".to_string(),
                                coefficient: 0.5,
                            },
                            DerivedFeatureTerm {
                                field: "height".to_string(),
                                coefficient: 0.05,
                            },
                        ],
                        intercept: 0.0,
                    },
                },
            },
            SlotShape::Dense(1),
            Modality::Structured,
        ),
        PanelSlotSpec::content(
            "game_terrain.strategic_value.linear_feature",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::DerivedFeature {
                    formula: DerivedFeatureFormula::Linear {
                        terms: vec![
                            DerivedFeatureTerm {
                                field: "cover_value".to_string(),
                                coefficient: 50.0,
                            },
                            DerivedFeatureTerm {
                                field: "resource_density".to_string(),
                                coefficient: 25.0,
                            },
                            DerivedFeatureTerm {
                                field: "height".to_string(),
                                coefficient: 0.1,
                            },
                            DerivedFeatureTerm {
                                field: "traversal_cost".to_string(),
                                coefficient: -0.2,
                            },
                        ],
                        intercept: 0.0,
                    },
                },
            },
            SlotShape::Dense(1),
            Modality::Structured,
        ),
    ];
    append_temporal_for_field(&mut slots, "game_terrain.updated_time");
    PanelTemplate {
        name: "game-terrain-default".to_string(),
        slots,
    }
}

pub fn game_event_default() -> PanelTemplate {
    let mut slots = vec![
        event_hashed("game_event.event_id.reference_hash", "event_id", 4096),
        event_hashed("game_event.trigger_id.reference_hash", "trigger_id", 4096),
        event_hashed("game_event.subject_id.reference_hash", "subject_id", 4096),
        event_hashed("game_event.action_id.reference_hash", "action_id", 4096),
        PanelSlotSpec::content(
            "game_event.event_type.categorical_one_hot",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::CategoricalOneHot {
                    field: "event_type".to_string(),
                    buckets: vec![
                        "unit_spawn".to_string(),
                        "unit_death".to_string(),
                        "item_pickup".to_string(),
                        "ability_cast".to_string(),
                        "zone_enter".to_string(),
                        "timer".to_string(),
                        "resource_change".to_string(),
                        "quest_update".to_string(),
                    ],
                },
            },
            SlotShape::Dense(8),
            Modality::Structured,
        ),
        PanelSlotSpec::content(
            "game_event.condition_type.categorical_one_hot",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::CategoricalOneHot {
                    field: "condition_type".to_string(),
                    buckets: vec![
                        "always".to_string(),
                        "threshold".to_string(),
                        "tag_match".to_string(),
                        "proximity".to_string(),
                        "inventory".to_string(),
                        "cooldown_ready".to_string(),
                        "variable_compare".to_string(),
                        "composite".to_string(),
                    ],
                },
            },
            SlotShape::Dense(8),
            Modality::Structured,
        ),
        PanelSlotSpec::content(
            "game_event.action_type.categorical_one_hot",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::CategoricalOneHot {
                    field: "action_type".to_string(),
                    buckets: vec![
                        "spawn".to_string(),
                        "despawn".to_string(),
                        "grant_item".to_string(),
                        "cast_ability".to_string(),
                        "modify_stat".to_string(),
                        "set_flag".to_string(),
                        "send_signal".to_string(),
                        "start_quest".to_string(),
                    ],
                },
            },
            SlotShape::Dense(8),
            Modality::Structured,
        ),
        PanelSlotSpec::content(
            "game_event.scope.categorical_one_hot",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::CategoricalOneHot {
                    field: "scope".to_string(),
                    buckets: vec![
                        "global".to_string(),
                        "zone".to_string(),
                        "faction".to_string(),
                        "unit".to_string(),
                        "player".to_string(),
                        "quest".to_string(),
                        "encounter".to_string(),
                        "editor".to_string(),
                    ],
                },
            },
            SlotShape::Dense(8),
            Modality::Structured,
        ),
        scalar_minmax("game_event.priority.scalar_min_max", "priority", 0.0, 100.0),
        scalar_minmax(
            "game_event.cooldown_ms.scalar_min_max",
            "cooldown_ms",
            0.0,
            600_000.0,
        ),
        scalar_minmax(
            "game_event.condition_count.scalar_min_max",
            "condition_count",
            0.0,
            32.0,
        ),
        scalar_minmax(
            "game_event.action_count.scalar_min_max",
            "action_count",
            0.0,
            32.0,
        ),
        scalar_minmax(
            "game_event.delay_ms.scalar_min_max",
            "delay_ms",
            0.0,
            600_000.0,
        ),
        scalar_minmax(
            "game_event.success_probability.scalar_min_max",
            "success_probability",
            0.0,
            1.0,
        ),
        PanelSlotSpec::content(
            "game_event.requires_authority.boolean_scalar",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::Boolean {
                    field: "requires_authority".to_string(),
                },
            },
            SlotShape::Dense(1),
            Modality::Structured,
        ),
        PanelSlotSpec::content(
            "game_event.tags.set_bag",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::SetBag {
                    fields: vec!["tags".to_string()],
                    vocabulary: vec![
                        "combat".to_string(),
                        "economy".to_string(),
                        "quest".to_string(),
                        "spawn".to_string(),
                        "despawn".to_string(),
                        "timer".to_string(),
                        "zone".to_string(),
                        "ai".to_string(),
                        "ui".to_string(),
                        "network".to_string(),
                        "balance".to_string(),
                        "debug".to_string(),
                        "editor".to_string(),
                        "one_shot".to_string(),
                    ],
                    separator: "|".to_string(),
                },
            },
            SlotShape::Sparse(14),
            Modality::Structured,
        ),
        PanelSlotSpec::content(
            "game_event.rule_vector.record_vector",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::RecordVector {
                    fields: vec![
                        record_field("priority", 0.0, 0.01),
                        record_field("cooldown_ms", 0.0, 0.00001),
                        record_field("delay_ms", 0.0, 0.00001),
                        record_field("condition_count", 0.0, 0.1),
                        record_field("action_count", 0.0, 0.1),
                        record_field("success_probability", 0.0, 1.0),
                    ],
                },
            },
            SlotShape::Dense(6),
            Modality::Structured,
        ),
        PanelSlotSpec::content(
            "game_event.urgency_score.linear_feature",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::DerivedFeature {
                    formula: DerivedFeatureFormula::Linear {
                        terms: vec![
                            DerivedFeatureTerm {
                                field: "priority".to_string(),
                                coefficient: 1.0,
                            },
                            DerivedFeatureTerm {
                                field: "cooldown_ms".to_string(),
                                coefficient: -0.0001,
                            },
                            DerivedFeatureTerm {
                                field: "delay_ms".to_string(),
                                coefficient: -0.0001,
                            },
                            DerivedFeatureTerm {
                                field: "action_count".to_string(),
                                coefficient: 1.0,
                            },
                        ],
                        intercept: 0.0,
                    },
                },
            },
            SlotShape::Dense(1),
            Modality::Structured,
        ),
        PanelSlotSpec::content(
            "game_event.complexity_score.linear_feature",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::DerivedFeature {
                    formula: DerivedFeatureFormula::Linear {
                        terms: vec![
                            DerivedFeatureTerm {
                                field: "condition_count".to_string(),
                                coefficient: 1.0,
                            },
                            DerivedFeatureTerm {
                                field: "action_count".to_string(),
                                coefficient: 1.5,
                            },
                            DerivedFeatureTerm {
                                field: "cooldown_ms".to_string(),
                                coefficient: 0.00001,
                            },
                        ],
                        intercept: 0.0,
                    },
                },
            },
            SlotShape::Dense(1),
            Modality::Structured,
        ),
    ];
    append_temporal_for_field(&mut slots, "game_event.event_time");
    PanelTemplate {
        name: "game-event-default".to_string(),
        slots,
    }
}

pub fn game_quest_default() -> PanelTemplate {
    let mut slots = vec![
        quest_hashed("game_quest.entity_id.reference_hash", "entity_id", 4096),
        quest_hashed("game_quest.quest_id.reference_hash", "quest_id", 4096),
        quest_hashed("game_quest.faction_id.reference_hash", "faction_id", 4096),
        quest_hashed("game_quest.dialogue_id.reference_hash", "dialogue_id", 4096),
        quest_hashed("game_quest.primary_ref.reference_hash", "primary_ref", 4096),
        text_keywords("game_quest.title.text_embedding"),
        text_keywords("game_quest.dialogue_line.text_embedding"),
        PanelSlotSpec::content(
            "game_quest.story_entity_type.categorical_one_hot",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::CategoricalOneHot {
                    field: "story_entity_type".to_string(),
                    buckets: vec![
                        "quest".to_string(),
                        "faction".to_string(),
                        "dialogue".to_string(),
                        "character".to_string(),
                        "lore".to_string(),
                        "cinematic".to_string(),
                        "objective".to_string(),
                        "choice".to_string(),
                    ],
                },
            },
            SlotShape::Dense(8),
            Modality::Structured,
        ),
        PanelSlotSpec::content(
            "game_quest.quest_stage.categorical_one_hot",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::CategoricalOneHot {
                    field: "quest_stage".to_string(),
                    buckets: vec![
                        "unavailable".to_string(),
                        "offered".to_string(),
                        "active".to_string(),
                        "completed".to_string(),
                        "failed".to_string(),
                        "hidden".to_string(),
                        "repeatable".to_string(),
                        "epilogue".to_string(),
                    ],
                },
            },
            SlotShape::Dense(8),
            Modality::Structured,
        ),
        PanelSlotSpec::content(
            "game_quest.faction_standing.ordinal_position",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::Ordinal {
                    field: "faction_standing".to_string(),
                    levels: vec![
                        "hostile".to_string(),
                        "wary".to_string(),
                        "neutral".to_string(),
                        "friendly".to_string(),
                        "allied".to_string(),
                        "exalted".to_string(),
                    ],
                },
            },
            SlotShape::Dense(1),
            Modality::Structured,
        ),
        PanelSlotSpec::content(
            "game_quest.dialogue_role.categorical_one_hot",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::CategoricalOneHot {
                    field: "dialogue_role".to_string(),
                    buckets: vec![
                        "narrator".to_string(),
                        "quest_giver".to_string(),
                        "vendor".to_string(),
                        "companion".to_string(),
                        "antagonist".to_string(),
                        "civilian".to_string(),
                        "system".to_string(),
                        "player".to_string(),
                    ],
                },
            },
            SlotShape::Dense(8),
            Modality::Structured,
        ),
        scalar_minmax(
            "game_quest.objective_count.scalar_min_max",
            "objective_count",
            0.0,
            32.0,
        ),
        scalar_minmax(
            "game_quest.reward_count.scalar_min_max",
            "reward_count",
            0.0,
            32.0,
        ),
        scalar_minmax(
            "game_quest.dialogue_node_count.scalar_min_max",
            "dialogue_node_count",
            0.0,
            128.0,
        ),
        scalar_minmax(
            "game_quest.choice_count.scalar_min_max",
            "choice_count",
            0.0,
            64.0,
        ),
        scalar_minmax(
            "game_quest.reputation_delta.scalar_min_max",
            "reputation_delta",
            -100.0,
            100.0,
        ),
        PanelSlotSpec::content(
            "game_quest.has_branching.boolean_scalar",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::Boolean {
                    field: "has_branching".to_string(),
                },
            },
            SlotShape::Dense(1),
            Modality::Structured,
        ),
        PanelSlotSpec::content(
            "game_quest.is_main_arc.boolean_scalar",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::Boolean {
                    field: "is_main_arc".to_string(),
                },
            },
            SlotShape::Dense(1),
            Modality::Structured,
        ),
        PanelSlotSpec::content(
            "game_quest.story_tags.set_bag",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::SetBag {
                    fields: vec!["story_tags".to_string()],
                    vocabulary: vec![
                        "main".to_string(),
                        "side".to_string(),
                        "faction".to_string(),
                        "dialogue".to_string(),
                        "lore".to_string(),
                        "tutorial".to_string(),
                        "combat".to_string(),
                        "exploration".to_string(),
                        "diplomacy".to_string(),
                        "economy".to_string(),
                        "betrayal".to_string(),
                        "romance".to_string(),
                        "timed".to_string(),
                        "repeatable".to_string(),
                        "cinematic".to_string(),
                        "hidden".to_string(),
                    ],
                    separator: "|".to_string(),
                },
            },
            SlotShape::Sparse(16),
            Modality::Structured,
        ),
        PanelSlotSpec::content(
            "game_quest.story_vector.record_vector",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::RecordVector {
                    fields: vec![
                        record_field("objective_count", 0.0, 0.1),
                        record_field("reward_count", 0.0, 0.1),
                        record_field("dialogue_node_count", 0.0, 0.02),
                        record_field("choice_count", 0.0, 0.05),
                        record_field("reputation_delta", 100.0, 0.005),
                    ],
                },
            },
            SlotShape::Dense(5),
            Modality::Structured,
        ),
        PanelSlotSpec::content(
            "game_quest.branching_pressure.linear_feature",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::DerivedFeature {
                    formula: DerivedFeatureFormula::Linear {
                        terms: vec![
                            DerivedFeatureTerm {
                                field: "choice_count".to_string(),
                                coefficient: 1.0,
                            },
                            DerivedFeatureTerm {
                                field: "dialogue_node_count".to_string(),
                                coefficient: 0.25,
                            },
                            DerivedFeatureTerm {
                                field: "objective_count".to_string(),
                                coefficient: 0.5,
                            },
                        ],
                        intercept: 0.0,
                    },
                },
            },
            SlotShape::Dense(1),
            Modality::Structured,
        ),
        PanelSlotSpec::content(
            "game_quest.reward_pressure.linear_feature",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::DerivedFeature {
                    formula: DerivedFeatureFormula::Linear {
                        terms: vec![
                            DerivedFeatureTerm {
                                field: "reward_count".to_string(),
                                coefficient: 2.0,
                            },
                            DerivedFeatureTerm {
                                field: "reputation_delta".to_string(),
                                coefficient: 0.1,
                            },
                            DerivedFeatureTerm {
                                field: "objective_count".to_string(),
                                coefficient: 0.5,
                            },
                        ],
                        intercept: 0.0,
                    },
                },
            },
            SlotShape::Dense(1),
            Modality::Structured,
        ),
    ];
    append_temporal_for_field(&mut slots, "game_quest.updated_time");
    PanelTemplate {
        name: "game-quest-default".to_string(),
        slots,
    }
}

pub fn game_economy_default() -> PanelTemplate {
    let mut slots = vec![
        economy_hashed("game_economy.economy_id.reference_hash", "economy_id", 4096),
        economy_hashed("game_economy.item_id.reference_hash", "item_id", 4096),
        economy_hashed(
            "game_economy.loot_table_id.reference_hash",
            "loot_table_id",
            4096,
        ),
        economy_hashed("game_economy.source_id.reference_hash", "source_id", 4096),
        economy_hashed(
            "game_economy.currency_id.reference_hash",
            "currency_id",
            4096,
        ),
        PanelSlotSpec::content(
            "game_economy.entity_type.categorical_one_hot",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::CategoricalOneHot {
                    field: "economy_entity_type".to_string(),
                    buckets: vec![
                        "currency".to_string(),
                        "loot_drop".to_string(),
                        "loot_table".to_string(),
                        "vendor_price".to_string(),
                        "quest_reward".to_string(),
                        "crafting_cost".to_string(),
                        "resource_node".to_string(),
                        "sink".to_string(),
                        "faucet".to_string(),
                        "trade_fee".to_string(),
                    ],
                },
            },
            SlotShape::Dense(10),
            Modality::Structured,
        ),
        PanelSlotSpec::content(
            "game_economy.rarity.ordinal_position",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::Ordinal {
                    field: "rarity".to_string(),
                    levels: vec![
                        "common".to_string(),
                        "uncommon".to_string(),
                        "rare".to_string(),
                        "epic".to_string(),
                        "legendary".to_string(),
                        "mythic".to_string(),
                    ],
                },
            },
            SlotShape::Dense(1),
            Modality::Structured,
        ),
        PanelSlotSpec::content(
            "game_economy.source_type.categorical_one_hot",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::CategoricalOneHot {
                    field: "source_type".to_string(),
                    buckets: vec![
                        "enemy".to_string(),
                        "quest".to_string(),
                        "chest".to_string(),
                        "vendor".to_string(),
                        "crafting".to_string(),
                        "gathering".to_string(),
                        "event".to_string(),
                        "system".to_string(),
                    ],
                },
            },
            SlotShape::Dense(8),
            Modality::Structured,
        ),
        PanelSlotSpec::content(
            "game_economy.sink_type.categorical_one_hot",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::CategoricalOneHot {
                    field: "sink_type".to_string(),
                    buckets: vec![
                        "none".to_string(),
                        "vendor".to_string(),
                        "crafting".to_string(),
                        "repair".to_string(),
                        "upgrade".to_string(),
                        "trade".to_string(),
                        "auction".to_string(),
                        "decay".to_string(),
                        "event_shop".to_string(),
                        "conversion".to_string(),
                    ],
                },
            },
            SlotShape::Dense(10),
            Modality::Structured,
        ),
        scalar_minmax(
            "game_economy.quantity.scalar_min_max",
            "quantity",
            0.0,
            1_000_000.0,
        ),
        scalar_minmax(
            "game_economy.min_quantity.scalar_min_max",
            "min_quantity",
            0.0,
            1_000_000.0,
        ),
        scalar_minmax(
            "game_economy.max_quantity.scalar_min_max",
            "max_quantity",
            0.0,
            1_000_000.0,
        ),
        scalar_minmax(
            "game_economy.unit_value.scalar_min_max",
            "unit_value",
            0.0,
            1_000_000.0,
        ),
        scalar_minmax(
            "game_economy.drop_rate.scalar_min_max",
            "drop_rate",
            0.0,
            1.0,
        ),
        scalar_minmax(
            "game_economy.drop_weight.scalar_min_max",
            "drop_weight",
            0.0,
            10_000.0,
        ),
        scalar_minmax(
            "game_economy.stock_limit.scalar_min_max",
            "stock_limit",
            0.0,
            100_000.0,
        ),
        scalar_minmax(
            "game_economy.respawn_seconds.scalar_min_max",
            "respawn_seconds",
            0.0,
            86_400.0,
        ),
        scalar_minmax(
            "game_economy.decay_half_life_seconds.scalar_min_max",
            "decay_half_life_seconds",
            0.0,
            2_592_000.0,
        ),
        PanelSlotSpec::content(
            "game_economy.source_bound.boolean_scalar",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::Boolean {
                    field: "source_bound".to_string(),
                },
            },
            SlotShape::Dense(1),
            Modality::Structured,
        ),
        PanelSlotSpec::content(
            "game_economy.tradeable.boolean_scalar",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::Boolean {
                    field: "tradeable".to_string(),
                },
            },
            SlotShape::Dense(1),
            Modality::Structured,
        ),
        PanelSlotSpec::content(
            "game_economy.unique_drop.boolean_scalar",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::Boolean {
                    field: "unique_drop".to_string(),
                },
            },
            SlotShape::Dense(1),
            Modality::Structured,
        ),
        PanelSlotSpec::content(
            "game_economy.tags.set_bag",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::SetBag {
                    fields: vec!["economy_tags".to_string()],
                    vocabulary: vec![
                        "currency".to_string(),
                        "loot".to_string(),
                        "reward".to_string(),
                        "vendor".to_string(),
                        "crafting".to_string(),
                        "gathering".to_string(),
                        "sink".to_string(),
                        "faucet".to_string(),
                        "consumable".to_string(),
                        "equipment".to_string(),
                        "rare".to_string(),
                        "seasonal".to_string(),
                        "player_bound".to_string(),
                        "decay".to_string(),
                        "quest".to_string(),
                        "economy".to_string(),
                        "trade".to_string(),
                        "event".to_string(),
                    ],
                    separator: "|".to_string(),
                },
            },
            SlotShape::Sparse(18),
            Modality::Structured,
        ),
        PanelSlotSpec::content(
            "game_economy.flow_vector.record_vector",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::RecordVector {
                    fields: vec![
                        record_field("quantity", 0.0, 0.00001),
                        record_field("unit_value", 0.0, 0.00001),
                        record_field("drop_rate", 0.0, 1.0),
                        record_field("drop_weight", 0.0, 0.0001),
                        record_field("stock_limit", 0.0, 0.0001),
                        record_field("respawn_seconds", 0.0, 0.00001),
                        record_field("decay_half_life_seconds", 0.0, 0.0000001),
                    ],
                },
            },
            SlotShape::Dense(7),
            Modality::Structured,
        ),
        PanelSlotSpec::content(
            "game_economy.expected_value_pressure.linear_feature",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::DerivedFeature {
                    formula: DerivedFeatureFormula::Linear {
                        terms: vec![
                            DerivedFeatureTerm {
                                field: "quantity".to_string(),
                                coefficient: 0.001,
                            },
                            DerivedFeatureTerm {
                                field: "unit_value".to_string(),
                                coefficient: 0.01,
                            },
                            DerivedFeatureTerm {
                                field: "drop_rate".to_string(),
                                coefficient: 100.0,
                            },
                            DerivedFeatureTerm {
                                field: "drop_weight".to_string(),
                                coefficient: 0.01,
                            },
                        ],
                        intercept: 0.0,
                    },
                },
            },
            SlotShape::Dense(1),
            Modality::Structured,
        ),
        PanelSlotSpec::content(
            "game_economy.scarcity_pressure.linear_feature",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::DerivedFeature {
                    formula: DerivedFeatureFormula::Linear {
                        terms: vec![
                            DerivedFeatureTerm {
                                field: "unit_value".to_string(),
                                coefficient: 0.01,
                            },
                            DerivedFeatureTerm {
                                field: "drop_rate".to_string(),
                                coefficient: -100.0,
                            },
                            DerivedFeatureTerm {
                                field: "stock_limit".to_string(),
                                coefficient: -0.001,
                            },
                            DerivedFeatureTerm {
                                field: "decay_half_life_seconds".to_string(),
                                coefficient: -0.000001,
                            },
                        ],
                        intercept: 0.0,
                    },
                },
            },
            SlotShape::Dense(1),
            Modality::Structured,
        ),
    ];
    append_temporal_for_field(&mut slots, "game_economy.updated_time");
    PanelTemplate {
        name: "game-economy-default".to_string(),
        slots,
    }
}

pub fn legal_default() -> PanelTemplate {
    let mut slots = vec![
        registry(
            "legal_bert_small",
            "legal-bert-small",
            SlotShape::Dense(768),
            Modality::Text,
        ),
        registry(
            "general_semantic",
            "semantic-bge-small-en-v1-5",
            SlotShape::Dense(768),
            Modality::Text,
        ),
        registry(
            "keyword_splade",
            "keyword-splade",
            SlotShape::Sparse(30_522),
            Modality::Text,
        ),
        registry("entity", "entity", SlotShape::Dense(768), Modality::Text),
        registry(
            "causal_dual",
            "causal-dual",
            SlotShape::Dense(768),
            Modality::Text,
        )
        .with_asymmetry(Asymmetry::Dual {
            a: SlotId::new(4),
            b: SlotId::new(4),
        }),
    ];
    append_temporal(&mut slots);
    PanelTemplate {
        name: "legal-default".to_string(),
        slots,
    }
}

pub fn medical_default() -> PanelTemplate {
    let mut slots = vec![
        registry(
            "biomedbert_small_embeddings",
            "biomedbert-small-embeddings",
            SlotShape::Dense(768),
            Modality::Text,
        ),
        registry(
            "general_semantic",
            "semantic-bge-small-en-v1-5",
            SlotShape::Dense(768),
            Modality::Text,
        ),
        registry(
            "medical_entity",
            "medical-entity",
            SlotShape::Dense(768),
            Modality::Text,
        ),
    ];
    append_temporal(&mut slots);
    PanelTemplate {
        name: "medical-default".to_string(),
        slots,
    }
}

pub fn bio_default() -> PanelTemplate {
    let mut slots = vec![
        registry(
            "protein_esm2",
            "protein-esm2-t6-8m-adapter",
            SlotShape::Dense(16),
            Modality::Protein,
        ),
        registry(
            "dna_dnabert2",
            "dna-dnabert2-117m-adapter",
            SlotShape::Dense(16),
            Modality::Dna,
        ),
        registry(
            "molecule_chemberta",
            "molecule-chemberta-zinc-adapter",
            SlotShape::Dense(16),
            Modality::Molecule,
        ),
        registry(
            "general_semantic",
            "semantic-bge-small-en-v1-5",
            SlotShape::Dense(768),
            Modality::Text,
        ),
    ];
    append_temporal(&mut slots);
    PanelTemplate {
        name: "bio-default".to_string(),
        slots,
    }
}

pub fn media_default() -> PanelTemplate {
    let mut slots = vec![
        registry(
            "media_semantic",
            "media-semantic",
            SlotShape::Dense(768),
            Modality::Mixed,
        ),
        registry(
            "image_siglip2",
            "image-siglip2-b16-adapter",
            SlotShape::Dense(768),
            Modality::Image,
        ),
        registry(
            "audio_clap",
            "audio-clap-htsat-adapter",
            SlotShape::Dense(512),
            Modality::Audio,
        ),
        registry(
            "audio_wave",
            "audio-wave",
            SlotShape::Dense(256),
            Modality::Audio,
        ),
        registry(
            "audio_emotion",
            "audio-emotion",
            SlotShape::Dense(128),
            Modality::Audio,
        ),
        registry(
            "speaker_wavlm",
            "speaker-wavlm",
            SlotShape::Dense(512),
            Modality::Audio,
        ),
        registry(
            "transcript",
            "transcript-semantic",
            SlotShape::Dense(768),
            Modality::Text,
        ),
        registry(
            "style_register",
            "style-register",
            SlotShape::Dense(768),
            Modality::Text,
        ),
    ];
    append_temporal(&mut slots);
    PanelTemplate {
        name: "media-default".to_string(),
        slots,
    }
}

fn append_temporal(slots: &mut Vec<PanelSlotSpec>) {
    slots.push(PanelSlotSpec::temporal(
        "E2_recency",
        AlgorithmicPanelLens::TemporalRecent,
        SlotShape::Dense(1),
    ));
    slots.push(PanelSlotSpec::temporal(
        "E3_periodic",
        AlgorithmicPanelLens::TemporalPeriodic,
        SlotShape::Dense(2),
    ));
    slots.push(PanelSlotSpec::temporal(
        "E4_positional",
        AlgorithmicPanelLens::TemporalPositional,
        SlotShape::Dense(4),
    ));
}

fn append_temporal_for_field(slots: &mut Vec<PanelSlotSpec>, field_prefix: &str) {
    slots.push(PanelSlotSpec::temporal(
        format!("{field_prefix}.temporal_recency"),
        AlgorithmicPanelLens::TemporalRecent,
        SlotShape::Dense(1),
    ));
    slots.push(PanelSlotSpec::temporal(
        format!("{field_prefix}.temporal_periodic"),
        AlgorithmicPanelLens::TemporalPeriodic,
        SlotShape::Dense(2),
    ));
    slots.push(PanelSlotSpec::temporal(
        format!("{field_prefix}.temporal_position"),
        AlgorithmicPanelLens::TemporalPositional,
        SlotShape::Dense(4),
    ));
}

fn tei(name: impl Into<String>, output: SlotShape, modality: Modality) -> PanelSlotSpec {
    PanelSlotSpec::content(
        name,
        PanelLensRuntime::TeiHttp {
            endpoint: TEI_GTE.to_string(),
        },
        output,
        modality,
    )
}

fn registry(
    name: impl Into<String>,
    registry_name: impl Into<String>,
    output: SlotShape,
    modality: Modality,
) -> PanelSlotSpec {
    PanelSlotSpec::registry(name, registry_name, output, modality)
}

fn alg(
    name: impl Into<String>,
    lens: AlgorithmicPanelLens,
    output: SlotShape,
    modality: Modality,
) -> PanelSlotSpec {
    PanelSlotSpec::content(
        name,
        PanelLensRuntime::Algorithmic { lens },
        output,
        modality,
    )
}

fn text_keywords(name: &'static str) -> PanelSlotSpec {
    alg(
        name,
        AlgorithmicPanelLens::SparseKeywords,
        SlotShape::Sparse(30_522),
        Modality::Text,
    )
}

fn hashed(name: &'static str, field: &'static str, dim: u32) -> PanelSlotSpec {
    hashed_with_salt(name, field, dim, "game-unit-default")
}

fn item_hashed(name: &'static str, field: &'static str, dim: u32) -> PanelSlotSpec {
    hashed_with_salt(name, field, dim, "game-item-default")
}

fn ability_hashed(name: &'static str, field: &'static str, dim: u32) -> PanelSlotSpec {
    hashed_with_salt(name, field, dim, "game-ability-default")
}

fn terrain_hashed(name: &'static str, field: &'static str, dim: u32) -> PanelSlotSpec {
    hashed_with_salt(name, field, dim, "game-terrain-default")
}

fn event_hashed(name: &'static str, field: &'static str, dim: u32) -> PanelSlotSpec {
    hashed_with_salt(name, field, dim, "game-event-default")
}

fn quest_hashed(name: &'static str, field: &'static str, dim: u32) -> PanelSlotSpec {
    hashed_with_salt(name, field, dim, "game-quest-default")
}

fn economy_hashed(name: &'static str, field: &'static str, dim: u32) -> PanelSlotSpec {
    hashed_with_salt(name, field, dim, "game-economy-default")
}

fn hashed_with_salt(
    name: &'static str,
    field: &'static str,
    dim: u32,
    template_name: &'static str,
) -> PanelSlotSpec {
    PanelSlotSpec::content(
        name,
        PanelLensRuntime::Algorithmic {
            lens: AlgorithmicPanelLens::HashedFeature {
                field: field.to_string(),
                dim,
                salt: format!("{template_name}:{field}"),
            },
        },
        SlotShape::Dense(dim),
        Modality::Structured,
    )
}

fn scalar_minmax(name: &'static str, field: &'static str, min: f64, max: f64) -> PanelSlotSpec {
    PanelSlotSpec::content(
        name,
        PanelLensRuntime::Algorithmic {
            lens: AlgorithmicPanelLens::ScalarField {
                field: field.to_string(),
                normalization: ScalarFieldNormalization::MinMax { min, max },
            },
        },
        SlotShape::Dense(1),
        Modality::Structured,
    )
}

fn scalar_raw(name: &'static str, field: &'static str) -> PanelSlotSpec {
    PanelSlotSpec::content(
        name,
        PanelLensRuntime::Algorithmic {
            lens: AlgorithmicPanelLens::ScalarField {
                field: field.to_string(),
                normalization: ScalarFieldNormalization::Raw,
            },
        },
        SlotShape::Dense(1),
        Modality::Structured,
    )
}

fn record_field(field: &'static str, offset: f64, scale: f64) -> RecordVectorField {
    RecordVectorField {
        field: field.to_string(),
        offset,
        scale,
    }
}
