use std::collections::BTreeSet;

use litd_engine::EngineError;

use super::{
    CinematicStage, DialogueTree, LoreContext, QuestArc, StoryCharacter, invalid_mcp_story,
    mcp_story_tools_store::McpStoryState,
};

const MAX_TEXT_LEN: usize = 4096;
const MAX_LIST_LEN: usize = 128;

pub(super) fn validate_request_identity(
    request_id: &str,
    requested_by: &str,
) -> Result<(), EngineError> {
    validate_single_line("request_id", request_id)?;
    validate_single_line("requested_by", requested_by)
}

pub(super) fn validate_character(character: &StoryCharacter) -> Result<(), EngineError> {
    validate_symbol("character.character_id", &character.character_id)?;
    validate_single_line("character.display_name", &character.display_name)?;
    validate_single_line("character.role", &character.role)?;
    validate_symbol_list("character.voice_tags", &character.voice_tags)
}

pub(super) fn validate_dialogue(
    state: &McpStoryState,
    dialogue: &DialogueTree,
) -> Result<(), EngineError> {
    validate_symbol("dialogue.dialogue_id", &dialogue.dialogue_id)?;
    validate_single_line("dialogue.title", &dialogue.title)?;
    if dialogue.nodes.is_empty() {
        return Err(invalid_mcp_story(
            "dialogue.nodes",
            "at least one node is required",
        ));
    }
    let character_ids = state
        .characters
        .iter()
        .map(|character| character.character_id.as_str())
        .collect::<BTreeSet<_>>();
    let node_ids = dialogue
        .nodes
        .iter()
        .map(|node| node.node_id.as_str())
        .collect::<BTreeSet<_>>();
    if node_ids.len() != dialogue.nodes.len() {
        return Err(invalid_mcp_story(
            "dialogue.nodes",
            "duplicate dialogue node id",
        ));
    }
    for node in &dialogue.nodes {
        validate_symbol("dialogue.node_id", &node.node_id)?;
        validate_symbol("dialogue.speaker_id", &node.speaker_id)?;
        if !character_ids.contains(node.speaker_id.as_str()) {
            return Err(invalid_mcp_story(
                "dialogue.speaker_id",
                format!("missing character {}", node.speaker_id),
            ));
        }
        validate_single_line("dialogue.line", &node.line)?;
        validate_symbol_list("dialogue.quest_effects", &node.quest_effects)?;
        let mut choice_ids = BTreeSet::new();
        for choice in &node.choices {
            validate_symbol("dialogue.choice_id", &choice.choice_id)?;
            if !choice_ids.insert(choice.choice_id.as_str()) {
                return Err(invalid_mcp_story(
                    "dialogue.choice_id",
                    format!("duplicate choice {}", choice.choice_id),
                ));
            }
            validate_single_line("dialogue.choice_text", &choice.text)?;
            validate_symbol_list("dialogue.conditions", &choice.conditions)?;
            validate_symbol_list("dialogue.effects", &choice.effects)?;
            if let Some(target) = &choice.target_node_id {
                validate_symbol("dialogue.choice_target", target)?;
                if !node_ids.contains(target.as_str()) {
                    return Err(invalid_mcp_story(
                        "dialogue.choice_target",
                        format!("choice {} targets missing node {target}", choice.choice_id),
                    ));
                }
            }
        }
    }
    Ok(())
}

pub(super) fn validate_quest(state: &McpStoryState, quest: &QuestArc) -> Result<(), EngineError> {
    validate_symbol("quest.quest_id", &quest.quest_id)?;
    validate_single_line("quest.title", &quest.title)?;
    let dialogue_ids = state
        .dialogues
        .iter()
        .map(|dialogue| dialogue.dialogue_id.as_str())
        .collect::<BTreeSet<_>>();
    for (field, value) in [
        ("quest.start_dialogue_id", quest.start_dialogue_id.as_ref()),
        (
            "quest.completion_dialogue_id",
            quest.completion_dialogue_id.as_ref(),
        ),
    ] {
        if let Some(dialogue_id) = value {
            validate_symbol(field, dialogue_id)?;
            if !dialogue_ids.contains(dialogue_id.as_str()) {
                return Err(invalid_mcp_story(
                    field,
                    format!("missing dialogue {dialogue_id}"),
                ));
            }
        }
    }
    if quest.objectives.is_empty() {
        return Err(invalid_mcp_story(
            "quest.objectives",
            "at least one objective is required",
        ));
    }
    let mut objective_ids = BTreeSet::new();
    for objective in &quest.objectives {
        validate_symbol("quest.objective_id", &objective.objective_id)?;
        if !objective_ids.insert(objective.objective_id.as_str()) {
            return Err(invalid_mcp_story(
                "quest.objective_id",
                format!("duplicate objective {}", objective.objective_id),
            ));
        }
        validate_single_line("quest.objective.description", &objective.description)?;
        validate_single_line("quest.objective.target_ref", &objective.target_ref)?;
        if objective.required_count == 0 {
            return Err(invalid_mcp_story(
                "quest.objective.required_count",
                "required count must be greater than zero",
            ));
        }
    }
    validate_symbol_list("quest.rewards", &quest.rewards)
}

pub(super) fn validate_cinematic(
    state: &McpStoryState,
    cinematic: &CinematicStage,
) -> Result<(), EngineError> {
    validate_symbol("cinematic.cinematic_id", &cinematic.cinematic_id)?;
    validate_single_line("cinematic.title", &cinematic.title)?;
    if cinematic.beats.is_empty() || cinematic.beats.len() > MAX_LIST_LEN {
        return Err(invalid_mcp_story(
            "cinematic.beats",
            format!("beat count must be in 1..={MAX_LIST_LEN}"),
        ));
    }
    let dialogue_ids = state
        .dialogues
        .iter()
        .map(|dialogue| dialogue.dialogue_id.as_str())
        .collect::<BTreeSet<_>>();
    let mut beat_ids = BTreeSet::new();
    let mut starts = BTreeSet::new();
    for beat in &cinematic.beats {
        validate_symbol("cinematic.beat_id", &beat.beat_id)?;
        if !beat_ids.insert(beat.beat_id.as_str()) || !starts.insert(beat.start_ms) {
            return Err(invalid_mcp_story(
                "cinematic.beats",
                "beat ids and start times must be unique",
            ));
        }
        if beat.duration_ms == 0 {
            return Err(invalid_mcp_story(
                "cinematic.duration_ms",
                "duration must be greater than zero",
            ));
        }
        validate_single_line("cinematic.camera", &beat.camera)?;
        validate_single_line("cinematic.mood", &beat.mood)?;
        validate_single_line("cinematic.staging", &beat.staging)?;
        if let Some(expression) = &beat.expression {
            validate_single_line("cinematic.expression", expression)?;
        }
        if let Some(dialogue_id) = &beat.dialogue_id {
            validate_symbol("cinematic.dialogue_id", dialogue_id)?;
            if !dialogue_ids.contains(dialogue_id.as_str()) {
                return Err(invalid_mcp_story(
                    "cinematic.dialogue_id",
                    format!("missing dialogue {dialogue_id}"),
                ));
            }
        }
    }
    Ok(())
}

pub(super) fn validate_lore(lore: &LoreContext) -> Result<(), EngineError> {
    validate_symbol("lore.lore_id", &lore.lore_id)?;
    validate_single_line("lore.title", &lore.title)?;
    if lore.body.trim().is_empty() || lore.body.len() > MAX_TEXT_LEN {
        return Err(invalid_mcp_story(
            "lore.body",
            "body must be bounded non-empty text",
        ));
    }
    if lore.source_refs.is_empty() {
        return Err(invalid_mcp_story(
            "lore.source_refs",
            "at least one source ref is required",
        ));
    }
    validate_symbol_list("lore.source_refs", &lore.source_refs)?;
    validate_symbol_list("lore.tags", &lore.tags)
}

fn validate_symbol_list(field: &str, values: &[String]) -> Result<(), EngineError> {
    if values.len() > MAX_LIST_LEN {
        return Err(invalid_mcp_story(
            field,
            format!("list length must be <= {MAX_LIST_LEN}"),
        ));
    }
    let mut seen = BTreeSet::new();
    for value in values {
        validate_symbol(field, value)?;
        if !seen.insert(value.as_str()) {
            return Err(invalid_mcp_story(field, format!("duplicate value {value}")));
        }
    }
    Ok(())
}

fn validate_single_line(field: &str, value: &str) -> Result<(), EngineError> {
    if value.trim().is_empty() || value.len() > MAX_TEXT_LEN || value.contains(['\n', '\r', '\t']) {
        return Err(invalid_mcp_story(
            field,
            "value must be non-empty bounded single-line text",
        ));
    }
    Ok(())
}

fn validate_symbol(field: &str, value: &str) -> Result<(), EngineError> {
    let mut chars = value.chars();
    let Some(first) = chars.next() else {
        return Err(invalid_mcp_story(field, "symbol cannot be empty"));
    };
    if !(first.is_ascii_alphabetic() || first == '_')
        || !chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
    {
        return Err(invalid_mcp_story(
            field,
            "symbol must be an ASCII identifier",
        ));
    }
    Ok(())
}
