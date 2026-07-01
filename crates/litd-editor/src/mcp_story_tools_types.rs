use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoryCharacter {
    pub character_id: String,
    pub display_name: String,
    pub role: String,
    pub voice_tags: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DialogueTree {
    pub dialogue_id: String,
    pub title: String,
    pub nodes: Vec<DialogueNode>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DialogueNode {
    pub node_id: String,
    pub speaker_id: String,
    pub line: String,
    pub choices: Vec<DialogueChoice>,
    pub quest_effects: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DialogueChoice {
    pub choice_id: String,
    pub text: String,
    pub target_node_id: Option<String>,
    pub conditions: Vec<String>,
    pub effects: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestArc {
    pub quest_id: String,
    pub title: String,
    pub start_dialogue_id: Option<String>,
    pub completion_dialogue_id: Option<String>,
    pub objectives: Vec<QuestObjective>,
    pub rewards: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestObjective {
    pub objective_id: String,
    pub description: String,
    pub target_ref: String,
    pub required_count: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CinematicStage {
    pub cinematic_id: String,
    pub title: String,
    pub beats: Vec<CinematicBeat>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CinematicBeat {
    pub beat_id: String,
    pub start_ms: u32,
    pub duration_ms: u32,
    pub camera: String,
    pub mood: String,
    pub staging: String,
    pub expression: Option<String>,
    pub dialogue_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoreContext {
    pub lore_id: String,
    pub title: String,
    pub body: String,
    pub source_refs: Vec<String>,
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UpsertDialogueQuestArgs {
    pub state_path: PathBuf,
    pub ledger_path: PathBuf,
    pub state_id: String,
    pub ledger_id: String,
    pub request_id: String,
    pub requested_by: String,
    pub characters: Vec<StoryCharacter>,
    pub dialogue: Option<DialogueTree>,
    pub quests: Vec<QuestArc>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StageCinematicArgs {
    pub state_path: PathBuf,
    pub ledger_path: PathBuf,
    pub state_id: String,
    pub ledger_id: String,
    pub request_id: String,
    pub requested_by: String,
    pub cinematic: CinematicStage,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UpsertLoreContextArgs {
    pub state_path: PathBuf,
    pub ledger_path: PathBuf,
    pub state_id: String,
    pub ledger_id: String,
    pub request_id: String,
    pub requested_by: String,
    pub lore: LoreContext,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadStoryArgs {
    pub state_path: PathBuf,
}
