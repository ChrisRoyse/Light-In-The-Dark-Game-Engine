//! Chunked node-atlas streaming: a bounded residency cache keyed by content-addressed
//! tile ids. As the camera moves, newly-selected tiles stream in and no-longer-needed
//! tiles are evicted LRU. When the working set exceeds capacity the atlas degrades
//! gracefully to the coarsest tiles (a valid, lower-detail draw) rather than failing
//! -- the "graceful coarse-tile fallback when streaming lags" from the issue. Tile
//! keys are sha256 content hashes so identical terrain content dedupes and the atlas
//! is Calyx-ingestible (#1348 / #1116).

use std::collections::HashMap;

use litd_hash::sha256_hex;

use super::{HeightField, SelectedTile};

/// Content-addressed identity of a tile: sha256 over its LOD, node coordinates, world
/// footprint, and the four sampled corner heights. Two tiles with identical content
/// share a key (dedupe); any change to footprint or terrain changes the key.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TileKey(pub String);

impl TileKey {
    /// Derive the key for a selected tile against the source heightfield.
    pub fn of(tile: &SelectedTile, field: &HeightField) -> Self {
        let mut bytes = Vec::with_capacity(64);
        bytes.extend_from_slice(&tile.lod.to_le_bytes());
        bytes.extend_from_slice(&tile.node_x.to_le_bytes());
        bytes.extend_from_slice(&tile.node_y.to_le_bytes());
        bytes.extend_from_slice(&tile.origin.x.to_le_bytes());
        bytes.extend_from_slice(&tile.origin.y.to_le_bytes());
        bytes.extend_from_slice(&tile.size.to_le_bytes());
        for (cx, cz) in [
            (tile.origin.x, tile.origin.y),
            (tile.origin.x + tile.size, tile.origin.y),
            (tile.origin.x, tile.origin.y + tile.size),
            (tile.origin.x + tile.size, tile.origin.y + tile.size),
        ] {
            bytes.extend_from_slice(&field.sample(cx, cz).to_le_bytes());
        }
        TileKey(sha256_hex(&bytes))
    }

    /// The hex digest.
    pub fn hex(&self) -> &str {
        &self.0
    }
}

/// The result of one streaming update: what became resident, what streamed in this
/// step, what was evicted, and whether the coarse fallback engaged.
#[derive(Debug, Clone, PartialEq)]
pub struct StreamUpdate {
    /// Keys resident after this update (a subset of the requested set when capped).
    pub resident: Vec<TileKey>,
    /// Keys newly loaded this update.
    pub loaded: Vec<TileKey>,
    /// Keys evicted this update.
    pub evicted: Vec<TileKey>,
    /// True when the requested working set exceeded capacity and the atlas kept only
    /// the coarsest tiles (graceful degradation, never an error).
    pub fallback_coarse: bool,
}

/// A fixed-capacity residency cache with LRU eviction and graceful coarse fallback.
#[derive(Debug, Clone)]
pub struct NodeAtlas {
    capacity: usize,
    /// key -> last-used tick (LRU).
    resident: HashMap<TileKey, u64>,
    tick: u64,
}

impl NodeAtlas {
    /// New atlas with `capacity` resident slots (>= 1).
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            resident: HashMap::new(),
            tick: 0,
        }
    }

    /// Resident slot capacity.
    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// Current resident count.
    pub fn resident_len(&self) -> usize {
        self.resident.len()
    }

    /// True if `key` is resident.
    pub fn contains(&self, key: &TileKey) -> bool {
        self.resident.contains_key(key)
    }

    /// Reconcile residency toward the requested tile set. Requested tiles are ordered
    /// coarsest-first so that, under pressure, the retained set stays a coherent
    /// low-detail terrain (graceful fallback). Returns the full delta for readback.
    pub fn update(&mut self, requested: &[(TileKey, u32)]) -> StreamUpdate {
        self.tick += 1;
        let tick = self.tick;

        // Priority: coarsest LOD (largest `lod`) first, so the survivors under a cap
        // form a complete coarse covering.
        let mut wanted: Vec<&(TileKey, u32)> = requested.iter().collect();
        wanted.sort_by(|a, b| b.1.cmp(&a.1));
        let fallback_coarse = wanted.len() > self.capacity;
        let keep_n = wanted.len().min(self.capacity);
        let keep: Vec<TileKey> = wanted[..keep_n].iter().map(|(k, _)| k.clone()).collect();

        let mut loaded = Vec::new();
        let mut evicted = Vec::new();

        // Evict anything not in the keep set.
        let keep_set: std::collections::HashSet<&TileKey> = keep.iter().collect();
        let to_evict: Vec<TileKey> = self
            .resident
            .keys()
            .filter(|k| !keep_set.contains(k))
            .cloned()
            .collect();
        for k in to_evict {
            self.resident.remove(&k);
            evicted.push(k);
        }

        // Load / touch the keep set. If somehow over capacity (never, given keep_n),
        // evict the LRU resident.
        for k in &keep {
            if self.resident.contains_key(k) {
                self.resident.insert(k.clone(), tick);
            } else {
                while self.resident.len() >= self.capacity {
                    if let Some(lru) = self
                        .resident
                        .iter()
                        .min_by_key(|(_, t)| **t)
                        .map(|(k, _)| k.clone())
                    {
                        self.resident.remove(&lru);
                        evicted.push(lru);
                    } else {
                        break;
                    }
                }
                self.resident.insert(k.clone(), tick);
                loaded.push(k.clone());
            }
        }

        let mut resident: Vec<TileKey> = self.resident.keys().cloned().collect();
        resident.sort_by(|a, b| a.0.cmp(&b.0));
        loaded.sort_by(|a, b| a.0.cmp(&b.0));
        evicted.sort_by(|a, b| a.0.cmp(&b.0));
        StreamUpdate {
            resident,
            loaded,
            evicted,
            fallback_coarse,
        }
    }
}
