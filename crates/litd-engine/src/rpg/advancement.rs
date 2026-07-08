use crate::EngineError;

use super::{
    AdvancementInput, AdvancementReadback, AdvancementRules,
    advancement_apply::{apply_advancement_action, grant_advancement_awards},
    advancement_readback::{advancement_awards, build_advancement_readback, level_cap},
    advancement_validate::{
        index_ability_catalog, validate_advancement_input, validate_advancement_rules,
    },
    build_ability_catalog_readback,
};

pub fn apply_advancement_plan(
    input: &AdvancementInput,
    rules: &AdvancementRules,
) -> Result<AdvancementReadback, EngineError> {
    validate_advancement_rules(rules)?;
    let catalog = build_ability_catalog_readback(&input.ability_catalog)?;
    let ability_index = index_ability_catalog(input);
    validate_advancement_input(input, rules, &ability_index)?;
    let awards = advancement_awards(input, rules);
    let level_cap = level_cap(input.to_level, rules)?;
    let mut state = input.starting.clone();
    grant_advancement_awards(&mut state, input.to_level, &awards)?;
    let mut actions = Vec::with_capacity(input.actions.len());
    for (index, action) in input.actions.iter().enumerate() {
        actions.push(apply_advancement_action(
            index,
            action,
            &mut state,
            input,
            rules,
            &ability_index,
            level_cap,
        )?);
    }
    build_advancement_readback(input, rules, &catalog, state, awards, level_cap, actions)
}
