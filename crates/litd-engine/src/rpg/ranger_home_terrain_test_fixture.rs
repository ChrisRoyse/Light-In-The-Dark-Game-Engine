use litd_engine::rpg::{
    RangerHomeTerrainCatalog, TERRAIN_PLAINSRUNNER_ID, ranger_home_terrain_catalog,
};

pub(crate) const PLAINSRUNNER_LOST: &[&str] = &["snare"];
pub(crate) const PLAINSRUNNER_GAINED: &[&str] = &["bramble_pit", "pursuit", "plainsrunning"];

pub(crate) fn ashen_reach_ranger_home_terrain_catalog() -> RangerHomeTerrainCatalog {
    ranger_home_terrain_catalog()
}

pub(crate) fn plainsrunner_spec(
    catalog: &RangerHomeTerrainCatalog,
) -> &litd_engine::rpg::RangerHomeTerrainSpec {
    catalog
        .terrains
        .iter()
        .find(|row| row.terrain_id == TERRAIN_PLAINSRUNNER_ID)
        .expect("plainsrunner row")
}
