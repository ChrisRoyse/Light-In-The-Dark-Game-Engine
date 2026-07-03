use std::{fs, path::Path};

use litd_hash::sha256_hex;
use serde_json::{Value, json};

use super::*;
use crate::{
    EngineError,
    fsv_artifacts::{begin_issue_run, issue_root},
};

#[test]
fn issue1320_astar_path_source_truth_fsv() {
    let run = begin_issue_run("issue1320_astar_path").unwrap();
    let navmesh_path = run.run_dir().join("astar-wall-navmesh.json");
    let path_path = run.run_dir().join("astar-wall-path.json");
    let before = json!({
        "navmesh": file_state(&navmesh_path),
        "path": file_state(&path_path),
    });

    let navmesh = bake_navmesh(&wall_input()).unwrap();
    let navmesh_readback = write_navmesh_json(&navmesh_path, &navmesh).unwrap();
    let loaded_navmesh = load_navmesh_json(&navmesh_path).unwrap().navmesh;
    let query = NavPathQuery::new(coord(0, 0), coord(4, 0), 100);
    let path = find_path_with_budget(&loaded_navmesh, query).unwrap();
    let path_readback = write_nav_path_json(&path_path, &path).unwrap();
    let disk_bytes = fs::read(&path_path).unwrap();
    let disk_path: NavPath = serde_json::from_slice(&disk_bytes).unwrap();
    let expected_coords = vec![
        (0, 0),
        (1, 0),
        (1, 1),
        (1, 2),
        (1, 3),
        (1, 4),
        (2, 4),
        (3, 4),
        (3, 3),
        (3, 2),
        (3, 1),
        (3, 0),
        (4, 0),
    ];
    assert_eq!(path_coords(&disk_path), expected_coords);
    assert_eq!(disk_path.total_cost_fp, 12 * 1024);
    assert_eq!(path_readback.sha256, sha256_hex(&disk_bytes));
    assert_eq!(path_readback.path_result, path);

    let start_goal = start_goal_edge(&loaded_navmesh, run.run_dir());
    let max_grid = max_grid_edge(run.run_dir());
    let empty_navmesh = failing_path_edge(
        "empty_navmesh",
        empty_navmesh(),
        NavPathQuery::new(coord(0, 0), coord(0, 0), 1),
        run.run_dir(),
    );
    let unreachable = failing_path_edge(
        "unreachable",
        bake_navmesh(&barrier_input()).unwrap(),
        NavPathQuery::new(coord(0, 1), coord(2, 1), 32),
        run.run_dir(),
    );
    let out_of_bounds = failing_path_edge(
        "out_of_bounds",
        loaded_navmesh.clone(),
        NavPathQuery::new(coord(-1, 0), coord(4, 0), 32),
        run.run_dir(),
    );
    let budget = failing_path_edge(
        "budget",
        loaded_navmesh.clone(),
        NavPathQuery::new(coord(0, 0), coord(4, 0), 2),
        run.run_dir(),
    );

    let after = json!({
        "navmesh": file_state(&navmesh_path),
        "path": file_state(&path_path),
    });
    let report = json!({
        "schema_version": 1,
        "issue": 1320,
        "source_of_truth": {
            "navmesh_path": navmesh_path,
            "navmesh_sha256": navmesh_readback.sha256,
            "navmesh_fnv1a64": navmesh_readback.fnv1a64,
            "path_path": path_path,
            "path_sha256": path_readback.sha256,
            "path_fnv1a64": path_readback.fnv1a64,
            "latest_manifest_path": run.latest_manifest_path(),
        },
        "happy_path": {
            "before": before,
            "after": after,
            "expected": {
                "coords": expected_coords,
                "total_cost_fp": 12288,
                "node_count": 13,
            },
            "actual": {
                "coords": path_coords(&disk_path),
                "total_cost_fp": disk_path.total_cost_fp,
                "node_count": disk_path.nodes.len(),
                "expanded_nodes": disk_path.expanded_nodes,
                "frontier_peak": disk_path.frontier_peak,
                "fnv1a64": disk_path.fnv1a64,
            }
        },
        "edges": {
            "start_equals_goal": start_goal,
            "max_grid": max_grid,
            "empty_navmesh": empty_navmesh,
            "unreachable": unreachable,
            "out_of_bounds": out_of_bounds,
            "budget": budget,
        }
    });
    let report_readback = run.write_report(&report).unwrap();
    assert_eq!(
        report_readback.json["happy_path"]["actual"]["node_count"],
        13
    );
    assert_eq!(
        report_readback.json["edges"]["unreachable"]["error"]["code"],
        "LITD-NAV-PATH-NOT-FOUND"
    );
    println!(
        "ISSUE1320_ASTAR_FSV_REPORT path={} bytes={} sha256={} path_json={} path_sha256={} path_fnv1a64={} node_count={} total_cost_fp={} start_goal_cost={} max_nodes={} empty_code={} unreachable_code={} out_of_bounds_code={} budget_code={}",
        report_readback.path.display(),
        report_readback.bytes.len(),
        report_readback.sha256,
        path_readback.path.display(),
        path_readback.sha256,
        path_readback.fnv1a64,
        disk_path.nodes.len(),
        disk_path.total_cost_fp,
        report_readback.json["edges"]["start_equals_goal"]["after"]["total_cost_fp"],
        report_readback.json["edges"]["max_grid"]["after"]["node_count"],
        report_readback.json["edges"]["empty_navmesh"]["error"]["code"],
        report_readback.json["edges"]["unreachable"]["error"]["code"],
        report_readback.json["edges"]["out_of_bounds"]["error"]["code"],
        report_readback.json["edges"]["budget"]["error"]["code"],
    );
}

fn start_goal_edge(navmesh: &BakedNavMesh, root: &Path) -> Value {
    let path = root.join("edge-start-goal-path.json");
    let before = file_state(&path);
    let result = find_path(navmesh, coord(1, 0), coord(1, 0)).unwrap();
    let readback = write_nav_path_json(&path, &result).unwrap();
    let disk = load_nav_path_json(&path).unwrap().path_result;
    assert_eq!(disk.nodes.len(), 1);
    assert_eq!(disk.total_cost_fp, 0);
    json!({
        "before": before,
        "after": {
            "exists": path.exists(),
            "bytes": readback.bytes,
            "sha256": readback.sha256,
            "fnv1a64": readback.fnv1a64,
            "node_count": disk.nodes.len(),
            "total_cost_fp": disk.total_cost_fp,
        }
    })
}

fn max_grid_edge(root: &Path) -> Value {
    let path = root.join("edge-max-grid-path.json");
    let before = file_state(&path);
    let navmesh = bake_navmesh(&open_grid_input(32, 32)).unwrap();
    let query = NavPathQuery::new(coord(0, 0), coord(31, 31), 2048);
    let result = find_path_with_budget(&navmesh, query).unwrap();
    let readback = write_nav_path_json(&path, &result).unwrap();
    let disk = load_nav_path_json(&path).unwrap().path_result;
    assert_eq!(disk.nodes.len(), 63);
    assert_eq!(disk.total_cost_fp, 62 * 1024);
    json!({
        "before": before,
        "after": {
            "exists": path.exists(),
            "bytes": readback.bytes,
            "sha256": readback.sha256,
            "fnv1a64": readback.fnv1a64,
            "node_count": disk.nodes.len(),
            "total_cost_fp": disk.total_cost_fp,
            "first": disk.nodes.first(),
            "last": disk.nodes.last(),
        },
        "expected": {
            "node_count": 63,
            "total_cost_fp": 63488,
        }
    })
}

fn failing_path_edge(
    label: &str,
    navmesh: BakedNavMesh,
    query: NavPathQuery,
    root: &Path,
) -> Value {
    let path = root.join(format!("edge-{label}-path.json"));
    let before = file_state(&path);
    let error = attempt_path_and_write(&navmesh, query, &path).unwrap_err();
    let after = file_state(&path);
    assert!(!path.exists());
    json!({
        "before": before,
        "after": after,
        "error": error_report(&error),
    })
}

fn attempt_path_and_write(
    navmesh: &BakedNavMesh,
    query: NavPathQuery,
    path: &Path,
) -> Result<(), EngineError> {
    let result = find_path_with_budget(navmesh, query)?;
    write_nav_path_json(path, &result).map(|_| ())
}

fn wall_input() -> NavBakeInput {
    let cells = rectangular_cells(5, 5);
    NavBakeInput::new(1024, cells, vec![blocker("stone_wall", 2, 0, 2, 3)])
}

fn barrier_input() -> NavBakeInput {
    let cells = rectangular_cells(3, 3);
    NavBakeInput::new(1024, cells, vec![blocker("closed_barrier", 1, 0, 1, 2)])
}

fn open_grid_input(width: i32, depth: i32) -> NavBakeInput {
    NavBakeInput::new(1024, rectangular_cells(width, depth), Vec::new())
}

fn rectangular_cells(width: i32, depth: i32) -> Vec<NavTerrainCellInput> {
    let mut cells = Vec::new();
    for z in 0..depth {
        for x in 0..width {
            cells.push(NavTerrainCellInput {
                id: format!("terrain_cell_{x}_{z}"),
                x,
                z,
                height_fp: 0,
                flags: NavPathingFlags::default(),
            });
        }
    }
    cells
}

fn empty_navmesh() -> BakedNavMesh {
    BakedNavMesh {
        schema: NAVMESH_SCHEMA.to_string(),
        source_input_schema: NAV_BAKE_INPUT_SCHEMA.to_string(),
        cell_size_fp: 1024,
        bounds: BakedNavBounds {
            min_x: 0,
            max_x: 0,
            min_z: 0,
            max_z: 0,
            width: 0,
            depth: 0,
        },
        terrain_cell_count: 0,
        static_blocker_count: 0,
        walkable_cell_count: 0,
        blocked_cell_count: 0,
        boundary_matches_input: true,
        cells: Vec::new(),
        fnv1a64: String::new(),
    }
}

fn coord(x: i32, z: i32) -> NavCellCoord {
    NavCellCoord::new(x, z)
}

fn blocker(id: &str, min_x: i32, min_z: i32, max_x: i32, max_z: i32) -> NavStaticBlockerInput {
    NavStaticBlockerInput {
        id: id.to_string(),
        min_x,
        min_z,
        max_x,
        max_z,
    }
}

fn path_coords(path: &NavPath) -> Vec<(i32, i32)> {
    path.nodes.iter().map(|node| (node.x, node.z)).collect()
}

fn file_state(path: &Path) -> Value {
    json!({
        "path": path.display().to_string(),
        "exists": path.exists(),
        "bytes": fs::metadata(path).map(|meta| meta.len()).ok(),
    })
}

fn error_report(error: &EngineError) -> Value {
    let report = error.report();
    json!({
        "code": report.code,
        "message": report.message,
        "remediation": report.remediation,
    })
}

#[test]
fn issue1320_latest_fsv_manifest_points_at_real_report() {
    let root = issue_root("issue1320_astar_path");
    let manifest_path = root.join("latest-manifest.json");
    if !manifest_path.exists() {
        return;
    }
    let bytes = fs::read(&manifest_path).unwrap();
    let manifest: Value = serde_json::from_slice(&bytes).unwrap();
    let report_path = Path::new(manifest["report_path"].as_str().unwrap());
    let report_bytes = fs::read(report_path).unwrap();
    assert_eq!(sha256_hex(&report_bytes), manifest["report_sha256"]);
}
