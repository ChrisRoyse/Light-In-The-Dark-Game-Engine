use super::*;
use crate::math::{Fixed, FixedVec3};

fn vec3(x: i32, y: i32, z: i32) -> FixedVec3 {
    FixedVec3::new(Fixed::from_i32(x), Fixed::from_i32(y), Fixed::from_i32(z))
}

fn damage_tag() -> TextTag {
    TextTag::new(
        "-50",
        vec3(10, 0, 0),
        vec3(0, 0, 1),
        [255, 0, 0, 255],
        3,
        true,
    )
    .unwrap()
}

#[test]
fn tag_ages_and_moves() {
    let mut set = TextTagSet::new();
    let handle = set.spawn(damage_tag());
    let expired = set.advance(1).unwrap();
    assert!(expired.is_empty());
    let tag = set.get(handle).unwrap();
    assert_eq!(tag.age_ticks, 1);
    // Moved +1 on z per tick.
    assert_eq!(tag.position.z, Fixed::from_i32(1));
}

#[test]
fn tag_expires_exactly_at_lifetime_and_is_reaped() {
    let mut set = TextTagSet::new();
    let handle = set.spawn(damage_tag());
    assert!(set.advance(2).unwrap().is_empty());
    let expired = set.advance(1).unwrap();
    assert_eq!(expired, vec![handle]);
    assert_eq!(set.active_count(), 0);
}

#[test]
fn large_dt_expires_immediately() {
    let mut set = TextTagSet::new();
    let handle = set.spawn(damage_tag());
    let expired = set.advance(1_000).unwrap();
    assert_eq!(expired, vec![handle]);
}

#[test]
fn empty_set_advance_is_noop() {
    let mut set = TextTagSet::new();
    assert!(set.advance(10).unwrap().is_empty());
    assert_eq!(set.active_count(), 0);
}

#[test]
fn zero_lifetime_rejected() {
    assert!(TextTag::new("x", vec3(0, 0, 0), vec3(0, 0, 0), [255; 4], 0, false).is_err());
}

#[test]
fn fade_alpha_decreases_over_lifetime() {
    let tag = TextTag::new("x", vec3(0, 0, 0), vec3(0, 0, 0), [0, 0, 0, 255], 4, true).unwrap();
    assert_eq!(tag.alpha(), 255); // age 0
    let mut set = TextTagSet::new();
    let handle = set.spawn(tag);
    set.advance(1).unwrap();
    // remaining 3 of 4 -> 255*3/4 = 191
    assert_eq!(set.get(handle).unwrap().alpha(), 191);
}

#[test]
fn no_fade_keeps_full_alpha() {
    let mut tag =
        TextTag::new("x", vec3(0, 0, 0), vec3(0, 0, 0), [0, 0, 0, 200], 4, false).unwrap();
    tag.age_ticks = 3;
    assert_eq!(tag.alpha(), 200);
}

#[test]
fn render_projection_lists_live_tags_in_handle_order() {
    let mut set = TextTagSet::new();
    let h0 = set.spawn(damage_tag());
    let h1 = set.spawn(damage_tag());
    let view = set.render();
    assert_eq!(view.len(), 2);
    assert_eq!(view[0].handle, h0);
    assert_eq!(view[1].handle, h1);
}

#[test]
fn state_fingerprint_is_deterministic() {
    let mut a = TextTagSet::new();
    let mut b = TextTagSet::new();
    a.spawn(damage_tag());
    b.spawn(damage_tag());
    a.advance(1).unwrap();
    b.advance(1).unwrap();
    assert_eq!(
        a.state_fingerprint().unwrap(),
        b.state_fingerprint().unwrap()
    );
    b.advance(1).unwrap();
    assert_ne!(
        a.state_fingerprint().unwrap(),
        b.state_fingerprint().unwrap()
    );
}
