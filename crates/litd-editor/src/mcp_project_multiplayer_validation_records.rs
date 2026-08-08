use std::collections::BTreeSet;

use litd_engine::EngineError;

use super::super::mcp_project_multiplayer_types::{
    MatchTicketRecord, MultiplayerLobbyRecord, MultiplayerLobbyStatus, PartyRecord,
};
use super::{
    multiplayer_error, validate_capacity, validate_endpoint, validate_id, validate_member_ids,
};

pub(super) fn validate_lobby_record(record: &MultiplayerLobbyRecord) -> Result<(), EngineError> {
    validate_id("lobby.lobby_id", &record.lobby_id)?;
    validate_id("lobby.project_id", &record.project_id)?;
    validate_id("lobby.package_id", &record.package_id)?;
    validate_id("lobby.host_player_id", &record.host_player_id)?;
    validate_endpoint(&record.endpoint)?;
    validate_capacity(record.max_players)?;
    validate_member_ids(&record.member_ids)?;
    validate_lobby_slots(record)?;
    if record.member_ids.len() > record.max_players {
        return Err(multiplayer_error(
            "lobby.capacity",
            "lobby is over capacity",
        ));
    }
    if record.member_ids.first() != Some(&record.host_player_id) {
        return Err(multiplayer_error(
            "lobby.host_player_id",
            "host must be the first lobby member",
        ));
    }
    if record.status == MultiplayerLobbyStatus::Full
        && record.member_ids.len() != record.max_players
    {
        return Err(multiplayer_error(
            "lobby.status",
            "full lobby must have exactly max_players members",
        ));
    }
    if record.package_sha256.len() != 64
        || record.installed_package_sha256 != record.package_sha256
        || record.package_bytes == 0
        || record.installed_package_bytes != record.package_bytes
        || !record.runtime_lock_verified
        || !record.playable_on_litd_runtime
    {
        return Err(multiplayer_error(
            "lobby.package",
            "package and runtime readback fields are invalid",
        ));
    }
    Ok(())
}

fn validate_lobby_slots(record: &MultiplayerLobbyRecord) -> Result<(), EngineError> {
    if record.slots.len() != record.member_ids.len() {
        return Err(multiplayer_error(
            "lobby.slots",
            "slot count must match lobby member count",
        ));
    }
    let mut slot_indexes = BTreeSet::new();
    let mut slot_players = BTreeSet::new();
    for (expected_index, slot) in record.slots.iter().enumerate() {
        validate_id("lobby.slot.player_id", &slot.player_id)?;
        validate_id("lobby.slot.team_id", &slot.team_id)?;
        if slot.slot_index != expected_index {
            return Err(multiplayer_error(
                "lobby.slot.slot_index",
                "slot indexes must be dense and zero-based",
            ));
        }
        if !slot_indexes.insert(slot.slot_index) || !slot_players.insert(slot.player_id.as_str()) {
            return Err(multiplayer_error(
                "lobby.slots",
                "slot indexes and players must be unique",
            ));
        }
        if record.member_ids.get(expected_index) != Some(&slot.player_id) {
            return Err(multiplayer_error(
                "lobby.slots",
                "slot player order must match lobby member order",
            ));
        }
    }
    Ok(())
}

pub(super) fn validate_party_record(record: &PartyRecord) -> Result<(), EngineError> {
    validate_id("party.party_id", &record.party_id)?;
    validate_id("party.leader_player_id", &record.leader_player_id)?;
    validate_id("party.invite_id", &record.invite_id)?;
    validate_capacity(record.max_players)?;
    validate_member_ids(&record.member_ids)?;
    if record.member_ids.len() > record.max_players {
        return Err(multiplayer_error(
            "party.capacity",
            "party is over capacity",
        ));
    }
    if !record
        .member_ids
        .iter()
        .any(|member| member == &record.leader_player_id)
    {
        return Err(multiplayer_error(
            "party.leader_player_id",
            "party members must include the leader",
        ));
    }
    Ok(())
}

pub(super) fn validate_ticket_record(record: &MatchTicketRecord) -> Result<(), EngineError> {
    validate_id("ticket.ticket_id", &record.ticket_id)?;
    validate_id("ticket.queue_id", &record.queue_id)?;
    validate_id("ticket.matched_lobby_id", &record.matched_lobby_id)?;
    validate_member_ids(&record.member_ids)?;
    if record.player_id.is_some() == record.party_id.is_some() {
        return Err(multiplayer_error(
            "ticket.participant",
            "ticket requires exactly one participant source",
        ));
    }
    if let Some(player_id) = record.player_id.as_deref() {
        validate_id("ticket.player_id", player_id)?;
    }
    if let Some(party_id) = record.party_id.as_deref() {
        validate_id("ticket.party_id", party_id)?;
    }
    for tag in &record.required_tags {
        validate_id("ticket.required_tags", tag)?;
    }
    Ok(())
}
