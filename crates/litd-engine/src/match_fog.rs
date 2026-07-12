//! WC3-parity per-player fog of war with shared vision + reveal/conceal
//! modifiers (#847, parent #804).
//!
//! Unlike the single presentation grid in [`crate::render::ui`], this layer keeps
//! **one fog grid per player** and computes each player's visible region from the
//! union of vision sources owned by that player **and** by every ally that shares
//! vision with them (see [`MatchPlayers::vision_donors`]). It is fully
//! deterministic: the grid space and all distance tests use fixed-point
//! [`Fixed`] math, so it integrates with the deterministic sim
//! ([`crate::sim`]) without introducing float divergence.
//!
//! Visibility modifiers:
//! - **reveal**: a [`VisionSource`] need not belong to a unit, so a scouting
//!   ward/flare simply adds a source (its area becomes Visible).
//! - **conceal**: a [`FogUnit`] flagged `concealed` is only visible to a viewer
//!   whose vision set includes a source within its `detect_radius`; otherwise it
//!   stays hidden even inside Visible fog.

use std::collections::BTreeMap;

use litd_hash::Fnv1a64;
use serde::{Deserialize, Serialize};

use crate::{
    EngineError,
    match_players::{MatchPlayers, PlayerId},
    math::{Fixed, FixedVec3},
    render::ui::{FogCell, FogSummary},
};

/// A deterministic ground-plane (XZ) grid mapping between world space and cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FogSpace {
    pub origin_x: Fixed,
    pub origin_z: Fixed,
    pub cell_size: Fixed,
    pub width: u32,
    pub height: u32,
}

impl FogSpace {
    pub fn new(
        origin_x: Fixed,
        origin_z: Fixed,
        cell_size: Fixed,
        width: u32,
        height: u32,
    ) -> Result<Self, EngineError> {
        if width == 0 || height == 0 {
            return invalid("fog.space", "width and height must be non-zero");
        }
        if cell_size.raw() <= 0 {
            return invalid("fog.cell_size", "cell size must be positive");
        }
        Ok(Self {
            origin_x,
            origin_z,
            cell_size,
            width,
            height,
        })
    }

    pub fn cell_count(&self) -> usize {
        (self.width * self.height) as usize
    }

    fn index(&self, x: u32, y: u32) -> usize {
        (y * self.width + x) as usize
    }

    /// Center of cell `(x, y)` in world XZ (Y is 0).
    fn cell_center(&self, x: u32, y: u32) -> Result<FixedVec3, EngineError> {
        let half = Fixed::from_ratio(1, 2)?;
        let fx = Fixed::from_i32(x as i32).checked_add(half)?;
        let fz = Fixed::from_i32(y as i32).checked_add(half)?;
        let cx = self.origin_x.checked_add(fx.checked_mul(self.cell_size)?)?;
        let cz = self.origin_z.checked_add(fz.checked_mul(self.cell_size)?)?;
        Ok(FixedVec3::new(cx, Fixed::ZERO, cz))
    }
}

/// A vision emitter. Owned by a player; not necessarily tied to a unit (a
/// standalone source is a reveal ward/flare).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct VisionSource {
    pub owner: PlayerId,
    pub position: FixedVec3,
    /// Radius within which terrain/units become visible.
    pub sight_radius: Fixed,
    /// Radius within which concealed units are detected (0 = no detection).
    pub detect_radius: Fixed,
}

impl VisionSource {
    fn validate(&self) -> Result<(), EngineError> {
        if self.sight_radius.raw() < 0 || self.detect_radius.raw() < 0 {
            return invalid("fog.vision_source", "radii must be non-negative");
        }
        Ok(())
    }
}

/// A unit queried for per-player visibility.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FogUnit {
    pub owner: PlayerId,
    pub position: FixedVec3,
    /// When true, only a detector within `detect_radius` can reveal this unit.
    pub concealed: bool,
}

/// One player's fog grid.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerFog {
    cells: Vec<FogCell>,
}

/// Per-player fog store.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PerPlayerFog {
    space: FogSpace,
    grids: BTreeMap<u32, PlayerFog>,
}

impl PerPlayerFog {
    /// Create a fully-hidden fog grid for each listed player.
    pub fn new(space: FogSpace, players: &[PlayerId]) -> Result<Self, EngineError> {
        let mut grids = BTreeMap::new();
        for player in players {
            grids.insert(
                player.0,
                PlayerFog {
                    cells: vec![FogCell::Hidden; space.cell_count()],
                },
            );
        }
        Ok(Self { space, grids })
    }

    pub fn space(&self) -> FogSpace {
        self.space
    }

    /// Recompute every player's fog from the current vision sources. Cells that
    /// were Visible but are no longer in range decay to Explored (remembered
    /// terrain); newly in-range cells become Visible.
    pub fn reveal(
        &mut self,
        players: &MatchPlayers,
        sources: &[VisionSource],
    ) -> Result<(), EngineError> {
        for source in sources {
            source.validate()?;
            if players.player(source.owner).is_none() {
                return invalid(
                    "fog.vision_source.owner",
                    format!("player {} is not on the roster", source.owner.0),
                );
            }
        }
        let space = self.space;
        for (&viewer_raw, grid) in self.grids.iter_mut() {
            let viewer = PlayerId(viewer_raw);
            for cell in grid.cells.iter_mut() {
                if *cell == FogCell::Visible {
                    *cell = FogCell::Explored;
                }
            }
            for source in sources {
                if source.sight_radius.raw() <= 0 || !players.shares_vision(source.owner, viewer) {
                    continue;
                }
                let sight_sq = source.sight_radius.checked_mul(source.sight_radius)?;
                for y in 0..space.height {
                    for x in 0..space.width {
                        let center = space.cell_center(x, y)?;
                        if dist_sq_xz(center, source.position)? <= sight_sq {
                            grid.cells[space.index(x, y)] = FogCell::Visible;
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// The fog state of a cell for a player.
    pub fn cell(&self, player: PlayerId, x: u32, y: u32) -> Result<FogCell, EngineError> {
        if x >= self.space.width || y >= self.space.height {
            return invalid("fog.cell", "coordinates outside the grid");
        }
        let grid = self
            .grids
            .get(&player.0)
            .ok_or_else(|| unknown_viewer(player))?;
        Ok(grid.cells[self.space.index(x, y)])
    }

    /// Count of Hidden/Explored/Visible cells for a player.
    pub fn summary(&self, player: PlayerId) -> Result<FogSummary, EngineError> {
        let grid = self
            .grids
            .get(&player.0)
            .ok_or_else(|| unknown_viewer(player))?;
        let mut summary = FogSummary {
            hidden: 0,
            explored: 0,
            visible: 0,
        };
        for cell in &grid.cells {
            match cell {
                FogCell::Hidden => summary.hidden += 1,
                FogCell::Explored => summary.explored += 1,
                FogCell::Visible => summary.visible += 1,
            }
        }
        Ok(summary)
    }

    /// Point-accurate visibility of `unit` to `viewer`, combining the viewer's
    /// vision set (own + vision-sharing allies) with the conceal/detect rule. A
    /// player always sees their own units.
    pub fn is_visible_to(
        &self,
        players: &MatchPlayers,
        sources: &[VisionSource],
        viewer: PlayerId,
        unit: FogUnit,
    ) -> Result<bool, EngineError> {
        if players.player(viewer).is_none() {
            return Err(unknown_viewer(viewer));
        }
        if unit.owner == viewer {
            return Ok(true);
        }
        let mut in_sight = false;
        let mut detected = false;
        for source in sources {
            if !players.shares_vision(source.owner, viewer) {
                continue;
            }
            let dist_sq = dist_sq_xz(source.position, unit.position)?;
            // A non-positive radius contributes nothing (no sight / no detection);
            // otherwise a unit at distance 0 would be falsely covered by a 0 radius.
            if source.sight_radius.raw() > 0
                && dist_sq <= source.sight_radius.checked_mul(source.sight_radius)?
            {
                in_sight = true;
            }
            if source.detect_radius.raw() > 0
                && dist_sq <= source.detect_radius.checked_mul(source.detect_radius)?
            {
                detected = true;
            }
        }
        if !in_sight {
            return Ok(false);
        }
        Ok(!unit.concealed || detected)
    }

    /// Deterministic FNV-1a fingerprint of every player's fog grid for FSV.
    pub fn state_digest(&self) -> u64 {
        let mut hasher = Fnv1a64::new();
        hasher.update_u64_le(u64::from(self.space.width));
        hasher.update_u64_le(u64::from(self.space.height));
        hasher.update_i64_le(self.space.cell_size.raw());
        for (viewer, grid) in &self.grids {
            hasher.update_u64_le(u64::from(*viewer));
            for cell in &grid.cells {
                hasher.update_u8(cell_tag(*cell));
            }
        }
        hasher.finish()
    }
}

fn cell_tag(cell: FogCell) -> u8 {
    match cell {
        FogCell::Hidden => 0,
        FogCell::Explored => 1,
        FogCell::Visible => 2,
    }
}

fn dist_sq_xz(a: FixedVec3, b: FixedVec3) -> Result<Fixed, EngineError> {
    let dx = a.x.checked_sub(b.x)?;
    let dz = a.z.checked_sub(b.z)?;
    dx.checked_mul(dx)?.checked_add(dz.checked_mul(dz)?)
}

fn unknown_viewer(player: PlayerId) -> EngineError {
    EngineError::MatchInvalid {
        domain: "fog".to_string(),
        field: "fog.viewer".to_string(),
        reason: format!("no fog grid for player {}", player.0),
    }
}

fn invalid<T>(field: &str, reason: impl Into<String>) -> Result<T, EngineError> {
    Err(EngineError::MatchInvalid {
        domain: "fog".to_string(),
        field: field.to_string(),
        reason: reason.into(),
    })
}

#[cfg(test)]
#[path = "match_fog_tests.rs"]
mod tests;
