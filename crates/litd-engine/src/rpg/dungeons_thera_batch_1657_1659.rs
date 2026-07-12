// Aggregator for the #1657-#1659 Thera dungeon batch (parent #987 world build,
// world-graph #1632): 20 AreaSpecs across crypts/undead (#1657), keeps/citadels
// (#1658), and towers/arcane sites (#1659). Registered as a single #[cfg(test)]
// module in lib.rs so the crate root stays under the <500-line ratchet (#1466/#800
// sec.6); the per-group fixtures, shared support, test support, and per-group tests
// live in sibling files here. #[path] resolves relative to this file's directory
// (crates/litd-engine/src/rpg/).
#[path = "dungeons_thera_fixture_crypts.rs"]
mod rpg_dungeons_thera_fixture_crypts;
#[path = "dungeons_thera_fixture_keeps_a.rs"]
mod rpg_dungeons_thera_fixture_keeps_a;
#[path = "dungeons_thera_fixture_keeps_b.rs"]
mod rpg_dungeons_thera_fixture_keeps_b;
#[path = "dungeons_thera_fixture_towers_a.rs"]
mod rpg_dungeons_thera_fixture_towers_a;
#[path = "dungeons_thera_fixture_towers_b.rs"]
mod rpg_dungeons_thera_fixture_towers_b;
#[path = "dungeons_thera_support.rs"]
mod rpg_dungeons_thera_support;
#[path = "dungeons_thera_test_support.rs"]
mod rpg_dungeons_thera_test_support;
#[path = "dungeons_thera_tests_crypts.rs"]
mod rpg_dungeons_thera_tests_crypts;
#[path = "dungeons_thera_tests_keeps.rs"]
mod rpg_dungeons_thera_tests_keeps;
#[path = "dungeons_thera_tests_towers.rs"]
mod rpg_dungeons_thera_tests_towers;
