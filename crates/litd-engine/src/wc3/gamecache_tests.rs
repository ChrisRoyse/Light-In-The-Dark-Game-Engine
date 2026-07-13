//! Unit tests for #850 game-cache / hashtable stores.

use super::*;

#[test]
fn gamecache_typed_roundtrip() {
    let mut c = GameCache::new();
    c.store_integer("hero", "level", 12);
    c.store_real("hero", "hp", 250);
    c.store_boolean("hero", "alive", true);
    c.store_string("hero", "name", "Arthas");
    assert_eq!(c.get_integer("hero", "level").unwrap(), 12);
    assert_eq!(c.get_real("hero", "hp").unwrap(), 250);
    assert!(c.get_boolean("hero", "alive").unwrap());
    assert_eq!(
        c.get("hero", "name"),
        Some(&CacheValue::Text("Arthas".to_string()))
    );
    assert!(c.have_integer("hero", "level"));
    assert!(!c.have_integer("hero", "name"));
    assert_eq!(c.mission_count(), 1);
    assert_eq!(c.key_count(), 4);
}

#[test]
fn gamecache_type_mismatch_fails_loud() {
    let mut c = GameCache::new();
    c.store_string("m", "k", "text");
    let err = c.get_integer("m", "k").unwrap_err();
    assert_eq!(err.code(), "LITD-WC3-CACHE-TYPE-MISMATCH");
    // Absent key is also a mismatch.
    assert_eq!(
        c.get_integer("m", "missing").unwrap_err().code(),
        "LITD-WC3-CACHE-TYPE-MISMATCH"
    );
}

#[test]
fn gamecache_last_store_type_puns() {
    let mut c = GameCache::new();
    c.store_integer("m", "k", 1);
    c.store_string("m", "k", "now text");
    assert!(c.get_integer("m", "k").is_err());
    assert_eq!(
        c.get("m", "k"),
        Some(&CacheValue::Text("now text".to_string()))
    );
}

#[test]
fn flush_mission_and_all() {
    let mut c = GameCache::new();
    c.store_integer("a", "x", 1);
    c.store_integer("b", "y", 2);
    c.flush_mission("a");
    assert!(!c.have_integer("a", "x"));
    assert!(c.have_integer("b", "y"));
    c.flush_all();
    assert_eq!(c.mission_count(), 0);
}

#[test]
fn hashtable_roundtrip_and_remove() {
    let mut h = Hashtable::new();
    h.save_integer(1, 10, 42);
    h.save_real(1, 11, 999);
    h.save_handle(2, 0, 0xABCD);
    assert_eq!(h.load_integer(1, 10).unwrap(), 42);
    assert_eq!(h.load(1, 11), Some(&CacheValue::Real(999)));
    assert_eq!(h.load(2, 0), Some(&CacheValue::Handle(0xABCD)));
    assert!(h.have_saved(1, 10));
    assert_eq!(h.parent_count(), 2);
    assert_eq!(h.key_count(), 3);
    h.remove(1, 10);
    assert!(!h.have_saved(1, 10));
    h.remove(2, 0); // empties parent 2
    assert_eq!(h.parent_count(), 1);
}

#[test]
fn hashtable_load_type_mismatch() {
    let mut h = Hashtable::new();
    h.save_real(1, 1, 5);
    let err = h.load_integer(1, 1).unwrap_err();
    assert_eq!(err.code(), "LITD-WC3-CACHE-TYPE-MISMATCH");
}

#[test]
fn state_hash_is_content_addressed_and_order_independent() {
    let mut a = GameCache::new();
    let mut b = GameCache::new();
    a.store_integer("m", "x", 1);
    a.store_integer("m", "y", 2);
    b.store_integer("m", "y", 2);
    b.store_integer("m", "x", 1);
    assert_eq!(a.state_hash(), b.state_hash());
    a.store_integer("m", "z", 3);
    assert_ne!(a.state_hash(), b.state_hash());
}
