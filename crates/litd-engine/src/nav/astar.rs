use std::collections::{BTreeMap, BTreeSet};

use litd_hash::Fnv1a64;
use serde::{Deserialize, Serialize};

use crate::{
    EngineError,
    nav::{BakedNavCell, BakedNavMesh, verify_navmesh_integrity},
};

pub const NAV_PATH_SCHEMA: &str = "litd.navmesh.path.v1";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct NavCellCoord {
    pub x: i32,
    pub z: i32,
}

impl NavCellCoord {
    pub const fn new(x: i32, z: i32) -> Self {
        Self { x, z }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct NavPathQuery {
    pub from: NavCellCoord,
    pub to: NavCellCoord,
    pub max_expansions: usize,
}

impl NavPathQuery {
    pub const fn new(from: NavCellCoord, to: NavCellCoord, max_expansions: usize) -> Self {
        Self {
            from,
            to,
            max_expansions,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NavPathNode {
    pub cell_id: String,
    pub x: i32,
    pub z: i32,
    pub step_cost_fp: i64,
    pub total_cost_fp: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NavPath {
    pub schema: String,
    pub navmesh_fnv1a64: String,
    pub from: NavCellCoord,
    pub to: NavCellCoord,
    pub query_max_expansions: usize,
    pub expanded_nodes: usize,
    pub frontier_peak: usize,
    pub nodes: Vec<NavPathNode>,
    pub total_cost_fp: i64,
    pub fnv1a64: String,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct OpenEntry {
    f_cost_fp: i64,
    h_cost_fp: i64,
    cell_id: String,
    g_cost_fp: i64,
    coord: NavCellCoord,
}

pub fn find_path(
    navmesh: &BakedNavMesh,
    from: NavCellCoord,
    to: NavCellCoord,
) -> Result<NavPath, EngineError> {
    find_path_with_budget(
        navmesh,
        NavPathQuery::new(from, to, navmesh.cells.len().max(1)),
    )
}

pub fn find_path_with_budget(
    navmesh: &BakedNavMesh,
    query: NavPathQuery,
) -> Result<NavPath, EngineError> {
    verify_navmesh_integrity(navmesh)?;
    validate_query(query)?;
    let index = nav_index(navmesh)?;
    let start = query_cell(navmesh, &index, query.from, "query.from")?;
    let goal = query_cell(navmesh, &index, query.to, "query.to")?;
    if !start.walkable || !goal.walkable {
        return Err(not_found(query, 0));
    }
    if query.from == query.to {
        return build_path(navmesh, query, &index, &BTreeMap::new(), 0, 0);
    }

    let mut open = BTreeSet::new();
    let mut g_score = BTreeMap::new();
    let mut came_from = BTreeMap::new();
    let start_h = heuristic_cost(navmesh, query.from, query.to)?;
    open.insert(OpenEntry {
        f_cost_fp: start_h,
        h_cost_fp: start_h,
        cell_id: start.id.clone(),
        g_cost_fp: 0,
        coord: query.from,
    });
    g_score.insert(query.from, 0_i64);
    let mut closed = BTreeSet::new();
    let mut expanded = 0_usize;
    let mut frontier_peak = open.len();

    while let Some(entry) = open.pop_first() {
        if g_score.get(&entry.coord).copied() != Some(entry.g_cost_fp) {
            continue;
        }
        if !closed.insert(entry.coord) {
            continue;
        }
        if entry.coord == query.to {
            return build_path(navmesh, query, &index, &came_from, expanded, frontier_peak);
        }
        if expanded == query.max_expansions {
            return Err(EngineError::NavPathBudgetExceeded {
                max_expansions: query.max_expansions,
                expanded,
            });
        }
        expanded += 1;
        for neighbor in walkable_neighbors(navmesh, &index, entry.coord) {
            if closed.contains(&neighbor) {
                continue;
            }
            let tentative_g = checked_add_cost(
                entry.g_cost_fp,
                step_cost(navmesh, &index, entry.coord, neighbor)?,
                "nav_path.g_cost",
            )?;
            let should_update = match g_score.get(&neighbor).copied() {
                None => true,
                Some(existing) if tentative_g < existing => true,
                Some(existing) if tentative_g == existing => {
                    predecessor_is_lower(navmesh, &index, &came_from, neighbor, entry.coord)
                }
                _ => false,
            };
            if should_update {
                came_from.insert(neighbor, entry.coord);
                g_score.insert(neighbor, tentative_g);
                let h_cost = heuristic_cost(navmesh, neighbor, query.to)?;
                let f_cost = checked_add_cost(tentative_g, h_cost, "nav_path.f_cost")?;
                let neighbor_cell = cell(navmesh, &index, neighbor).unwrap();
                open.insert(OpenEntry {
                    f_cost_fp: f_cost,
                    h_cost_fp: h_cost,
                    cell_id: neighbor_cell.id.clone(),
                    g_cost_fp: tentative_g,
                    coord: neighbor,
                });
                frontier_peak = frontier_peak.max(open.len());
            }
        }
    }
    Err(not_found(query, expanded))
}

pub fn verify_nav_path_integrity(nav_path: &NavPath) -> Result<(), EngineError> {
    if nav_path.schema != NAV_PATH_SCHEMA {
        return invalid_config("path.schema", "must be litd.navmesh.path.v1");
    }
    if nav_path.nodes.is_empty() {
        return invalid_config("path.nodes", "must contain at least the start node");
    }
    if nav_path.nodes.first().map(coord_of) != Some(nav_path.from) {
        return invalid_config("path.nodes.first", "must match query.from");
    }
    if nav_path.nodes.last().map(coord_of) != Some(nav_path.to) {
        return invalid_config("path.nodes.last", "must match query.to");
    }
    let mut total = 0_i64;
    for (index, node) in nav_path.nodes.iter().enumerate() {
        if index == 0 && node.step_cost_fp != 0 {
            return invalid_config("path.nodes[0].step_cost_fp", "must be zero");
        }
        total = checked_add_cost(total, node.step_cost_fp, "nav_path.verify_total")?;
        if node.total_cost_fp != total {
            return invalid_config("path.nodes.total_cost_fp", "must be cumulative");
        }
    }
    if total != nav_path.total_cost_fp {
        return invalid_config("path.total_cost_fp", "must match final node total");
    }
    let actual = compute_nav_path_fnv1a64(nav_path);
    if actual != nav_path.fnv1a64 {
        return Err(EngineError::NavReadbackMismatch {
            field: "nav_path.fnv1a64".to_string(),
            expected: nav_path.fnv1a64.clone(),
            actual,
        });
    }
    Ok(())
}

fn build_path(
    navmesh: &BakedNavMesh,
    query: NavPathQuery,
    index: &BTreeMap<NavCellCoord, usize>,
    came_from: &BTreeMap<NavCellCoord, NavCellCoord>,
    expanded_nodes: usize,
    frontier_peak: usize,
) -> Result<NavPath, EngineError> {
    let mut coords = vec![query.to];
    let mut cursor = query.to;
    while cursor != query.from {
        cursor = *came_from
            .get(&cursor)
            .ok_or_else(|| EngineError::NavPathNotFound {
                from: coord_label(query.from),
                to: coord_label(query.to),
                expansions: expanded_nodes,
            })?;
        coords.push(cursor);
    }
    coords.reverse();
    let mut nodes = Vec::with_capacity(coords.len());
    let mut total_cost_fp = 0_i64;
    let mut previous = None;
    for coord in coords {
        let cell = cell(navmesh, index, coord).unwrap();
        let step_cost_fp = match previous {
            Some(prev) => step_cost(navmesh, index, prev, coord)?,
            None => 0,
        };
        total_cost_fp = checked_add_cost(total_cost_fp, step_cost_fp, "nav_path.total_cost")?;
        nodes.push(NavPathNode {
            cell_id: cell.id.clone(),
            x: coord.x,
            z: coord.z,
            step_cost_fp,
            total_cost_fp,
        });
        previous = Some(coord);
    }
    let mut path = NavPath {
        schema: NAV_PATH_SCHEMA.to_string(),
        navmesh_fnv1a64: navmesh.fnv1a64.clone(),
        from: query.from,
        to: query.to,
        query_max_expansions: query.max_expansions,
        expanded_nodes,
        frontier_peak,
        total_cost_fp,
        nodes,
        fnv1a64: String::new(),
    };
    path.fnv1a64 = compute_nav_path_fnv1a64(&path);
    verify_nav_path_integrity(&path)?;
    Ok(path)
}

fn compute_nav_path_fnv1a64(path: &NavPath) -> String {
    let mut hasher = Fnv1a64::new();
    update_str(&mut hasher, &path.schema);
    update_str(&mut hasher, &path.navmesh_fnv1a64);
    hash_coord(&mut hasher, path.from);
    hash_coord(&mut hasher, path.to);
    hasher.update_u64_le(path.query_max_expansions as u64);
    hasher.update_u64_le(path.expanded_nodes as u64);
    hasher.update_u64_le(path.frontier_peak as u64);
    hasher.update_i64_le(path.total_cost_fp);
    hasher.update_u64_le(path.nodes.len() as u64);
    for node in &path.nodes {
        update_str(&mut hasher, &node.cell_id);
        hasher.update_i64_le(i64::from(node.x));
        hasher.update_i64_le(i64::from(node.z));
        hasher.update_i64_le(node.step_cost_fp);
        hasher.update_i64_le(node.total_cost_fp);
    }
    hasher.finish_hex()
}

fn nav_index(navmesh: &BakedNavMesh) -> Result<BTreeMap<NavCellCoord, usize>, EngineError> {
    let mut index = BTreeMap::new();
    for (cell_index, cell) in navmesh.cells.iter().enumerate() {
        let coord = NavCellCoord::new(cell.x, cell.z);
        if index.insert(coord, cell_index).is_some() {
            return invalid_config("navmesh.cells", "duplicate coordinate in navmesh");
        }
    }
    Ok(index)
}

fn query_cell<'a>(
    navmesh: &'a BakedNavMesh,
    index: &BTreeMap<NavCellCoord, usize>,
    coord: NavCellCoord,
    field: &str,
) -> Result<&'a BakedNavCell, EngineError> {
    cell(navmesh, index, coord).ok_or_else(|| EngineError::NavInvalidConfig {
        field: field.to_string(),
        reason: format!("coordinate {} is outside the navmesh", coord_label(coord)),
    })
}

fn cell<'a>(
    navmesh: &'a BakedNavMesh,
    index: &BTreeMap<NavCellCoord, usize>,
    coord: NavCellCoord,
) -> Option<&'a BakedNavCell> {
    index
        .get(&coord)
        .map(|cell_index| &navmesh.cells[*cell_index])
}

fn walkable_neighbors(
    navmesh: &BakedNavMesh,
    index: &BTreeMap<NavCellCoord, usize>,
    coord: NavCellCoord,
) -> Vec<NavCellCoord> {
    let mut neighbors = Vec::new();
    for candidate in neighbor_coords(coord) {
        if let Some(candidate_cell) = cell(navmesh, index, candidate) {
            if candidate_cell.walkable {
                neighbors.push((candidate_cell.id.as_str(), candidate));
            }
        }
    }
    neighbors.sort_by_key(|(cell_id, _)| *cell_id);
    neighbors.into_iter().map(|(_, coord)| coord).collect()
}

fn neighbor_coords(coord: NavCellCoord) -> Vec<NavCellCoord> {
    let mut coords = Vec::with_capacity(4);
    if let Some(z) = coord.z.checked_sub(1) {
        coords.push(NavCellCoord::new(coord.x, z));
    }
    if let Some(x) = coord.x.checked_sub(1) {
        coords.push(NavCellCoord::new(x, coord.z));
    }
    if let Some(x) = coord.x.checked_add(1) {
        coords.push(NavCellCoord::new(x, coord.z));
    }
    if let Some(z) = coord.z.checked_add(1) {
        coords.push(NavCellCoord::new(coord.x, z));
    }
    coords
}

fn predecessor_is_lower(
    navmesh: &BakedNavMesh,
    index: &BTreeMap<NavCellCoord, usize>,
    came_from: &BTreeMap<NavCellCoord, NavCellCoord>,
    neighbor: NavCellCoord,
    candidate_parent: NavCellCoord,
) -> bool {
    let Some(existing_parent) = came_from.get(&neighbor).copied() else {
        return true;
    };
    let candidate_id = cell(navmesh, index, candidate_parent).unwrap().id.as_str();
    let existing_id = cell(navmesh, index, existing_parent).unwrap().id.as_str();
    candidate_id < existing_id
}

fn heuristic_cost(
    navmesh: &BakedNavMesh,
    from: NavCellCoord,
    to: NavCellCoord,
) -> Result<i64, EngineError> {
    let dx = i128::from((i64::from(from.x) - i64::from(to.x)).abs());
    let dz = i128::from((i64::from(from.z) - i64::from(to.z)).abs());
    fit_cost(
        (dx + dz) * i128::from(navmesh.cell_size_fp),
        "nav_path.heuristic",
    )
}

fn step_cost(
    navmesh: &BakedNavMesh,
    index: &BTreeMap<NavCellCoord, usize>,
    from: NavCellCoord,
    to: NavCellCoord,
) -> Result<i64, EngineError> {
    let from_cell = cell(navmesh, index, from).unwrap();
    let to_cell = cell(navmesh, index, to).unwrap();
    let height_delta = (i128::from(from_cell.height_fp) - i128::from(to_cell.height_fp)).abs();
    fit_cost(
        i128::from(navmesh.cell_size_fp) + height_delta,
        "nav_path.step_cost",
    )
}

fn validate_query(query: NavPathQuery) -> Result<(), EngineError> {
    if query.max_expansions == 0 {
        return invalid_config("query.max_expansions", "must be greater than zero");
    }
    Ok(())
}

fn coord_of(node: &NavPathNode) -> NavCellCoord {
    NavCellCoord::new(node.x, node.z)
}

fn checked_add_cost(left: i64, right: i64, operation: &'static str) -> Result<i64, EngineError> {
    left.checked_add(right)
        .ok_or(EngineError::FixedPointOverflow { operation })
}

fn fit_cost(value: i128, operation: &'static str) -> Result<i64, EngineError> {
    if value < i64::MIN as i128 || value > i64::MAX as i128 {
        return Err(EngineError::FixedPointOverflow { operation });
    }
    Ok(value as i64)
}

fn not_found(query: NavPathQuery, expansions: usize) -> EngineError {
    EngineError::NavPathNotFound {
        from: coord_label(query.from),
        to: coord_label(query.to),
        expansions,
    }
}

fn coord_label(coord: NavCellCoord) -> String {
    format!("{},{}", coord.x, coord.z)
}

fn hash_coord(hasher: &mut Fnv1a64, coord: NavCellCoord) {
    hasher.update_i64_le(i64::from(coord.x));
    hasher.update_i64_le(i64::from(coord.z));
}

fn update_str(hasher: &mut Fnv1a64, value: &str) {
    hasher.update_u64_le(value.len() as u64);
    hasher.update(value.as_bytes());
}

fn invalid_config<T>(
    field: impl Into<String>,
    reason: impl Into<String>,
) -> Result<T, EngineError> {
    Err(EngineError::NavInvalidConfig {
        field: field.into(),
        reason: reason.into(),
    })
}
