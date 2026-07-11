use std::{collections::BTreeMap, path::PathBuf};

use litd_engine::wasm_script::WasmScriptArtifact;
use serde::{Deserialize, Serialize};

use crate::sound_editor::{
    NamedSoundVariable, SoundCategory, SoundEditorRecord, TriggerSoundBinding,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TriggerValueType {
    Integer,
    Real,
    Boolean,
    String,
    UnitId,
    RegionId,
    SoundVariable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TriggerVariableScope {
    Global,
    Local,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TriggerVariable {
    pub name: String,
    pub value_type: TriggerValueType,
    pub scope: TriggerVariableScope,
    pub is_array: bool,
    pub initial_value: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EcaGraph {
    pub trigger_id: String,
    pub display_name: String,
    pub enabled: bool,
    pub folder_path: Option<String>,
    pub events: Vec<EcaNode>,
    pub conditions: Vec<EcaNode>,
    pub actions: Vec<EcaNode>,
    pub wasm_escape: Option<WasmEscape>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EcaNode {
    pub node_id: String,
    pub operation: String,
    pub order: u32,
    pub args: BTreeMap<String, String>,
    pub variable_refs: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WasmEscape {
    pub script_id: String,
    pub wat_source: String,
    pub wat_source_sha256: Option<String>,
    pub entry_point: String,
    pub fuel_budget: u64,
    pub approved_reason: String,
    pub gui_metadata_json: Option<String>,
    pub artifact: Option<WasmScriptArtifact>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RuntimeCueKind {
    Timer,
    Camera,
    Dialog,
    Fog,
    Effect,
    Sound,
    Quest,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimeCue {
    pub cue_id: String,
    pub trigger_id: String,
    pub kind: RuntimeCueKind,
    pub properties: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UpsertVariableArgs {
    pub state_path: PathBuf,
    pub ledger_path: PathBuf,
    pub state_id: String,
    pub ledger_id: String,
    pub request_id: String,
    pub requested_by: String,
    pub variable: TriggerVariable,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UpsertEcaGraphArgs {
    pub state_path: PathBuf,
    pub ledger_path: PathBuf,
    pub state_id: String,
    pub ledger_id: String,
    pub request_id: String,
    pub requested_by: String,
    pub graph: EcaGraph,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UpsertRuntimeCueArgs {
    pub state_path: PathBuf,
    pub ledger_path: PathBuf,
    pub state_id: String,
    pub ledger_id: String,
    pub request_id: String,
    pub requested_by: String,
    pub cue: RuntimeCue,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadTriggerRuntimeArgs {
    pub state_path: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImportSoundArgs {
    pub record_path: PathBuf,
    pub ledger_path: PathBuf,
    pub ledger_id: String,
    pub request_id: String,
    pub requested_by: String,
    pub initial_record: Option<SoundEditorRecord>,
    pub source_path: PathBuf,
    pub category: SoundCategory,
    pub asset_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UpsertSoundVariableArgs {
    pub record_path: PathBuf,
    pub ledger_path: PathBuf,
    pub ledger_id: String,
    pub request_id: String,
    pub requested_by: String,
    pub initial_record: Option<SoundEditorRecord>,
    pub sound: NamedSoundVariable,
    pub trigger_binding: Option<TriggerSoundBinding>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PreviewSoundArgs {
    pub record_path: PathBuf,
    pub runtime_path: PathBuf,
    pub ledger_path: PathBuf,
    pub ledger_id: String,
    pub request_id: String,
    pub requested_by: String,
    pub variable_name: String,
    pub cursor_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadSoundEditorArgs {
    pub record_path: PathBuf,
    pub runtime_path: Option<PathBuf>,
}
