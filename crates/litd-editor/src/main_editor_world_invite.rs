use litd_editor::mcp_project_tools::{
    FriendshipStatus, GameInviteStatus, SOCIAL_GRAPH_TOOL, SocialGraphAction,
    call_mcp_project_tool, read_multiplayer_session_state, read_publish_catalog,
    read_social_graph_state,
};
use litd_engine::EngineError;
use serde_json::json;

use super::*;

impl EditorShellRuntime {
    pub(crate) fn invite_friend_to_hosted_world_command(&mut self) -> Result<(), EngineError> {
        let target_account = self.world_creation.invite_target_account.trim().to_string();
        if target_account.is_empty() {
            return Err(delivery_error(
                "invite.target_account",
                "enter an existing accepted-friend account before inviting",
            ));
        }
        let record = self
            .world_creation
            .active_record
            .as_ref()
            .ok_or_else(|| delivery_error("invite.active_world", "no active world record"))?
            .clone();
        let paths = WorldPublishPaths::from_env()?;
        let project_id = project_id_for(&record.document_fingerprint);
        let catalog = read_publish_catalog(&paths.catalog_path)?;
        let published = catalog
            .catalog
            .entries
            .iter()
            .filter(|entry| entry.project_id == project_id)
            .max_by_key(|entry| entry.publish_id.as_str())
            .ok_or_else(|| {
                delivery_error(
                    "invite.publish",
                    "active world has no published catalog entry",
                )
            })?;
        let publish_suffix = published
            .publish_id
            .strip_prefix("litd.publish.")
            .ok_or_else(|| {
                delivery_error("invite.publish_id", "publish id has an invalid prefix")
            })?;
        let lobby_id = format!("lobby.world_{publish_suffix}");
        let multiplayer = read_multiplayer_session_state(&paths.multiplayer_state)?;
        let lobby = multiplayer
            .state
            .lobbies
            .iter()
            .find(|lobby| lobby.lobby_id == lobby_id)
            .ok_or_else(|| delivery_error("invite.lobby", "hosted lobby is missing"))?;
        if lobby.content_address != published.content_address
            || !lobby.runtime_lock_verified
            || !lobby.playable_on_litd_runtime
        {
            return Err(delivery_error(
                "invite.lobby",
                "hosted lobby failed content-address or runtime readback",
            ));
        }
        let social = read_social_graph_state(&paths.social_state)?;
        if !social
            .state
            .accounts
            .iter()
            .any(|account| account.account_id == HOST_ACCOUNT_ID)
        {
            return Err(delivery_error(
                "invite.host_account",
                "share a join link first so the host account is persisted",
            ));
        }
        if !social
            .state
            .accounts
            .iter()
            .any(|account| account.account_id == target_account)
        {
            return Err(delivery_error(
                "invite.target_account",
                "target account does not exist in the social graph",
            ));
        }
        let accepted_friendship = social.state.friendships.iter().any(|friendship| {
            friendship.status == FriendshipStatus::Accepted
                && ((friendship.requester_account_id == HOST_ACCOUNT_ID
                    && friendship.addressee_account_id == target_account)
                    || (friendship.requester_account_id == target_account
                        && friendship.addressee_account_id == HOST_ACCOUNT_ID))
        });
        if !accepted_friendship {
            return Err(delivery_error(
                "invite.friendship",
                "target account is not an accepted friend of the host account",
            ));
        }
        let invite_id = format!("invite.world_{publish_suffix}_{target_account}");
        if let Some(invite) = social
            .state
            .invites
            .iter()
            .find(|invite| invite.invite_id == invite_id)
        {
            validate_invite_readback(
                invite,
                &lobby_id,
                &target_account,
                &published.content_address,
            )?;
            self.world_creation.status = format!("invited:{}", invite.connect_string);
            self.world_creation.last_share_link = invite.connect_string.clone();
            self.world_creation.last_error.clear();
            return Ok(());
        }
        call_mcp_project_tool(
            SOCIAL_GRAPH_TOOL,
            json!({
                "request_id": "editor-world-invite-friend",
                "requested_by": "litd-editor-gui",
                "state_path": paths.state_path,
                "state_id": "editor-world-project-state",
                "ledger_path": paths.social_ledger,
                "ledger_id": "editor-world-social-ledger",
                "social_state_path": paths.social_state,
                "social_state_id": "editor-world-social-state",
                "multiplayer_state_path": paths.multiplayer_state,
                "action": SocialGraphAction::SendLobbyInvite,
                "account_id": HOST_ACCOUNT_ID,
                "target_account_id": target_account,
                "lobby_id": lobby_id,
                "invite_id": invite_id
            }),
        )?;
        let invite = read_social_graph_state(&paths.social_state)?
            .state
            .invites
            .into_iter()
            .find(|invite| {
                invite.invite_id
                    == format!(
                        "invite.world_{publish_suffix}_{}",
                        self.world_creation.invite_target_account.trim()
                    )
            })
            .ok_or_else(|| delivery_error("invite.readback", "invite was not persisted"))?;
        validate_invite_readback(
            &invite,
            &lobby_id,
            &target_account,
            &published.content_address,
        )?;
        self.world_creation.status = format!("invited:{}", invite.connect_string);
        self.world_creation.last_share_link = invite.connect_string.clone();
        self.world_creation.last_error.clear();
        Ok(())
    }

    pub(super) fn world_share_link_controls(&mut self, ui: &mut egui::Ui) {
        if self.world_creation.last_share_link.is_empty() {
            return;
        }
        ui.horizontal(|ui| {
            ui.label("Share link ready");
            if ui.button("Copy Link").clicked() {
                ui.ctx()
                    .copy_text(self.world_creation.last_share_link.clone());
                self.world_creation.status = "copied:share_link".to_string();
            }
        });
    }
}

fn validate_invite_readback(
    invite: &litd_editor::mcp_project_tools::GameInviteRecord,
    lobby_id: &str,
    target_account: &str,
    content_address: &str,
) -> Result<(), EngineError> {
    if invite.lobby_id != lobby_id
        || invite.to_account_id != target_account
        || invite.content_address != content_address
        || !matches!(
            invite.status,
            GameInviteStatus::Sent | GameInviteStatus::Accepted
        )
    {
        return Err(delivery_error("invite.readback", "invite identity drifted"));
    }
    Ok(())
}
