//! The authored help corpus (#900): grounded how-to guides plus a few live
//! project entities, ingested into Calyx so the editor's ONE help path can
//! answer context-aware "How do I...?" questions with real citations.
//!
//! Each guide is an [`EngineContentRecord`] whose `source.path` is the canonical
//! `help://editor/guides/<id>` location of that help doc and whose body is the
//! real how-to text. (Guides ride the `Lore`/knowledge content kind; the help
//! engine recognizes a guide by its `help://editor/guides/` source prefix so
//! citations can label it "guide" without a new content-kind variant.) The
//! project entities (a unit, an ability) are the SAME base object-editor sample
//! the editor ships (`base.unit.footman`, `ability.issue732.defend`), so "how do
//! I add a unit ability" can cite both the how-to guide AND the concrete example
//! a beginner copies.

use serde_json::json;

use crate::calyx_content::{EngineContentKind, EngineContentRecord, EngineContentSource};

/// Canonical source-path prefix for an authored help guide. The help engine uses
/// it to tell a how-to guide (docs corpus) from a project entity in a citation.
pub const HELP_GUIDE_SOURCE_PREFIX: &str = "help://editor/guides/";

/// Stable id of the guide that answers "how do I add a unit ability" -- the
/// #900 headless-FSV target. Kept as a constant so tests/examples assert the
/// grounded top citation without re-typing the string.
pub const HELP_GUIDE_ADD_UNIT_ABILITY: &str = "guide-add-unit-ability";

/// The authored help corpus: how-to guides (the docs corpus) plus live project
/// entities (the current project). Deterministic and ordering-stable.
pub fn help_corpus() -> Vec<EngineContentRecord> {
    vec![
        guide(
            HELP_GUIDE_ADD_UNIT_ABILITY,
            "Add an ability to a unit",
            "add a unit ability grant give ability to unit",
            json!({
                "task": "add a unit ability",
                "summary": "Grant an existing ability to a unit by editing that unit's abilities list in the Object Editor.",
                "steps": [
                    "Switch the editor to Objects mode and open the Object Editor.",
                    "In the object list, select the Unit you want to modify (for example base.unit.footman).",
                    "Find the abilities.normal property on the selected unit inspector.",
                    "Add the ability id to the comma-separated abilities.normal value (for example ability.issue732.defend).",
                    "Save the project; the unit now owns the ability and playtest will show it on the unit's command card."
                ],
                "fields": ["abilities.normal", "object.category=Unit"],
                "keywords": ["ability", "unit", "grant", "abilities", "command card", "object editor"],
                "related": ["guide-create-ability", "guide-add-unit"]
            }),
        ),
        guide(
            "guide-create-ability",
            "Create a new ability",
            "create new ability author ability spell effect",
            json!({
                "task": "create a new ability",
                "summary": "Author a brand-new ability, then grant it to units that should use it.",
                "steps": [
                    "Open the Object Editor and choose the Ability category.",
                    "Duplicate a similar base ability to inherit sane defaults.",
                    "Give the new ability a unique id and display name, then tune its cost, cooldown, range and effect.",
                    "Grant the finished ability to a unit via that unit's abilities.normal list."
                ],
                "keywords": ["ability", "create", "author", "cooldown", "effect", "spell"],
                "related": ["guide-add-unit-ability"]
            }),
        ),
        guide(
            "guide-add-unit",
            "Add a unit to your map",
            "add unit place unit spawn unit to map",
            json!({
                "task": "add a unit",
                "summary": "Place a unit on the map from the unit palette, then position and configure it.",
                "steps": [
                    "Switch to Objects mode and select a unit from the palette.",
                    "Click in the world viewport to place the unit at that location.",
                    "Use the inspector to set the owning player, facing and starting stats."
                ],
                "keywords": ["unit", "place", "spawn", "palette", "viewport", "player"],
                "related": ["guide-add-unit-ability"]
            }),
        ),
        guide(
            "guide-paint-terrain",
            "Paint terrain and place doodads",
            "paint terrain place doodad brush foliage sculpt",
            json!({
                "task": "paint terrain",
                "summary": "Sculpt the ground and scatter doodads with the terrain brush.",
                "steps": [
                    "Switch to Terrain mode to reveal the brush controls.",
                    "Pick a brush radius, falloff and density, then drag over the world to sculpt.",
                    "Choose a doodad from the palette and use Add Foliage to scatter it."
                ],
                "keywords": ["terrain", "brush", "doodad", "foliage", "sculpt", "density"],
                "related": []
            }),
        ),
        guide(
            "guide-create-trigger",
            "Create a trigger or event",
            "create trigger event script gameplay logic",
            json!({
                "task": "create a trigger",
                "summary": "Wire gameplay logic with an event-condition-action trigger graph.",
                "steps": [
                    "Switch to Triggers mode and add a new trigger graph.",
                    "Pick an event that starts the trigger (for example a unit entering a region).",
                    "Add conditions and actions, then save so the trigger runs during play."
                ],
                "keywords": ["trigger", "event", "condition", "action", "region", "logic"],
                "related": []
            }),
        ),
        guide(
            "guide-save-and-undo",
            "Save your project and undo changes",
            "save project undo redo autosave revert changes",
            json!({
                "task": "save and undo",
                "summary": "Persist your work and safely undo mistakes.",
                "steps": [
                    "Use Save (or rely on autosave) to persist the project to disk.",
                    "Press Undo to revert the last change and Redo to reapply it.",
                    "Autosave keeps a recent snapshot so long sessions never lose work."
                ],
                "keywords": ["save", "undo", "redo", "autosave", "revert", "history"],
                "related": []
            }),
        ),
        guide(
            "guide-playtest",
            "Playtest your map",
            "playtest test play run map preview game",
            json!({
                "task": "playtest",
                "summary": "Jump straight into the running game to feel your changes live.",
                "steps": [
                    "Press Play to enter play mode and drive the game with the play camera.",
                    "Exit play mode to return to editing with your edits preserved.",
                    "Iterate: tweak, play, and repeat for a tight author-to-see loop."
                ],
                "keywords": ["playtest", "play", "preview", "run", "camera", "iterate"],
                "related": []
            }),
        ),
        project_unit(),
        project_ability(),
    ]
}

/// The live-project unit the editor ships in its object-editor sample. Included
/// so help answers can cite a concrete unit the user can open and copy.
fn project_unit() -> EngineContentRecord {
    entity(
        EngineContentKind::Unit,
        "base.unit.footman",
        "Footman",
        "project://objects/base.unit.footman",
        json!({
            "object.category": "Unit",
            "object.display_name": "Footman",
            "abilities.normal": "ability.issue732.defend",
            "stats.move_speed": 270,
            "keywords": ["unit", "footman", "abilities", "melee"]
        }),
    )
}

/// The live-project ability the sample footman owns.
fn project_ability() -> EngineContentRecord {
    entity(
        EngineContentKind::Ability,
        "ability.issue732.defend",
        "Defend",
        "project://objects/ability.issue732.defend",
        json!({
            "object.category": "Ability",
            "object.display_name": "Defend",
            "summary": "A stance ability that reduces incoming pierce damage while active.",
            "keywords": ["ability", "defend", "stance", "unit"]
        }),
    )
}

fn guide(id: &str, title: &str, tagline: &str, payload: serde_json::Value) -> EngineContentRecord {
    let mut payload = payload;
    if let Some(object) = payload.as_object_mut() {
        object.insert("doc_kind".to_string(), json!("guide"));
        object.insert("tagline".to_string(), json!(tagline));
    }
    entity(
        EngineContentKind::Lore,
        id,
        title,
        &format!("{HELP_GUIDE_SOURCE_PREFIX}{id}"),
        payload,
    )
}

fn entity(
    kind: EngineContentKind,
    id: &str,
    display_name: &str,
    source_path: &str,
    payload: serde_json::Value,
) -> EngineContentRecord {
    EngineContentRecord {
        kind,
        id: id.to_string(),
        display_name: display_name.to_string(),
        payload,
        source: EngineContentSource {
            path: source_path.to_string(),
            author: "issue900-help-corpus".to_string(),
            source_hash: litd_hash::sha256_hex(
                format!("issue900:{}:{id}", kind.as_str()).as_bytes(),
            ),
        },
        anchors: Vec::new(),
    }
}
