//! #851 -- WC3 unit groups / player groups / selection + order systems.
//!
//! The deterministic *sim-side* command layer that made WC3 maps controllable:
//! player ownership (rosters/forces), unit groups (`CreateGroup`/`GroupAddUnit`/
//! `ForGroup`/`FirstOfGroup`), per-player selection (`SelectUnit`/`ClearSelection`),
//! and standing unit orders (`IssueImmediateOrder`/`GroupPointOrder`). Every
//! collection is `BTreeMap`/`BTreeSet`-keyed so iteration -- and therefore the
//! FNV-1a [`UnitGroupRuntime::state_hash`] -- is order-independent and reproducible
//! across a lockstep replay or a #850 save/load round-trip.

use std::collections::{BTreeMap, BTreeSet};

use litd_hash::Fnv1a64;
use serde::{Deserialize, Serialize};

use super::{PlayerId, Wc3Error, Wc3Handle, hash_i64, hash_u64, hash_vec3};
use crate::{math::FixedVec3, sim::SimBodyId};

/// A standing unit order, mirroring the WC3 order natives. Immediate orders carry
/// no target; point orders carry a world point; target orders carry a unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OrderKind {
    Stop,
    HoldPosition,
    Move(FixedVec3),
    AttackPoint(FixedVec3),
    AttackUnit(SimBodyId),
    Follow(SimBodyId),
    Patrol { from: FixedVec3, to: FixedVec3 },
}

impl OrderKind {
    fn tag(self) -> u64 {
        match self {
            Self::Stop => 0,
            Self::HoldPosition => 1,
            Self::Move(_) => 2,
            Self::AttackPoint(_) => 3,
            Self::AttackUnit(_) => 4,
            Self::Follow(_) => 5,
            Self::Patrol { .. } => 6,
        }
    }

    fn hash_into(self, hasher: &mut Fnv1a64) {
        hash_u64(hasher, self.tag());
        match self {
            Self::Stop | Self::HoldPosition => {}
            Self::Move(p) | Self::AttackPoint(p) => hash_vec3(hasher, p),
            Self::AttackUnit(u) | Self::Follow(u) => hash_u64(hasher, u64::from(u.index())),
            Self::Patrol { from, to } => {
                hash_vec3(hasher, from);
                hash_vec3(hasher, to);
            }
        }
    }
}

/// A standing order plus who issued it and a monotonic sequence for deterministic
/// tie-breaking (mirrors WC3's last-order-wins with issue ordering).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrderRecord {
    pub kind: OrderKind,
    pub issued_by: u16,
    pub sequence: u64,
}

/// Per-player sim state: which units it owns and which it currently has selected.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerState {
    pub owned: BTreeSet<u32>,
    pub selection: BTreeSet<u32>,
}

/// A WC3 unit group: an ordered set of units. Order is the add order (what
/// `ForGroup`/`FirstOfGroup` enumerate); `members_set` gives O(log n) membership.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnitGroup {
    members: Vec<u32>,
    members_set: BTreeSet<u32>,
}

impl UnitGroup {
    pub fn members(&self) -> impl Iterator<Item = SimBodyId> + '_ {
        self.members.iter().copied().map(SimBodyId::from_raw)
    }

    pub fn first(&self) -> Option<SimBodyId> {
        self.members.first().copied().map(SimBodyId::from_raw)
    }

    pub fn len(&self) -> usize {
        self.members.len()
    }

    pub fn is_empty(&self) -> bool {
        self.members.is_empty()
    }

    pub fn contains(&self, unit: SimBodyId) -> bool {
        self.members_set.contains(&unit.index())
    }

    fn add(&mut self, unit: SimBodyId) {
        if self.members_set.insert(unit.index()) {
            self.members.push(unit.index());
        }
    }

    fn remove(&mut self, unit: SimBodyId) {
        if self.members_set.remove(&unit.index()) {
            self.members.retain(|m| *m != unit.index());
        }
    }
}

/// Aggregate counters for FSV readback.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnitGroupStats {
    pub player_count: usize,
    pub group_count: usize,
    pub ordered_units: usize,
    pub total_group_members: usize,
    pub total_selected: usize,
}

/// The whole WC3 group/player/selection/order world (sim-side, hashable).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnitGroupRuntime {
    players: BTreeMap<u16, PlayerState>,
    groups: BTreeMap<u64, UnitGroup>,
    orders: BTreeMap<u32, OrderRecord>,
    next_group_handle: u64,
    order_seq: u64,
}

/// Alias for the primary `wc3::groups` runtime type, so `wc3::Wc3PlayerRuntime`
/// reads naturally at the roster call sites.
pub type Wc3PlayerRuntime = UnitGroupRuntime;

impl UnitGroupRuntime {
    pub fn new() -> Self {
        Self::default()
    }

    // --- Players / forces (ownership) ---

    /// Ensure a player slot exists in the roster (idempotent).
    pub fn register_player(&mut self, player: PlayerId) {
        self.players.entry(player.slot()).or_default();
    }

    /// Assign (or reassign) a unit's owning player. Removes it from any previous
    /// owner's set first so ownership stays single-valued (WC3 `SetPlayerUnit`).
    pub fn set_owner(&mut self, unit: SimBodyId, player: PlayerId) {
        let idx = unit.index();
        for state in self.players.values_mut() {
            state.owned.remove(&idx);
        }
        self.players
            .entry(player.slot())
            .or_default()
            .owned
            .insert(idx);
    }

    pub fn owner_of(&self, unit: SimBodyId) -> Option<PlayerId> {
        self.players
            .iter()
            .find(|(_, state)| state.owned.contains(&unit.index()))
            .and_then(|(slot, _)| PlayerId::new(*slot).ok())
    }

    pub fn owned_units(&self, player: PlayerId) -> Vec<SimBodyId> {
        self.players
            .get(&player.slot())
            .map(|state| {
                state
                    .owned
                    .iter()
                    .copied()
                    .map(SimBodyId::from_raw)
                    .collect()
            })
            .unwrap_or_default()
    }

    // --- Unit groups ---

    /// `CreateGroup`: allocate an empty group and return its stable handle.
    pub fn create_group(&mut self) -> Wc3Handle {
        let handle = self.next_group_handle;
        self.next_group_handle += 1;
        self.groups.insert(handle, UnitGroup::default());
        Wc3Handle::from_raw(handle)
    }

    /// `DestroyGroup`: fail loud if the handle was never created / already gone.
    pub fn destroy_group(&mut self, group: Wc3Handle) -> Result<(), Wc3Error> {
        self.groups
            .remove(&group.raw())
            .map(|_| ())
            .ok_or(Wc3Error::GroupMissing {
                handle: group.raw(),
            })
    }

    fn group_mut(&mut self, group: Wc3Handle) -> Result<&mut UnitGroup, Wc3Error> {
        self.groups
            .get_mut(&group.raw())
            .ok_or(Wc3Error::GroupMissing {
                handle: group.raw(),
            })
    }

    pub fn group(&self, group: Wc3Handle) -> Result<&UnitGroup, Wc3Error> {
        self.groups.get(&group.raw()).ok_or(Wc3Error::GroupMissing {
            handle: group.raw(),
        })
    }

    /// `GroupAddUnit` (no duplicates, preserves add order).
    pub fn group_add_unit(&mut self, group: Wc3Handle, unit: SimBodyId) -> Result<(), Wc3Error> {
        self.group_mut(group)?.add(unit);
        Ok(())
    }

    /// `GroupRemoveUnit`.
    pub fn group_remove_unit(&mut self, group: Wc3Handle, unit: SimBodyId) -> Result<(), Wc3Error> {
        self.group_mut(group)?.remove(unit);
        Ok(())
    }

    /// `GroupClear`.
    pub fn group_clear(&mut self, group: Wc3Handle) -> Result<(), Wc3Error> {
        let g = self.group_mut(group)?;
        g.members.clear();
        g.members_set.clear();
        Ok(())
    }

    /// `GroupAddGroup`: add every member of `src` into `dest` (in `src` order).
    pub fn group_add_group(&mut self, dest: Wc3Handle, src: Wc3Handle) -> Result<(), Wc3Error> {
        let src_members: Vec<u32> = self.group(src)?.members.clone();
        let d = self.group_mut(dest)?;
        for m in src_members {
            d.add(SimBodyId::from_raw(m));
        }
        Ok(())
    }

    /// `GroupEnumUnitsOfPlayer`: (re)fill `group` with a player's owned units, in
    /// canonical id order.
    pub fn enum_units_of_player(
        &mut self,
        group: Wc3Handle,
        player: PlayerId,
    ) -> Result<(), Wc3Error> {
        let owned: Vec<u32> = self
            .players
            .get(&player.slot())
            .map(|s| s.owned.iter().copied().collect())
            .unwrap_or_default();
        let g = self.group_mut(group)?;
        g.members.clear();
        g.members_set.clear();
        for u in owned {
            g.add(SimBodyId::from_raw(u));
        }
        Ok(())
    }

    // --- Selection ---

    /// `SelectUnit`: add-to or replace a player's selection.
    pub fn select_unit(&mut self, player: PlayerId, unit: SimBodyId, add_to_selection: bool) {
        let state = self.players.entry(player.slot()).or_default();
        if !add_to_selection {
            state.selection.clear();
        }
        state.selection.insert(unit.index());
    }

    /// `ClearSelection`.
    pub fn clear_selection(&mut self, player: PlayerId) {
        if let Some(state) = self.players.get_mut(&player.slot()) {
            state.selection.clear();
        }
    }

    pub fn selected_units(&self, player: PlayerId) -> Vec<SimBodyId> {
        self.players
            .get(&player.slot())
            .map(|s| {
                s.selection
                    .iter()
                    .copied()
                    .map(SimBodyId::from_raw)
                    .collect()
            })
            .unwrap_or_default()
    }

    // --- Orders ---

    /// `IssueImmediateOrder`/`IssuePointOrder`/`IssueTargetOrder`: set a unit's
    /// standing order (last order wins, recorded with an issue sequence).
    pub fn issue_order(&mut self, unit: SimBodyId, kind: OrderKind, by: PlayerId) {
        let sequence = self.order_seq;
        self.order_seq += 1;
        if matches!(kind, OrderKind::Stop) {
            self.orders.remove(&unit.index());
            return;
        }
        self.orders.insert(
            unit.index(),
            OrderRecord {
                kind,
                issued_by: by.slot(),
                sequence,
            },
        );
    }

    /// `GroupPointOrder`/`GroupTargetOrder`: issue one order to every group member
    /// in enumeration order. Returns how many units received it.
    pub fn issue_group_order(
        &mut self,
        group: Wc3Handle,
        kind: OrderKind,
        by: PlayerId,
    ) -> Result<usize, Wc3Error> {
        let members: Vec<u32> = self.group(group)?.members.clone();
        for m in &members {
            self.issue_order(SimBodyId::from_raw(*m), kind, by);
        }
        Ok(members.len())
    }

    /// Issue an order to a player's whole current selection (the RTS control path).
    pub fn issue_selection_order(&mut self, player: PlayerId, kind: OrderKind) -> usize {
        let selection: Vec<u32> = self
            .players
            .get(&player.slot())
            .map(|s| s.selection.iter().copied().collect())
            .unwrap_or_default();
        for m in &selection {
            self.issue_order(SimBodyId::from_raw(*m), kind, player);
        }
        selection.len()
    }

    pub fn order_of(&self, unit: SimBodyId) -> Option<OrderRecord> {
        self.orders.get(&unit.index()).copied()
    }

    /// Drop every record referencing a removed unit (call when a unit dies) so the
    /// state hash never carries a dangling reference.
    pub fn forget_unit(&mut self, unit: SimBodyId) {
        let idx = unit.index();
        self.orders.remove(&idx);
        for state in self.players.values_mut() {
            state.owned.remove(&idx);
            state.selection.remove(&idx);
        }
        for group in self.groups.values_mut() {
            group.remove(unit);
        }
    }

    // --- Readback ---

    pub fn stats(&self) -> UnitGroupStats {
        UnitGroupStats {
            player_count: self.players.len(),
            group_count: self.groups.len(),
            ordered_units: self.orders.len(),
            total_group_members: self.groups.values().map(UnitGroup::len).sum(),
            total_selected: self.players.values().map(|s| s.selection.len()).sum(),
        }
    }

    /// Order-independent FNV-1a digest of the entire group/player/order world.
    pub fn state_hash(&self) -> u64 {
        let mut hasher = Fnv1a64::new();
        hash_u64(&mut hasher, self.next_group_handle);
        hash_u64(&mut hasher, self.order_seq);
        hash_u64(&mut hasher, self.players.len() as u64);
        for (slot, state) in &self.players {
            hash_u64(&mut hasher, u64::from(*slot));
            hash_u64(&mut hasher, state.owned.len() as u64);
            for u in &state.owned {
                hash_u64(&mut hasher, u64::from(*u));
            }
            hash_u64(&mut hasher, state.selection.len() as u64);
            for u in &state.selection {
                hash_u64(&mut hasher, u64::from(*u));
            }
        }
        hash_u64(&mut hasher, self.groups.len() as u64);
        for (handle, group) in &self.groups {
            hash_u64(&mut hasher, *handle);
            hash_u64(&mut hasher, group.members.len() as u64);
            for u in &group.members {
                hash_u64(&mut hasher, u64::from(*u));
            }
        }
        hash_u64(&mut hasher, self.orders.len() as u64);
        for (unit, record) in &self.orders {
            hash_u64(&mut hasher, u64::from(*unit));
            hash_u64(&mut hasher, u64::from(record.issued_by));
            hash_i64(&mut hasher, record.sequence as i64);
            record.kind.hash_into(&mut hasher);
        }
        hasher.finish()
    }
}

#[cfg(test)]
#[path = "groups_tests.rs"]
mod groups_tests;
