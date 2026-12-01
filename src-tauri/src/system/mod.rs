use std::sync::Arc;

use crate::diagnostics::logging::{LogLevel, LogRecord, RuntimeLogger};

pub mod app_identity;
pub mod app_windows;
pub mod hotkeys;
pub mod paths;
pub mod performance;
pub mod smtc;

pub fn initialize_optional<T, E: std::fmt::Display>(
    logger: &Arc<RuntimeLogger>,
    target: &str,
    message: &str,
    initialize: impl FnOnce() -> Result<T, E>,
) -> Option<T> {
    match initialize() {
        Ok(integration) => Some(integration),
        Err(error) => {
            let _ = logger.record(LogRecord::new(
                LogLevel::Warn,
                target,
                format!("{message}: {error}"),
            ));
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, path::PathBuf};

    use super::*;
    use crate::diagnostics::logging::LogQuery;

    struct TestDirectory(PathBuf);

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn optional_integration_preserves_success_and_logs_failures() {
        let directory = TestDirectory(
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .parent()
                .expect("project root")
                .join(".agent/tmp/system-integration-tests")
                .join(std::process::id().to_string()),
        );
        let _ = fs::remove_dir_all(&directory.0);
        let logger = Arc::new(RuntimeLogger::new(&directory.0).expect("runtime logger"));

        let available =
            initialize_optional(&logger, "system.test", "unavailable", || Ok::<_, &str>(42));
        let unavailable = initialize_optional(&logger, "system.test", "unavailable", || {
            Err::<(), _>("synthetic system failure")
        });

        assert_eq!(available, Some(42));
        assert_eq!(unavailable, None);
        let logs = logger
            .read(LogQuery {
                target: Some("system.test".to_string()),
                ..LogQuery::default()
            })
            .expect("read integration logs");
        assert_eq!(logs.entries.len(), 1);
        assert_eq!(logs.entries[0].level, LogLevel::Warn);
        assert!(logs.entries[0].message.contains("synthetic system failure"));
    }
}
