//! Pure-Rust client logic for the 4C mobile approval shell.
//!
//! No GUI, network, or platform dependencies: pairing-payload parsing,
//! endpoint validation, the Waiting queue model, and request construction
//! for the daemon's existing HTTP API. Transport is injected by the shell
//! so every rule here is unit-testable on any host.

pub mod pairing;
pub mod requests;
pub mod waiting;

pub use pairing::{Endpoint, Pairing, PairingError};
pub use requests::{AnswerError, AnswerRequest, HttpRequest, pending_request, summary_request};
pub use waiting::{
    GroupWaiting, Question, QuestionOption, WaitingItem, parse_pending, parse_summary,
};
