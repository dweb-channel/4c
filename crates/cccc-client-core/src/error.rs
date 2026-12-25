use crate::credentials::SecureStoreError;

/// What a caller has to tell apart. `detail` is for logs, not for display.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[cfg_attr(feature = "mobile", derive(uniffi::Error))]
pub enum ClientError {
    #[error("invalid input: {detail}")]
    InvalidInput { detail: String },
    #[error("this device is not paired with that Host")]
    NotPaired,
    /// The Host no longer accepts this device. Its local data has been removed.
    #[error("the Host revoked this device")]
    Revoked,
    /// The Host could not be reached.
    #[error("the Host is unavailable: {detail}")]
    Unavailable { detail: String },
    /// The Host answered but cannot do this right now. Try again later.
    #[error("the Host is busy ({code}): {detail}")]
    Busy { code: String, detail: String },
    /// The Host answered and refused. Repeating the request will not help.
    #[error("the Host refused the request ({code}): {detail}")]
    Rejected {
        status: u16,
        code: String,
        detail: String,
    },
    /// The same key or approval already carries a different decision.
    #[error("conflicts with an earlier action: {detail}")]
    Conflict { detail: String },
    #[error("a different Host answered at this address")]
    HostMismatch,
    /// The device key could not be read, for example while the phone is locked.
    #[error("secure storage failed: {detail}")]
    SecureStorage { detail: String },
    #[error("local storage failed: {detail}")]
    Storage { detail: String },
}

impl ClientError {
    pub(crate) fn invalid(detail: impl Into<String>) -> Self {
        Self::InvalidInput {
            detail: detail.into(),
        }
    }

    pub(crate) fn unavailable(detail: impl Into<String>) -> Self {
        Self::Unavailable {
            detail: detail.into(),
        }
    }

    pub(crate) fn conflict(detail: impl Into<String>) -> Self {
        Self::Conflict {
            detail: detail.into(),
        }
    }
}

impl From<rusqlite::Error> for ClientError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Storage {
            detail: error.to_string(),
        }
    }
}

impl From<serde_json::Error> for ClientError {
    fn from(error: serde_json::Error) -> Self {
        Self::Storage {
            detail: error.to_string(),
        }
    }
}

impl From<SecureStoreError> for ClientError {
    fn from(error: SecureStoreError) -> Self {
        let SecureStoreError::Failed { detail } = error;
        Self::SecureStorage { detail }
    }
}
