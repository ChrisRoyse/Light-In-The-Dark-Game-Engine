use litd_engine::{
    ai::load_ai_controller_run_json,
    fsv_artifacts::begin_issue_run,
    math::{Fixed, FixedVec3},
    nav::{NavBakeInput, NavCellCoord, NavPathingFlags, NavTerrainCellInput, bake_navmesh},
    sim::{FixedTickSim, SimConfig},
};

use super::*;

#[test]
fn computer_opponent_authors_and_lowers_chase_order() {
    crate::mcp_project_tools::ensure_project_root_env_for_tests();
    let run = begin_issue_run("issue852_computer_opponents_unit").unwrap();
    let root = run.run_dir();
    let state_path = root.join("agent-state-aster");
    let opponents = vec![opponent("agent.unit", "unit.ai", 852)];
    let authoring = author_computer_opponents(&ComputerOpponentAuthoringArgs {
        state_path: state_path.clone(),
        ledger_dir: root.join("authoring-ledgers"),
        state_id: "issue852_unit_state".to_string(),
        requested_by: "issue852_unit".to_string(),
        opponents: opponents.clone(),
    })
    .unwrap();
    assert_eq!(authoring.binding_count, 1);
    let mut sim = FixedTickSim::<4>::new(SimConfig::new(1).unwrap(), 852).unwrap();
    let ai = sim
        .spawn_body(v(0, 0, 0), FixedVec3::ZERO, FixedVec3::ZERO)
        .unwrap();
    let human = sim
        .spawn_body(v(2, 0, 0), FixedVec3::ZERO, FixedVec3::ZERO)
        .unwrap();
    let controller_path = root.join("controller-aster");
    let ledger_path = root.join("opponent-ledger-aster");
    let ledger = lower_computer_opponent_orders(
        &ComputerOpponentRuntimeArgs {
            run_id: "issue852-unit".to_string(),
            state_path,
            controller_run_path: controller_path.clone(),
            ledger_path: ledger_path.clone(),
            opponents,
            objects: vec![ComputerOpponentObject {
                object_id: "unit.ai".to_string(),
                body_id: ai,
                nav_cell: NavCellCoord::new(0, 0),
                faction: "ai".to_string(),
                source_id: 852,
                alive: true,
            }],
            targets: vec![ComputerOpponentTarget {
                entity_id: "player.human".to_string(),
                body_id: human,
                nav_cell: NavCellCoord::new(2, 0),
                faction: "human".to_string(),
                alive: true,
            }],
        },
        &line_navmesh(3),
        &sim,
    )
    .unwrap();
    let controller = load_ai_controller_run_json(&controller_path).unwrap();
    assert_eq!(controller.report.order_count, 1);
    assert_eq!(ledger.ledger.order_count, 1);
    assert_eq!(read_computer_opponent_ledger(&ledger_path).unwrap(), ledger);
}

#[test]
fn duplicate_computer_player_fails_loud_before_write() {
    crate::mcp_project_tools::ensure_project_root_env_for_tests();
    let run = begin_issue_run("issue852_computer_opponents_duplicate").unwrap();
    let root = run.run_dir();
    let mut opponents = vec![
        opponent("agent.a", "unit.a", 852),
        opponent("agent.b", "unit.b", 853),
    ];
    opponents[1].player_id = opponents[0].player_id;
    let state_path = root.join("duplicate-state-aster");
    let error = author_computer_opponents(&ComputerOpponentAuthoringArgs {
        state_path: state_path.clone(),
        ledger_dir: root.join("duplicate-ledgers"),
        state_id: "issue852_duplicate".to_string(),
        requested_by: "issue852_unit".to_string(),
        opponents,
    })
    .unwrap_err()
    .to_string();
    assert!(error.contains("duplicate player id"));
    assert!(!state_path.exists());
}

fn opponent(agent_id: &str, object_id: &str, source_id: u32) -> ComputerOpponentDefinition {
    ComputerOpponentDefinition {
        player_id: (source_id % 10) as u8,
        player_name: agent_id.to_string(),
        agent_id: agent_id.to_string(),
        object_id: object_id.to_string(),
        display_name: agent_id.to_string(),
        faction: "ai".to_string(),
        source_id,
        region_id: "region.test".to_string(),
        enabled: true,
        script: ComputerOpponentScript {
            script_id: format!("script.{agent_id}"),
            behavior_preset: "melee_guardian".to_string(),
            prompt: "guard lane and attack enemies".to_string(),
            model_id: "model.local.tiny_agent".to_string(),
            personality: "melee".to_string(),
            allowed_intents: vec!["intent.attack".to_string(), "intent.chase".to_string()],
            forbidden_intents: vec!["intent.attack_civilian".to_string()],
            sight_range_cells: 8,
            attack_range_cells: 1,
            threat_range_cells: 8,
            path_max_expansions: 16,
            attack_damage_fp: 7,
        },
    }
}

fn line_navmesh(width: i32) -> litd_engine::nav::BakedNavMesh {
    let cells = (0..width)
        .map(|x| NavTerrainCellInput {
            id: format!("cell.{x:02}"),
            x,
            z: 0,
            height_fp: 0,
            flags: NavPathingFlags::default(),
        })
        .collect::<Vec<_>>();
    bake_navmesh(&NavBakeInput::new(Fixed::ONE.raw(), cells, Vec::new())).unwrap()
}

fn v(x: i32, y: i32, z: i32) -> FixedVec3 {
    FixedVec3::from_i32s(x, y, z)
}
