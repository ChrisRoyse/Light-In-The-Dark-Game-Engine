//! WC3-parity victory/defeat evaluation + game-over flow (#838, parent #804).
//!
//! Deterministic and pure: given the [`MatchPlayers`](crate::match_players)
//! roster/alliance graph and a per-player asset presence snapshot, decide who has
//! been defeated and whether the match is over. Defeat follows Warcraft III's
//! default melee rule (a player with no remaining assets is eliminated), and the
//! match ends when exactly one mutually-allied group of competitors remains
//! (Victory) or none do (Draw).
//!
//! The evaluator never mutates the roster on its own; call
//! [`GameEvaluation::apply`] to commit the newly-defeated statuses, keeping the
//! source of truth explicit and auditable.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde::{Deserialize, Serialize};

use crate::{
    EngineError,
    match_players::{MatchPlayers, PlayerId, PlayerStatus},
};

/// Remaining victory-relevant assets (units + structures) for one player at the
/// evaluation instant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerPresence {
    pub player: PlayerId,
    pub remaining_units: u32,
}

/// Configurable defeat/victory rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct VictoryRules {
    /// Eliminate a player the moment their asset count reaches zero (WC3 melee
    /// default). When false, only explicit resignations (status set to
    /// `Defeated`/`Left` on the roster) remove a player.
    pub defeat_when_no_units: bool,
}

impl Default for VictoryRules {
    fn default() -> Self {
        Self {
            defeat_when_no_units: true,
        }
    }
}

/// The result of the match from the perspective of a single player, used to pick
/// the game-over screen shown to that player.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MatchResult {
    Victory,
    Defeat,
    Draw,
    /// Match not yet decided for this player.
    Ongoing,
}

impl MatchResult {
    /// The banner text a game-over screen shows for this result.
    pub fn banner(self) -> &'static str {
        match self {
            MatchResult::Victory => "VICTORY!",
            MatchResult::Defeat => "DEFEAT",
            MatchResult::Draw => "DRAW",
            MatchResult::Ongoing => "",
        }
    }
}

/// Whole-match outcome.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum GameOutcome {
    /// Two or more rival groups remain; play continues.
    Ongoing,
    /// Every surviving competitor is in one mutually-allied group.
    Victory { winners: Vec<PlayerId> },
    /// No competitors survive (mutual elimination).
    Draw,
}

impl GameOutcome {
    pub fn is_over(&self) -> bool {
        !matches!(self, GameOutcome::Ongoing)
    }
}

/// The full result of one evaluation pass.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameEvaluation {
    pub outcome: GameOutcome,
    /// Players that transitioned to `Defeated` during this pass (ascending id).
    pub newly_defeated: Vec<PlayerId>,
    /// The status every roster player would hold after this pass (ascending id).
    pub statuses: Vec<(PlayerId, PlayerStatus)>,
}

impl GameEvaluation {
    /// Commit the evaluated statuses back onto the roster (the game-over flow's
    /// state write). Idempotent for an unchanged snapshot.
    pub fn apply(&self, players: &mut MatchPlayers) -> Result<(), EngineError> {
        for (id, status) in &self.statuses {
            players.set_status(*id, *status)?;
        }
        Ok(())
    }

    /// Build the per-player game-over screen model for the current outcome.
    pub fn game_over_screen(&self) -> GameOverScreen {
        let winners: BTreeSet<u32> = match &self.outcome {
            GameOutcome::Victory { winners } => winners.iter().map(|p| p.0).collect(),
            _ => BTreeSet::new(),
        };
        let results = self
            .statuses
            .iter()
            .map(|(id, _status)| {
                let result = match &self.outcome {
                    GameOutcome::Ongoing => MatchResult::Ongoing,
                    GameOutcome::Draw => MatchResult::Draw,
                    GameOutcome::Victory { .. } => {
                        if winners.contains(&id.0) {
                            MatchResult::Victory
                        } else {
                            MatchResult::Defeat
                        }
                    }
                };
                (*id, result)
            })
            .collect();
        GameOverScreen {
            outcome: self.outcome.clone(),
            results,
        }
    }
}

/// Presentation-ready game-over model (data only; no rendering).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameOverScreen {
    pub outcome: GameOutcome,
    pub results: Vec<(PlayerId, MatchResult)>,
}

impl GameOverScreen {
    pub fn result_for(&self, player: PlayerId) -> MatchResult {
        self.results
            .iter()
            .find(|(id, _)| *id == player)
            .map(|(_, r)| *r)
            .unwrap_or(MatchResult::Ongoing)
    }
}

/// Evaluate the match. `presences` must cover every currently-active competing
/// player exactly once; unknown or duplicate players are a loud error.
pub fn evaluate(
    players: &MatchPlayers,
    presences: &[PlayerPresence],
    rules: VictoryRules,
) -> Result<GameEvaluation, EngineError> {
    let mut presence_map: BTreeMap<u32, u32> = BTreeMap::new();
    for presence in presences {
        if players.player(presence.player).is_none() {
            return invalid(
                "presence.player",
                format!("player {} is not on the roster", presence.player.0),
            );
        }
        if presence_map
            .insert(presence.player.0, presence.remaining_units)
            .is_some()
        {
            return invalid(
                "presence.player",
                format!("duplicate presence for player {}", presence.player.0),
            );
        }
    }

    // Resolve the post-pass status of every player.
    let mut statuses: Vec<(PlayerId, PlayerStatus)> = Vec::new();
    let mut newly_defeated: Vec<PlayerId> = Vec::new();
    for slot in players.players() {
        let mut status = slot.status;
        if slot.is_competing() {
            let remaining = presence_map.get(&slot.id.0).copied();
            match remaining {
                Some(units) => {
                    if rules.defeat_when_no_units && units == 0 {
                        status = PlayerStatus::Defeated;
                        newly_defeated.push(slot.id);
                    }
                }
                None => {
                    return invalid(
                        "presence",
                        format!("missing presence for active player {}", slot.id.0),
                    );
                }
            }
        }
        statuses.push((slot.id, status));
    }

    let survivors: Vec<PlayerId> = statuses
        .iter()
        .filter(|(id, status)| {
            *status == PlayerStatus::Active
                && players
                    .player(*id)
                    .map(|s| s.is_competing())
                    .unwrap_or(false)
        })
        .map(|(id, _)| *id)
        .collect();

    let outcome = decide_outcome(players, &survivors);
    Ok(GameEvaluation {
        outcome,
        newly_defeated,
        statuses,
    })
}

/// Group survivors into mutually-allied connected components; decide the outcome.
fn decide_outcome(players: &MatchPlayers, survivors: &[PlayerId]) -> GameOutcome {
    if survivors.is_empty() {
        return GameOutcome::Draw;
    }
    let remaining: BTreeSet<u32> = survivors.iter().map(|p| p.0).collect();
    let mut visited: BTreeSet<u32> = BTreeSet::new();
    let mut components: Vec<Vec<PlayerId>> = Vec::new();
    for &start in &remaining {
        if visited.contains(&start) {
            continue;
        }
        let mut component: Vec<PlayerId> = Vec::new();
        let mut queue: VecDeque<u32> = VecDeque::new();
        queue.push_back(start);
        visited.insert(start);
        while let Some(current) = queue.pop_front() {
            component.push(PlayerId(current));
            for &other in &remaining {
                if visited.contains(&other) {
                    continue;
                }
                if players.are_mutually_allied(PlayerId(current), PlayerId(other)) {
                    visited.insert(other);
                    queue.push_back(other);
                }
            }
        }
        component.sort();
        components.push(component);
    }
    if components.len() == 1 {
        GameOutcome::Victory {
            winners: components.into_iter().next().unwrap_or_default(),
        }
    } else {
        GameOutcome::Ongoing
    }
}

fn invalid<T>(field: &str, reason: impl Into<String>) -> Result<T, EngineError> {
    Err(EngineError::MatchInvalid {
        domain: "victory".to_string(),
        field: field.to_string(),
        reason: reason.into(),
    })
}

#[cfg(test)]
#[path = "match_victory_tests.rs"]
mod tests;
