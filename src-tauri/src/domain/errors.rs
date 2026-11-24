use std::{fmt, io};

use serde::{Deserialize, Serialize};

use super::ids::MusicSource;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppErrorKind {
    InvalidInput,
    Unauthorized,
    SessionExpired,
    Forbidden,
    NotFound,
    Timeout,
    RateLimited,
    Unavailable,
    Protocol,
    Storage,
    Playback,
    Cancelled,
    Internal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppError {
    pub code: String,
    pub kind: AppErrorKind,
    pub message: String,
    pub retryable: bool,
    pub provider: Option<MusicSource>,
}

impl AppError {
    pub fn new(kind: AppErrorKind, code: impl Into<String>, message: impl Into<String>) -> Self {
        let retryable = matches!(
            kind,
            AppErrorKind::Timeout | AppErrorKind::RateLimited | AppErrorKind::Unavailable
        );
        Self {
            code: code.into(),
            kind,
            message: message.into(),
            retryable,
            provider: None,
        }
    }

    pub fn invalid_input(message: impl Into<String>) -> Self {
        Self::new(AppErrorKind::InvalidInput, "invalid_input", message)
    }

    pub fn forbidden(message: impl Into<String>) -> Self {
        Self::new(AppErrorKind::Forbidden, "forbidden", message)
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(AppErrorKind::Internal, "internal_error", message)
    }

    pub fn storage(message: impl Into<String>) -> Self {
        Self::new(AppErrorKind::Storage, "storage_error", message)
    }

    pub fn with_provider(mut self, provider: MusicSource) -> Self {
        self.provider = Some(provider);
        self
    }
}

impl fmt::Display for AppError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for AppError {}

impl From<io::Error> for AppError {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::TimedOut => Self::new(
                AppErrorKind::Timeout,
                "storage_timeout",
                "storage operation timed out",
            ),
            _ => Self::storage("storage operation failed"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_a_stable_frontend_error_contract() {
        let error = AppError::new(
            AppErrorKind::Timeout,
            "provider_timeout",
            "request timed out",
        )
        .with_provider(MusicSource::Qq);
        let value = serde_json::to_value(&error).expect("serialize error");
        assert_eq!(value["code"], "provider_timeout");
        assert_eq!(value["kind"], "timeout");
        assert_eq!(value["retryable"], true);
        assert_eq!(value["provider"], "qq");
        assert!(value.get("retryable").is_some());
    }

    #[test]
    fn io_conversion_does_not_expose_paths_or_os_details() {
        let error = AppError::from(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "C:\\private\\account.db is locked",
        ));
        assert_eq!(error.kind, AppErrorKind::Storage);
        assert!(!error.retryable);
        assert!(!error.message.contains("private"));
    }
}
