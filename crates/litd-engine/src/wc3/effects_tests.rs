//! Unit tests for #844 special effects.

use super::*;
use crate::sim::SimBodyId;

fn unit(i: u32) -> SimBodyId {
    SimBodyId::from_raw(i)
}

#[test]
fn point_and_unit_effects_attach() {
    let mut rt = SpecialEffectRuntime::new();
    let e1 = rt
        .add_effect_at_point("Abilities\\bolt.mdx", FixedVec3::from_i32s(5, 0, 5))
        .unwrap();
    let e2 = rt
        .add_effect_on_unit("aura.mdx", unit(3), "overhead")
        .unwrap();
    assert_eq!(rt.alive_count(), 2);
    assert!(matches!(
        rt.effect(e1).unwrap().anchor,
        EffectAnchor::Point(_)
    ));
    assert!(matches!(
        rt.effect(e2).unwrap().anchor,
        EffectAnchor::Unit { .. }
    ));
    assert_eq!(rt.effects_on_unit(unit(3)), vec![e2]);
}

#[test]
fn empty_model_and_attach_fail_loud() {
    let mut rt = SpecialEffectRuntime::new();
    assert_eq!(
        rt.add_effect_at_point("  ", FixedVec3::ZERO)
            .unwrap_err()
            .code(),
        "LITD-WC3-INVALID-CONFIG"
    );
    assert_eq!(
        rt.add_effect_on_unit("m.mdx", unit(0), "")
            .unwrap_err()
            .code(),
        "LITD-WC3-INVALID-CONFIG"
    );
}

#[test]
fn timed_effect_expires_on_clock() {
    let mut rt = SpecialEffectRuntime::new();
    rt.add_timed_effect_at_point("blood.mdx", FixedVec3::ZERO, 1000)
        .unwrap();
    let persistent = rt.add_effect_at_point("aura.mdx", FixedVec3::ZERO).unwrap();
    assert_eq!(rt.advance_ms(500), 0);
    assert_eq!(rt.alive_count(), 2);
    assert_eq!(rt.advance_ms(600), 1); // crosses 1000ms
    assert_eq!(rt.alive_count(), 1);
    assert_eq!(rt.expired_total(), 1);
    assert!(rt.effect(persistent).is_some());
}

#[test]
fn zero_lifetime_timed_effect_rejected() {
    let mut rt = SpecialEffectRuntime::new();
    assert_eq!(
        rt.add_timed_effect_at_point("m.mdx", FixedVec3::ZERO, 0)
            .unwrap_err()
            .code(),
        "LITD-WC3-INVALID-CONFIG"
    );
}

#[test]
fn destroy_and_scale() {
    let mut rt = SpecialEffectRuntime::new();
    let e = rt.add_effect_at_point("m.mdx", FixedVec3::ZERO).unwrap();
    rt.set_scale(e, 2500).unwrap();
    assert_eq!(rt.effect(e).unwrap().scale_milli, 2500);
    assert_eq!(
        rt.set_scale(e, 0).unwrap_err().code(),
        "LITD-WC3-INVALID-CONFIG"
    );
    rt.destroy_effect(e).unwrap();
    assert_eq!(
        rt.destroy_effect(e).unwrap_err().code(),
        "LITD-WC3-EFFECT-MISSING"
    );
    assert_eq!(rt.alive_count(), 0);
}

#[test]
fn destroy_effects_on_unit_death() {
    let mut rt = SpecialEffectRuntime::new();
    rt.add_effect_on_unit("a.mdx", unit(5), "origin").unwrap();
    rt.add_effect_on_unit("b.mdx", unit(5), "overhead").unwrap();
    rt.add_effect_on_unit("c.mdx", unit(6), "origin").unwrap();
    assert_eq!(rt.destroy_effects_on_unit(unit(5)), 2);
    assert_eq!(rt.alive_count(), 1);
}

#[test]
fn presentation_digest_reflects_state() {
    let mut rt = SpecialEffectRuntime::new();
    let d0 = rt.presentation_digest();
    rt.add_effect_at_point("m.mdx", FixedVec3::from_i32s(1, 1, 1))
        .unwrap();
    assert_ne!(d0, rt.presentation_digest());
}
