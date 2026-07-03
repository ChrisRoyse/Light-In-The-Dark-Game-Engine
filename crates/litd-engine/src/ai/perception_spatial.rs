use crate::{EngineError, math::FixedVec3, nav::NavCellCoord};

use super::{PerceptionBlocker, blackboard::invalid_config};

const MAX_LINE_OF_SIGHT_CELLS: i64 = 4096;

pub(super) fn manhattan_xz_fp(left: FixedVec3, right: FixedVec3) -> Result<i64, EngineError> {
    let dx = (left.x.raw() as i128 - right.x.raw() as i128).abs();
    let dz = (left.z.raw() as i128 - right.z.raw() as i128).abs();
    fit_i64(dx + dz, "perception.distance_fp")
}

pub(super) fn line_of_sight(
    from: NavCellCoord,
    to: NavCellCoord,
    blockers: &[PerceptionBlocker],
) -> Result<bool, EngineError> {
    let target_x = i64::from(to.x);
    let target_z = i64::from(to.z);
    let mut x = i64::from(from.x);
    let mut z = i64::from(from.z);
    let dx = (target_x - x).abs();
    let dz_abs = (target_z - z).abs();
    let cell_count = dx.max(dz_abs) + 1;
    if cell_count > MAX_LINE_OF_SIGHT_CELLS {
        return invalid_config(
            "perception.line_of_sight",
            format!("line spans {cell_count} cells, max {MAX_LINE_OF_SIGHT_CELLS}"),
        );
    }
    let dz = -dz_abs;
    let sx = if x < target_x { 1 } else { -1 };
    let sz = if z < target_z { 1 } else { -1 };
    let mut error = dx + dz;
    loop {
        let cell = NavCellCoord::new(x as i32, z as i32);
        if cell == from || cell == to {
            if x == target_x && z == target_z {
                break;
            }
            step_line(&mut x, &mut z, sx, sz, dx, dz, &mut error);
            continue;
        }
        if blockers.iter().any(|blocker| contains(blocker, cell)) {
            return Ok(false);
        }
        if x == target_x && z == target_z {
            break;
        }
        step_line(&mut x, &mut z, sx, sz, dx, dz, &mut error);
    }
    Ok(true)
}

fn fit_i64(value: i128, field: &'static str) -> Result<i64, EngineError> {
    if value > i64::MAX as i128 {
        return invalid_config(field, "fixed-point distance exceeded i64 range");
    }
    Ok(value as i64)
}

fn step_line(x: &mut i64, z: &mut i64, sx: i64, sz: i64, dx: i64, dz: i64, error: &mut i64) {
    let doubled = *error * 2;
    if doubled >= dz {
        *error += dz;
        *x += sx;
    }
    if doubled <= dx {
        *error += dx;
        *z += sz;
    }
}

fn contains(blocker: &PerceptionBlocker, cell: NavCellCoord) -> bool {
    cell.x >= blocker.min.x
        && cell.x <= blocker.max.x
        && cell.z >= blocker.min.z
        && cell.z <= blocker.max.z
}
