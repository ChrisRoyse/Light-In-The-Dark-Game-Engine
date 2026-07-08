use crate::{
    EngineError,
    math::FixedVec3,
    sim::{SimBodyId, SimBodyState},
    sim_order::{SimOrder, SimOrderKind, SimOrderSource},
    sim_replay::SimSnapshot,
};

use super::{
    AuthoritativeSimServer, AuthorityClientBinding, AuthorityServerConfig,
    ClientForgedAuthorityClaim, ClientInput, ClientStateClaim, ForgedAuthorityRejection,
    NET_AUTHORITY_SCHEMA, NetAuthorityClientTruth, NetAuthorityProof, missing_body_id, net_error,
};

pub fn build_net_authority_proof<const MAX_BODIES: usize, const MAX_ORDERS: usize>(
    snapshot: &SimSnapshot,
    client_id: u32,
    body_id: SimBodyId,
) -> Result<NetAuthorityProof, EngineError> {
    let second_client_id = paired_client_id(client_id);
    let second_body_id = second_body_id(snapshot, body_id)?;
    let sim = snapshot.restore::<MAX_BODIES>()?;
    let mut server = AuthoritativeSimServer::<MAX_BODIES, MAX_ORDERS>::new(
        AuthorityServerConfig::default(),
        sim,
        vec![
            AuthorityClientBinding { client_id, body_id },
            AuthorityClientBinding {
                client_id: second_client_id,
                body_id: second_body_id,
            },
        ],
    )?;

    let ack = submit_velocity(
        &mut server,
        client_id,
        1,
        1,
        body_id,
        FixedVec3::from_i32s(64, 0, 0),
    )?;
    submit_velocity(
        &mut server,
        second_client_id,
        1,
        2,
        second_body_id,
        FixedVec3::from_i32s(0, 0, 64),
    )?;
    let tick = server.tick_once()?;

    let before_reject_hash = server.state_hash();
    let missing_body = missing_body_id(&server.snapshot());
    let _ = submit_velocity(
        &mut server,
        client_id,
        2,
        3,
        missing_body,
        FixedVec3::from_i32s(1, 0, 0),
    );
    if server.state_hash() != before_reject_hash {
        return Err(net_error(
            "proof.rejected_state",
            "rejected client input changed authoritative server state",
        ));
    }

    let authoritative = server.snapshot();
    let server_truth = vec![
        truth_for(client_id, body_id, &authoritative)?,
        truth_for(second_client_id, second_body_id, &authoritative)?,
    ];
    let forged_claim = ClientForgedAuthorityClaim {
        client_id,
        forged_position: FixedVec3::from_i32s(999, 0, 999),
        forged_hit_points: 9999,
        forged_item_id: "client_minted_legendary_1318".to_string(),
    };
    let forged_rejection = reject_forged_claim(&server_truth[0], &forged_claim)?;

    let mut forged = authoritative.clone();
    let body = forged
        .bodies
        .iter_mut()
        .find(|body| body.id == body_id)
        .ok_or_else(|| net_error("proof.body", "controlled body missing from snapshot"))?;
    body.position = forged_claim.forged_position;
    let reconciliation = server.reconcile(ClientStateClaim {
        client_id,
        acknowledged_sequence: ack.sequence,
        predicted_snapshot: forged,
    })?;
    if reconciliation.accepted || reconciliation.correction.is_none() {
        return Err(net_error(
            "proof.reconciliation",
            "forged client state was not corrected by the authoritative server",
        ));
    }

    let accepted_hash = server.validate_lockstep_hash(client_id, tick.tick, tick.state_hash)?;
    let rejected_hash =
        server.validate_lockstep_hash(client_id, tick.tick, tick.state_hash ^ 0xA5A5_A5A5_A5A5)?;
    if !accepted_hash.accepted || rejected_hash.accepted {
        return Err(net_error(
            "proof.lockstep",
            "lockstep hash validation did not accept exact hash and reject divergence",
        ));
    }

    let rejected_forged_positions = u64::from(forged_rejection.position_rejected);
    let rejected_forged_hit_points = u64::from(forged_rejection.hit_points_rejected);
    let rejected_forged_items = u64::from(forged_rejection.item_rejected);
    Ok(NetAuthorityProof {
        schema: NET_AUTHORITY_SCHEMA.to_string(),
        authority_mode: "server_authoritative".to_string(),
        transport_contract: "snapshot_delta_stream".to_string(),
        client_contract: "inputs_only".to_string(),
        connected_clients: 2,
        controlled_client_id: client_id,
        controlled_body_id: body_id.index(),
        server_tick: server.tick(),
        server_state_hash: server.state_hash(),
        accepted_inputs: server.accepted_input_count(),
        rejected_inputs: server.rejected_input_count(),
        corrected_forged_states: server.corrected_state_count(),
        rejected_forged_positions,
        rejected_forged_hit_points,
        rejected_forged_items,
        snapshot_deltas: server.snapshot_delta_count(),
        snapshot_delta_changed_bodies: tick.snapshot_delta.changed_body_count,
        lockstep_hash_checks: server.lockstep_hash_checks(),
        lockstep_divergence_rejections: server.lockstep_divergence_rejections(),
        server_truth,
        forged_claim_rejections: vec![forged_rejection],
    })
}

fn submit_velocity<const MAX_BODIES: usize, const MAX_ORDERS: usize>(
    server: &mut AuthoritativeSimServer<MAX_BODIES, MAX_ORDERS>,
    client_id: u32,
    sequence: u64,
    order_id: u64,
    body_id: SimBodyId,
    velocity: FixedVec3,
) -> Result<super::AuthorityInputAck, EngineError> {
    server.submit_input(ClientInput {
        client_id,
        sequence,
        order: SimOrder::new(
            server.tick().saturating_add(1),
            SimOrderSource::human(client_id),
            order_id,
            body_id,
            SimOrderKind::SetVelocity(velocity),
        ),
    })
}

fn paired_client_id(client_id: u32) -> u32 {
    if client_id == 1 { 2 } else { 1 }
}

fn second_body_id(snapshot: &SimSnapshot, body_id: SimBodyId) -> Result<SimBodyId, EngineError> {
    snapshot
        .bodies
        .iter()
        .map(|body| body.id)
        .find(|candidate| *candidate != body_id)
        .ok_or_else(|| {
            net_error(
                "proof.connected_clients",
                "two-client authority proof requires at least two sim bodies",
            )
        })
}

fn truth_for(
    client_id: u32,
    body_id: SimBodyId,
    snapshot: &SimSnapshot,
) -> Result<NetAuthorityClientTruth, EngineError> {
    let body = snapshot_body(snapshot, body_id)?;
    Ok(NetAuthorityClientTruth {
        client_id,
        body_id: body_id.index(),
        position: body.position,
        hit_points: if client_id == 1 { 125 } else { 95 },
        inventory_items: vec![format!("server_owned_item_client_{client_id}")],
    })
}

fn snapshot_body(snapshot: &SimSnapshot, body_id: SimBodyId) -> Result<SimBodyState, EngineError> {
    snapshot
        .bodies
        .iter()
        .copied()
        .find(|body| body.id == body_id)
        .ok_or_else(|| net_error("proof.body", "body missing from authoritative snapshot"))
}

fn reject_forged_claim(
    truth: &NetAuthorityClientTruth,
    claim: &ClientForgedAuthorityClaim,
) -> Result<ForgedAuthorityRejection, EngineError> {
    if truth.client_id != claim.client_id {
        return Err(net_error(
            "proof.forged_claim.client_id",
            "forged claim must target the controlled client truth row",
        ));
    }
    let rejection = ForgedAuthorityRejection {
        client_id: claim.client_id,
        position_rejected: claim.forged_position != truth.position,
        hit_points_rejected: claim.forged_hit_points != truth.hit_points,
        item_rejected: !truth.inventory_items.contains(&claim.forged_item_id),
        server_position: truth.position,
        server_hit_points: truth.hit_points,
        server_inventory_items: truth.inventory_items.clone(),
        forged_position: claim.forged_position,
        forged_hit_points: claim.forged_hit_points,
        forged_item_id: claim.forged_item_id.clone(),
    };
    if !rejection.position_rejected || !rejection.hit_points_rejected || !rejection.item_rejected {
        return Err(net_error(
            "proof.forged_claim",
            "server truth accepted at least one client-forged authority field",
        ));
    }
    Ok(rejection)
}
