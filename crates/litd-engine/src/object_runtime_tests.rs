use std::collections::BTreeMap;

use super::*;

fn bag() -> BTreeMap<String, String> {
    BTreeMap::from([
        ("stats.hit_points".to_string(), "420".to_string()),
        ("stats.armor".to_string(), "-2".to_string()),
        ("combat.damage".to_string(), "12-14".to_string()),
        ("combat.single".to_string(), "7".to_string()),
        (
            "techtree.requires".to_string(),
            "a | b,,none; a c".to_string(),
        ),
        ("not_a_number".to_string(), "abc".to_string()),
    ])
}

#[test]
fn required_and_optional_getters() {
    let map = bag();
    let props = AuthoredProps::new("unit", "unit.test", &map);
    assert_eq!(props.req_i64("stats.hit_points").unwrap(), 420);
    assert_eq!(props.i64_or("missing", 99).unwrap(), 99);
    assert!(props.req_i64("missing").is_err());
    assert!(props.req_str("missing").is_err());
    assert!(props.opt_i64("not_a_number").is_err());
}

#[test]
fn sign_and_range_guards() {
    let map = bag();
    let props = AuthoredProps::new("unit", "unit.test", &map);
    assert!(props.req_nonneg_i64("stats.armor").is_err()); // -2 < 0
    assert!(props.req_positive_i64("stats.armor").is_err());
    assert_eq!(props.req_positive_i64("stats.hit_points").unwrap(), 420);
}

#[test]
fn damage_range_single_and_pair() {
    let map = bag();
    let props = AuthoredProps::new("unit", "unit.test", &map);
    assert_eq!(props.damage_range("combat.damage").unwrap(), (12, 14));
    assert_eq!(props.damage_range("combat.single").unwrap(), (7, 7));
}

#[test]
fn ref_list_dedupes_and_drops_sentinels() {
    let map = bag();
    let props = AuthoredProps::new("unit", "unit.test", &map);
    // "a | b,,none; a c" -> [a, b, c] (none dropped, a de-duplicated)
    assert_eq!(
        props.ref_list("techtree.requires"),
        vec!["a".to_string(), "b".to_string(), "c".to_string()]
    );
    assert!(props.ref_list("missing").is_empty());
}
