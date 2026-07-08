//! Identity-lock wrapper for canonical structured entities.

use calyx_aster::vault::AsterVault;
use calyx_core::{Clock, CxId};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::WardError;
use crate::guard::{MatchedSlots, ProducedSlots};
use crate::profile::{GuardProfile, NoveltyAction};
use crate::query::TrustedRegion;
use crate::structured_content::{
    StructuredContentGuardDecision, StructuredContentGuardInput, StructuredContentGuardRun,
    guard_structured_content,
};

/// Canonical trusted region for one structured game entity.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CanonicalEntityIdentityLock {
    pub canonical_cx: CxId,
    pub entity_id: String,
    pub entity_kind: String,
    pub guard_profile: GuardProfile,
    pub matched_slots: MatchedSlots,
}

/// Candidate structured content authored for a canonical entity.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CanonicalEntityCandidate {
    pub content_id: CxId,
    pub agent_id: String,
    pub lowered_artifact: Value,
    pub produced_slots: ProducedSlots,
    pub high_stakes: bool,
}

/// Durable result for a canonical entity identity-lock guard call.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CanonicalEntityIdentityLockRun {
    pub entity_id: String,
    pub entity_kind: String,
    pub canonical_cx: CxId,
    pub accepted: bool,
    pub guard_run: StructuredContentGuardRun,
}

/// Guards a generated structured entity patch against its canonical identity region.
pub fn guard_canonical_entity_generation<C>(
    vault: &AsterVault<C>,
    lock: &CanonicalEntityIdentityLock,
    candidate: CanonicalEntityCandidate,
) -> Result<CanonicalEntityIdentityLockRun, WardError>
where
    C: Clock,
{
    validate_lock(lock)?;
    let guard_run = guard_structured_content(
        vault,
        &lock.guard_profile,
        StructuredContentGuardInput {
            content_id: candidate.content_id,
            agent_id: candidate.agent_id,
            artifact_kind: "canonical_entity_lock".to_string(),
            lowered_artifact: candidate.lowered_artifact,
            produced_slots: candidate.produced_slots,
            trusted_regions: vec![TrustedRegion {
                cx_id: lock.canonical_cx,
                slots: lock.matched_slots.clone(),
            }],
            high_stakes: candidate.high_stakes,
        },
    )?;
    let accepted = matches!(
        guard_run.row.decision,
        StructuredContentGuardDecision::Accepted { .. }
    );
    Ok(CanonicalEntityIdentityLockRun {
        entity_id: lock.entity_id.clone(),
        entity_kind: lock.entity_kind.clone(),
        canonical_cx: lock.canonical_cx,
        accepted,
        guard_run,
    })
}

fn validate_lock(lock: &CanonicalEntityIdentityLock) -> Result<(), WardError> {
    if lock.entity_id.trim().is_empty() {
        return Err(WardError::InvalidInput {
            reason: "canonical entity identity-lock requires non-empty entity_id".to_string(),
        });
    }
    if lock.entity_kind.trim().is_empty() {
        return Err(WardError::InvalidInput {
            reason: "canonical entity identity-lock requires non-empty entity_kind".to_string(),
        });
    }
    if lock.guard_profile.novelty_action != NoveltyAction::RejectClosed {
        return Err(WardError::InvalidRequiredSlotDerivation {
            reason: "canonical entity identity-lock requires RejectClosed novelty action",
        });
    }
    Ok(())
}
