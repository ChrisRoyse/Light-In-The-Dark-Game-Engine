//! #850 -- WC3 game-cache + hashtable equivalent (the campaign/RPG persistence
//! key-value stores). `GameCache` mirrors `InitGameCache`/`StoreInteger`/
//! `GetStoredReal`/`FlushStoredMission` (string mission-key -> string key ->
//! typed value); `Hashtable` mirrors `SaveInteger`/`LoadReal` (integer parent-key
//! -> integer child-key -> typed value). Value types follow jassdoc `Blizzard.j`:
//! BOOLEAN / INTEGER / REAL / STRING / (unit-)HANDLE.
//!
//! Both are `BTreeMap`-keyed, so iteration and the FNV-1a `state_hash` are
//! order-independent -- the invariant the #850 save/reload round-trip proves.

use std::collections::BTreeMap;

use litd_hash::Fnv1a64;
use serde::{Deserialize, Serialize};

use super::{Wc3Error, hash_i64, hash_str, hash_u64};

/// A typed cache/hashtable value. `Real` is stored as `Fixed` raw bits so cache
/// persistence stays bit-exact and determinism-safe (no float in the sim hash).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CacheValue {
    Boolean(bool),
    Integer(i64),
    /// Fixed-point real, stored as raw `Fixed` bits (see `math::Fixed::raw`).
    Real(i64),
    Text(String),
    /// A handle reference (WC3 stored unit / handle id).
    Handle(u64),
}

impl CacheValue {
    fn type_name(&self) -> &'static str {
        match self {
            Self::Boolean(_) => "boolean",
            Self::Integer(_) => "integer",
            Self::Real(_) => "real",
            Self::Text(_) => "string",
            Self::Handle(_) => "handle",
        }
    }

    fn hash_into(&self, hasher: &mut Fnv1a64) {
        match self {
            Self::Boolean(b) => {
                hash_u64(hasher, 0);
                hash_u64(hasher, u64::from(*b));
            }
            Self::Integer(i) => {
                hash_u64(hasher, 1);
                hash_i64(hasher, *i);
            }
            Self::Real(r) => {
                hash_u64(hasher, 2);
                hash_i64(hasher, *r);
            }
            Self::Text(s) => {
                hash_u64(hasher, 3);
                hash_str(hasher, s);
            }
            Self::Handle(h) => {
                hash_u64(hasher, 4);
                hash_u64(hasher, *h);
            }
        }
    }
}

macro_rules! typed_accessors {
    ($store:ident, $variant:ident, $ty:ty, $get:ident, $have:ident) => {
        impl $store {
            pub fn $get(&self, mission: &str, key: &str) -> Result<$ty, Wc3Error> {
                match self.get(mission, key) {
                    Some(CacheValue::$variant(v)) => Ok(*v),
                    _ => Err(Wc3Error::CacheTypeMismatch {
                        mission: mission.to_string(),
                        key: key.to_string(),
                        expected: stringify!($variant).to_string(),
                    }),
                }
            }

            pub fn $have(&self, mission: &str, key: &str) -> bool {
                matches!(self.get(mission, key), Some(CacheValue::$variant(_)))
            }
        }
    };
}

/// WC3 `gamecache`: string mission-key -> string key -> typed value.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameCache {
    missions: BTreeMap<String, BTreeMap<String, CacheValue>>,
}

impl GameCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// `StoreInteger`/`StoreReal`/...: overwrite whatever type was there (WC3 keys
    /// are type-punned by the last store).
    pub fn store(&mut self, mission: &str, key: &str, value: CacheValue) {
        self.missions
            .entry(mission.to_string())
            .or_default()
            .insert(key.to_string(), value);
    }

    pub fn store_integer(&mut self, mission: &str, key: &str, value: i64) {
        self.store(mission, key, CacheValue::Integer(value));
    }

    pub fn store_real(&mut self, mission: &str, key: &str, raw: i64) {
        self.store(mission, key, CacheValue::Real(raw));
    }

    pub fn store_boolean(&mut self, mission: &str, key: &str, value: bool) {
        self.store(mission, key, CacheValue::Boolean(value));
    }

    pub fn store_string(&mut self, mission: &str, key: &str, value: &str) {
        self.store(mission, key, CacheValue::Text(value.to_string()));
    }

    pub fn get(&self, mission: &str, key: &str) -> Option<&CacheValue> {
        self.missions.get(mission).and_then(|m| m.get(key))
    }

    /// `FlushStoredMission`: drop one mission's whole key set.
    pub fn flush_mission(&mut self, mission: &str) {
        self.missions.remove(mission);
    }

    /// `FlushGameCache`: drop everything.
    pub fn flush_all(&mut self) {
        self.missions.clear();
    }

    pub fn mission_count(&self) -> usize {
        self.missions.len()
    }

    pub fn key_count(&self) -> usize {
        self.missions.values().map(BTreeMap::len).sum()
    }

    pub fn state_hash(&self) -> u64 {
        let mut hasher = Fnv1a64::new();
        hash_u64(&mut hasher, self.missions.len() as u64);
        for (mission, keys) in &self.missions {
            hash_str(&mut hasher, mission);
            hash_u64(&mut hasher, keys.len() as u64);
            for (key, value) in keys {
                hash_str(&mut hasher, key);
                value.hash_into(&mut hasher);
            }
        }
        hasher.finish()
    }
}

typed_accessors!(GameCache, Integer, i64, get_integer, have_integer);
typed_accessors!(GameCache, Real, i64, get_real, have_real);
typed_accessors!(GameCache, Boolean, bool, get_boolean, have_boolean);

/// WC3 `hashtable`: integer parent-key -> integer child-key -> typed value.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hashtable {
    parents: BTreeMap<i64, BTreeMap<i64, CacheValue>>,
}

impl Hashtable {
    pub fn new() -> Self {
        Self::default()
    }

    /// `SaveInteger`/`SaveReal`/...
    pub fn save(&mut self, parent: i64, child: i64, value: CacheValue) {
        self.parents.entry(parent).or_default().insert(child, value);
    }

    pub fn save_integer(&mut self, parent: i64, child: i64, value: i64) {
        self.save(parent, child, CacheValue::Integer(value));
    }

    pub fn save_real(&mut self, parent: i64, child: i64, raw: i64) {
        self.save(parent, child, CacheValue::Real(raw));
    }

    pub fn save_handle(&mut self, parent: i64, child: i64, handle: u64) {
        self.save(parent, child, CacheValue::Handle(handle));
    }

    pub fn load(&self, parent: i64, child: i64) -> Option<&CacheValue> {
        self.parents.get(&parent).and_then(|c| c.get(&child))
    }

    pub fn load_integer(&self, parent: i64, child: i64) -> Result<i64, Wc3Error> {
        match self.load(parent, child) {
            Some(CacheValue::Integer(v)) => Ok(*v),
            other => Err(Wc3Error::CacheTypeMismatch {
                mission: parent.to_string(),
                key: child.to_string(),
                expected: format!("integer (found {})", describe(other)),
            }),
        }
    }

    pub fn have_saved(&self, parent: i64, child: i64) -> bool {
        self.load(parent, child).is_some()
    }

    /// `RemoveSavedInteger`/... : drop a single child key.
    pub fn remove(&mut self, parent: i64, child: i64) {
        if let Some(children) = self.parents.get_mut(&parent) {
            children.remove(&child);
            if children.is_empty() {
                self.parents.remove(&parent);
            }
        }
    }

    /// `FlushChildHashtable`: drop one parent's whole child set.
    pub fn flush_parent(&mut self, parent: i64) {
        self.parents.remove(&parent);
    }

    pub fn parent_count(&self) -> usize {
        self.parents.len()
    }

    pub fn key_count(&self) -> usize {
        self.parents.values().map(BTreeMap::len).sum()
    }

    pub fn state_hash(&self) -> u64 {
        let mut hasher = Fnv1a64::new();
        hash_u64(&mut hasher, self.parents.len() as u64);
        for (parent, children) in &self.parents {
            hash_i64(&mut hasher, *parent);
            hash_u64(&mut hasher, children.len() as u64);
            for (child, value) in children {
                hash_i64(&mut hasher, *child);
                value.hash_into(&mut hasher);
            }
        }
        hasher.finish()
    }
}

fn describe(value: Option<&CacheValue>) -> &'static str {
    value.map_or("absent", CacheValue::type_name)
}

#[cfg(test)]
#[path = "gamecache_tests.rs"]
mod gamecache_tests;
