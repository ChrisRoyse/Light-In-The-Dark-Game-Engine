//! Unit tests for #851 group/player/selection/order systems.

use super::*;
use crate::sim::SimBodyId;

fn unit(i: u32) -> SimBodyId {
    SimBodyId::from_raw(i)
}

#[test]
fn ownership_is_single_valued() {
    let mut rt = UnitGroupRuntime::new();
    let p0 = PlayerId::new(0).unwrap();
    let p1 = PlayerId::new(1).unwrap();
    rt.set_owner(unit(5), p0);
    assert_eq!(rt.owner_of(unit(5)), Some(p0));
    rt.set_owner(unit(5), p1);
    assert_eq!(rt.owner_of(unit(5)), Some(p1));
    assert!(rt.owned_units(p0).is_empty());
    assert_eq!(rt.owned_units(p1), vec![unit(5)]);
}

#[test]
fn group_add_dedups_and_preserves_order() {
    let mut rt = UnitGroupRuntime::new();
    let g = rt.create_group();
    rt.group_add_unit(g, unit(3)).unwrap();
    rt.group_add_unit(g, unit(1)).unwrap();
    rt.group_add_unit(g, unit(3)).unwrap();
    let members: Vec<_> = rt.group(g).unwrap().members().collect();
    assert_eq!(members, vec![unit(3), unit(1)]);
    assert_eq!(rt.group(g).unwrap().first(), Some(unit(3)));
    assert!(rt.group(g).unwrap().contains(unit(1)));
}

#[test]
fn destroyed_group_is_gone() {
    let mut rt = UnitGroupRuntime::new();
    let g = rt.create_group();
    rt.destroy_group(g).unwrap();
    let err = rt.group_add_unit(g, unit(0)).unwrap_err();
    assert_eq!(err.code(), "LITD-WC3-GROUP-MISSING");
    assert_eq!(
        rt.destroy_group(g).unwrap_err().code(),
        "LITD-WC3-GROUP-MISSING"
    );
}

#[test]
fn enum_units_of_player_fills_group() {
    let mut rt = UnitGroupRuntime::new();
    let p = PlayerId::new(2).unwrap();
    rt.set_owner(unit(9), p);
    rt.set_owner(unit(4), p);
    let g = rt.create_group();
    rt.enum_units_of_player(g, p).unwrap();
    let members: Vec<_> = rt.group(g).unwrap().members().collect();
    // Canonical id order (BTreeSet).
    assert_eq!(members, vec![unit(4), unit(9)]);
}

#[test]
fn selection_replace_vs_add() {
    let mut rt = UnitGroupRuntime::new();
    let p = PlayerId::new(0).unwrap();
    rt.select_unit(p, unit(1), false);
    rt.select_unit(p, unit(2), true);
    assert_eq!(rt.selected_units(p), vec![unit(1), unit(2)]);
    rt.select_unit(p, unit(3), false); // replace
    assert_eq!(rt.selected_units(p), vec![unit(3)]);
    rt.clear_selection(p);
    assert!(rt.selected_units(p).is_empty());
}

#[test]
fn issue_selection_order_hits_every_selected_unit() {
    let mut rt = UnitGroupRuntime::new();
    let p = PlayerId::new(0).unwrap();
    rt.select_unit(p, unit(1), false);
    rt.select_unit(p, unit(2), true);
    let n = rt.issue_selection_order(p, OrderKind::Move(FixedVec3::from_i32s(10, 0, 0)));
    assert_eq!(n, 2);
    assert_eq!(
        rt.order_of(unit(1)).map(|r| r.kind),
        Some(OrderKind::Move(FixedVec3::from_i32s(10, 0, 0)))
    );
    // Stop clears the standing order.
    rt.issue_order(unit(1), OrderKind::Stop, p);
    assert!(rt.order_of(unit(1)).is_none());
}

#[test]
fn group_order_counts_members_and_last_order_wins() {
    let mut rt = UnitGroupRuntime::new();
    let p = PlayerId::new(1).unwrap();
    let g = rt.create_group();
    rt.group_add_unit(g, unit(7)).unwrap();
    rt.group_add_unit(g, unit(8)).unwrap();
    let target = unit(99);
    let n = rt
        .issue_group_order(g, OrderKind::AttackUnit(target), p)
        .unwrap();
    assert_eq!(n, 2);
    assert_eq!(
        rt.order_of(unit(7)).map(|r| r.kind),
        Some(OrderKind::AttackUnit(target))
    );
    // Re-issue: last order wins with a higher sequence.
    let s1 = rt.order_of(unit(7)).unwrap().sequence;
    rt.issue_order(unit(7), OrderKind::HoldPosition, p);
    let s2 = rt.order_of(unit(7)).unwrap().sequence;
    assert!(s2 > s1);
    assert_eq!(rt.order_of(unit(7)).unwrap().kind, OrderKind::HoldPosition);
}

#[test]
fn forget_unit_purges_all_references() {
    let mut rt = UnitGroupRuntime::new();
    let p = PlayerId::new(0).unwrap();
    rt.set_owner(unit(5), p);
    rt.select_unit(p, unit(5), false);
    let g = rt.create_group();
    rt.group_add_unit(g, unit(5)).unwrap();
    rt.issue_order(unit(5), OrderKind::HoldPosition, p);
    let before = rt.state_hash();
    rt.forget_unit(unit(5));
    assert!(rt.owner_of(unit(5)).is_none());
    assert!(rt.selected_units(p).is_empty());
    assert!(!rt.group(g).unwrap().contains(unit(5)));
    assert!(rt.order_of(unit(5)).is_none());
    assert_ne!(before, rt.state_hash());
}

#[test]
fn state_hash_is_order_independent() {
    let mut a = UnitGroupRuntime::new();
    let mut b = UnitGroupRuntime::new();
    let p = PlayerId::new(0).unwrap();
    // Same logical state, different insertion order.
    a.set_owner(unit(1), p);
    a.set_owner(unit(2), p);
    b.set_owner(unit(2), p);
    b.set_owner(unit(1), p);
    assert_eq!(a.state_hash(), b.state_hash());
}

#[test]
fn player_slot_ceiling_fails_loud() {
    assert_eq!(
        PlayerId::new(28).unwrap_err().code(),
        "LITD-WC3-INVALID-CONFIG"
    );
    assert!(PlayerId::new(27).is_ok());
}
