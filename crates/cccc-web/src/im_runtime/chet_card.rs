//! Streaming cards for Chet's answers to private IM chats.
//!
//! The answer is shown while Chet writes it, from the volatile lifecycle of
//! the turn holding the chat's input. Nothing here is stored: the durable
//! delivery is still the `im_delivery` recorded when the result reaches the
//! reply worker, and a card left unfinished by a restart is abandoned, so the
//! answer then goes as text.
use std::collections::{HashMap, VecDeque};

use cccc_contracts::chet::ImInput;
use cccc_daemon::experimental_codex_voice::AnalystLifecycleEvent;
use serde_json::json;
use uuid::Uuid;

/// Turns followed at once; the oldest card is abandoned beyond this.
const MAX_TURNS: usize = 64;
/// Partial text kept per turn. The card shows at most 4,096 characters.
const MAX_SNAPSHOT_BYTES: usize = 64 * 1024;

#[derive(Clone, Debug, Eq, PartialEq)]
enum CardState {
    None,
    Opening,
    Open,
    /// Finalized; `true` when it shows the whole answer.
    Finished(bool),
    /// Refused or abandoned: the answer goes as text.
    Failed,
}

#[derive(Debug)]
struct Turn {
    inputs: Vec<Uuid>,
    /// The chat the card answers: the first of this bridge's inputs seen.
    target: Option<ImInput>,
    snapshot: String,
    card: CardState,
}

/// What the reply worker should do with a card.
#[derive(Debug, Eq, PartialEq)]
pub(super) enum CardAction {
    Open {
        stream_id: String,
        input: ImInput,
        snapshot: String,
    },
    Update {
        stream_id: String,
        chat_id: String,
        snapshot: String,
    },
    Finish {
        stream_id: String,
        chat_id: String,
        text: String,
    },
    Drop {
        stream_id: String,
        chat_id: String,
    },
}

/// How an input's answer reaches its chat.
#[derive(Debug, Eq, PartialEq)]
pub(super) enum CardDelivery {
    /// A finalized card already shows the whole answer.
    Shown,
    /// A card is open: finalize it with the answer.
    Open { stream_id: String, chat_id: String },
    /// No usable card: send text.
    Text,
}

#[derive(Default)]
pub(super) struct ChetCards {
    generation: Option<String>,
    turns: HashMap<String, Turn>,
    order: VecDeque<String>,
}

impl ChetCards {
    /// Follow a new Chet. Cards of the previous one are abandoned.
    pub(super) fn follow(&mut self, generation: Option<String>) -> Vec<CardAction> {
        if self.generation == generation {
            return Vec::new();
        }
        self.generation = generation;
        self.order.clear();
        self.turns
            .drain()
            .filter_map(|(turn_id, turn)| abandon(&turn_id, &turn))
            .collect()
    }

    pub(super) fn generation(&self) -> Option<&str> {
        self.generation.as_deref()
    }

    /// Apply one lifecycle event. `resolve` names this bridge's IM input for
    /// an ID, or `None` for any other input.
    pub(super) fn observe(
        &mut self,
        event: &AnalystLifecycleEvent,
        resolve: impl Fn(Uuid) -> Option<ImInput>,
    ) -> Vec<CardAction> {
        match event {
            AnalystLifecycleEvent::Started { receipt, .. }
            | AnalystLifecycleEvent::Associated { receipt, .. } => {
                let Some(id) = im_input_id(&receipt.delegation_id) else {
                    return Vec::new();
                };
                let mut actions = self.track(&receipt.turn_id);
                let turn = self
                    .turns
                    .get_mut(&receipt.turn_id)
                    .expect("tracked turn exists");
                if !turn.inputs.contains(&id) {
                    turn.inputs.push(id);
                }
                if turn.target.is_none() {
                    turn.target = resolve(id);
                }
                actions.extend(self.show(&receipt.turn_id));
                actions
            }
            AnalystLifecycleEvent::Progress { turn_id, text, .. } => {
                let Some(turn) = self.turns.get_mut(turn_id) else {
                    return Vec::new();
                };
                if turn.snapshot.len() + text.len() <= MAX_SNAPSHOT_BYTES {
                    turn.snapshot.push_str(text);
                }
                if turn.target.is_none() {
                    turn.target = turn.inputs.iter().find_map(|id| resolve(*id));
                }
                self.show(turn_id)
            }
            AnalystLifecycleEvent::Completed {
                turn_id,
                status,
                result,
                error,
                ..
            } => {
                let Some(turn) = self.turns.get_mut(turn_id) else {
                    return Vec::new();
                };
                let Some(target) = turn.target.as_ref() else {
                    return Vec::new();
                };
                match turn.card {
                    CardState::Open => {
                        let text = super::chet_route::reply_text(&json!({
                            "kind":"result",
                            "outcome":{"status":status,"text":result,"error":error},
                        }));
                        turn.card = CardState::Finished(false);
                        vec![CardAction::Finish {
                            stream_id: stream_id(turn_id),
                            chat_id: target.chat_id.clone(),
                            text,
                        }]
                    }
                    // A card still being created when the turn ended is not
                    // finalized; the answer goes as text.
                    CardState::None | CardState::Opening => {
                        turn.card = CardState::Failed;
                        Vec::new()
                    }
                    CardState::Finished(_) | CardState::Failed => Vec::new(),
                }
            }
            _ => Vec::new(),
        }
    }

    /// Record whether DingTalk accepted a card the worker opened.
    pub(super) fn opened(&mut self, turn_id: &str, accepted: bool) {
        if let Some(turn) = self.turns.get_mut(turn_id)
            && turn.card == CardState::Opening
        {
            turn.card = if accepted {
                CardState::Open
            } else {
                CardState::Failed
            };
        }
    }

    /// Record a finalized card; `shown_all` when it holds the whole answer.
    pub(super) fn finished(&mut self, turn_id: &str, shown_all: bool) {
        if let Some(turn) = self.turns.get_mut(turn_id) {
            turn.card = CardState::Finished(shown_all);
        }
    }

    /// How the answer to this input reaches its chat. An open card is handed
    /// out once, so it is never finalized twice.
    pub(super) fn delivery(&mut self, input_id: Uuid, chat_id: &str) -> CardDelivery {
        let Some((turn_id, turn)) = self
            .turns
            .iter_mut()
            .find(|(_, turn)| turn.inputs.contains(&input_id))
        else {
            return CardDelivery::Text;
        };
        if turn
            .target
            .as_ref()
            .is_none_or(|target| target.chat_id != chat_id)
        {
            return CardDelivery::Text;
        }
        match turn.card {
            CardState::Finished(true) => CardDelivery::Shown,
            CardState::Open => {
                turn.card = CardState::Finished(false);
                CardDelivery::Open {
                    stream_id: stream_id(turn_id),
                    chat_id: chat_id.to_owned(),
                }
            }
            _ => CardDelivery::Text,
        }
    }

    fn track(&mut self, turn_id: &str) -> Vec<CardAction> {
        if self.turns.contains_key(turn_id) {
            return Vec::new();
        }
        self.turns.insert(
            turn_id.to_owned(),
            Turn {
                inputs: Vec::new(),
                target: None,
                snapshot: String::new(),
                card: CardState::None,
            },
        );
        self.order.push_back(turn_id.to_owned());
        let mut actions = Vec::new();
        while self.order.len() > MAX_TURNS {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            if let Some(turn) = self.turns.remove(&oldest) {
                actions.extend(abandon(&oldest, &turn));
            }
        }
        actions
    }

    fn show(&mut self, turn_id: &str) -> Vec<CardAction> {
        let Some(turn) = self.turns.get_mut(turn_id) else {
            return Vec::new();
        };
        let Some(target) = turn.target.as_ref() else {
            return Vec::new();
        };
        if turn.snapshot.trim().is_empty() {
            return Vec::new();
        }
        match turn.card {
            CardState::None => {
                turn.card = CardState::Opening;
                vec![CardAction::Open {
                    stream_id: stream_id(turn_id),
                    input: target.clone(),
                    snapshot: turn.snapshot.clone(),
                }]
            }
            CardState::Open => vec![CardAction::Update {
                stream_id: stream_id(turn_id),
                chat_id: target.chat_id.clone(),
                snapshot: turn.snapshot.clone(),
            }],
            _ => Vec::new(),
        }
    }
}

fn abandon(turn_id: &str, turn: &Turn) -> Option<CardAction> {
    matches!(turn.card, CardState::Open | CardState::Opening)
        .then(|| turn.target.as_ref())
        .flatten()
        .map(|target| CardAction::Drop {
            stream_id: stream_id(turn_id),
            chat_id: target.chat_id.clone(),
        })
}

pub(super) fn stream_id(turn_id: &str) -> String {
    format!("chet:{turn_id}")
}

pub(super) fn turn_of(stream_id: &str) -> &str {
    stream_id.strip_prefix("chet:").unwrap_or(stream_id)
}

/// Only Chet text inputs can be IM inputs.
fn im_input_id(delegation_id: &str) -> Option<Uuid> {
    Uuid::parse_str(delegation_id.strip_prefix("chet-input:")?).ok()
}

#[cfg(test)]
#[path = "chet_card_tests.rs"]
mod tests;
