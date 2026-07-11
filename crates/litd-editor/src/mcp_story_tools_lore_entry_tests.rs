use std::{fs, path::Path};

use serde_json::json;

use super::*;

#[test]
fn issue1049_lore_entries_author_world_bible_and_read_real_state() {
    crate::mcp_project_tools::ensure_project_root_env_for_tests();
    let (_fsv_run, root) =
        crate::fsv_support::artifact_dir("issue1049_lore_entries", "unit").unwrap();
    reset_root(&root);
    let state_path = root.join("story-state-aster");
    let ledger_path = root.join("lore-entry-ledger-aster");

    let output = call_mcp_story_tool(
        UPSERT_LORE_ENTRY_TOOL,
        json!({
            "state_path": state_path,
            "ledger_path": ledger_path,
            "state_id": "issue1049-world-bible-state",
            "ledger_id": "issue1049-lore-entry-ledger",
            "request_id": "issue1049-world-bible",
            "requested_by": "litd-editor-issue1049-test",
            "entries": sample_world_bible_entries()
        }),
    )
    .unwrap();
    assert_eq!(output.tool_name, UPSERT_LORE_ENTRY_TOOL);

    let read = call_mcp_story_tool(READ_STORY_TOOL, json!({ "state_path": state_path })).unwrap();
    let state = &read.result["state_readback"];
    assert_eq!(state["lore_entry_count"], 10);
    assert_eq!(state["lore_entry_link_count"], 9);
    assert_eq!(state["lore_timeline_marker_count"], 2);
    assert_eq!(state["lore_kind_counts"]["deity"], 1);
    assert_eq!(state["lore_kind_counts"]["timeline"], 1);
    assert_eq!(
        state["state"]["lore_entries"][0]["body_rich_text"],
        "## Vhael\nA quiet star-deity whose ember laws shape oaths in the Ashen Reach."
    );
    let ledger = read_mcp_story_tool_ledger(&ledger_path).unwrap();
    assert_eq!(ledger.ledger.records[0].tool_name, UPSERT_LORE_ENTRY_TOOL);
    assert_eq!(ledger.ledger.records[0].lore_entry_count, 10);
    assert_eq!(ledger.ledger.records[0].lore_entry_link_count, 9);
}

#[test]
fn issue1049_lore_entries_edges_fail_closed_without_writing() {
    crate::mcp_project_tools::ensure_project_root_env_for_tests();
    let (_fsv_run, root) =
        crate::fsv_support::artifact_dir("issue1049_lore_entries", "edges").unwrap();
    reset_root(&root);
    let state_path = root.join("story-state-aster");
    let seed_ledger = root.join("seed-ledger-aster");
    seed_world_bible(&state_path, &seed_ledger);
    let edge_ledger = root.join("edge-ledger-aster");

    assert_edge_no_write(
        &state_path,
        &edge_ledger,
        json!([]),
        "at least one lore entry",
    );
    let mut dangling = sample_world_bible_entries();
    dangling[0]["links"][0]["target_entry_id"] = json!("place_missing");
    assert_edge_no_write(
        &state_path,
        &edge_ledger,
        dangling,
        "links to missing lore entry",
    );
    let mut active = sample_world_bible_entries();
    active[0]["body_rich_text"] = json!("## Broken\n<script>alert(1)</script>");
    assert_edge_no_write(&state_path, &edge_ledger, active, "active rich-text");
    let mut timeline = sample_world_bible_entries();
    timeline[8]["timeline_markers"] = json!([]);
    assert_edge_no_write(&state_path, &edge_ledger, timeline, "timeline and history");
}

fn seed_world_bible(state_path: &Path, ledger_path: &Path) {
    call_mcp_story_tool(
        UPSERT_LORE_ENTRY_TOOL,
        json!({
            "state_path": state_path,
            "ledger_path": ledger_path,
            "state_id": "issue1049-world-bible-state",
            "ledger_id": "issue1049-seed-ledger",
            "request_id": "issue1049-seed",
            "requested_by": "litd-editor-issue1049-test",
            "entries": sample_world_bible_entries()
        }),
    )
    .unwrap();
}

fn assert_edge_no_write(
    state_path: &Path,
    ledger_path: &Path,
    entries: serde_json::Value,
    expected: &str,
) {
    let before = state(state_path, ledger_path);
    let error = call_mcp_story_tool(
        UPSERT_LORE_ENTRY_TOOL,
        json!({
            "state_path": state_path,
            "ledger_path": ledger_path,
            "state_id": "issue1049-world-bible-state",
            "ledger_id": "issue1049-edge-ledger",
            "request_id": "issue1049-edge",
            "requested_by": "litd-editor-issue1049-test",
            "entries": entries
        }),
    )
    .unwrap_err();
    let after = state(state_path, ledger_path);
    assert_eq!(before, after);
    assert!(error.to_string().contains(expected), "{error}");
}

fn sample_world_bible_entries() -> serde_json::Value {
    json!([
        entry(
            "deity_vhael",
            "deity",
            "Vhael",
            "Star-deity of ember oaths.",
            "## Vhael\nA quiet star-deity whose ember laws shape oaths in the Ashen Reach.",
            "domain",
            "embers",
            [link(
                "place_ashen_reach",
                "watches",
                "Vhael watches the Reach through ash-stars."
            )],
            json!([])
        ),
        entry(
            "cabal_sable_choir",
            "cabal",
            "Sable Choir",
            "A hidden cabal of ash-singers.",
            "## Sable Choir\nThe Choir records forbidden hymns in smoke-glass vaults.",
            "agenda",
            "memory",
            [link(
                "deity_vhael",
                "serves",
                "The Choir claims its songs preserve Vhael's law."
            )],
            json!([])
        ),
        entry(
            "faction_ember_crown",
            "faction",
            "Ember Crown",
            "A claimant faction seeking ancient regalia.",
            "## Ember Crown\nCrownward houses gather relic taxes from road settlements.",
            "stance",
            "claimant",
            [link(
                "artifact_cinder_astrolabe",
                "seeks",
                "The Crown wants the astrolabe as proof of mandate."
            )],
            json!([])
        ),
        entry(
            "race_glassborn",
            "race",
            "Glassborn",
            "A people marked by translucent ash-veins.",
            "## Glassborn\nGlassborn artisans read stormlight trapped inside cinder panes.",
            "origin",
            "ashfall",
            [link(
                "place_ashen_reach",
                "inhabits",
                "Glassborn enclaves sit along the Reach's broken roads."
            )],
            json!([])
        ),
        entry(
            "place_ashen_reach",
            "place",
            "Ashen Reach",
            "A wind-scoured frontier of cinder roads.",
            "## Ashen Reach\nBlack rain and ember roads divide the last bright settlements.",
            "region",
            "frontier",
            json!([]),
            json!([])
        ),
        entry(
            "event_first_ashen_rain",
            "event",
            "First Ashen Rain",
            "The first skyfall that changed the Reach.",
            "## First Ashen Rain\nThe rain made maps unreliable and turned temple bells black.",
            "era",
            "rainfall",
            [link(
                "culture_roadwake",
                "shaped",
                "Roadwake rites began after the first black rain."
            )],
            json!([])
        ),
        entry(
            "artifact_cinder_astrolabe",
            "artifact",
            "Cinder Astrolabe",
            "A relic that maps ember constellations.",
            "## Cinder Astrolabe\nIts rings click only when a sworn oath is broken nearby.",
            "material",
            "smoke_bronze",
            [link(
                "deity_vhael",
                "attuned_to",
                "The astrolabe answers Vhael's ember laws."
            )],
            json!([])
        ),
        entry(
            "culture_roadwake",
            "culture",
            "Roadwake",
            "Funerary road culture of caravan kin.",
            "## Roadwake\nRoadwake families burn cedar wheels for the dead at dawn.",
            "rite",
            "wheel_pyres",
            [link(
                "place_ashen_reach",
                "belongs_to",
                "Roadwake rites mark safe paths through the Reach."
            )],
            json!([])
        ),
        entry(
            "timeline_fall_of_day",
            "timeline",
            "Fall of Day",
            "Timeline of the Reach's dimming.",
            "## Fall of Day\nA living chronology used by scribes to align ruins and reigns.",
            "span",
            "three_eras",
            [link(
                "event_first_ashen_rain",
                "contains",
                "The first ash rain begins the dimming calendar."
            )],
            [
                marker("marker_rain", "First Ashen Rain", 1),
                marker("marker_crown", "Ember Crown Rises", 2)
            ]
        ),
        entry(
            "entity_orren_mapless",
            "entity",
            "Orren Mapless",
            "A guide who remembers roads by scent.",
            "## Orren Mapless\nOrren carries no charts and refuses Crown coin.",
            "profession",
            "guide",
            [link(
                "culture_roadwake",
                "raised_by",
                "Roadwake caravans taught Orren the mourning roads."
            )],
            json!([])
        )
    ])
}

fn entry(
    entry_id: &str,
    kind: &str,
    title: &str,
    summary: &str,
    body_rich_text: &str,
    meta_key: &str,
    meta_value: &str,
    links: impl serde::Serialize,
    timeline_markers: impl serde::Serialize,
) -> serde_json::Value {
    json!({
        "entry_id": entry_id,
        "kind": kind,
        "title": title,
        "summary": summary,
        "body_rich_text": body_rich_text,
        "metadata": { meta_key: meta_value },
        "source_refs": ["issue_1048", "issue_1049"],
        "tags": ["ashen_reach", "world_bible"],
        "links": links,
        "timeline_markers": timeline_markers
    })
}

fn link(target_entry_id: &str, relation: &str, description: &str) -> serde_json::Value {
    json!({
        "target_entry_id": target_entry_id,
        "relation": relation,
        "description": description
    })
}

fn marker(marker_id: &str, label: &str, order: i32) -> serde_json::Value {
    json!({
        "marker_id": marker_id,
        "label": label,
        "order": order,
        "description": format!("{label} chronology marker")
    })
}

fn state(state_path: &Path, ledger_path: &Path) -> serde_json::Value {
    let readback = if state_path.exists() {
        Some(read_mcp_story_state(state_path).unwrap())
    } else {
        None
    };
    json!({
        "state_exists": state_path.exists(),
        "state_bytes": fs::metadata(state_path).map(|metadata| metadata.len()).unwrap_or(0),
        "lore_entry_count": readback.as_ref().map(|readback| readback.lore_entry_count).unwrap_or(0),
        "lore_entry_link_count": readback.as_ref().map(|readback| readback.lore_entry_link_count).unwrap_or(0),
        "lore_timeline_marker_count": readback.as_ref().map(|readback| readback.lore_timeline_marker_count).unwrap_or(0),
        "ledger_exists": ledger_path.exists(),
        "ledger_bytes": fs::metadata(ledger_path).map(|metadata| metadata.len()).unwrap_or(0)
    })
}

fn reset_root(root: &Path) {
    if root.exists() {
        fs::remove_dir_all(root).unwrap();
    }
    fs::create_dir_all(root).unwrap();
}
