//! Pure-Rust client logic for the 4C mobile approval shell.
//!
//! No GUI, network, or platform dependencies: pairing-payload parsing,
//! endpoint validation, the persisted pairing record, the Waiting queue
//! model, and request construction
//! for the daemon's existing HTTP API. Transport is injected by the shell
//! so every rule here is unit-testable on any host.

pub mod branding;
pub mod pairing;
pub mod requests;
pub mod stored;
pub mod waiting;

pub use branding::{
    Branding, MAX_LOGO_BYTES, branding_request, logo_data_url, logo_media_type, logo_request,
    parse_branding,
};
pub use pairing::{Endpoint, Pairing, PairingError};
pub use requests::{AnswerError, AnswerRequest, HttpRequest, pending_request, summary_request};
pub use stored::{STORED_PAIRING_FORMAT, StoredPairingError, decode_pairing, encode_pairing};
pub use waiting::{
    GroupWaiting, Question, QuestionOption, WaitingItem, parse_pending, parse_summary,
};
