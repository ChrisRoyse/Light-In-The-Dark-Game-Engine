//! Per-observer perception-verdict cache with generation-based invalidation
//! (#1600). The resolver (`resolve_observer_context`) is the single source of
//! truth; this memoizes its per-observer verdict so a crowd of 200-500 observers
//! (#1044 budget) re-resolves only when the world it was computed against
//! actually changed.
//!
//! Invalidation is two-signal and correctness-first — the cache NEVER returns a
//! verdict computed against stale world state:
//!
//!   * `generation` — an explicit token the caller bumps via
//!     [`PerceptionVerdictCache::invalidate_all`] on any state/terrain/light
//!     change, exactly the trigger #1600 names. A bumped generation makes every
//!     stale entry miss lazily (no map sweep on the hot path).
//!   * `sim_state_hash` — the deterministic fingerprint of the world truth the
//!     entry was resolved against (#907). If it differs from the requested one,
//!     the entry is stale even if the caller forgot to bump — a self-defending
//!     invariant, not a silent fallback.
//!
//! The cached unit is one observer's [`ObserverPerceptContext`], which itself
//! enumerates that observer's per-target (O,E) sight/sound/magic verdicts, so a
//! hit answers "can O perceive E" for every E without re-touching the sim.

use std::collections::HashMap;

use crate::EngineError;

use super::{
    percept_resolve::resolve_observer_context,
    percept_types::{ObserverPerceptContext, PerceptObserverInput, PerceptTargetInput},
    perception::PerceptionBlocker,
};

/// A generation- and state-hash-keyed memo of per-observer perception verdicts.
#[derive(Debug, Clone)]
pub struct PerceptionVerdictCache {
    generation: u64,
    entries: HashMap<u64, CacheEntry>,
    hits: u64,
    misses: u64,
}

#[derive(Debug, Clone)]
struct CacheEntry {
    generation: u64,
    sim_state_hash: u64,
    context: ObserverPerceptContext,
}

impl Default for PerceptionVerdictCache {
    fn default() -> Self {
        Self::new()
    }
}

impl PerceptionVerdictCache {
    /// A fresh cache at generation 1 (generation 0 is reserved as "never
    /// resolved", so a first lookup always misses).
    pub fn new() -> Self {
        Self {
            generation: 1,
            entries: HashMap::new(),
            hits: 0,
            misses: 0,
        }
    }

    /// The current world generation. Every live entry was resolved at this value.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Cumulative cache hits since construction.
    pub fn hits(&self) -> u64 {
        self.hits
    }

    /// Cumulative cache misses (i.e. resolver invocations) since construction.
    pub fn misses(&self) -> u64 {
        self.misses
    }

    /// Number of retained entries (fresh or not — stale ones are reclaimed lazily
    /// on their next lookup).
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True when no observer has been resolved yet.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Invalidate every entry by advancing the generation. Call on any
    /// state/terrain/light change (#1600). O(1): stale entries simply miss on
    /// their next lookup rather than being swept now.
    pub fn invalidate_all(&mut self) {
        self.generation = self.generation.saturating_add(1);
    }

    /// Resolve `observer` against the world truth, serving a cached verdict when
    /// one exists for the current generation AND the same `sim_state_hash`.
    /// Returns the freshly-resolved-or-cached [`ObserverPerceptContext`].
    pub fn resolve_cached(
        &mut self,
        observer: &PerceptObserverInput,
        targets: &[PerceptTargetInput],
        blockers: &[PerceptionBlocker],
        tick: u64,
        sim_state_hash: u64,
    ) -> Result<ObserverPerceptContext, EngineError> {
        let key = observer.body_id.index() as u64;
        let fresh = self.entries.get(&key).is_some_and(|entry| {
            entry.generation == self.generation && entry.sim_state_hash == sim_state_hash
        });
        if fresh {
            self.hits += 1;
            // Unwrap-safe: `fresh` proved the entry is present.
            return Ok(self.entries.get(&key).unwrap().context.clone());
        }
        let context = resolve_observer_context(observer, targets, blockers, tick, sim_state_hash)?;
        self.entries.insert(
            key,
            CacheEntry {
                generation: self.generation,
                sim_state_hash,
                context: context.clone(),
            },
        );
        self.misses += 1;
        Ok(context)
    }
}
