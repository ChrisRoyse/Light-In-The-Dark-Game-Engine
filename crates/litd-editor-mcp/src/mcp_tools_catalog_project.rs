//! Project lifecycle and playtest MCP catalog entries.

use super::super::{
    McpToolDomainGroup,
    mcp_tools_builders::{domain, mut_tool, read_tool},
};

pub(super) fn project_playtest_domain() -> McpToolDomainGroup {
    domain(
        "project_playtest",
        "Project lifecycle, playtest, package, delivery, multiplayer, social, ranking, update, moderation, and server browser tools",
        926,
        &[
            738, 805, 1042, 1156, 1157, 1158, 1159, 1160, 1161, 1162, 1163,
        ],
        &["editor.play", "editor.project"],
        "egui://editor.project",
        &["litd.editor.play", "litd.editor.project"],
        "litd.editor.project.read_project",
        &[
            "docs/readme/ED09-test-in-editor.png",
            "docs/readme/ED10-publish-ecosystem.png",
            "docs/readme/ED12-play-topdown.png",
            "docs/readme/ED13-play-firstperson.png",
            "docs/readme/S13-multiplayer-host.png",
        ],
        vec![
            mut_tool(
                "editor.project.new_open_save",
                "Create, open, save, and snapshot LitD world projects",
                "egui://editor.project/new_open_save",
                "litd.editor.project.read_project",
            ),
            mut_tool(
                "editor.play.run_headless_playtest",
                "Run deterministic headless playtests and return verdict artifacts",
                "egui://editor.project/run_headless_playtest",
                "litd.editor.project.read_project",
            ),
            mut_tool(
                "editor.play.launch_human_playtest",
                "Launch human playtest sessions with shared GUI/MCP readback",
                "egui://editor.project/human_playtest",
                "litd.editor.play.read_human_loop",
            ),
            mut_tool(
                "editor.play.capture_human_feedback",
                "Capture human feedback for a launched playtest session",
                "egui://editor.project/human_playtest/feedback",
                "litd.editor.play.read_human_loop",
            ),
            mut_tool(
                "editor.play.capture_context_feedback",
                "Capture a note, world marker, screenshot blob, and semantic feedback constellation",
                "egui://editor.project/context_feedback",
                "litd.editor.play.read_context_feedback",
            ),
            mut_tool(
                "editor.play.capture_responsiveness_hud",
                "Capture input-to-reaction latency, frame spikes, and overlay perturbation metrics",
                "egui://editor.project/responsiveness_hud",
                "litd.editor.play.read_responsiveness_hud",
            ),
            mut_tool(
                "editor.play.enter_immersive_from_here",
                "Enter full-fidelity human immersive play from cursor or chosen spawn",
                "egui://editor.project/immersive_play",
                "litd.editor.play.read_immersive_play",
            ),
            mut_tool(
                "editor.play.capture_hot_reload",
                "Capture live play hot-reload patches without restarting the running world",
                "egui://editor.project/live_hot_reload",
                "litd.editor.play.read_hot_reload",
            ),
            mut_tool(
                "editor.play.enter_world_instant",
                "Measure one-click edit-to-play entry from cursor with bounded latency",
                "egui://editor.project/instant_play",
                "litd.editor.play.read_instant_play",
            ),
            mut_tool(
                "editor.play.capture_latency_budget",
                "Capture agent-loop latency budget tiers with cold and warm source-of-truth metrics",
                "egui://editor.project/agent_latency_budget",
                "litd.editor.play.read_latency_budget",
            ),
            mut_tool(
                "editor.play.capture_session",
                "Record deterministic play input, replay proof, and A/B variant state",
                "egui://editor.project/session_capture",
                "litd.editor.play.read_session_capture",
            ),
            mut_tool(
                "editor.play.restart_again",
                "Restart a captured play session from its checkpoint with the again command",
                "egui://editor.project/session_capture/restart",
                "litd.editor.play.read_session_capture",
            ),
            mut_tool(
                "editor.play.toggle_ab_variant",
                "Toggle between isolated A/B playtest variants",
                "egui://editor.project/session_capture/variant",
                "litd.editor.play.read_session_capture",
            ),
            mut_tool(
                "editor.play.pause_jump_to_editor",
                "Pause play and focus the exact runtime target in the editor",
                "egui://editor.project/edit_from_play/pause",
                "litd.editor.play.read_edit_from_play",
            ),
            mut_tool(
                "editor.play.resume_from_editor_edit",
                "Resume play after a validated focused editor edit",
                "egui://editor.project/edit_from_play/resume",
                "litd.editor.play.read_edit_from_play",
            ),
            mut_tool(
                "editor.project.quick_share_playtest",
                "Package and host a runtime-locked playtest build for another human",
                "egui://editor.project/quick_share",
                "litd.editor.project.read_quick_share",
            ),
            mut_tool(
                "editor.project.package_litdgame",
                "Package a sealed ecosystem-bound .litdgame artifact",
                "egui://editor.project/package_litdgame",
                "litd.editor.project.read_project",
            ),
            mut_tool(
                "editor.project.publish_litdgame",
                "Package and publish a sealed .litdgame artifact into the local ecosystem catalog",
                "egui://editor.project/publish_litdgame",
                "litd.editor.project.read_project",
            ),
            mut_tool(
                "editor.project.deliver_litdgame",
                "Store and install a published .litdgame by verified content address",
                "egui://editor.project/deliver_litdgame",
                "litd.editor.project.read_project",
            ),
            mut_tool(
                "editor.project.open_hub_launcher",
                "Browse, search, inspect install status, and launch installed community games",
                "egui://editor.project/hub_launcher",
                "litd.editor.project.read_project",
            ),
            mut_tool(
                "editor.project.manage_multiplayer_session",
                "Host, join, party, and matchmake local-first multiplayer sessions",
                "egui://editor.project/multiplayer_session",
                "litd.editor.project.read_project",
            ),
            mut_tool(
                "editor.project.manage_social_graph",
                "Manage local-first accounts, profiles, friends, presence, and game invites",
                "egui://editor.project/social_graph",
                "litd.editor.project.read_project",
            ),
            mut_tool(
                "editor.project.manage_leaderboards_reviews",
                "Manage local-first ladders, leaderboard scores, ratings, reviews, and review votes",
                "egui://editor.project/leaderboards_reviews",
                "litd.editor.project.read_project",
            ),
            mut_tool(
                "editor.project.manage_game_updates",
                "Manage local-first game update releases, compatibility checks, and update notifications",
                "egui://editor.project/game_updates",
                "litd.editor.project.read_project",
            ),
            mut_tool(
                "editor.project.manage_moderation_safety",
                "Manage local-first reports, sanctions, appeals, and server admin controls",
                "egui://editor.project/moderation_safety",
                "litd.editor.project.read_project",
            ),
            mut_tool(
                "editor.project.evaluate_content_trust",
                "Evaluate shared-content trust before ecosystem import and persist the decision ledger",
                "egui://editor.project/content_trust",
                "litd.editor.project.read_content_trust",
            ),
            mut_tool(
                "editor.project.manage_server_browser",
                "Publish and query local-first public/private server browser listings",
                "egui://editor.project/server_browser",
                "litd.editor.project.read_project",
            ),
            read_tool(
                "editor.play.read_human_loop",
                "Read human playtest session, feedback, and agent verdict ledgers",
                "egui://editor.project/human_playtest/readback",
            ),
            read_tool(
                "editor.play.read_context_feedback",
                "Read context feedback annotations, screenshot blobs, Sextant hits, and Loom duplicate links",
                "egui://editor.project/context_feedback/readback",
            ),
            read_tool(
                "editor.play.read_responsiveness_hud",
                "Read responsiveness HUD metrics, frame spikes, and overlay perturbation proof",
                "egui://editor.project/responsiveness_hud/readback",
            ),
            read_tool(
                "editor.play.read_immersive_play",
                "Read immersive play render, HUD, input, screenshot, pause, fullscreen, and exit-restore proof",
                "egui://editor.project/immersive_play/readback",
            ),
            read_tool(
                "editor.play.read_hot_reload",
                "Read live hot-reload patch, preserved runtime state, structural-defer notice, and rapid-reload proof",
                "egui://editor.project/live_hot_reload/readback",
            ),
            read_tool(
                "editor.play.read_instant_play",
                "Read instant edit-to-play latency, cursor spawn transform, large-world, and repeat stability proof",
                "egui://editor.project/instant_play/readback",
            ),
            read_tool(
                "editor.play.read_latency_budget",
                "Read agent-loop latency tiers, cold/warm cache metrics, slowest stage, and budget verdict",
                "egui://editor.project/agent_latency_budget/readback",
            ),
            read_tool(
                "editor.play.read_session_capture",
                "Read captured play session, restart replay, and A/B variant proof",
                "egui://editor.project/session_capture/readback",
            ),
            read_tool(
                "editor.play.read_edit_from_play",
                "Read edit-from-play focus, edit, resume, and round-trip proof",
                "egui://editor.project/edit_from_play/readback",
            ),
            read_tool(
                "editor.project.read_quick_share",
                "Read quick-share package, host, and second-client load proof",
                "egui://editor.project/quick_share/readback",
            ),
            read_tool(
                "editor.project.read_content_trust",
                "Read persisted shared-content trust ledger decisions from Aster",
                "egui://editor.project/content_trust/readback",
            ),
            read_tool(
                "editor.project.read_project",
                "Read project lifecycle, playtest, replay, and package artifacts",
                "egui://editor.project/read_project",
            ),
        ],
    )
}
