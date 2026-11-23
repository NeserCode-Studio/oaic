use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::PathBuf,
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

use serde::Serialize;

use super::redaction::REDACTION_VERSION;

const DEFAULT_RETENTION_DAYS: i64 = 14;

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Trace,
    Debug,
    Info,
    Warn,
    Error,
}

#[derive(Debug, Clone, Serialize)]
pub struct LogRecord {
    pub timestamp: String,
    pub level: LogLevel,
    pub target: String,
    pub message: String,
    pub correlation_id: Option<String>,
    pub provider: Option<String>,
    pub endpoint: Option<String>,
    pub method: Option<String>,
    pub status_code: Option<u16>,
    pub latency_ms: Option<u64>,
    pub retry_count: Option<u32>,
    pub error_code: Option<String>,
    pub error_kind: Option<String>,
    pub redaction_version: u32,
}

impl LogRecord {
    pub fn new(level: LogLevel, target: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            timestamp: current_timestamp(),
            level,
            target: target.into(),
            message: message.into(),
            correlation_id: None,
            provider: None,
            endpoint: None,
            method: None,
            status_code: None,
            latency_ms: None,
            retry_count: None,
            error_code: None,
            error_kind: None,
            redaction_version: REDACTION_VERSION,
        }
    }

    pub fn with_request(
        mut self,
        provider: impl Into<String>,
        endpoint: impl Into<String>,
    ) -> Self {
        self.provider = Some(provider.into());
        self.endpoint = Some(endpoint.into());
        self
    }
}

#[derive(Debug)]
struct LogFile {
    date: String,
    file: File,
}

#[derive(Debug)]
pub struct JsonLogger {
    directory: PathBuf,
    file: Mutex<Option<LogFile>>,
    retention_days: i64,
}

impl JsonLogger {
    pub fn new(directory: impl Into<PathBuf>) -> io::Result<Self> {
        let directory = directory.into();
        fs::create_dir_all(&directory)?;
        let logger = Self {
            directory,
            file: Mutex::new(None),
            retention_days: DEFAULT_RETENTION_DAYS,
        };
        logger.remove_expired_files()?;
        Ok(logger)
    }

    pub fn log(&self, record: &LogRecord) -> io::Result<()> {
        let line = serde_json::to_vec(record).map_err(io::Error::other)?;
        let mut guard = self.file.lock().expect("logger lock poisoned");
        let date = current_date();

        if guard.as_ref().map(|file| file.date != date).unwrap_or(true) {
            let path = self.log_path(&date);
            let file = OpenOptions::new().create(true).append(true).open(&path)?;
            *guard = Some(LogFile { date, file });
        }

        let current = guard.as_mut().expect("log file initialized");
        current.file.write_all(&line)?;
        current.file.write_all(b"\n")?;
        current.file.flush()
    }

    fn log_path(&self, date: &str) -> PathBuf {
        self.directory.join(format!("oaic.log.{}.jsonl", date))
    }

    fn remove_expired_files(&self) -> io::Result<()> {
        let cutoff = epoch_date(-self.retention_days);
        for entry in fs::read_dir(&self.directory)? {
            let entry = entry?;
            if !entry.file_type()?.is_file() {
                continue;
            }
            let file_name = entry.file_name();
            let Some(date) = log_file_date(&file_name.to_string_lossy()) else {
                continue;
            };
            if date.as_str() < cutoff.as_str() {
                let _ = fs::remove_file(entry.path());
            }
        }
        Ok(())
    }
}

pub fn current_timestamp() -> String {
    let seconds = unix_seconds();
    let (year, month, day) = civil_from_days(seconds / 86_400);
    let seconds_of_day = seconds.rem_euclid(86_400);
    let hour = seconds_of_day / 3_600;
    let minute = (seconds_of_day % 3_600) / 60;
    let second = seconds_of_day % 60;
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        year, month, day, hour, minute, second
    )
}

fn current_date() -> String {
    epoch_date(0)
}

fn epoch_date(day_offset: i64) -> String {
    let seconds = unix_seconds() + day_offset * 86_400;
    let (year, month, day) = civil_from_days(seconds.div_euclid(86_400));
    format!("{:04}-{:02}-{:02}", year, month, day)
}

fn unix_seconds() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or_default()
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let day_of_era = z - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = if month_prime < 10 {
        month_prime + 3
    } else {
        month_prime - 9
    };
    let year = if month <= 2 { year + 1 } else { year };
    (year, month as u32, day as u32)
}

fn log_file_date(file_name: &str) -> Option<String> {
    let prefix = "oaic.log.";
    let suffix = ".jsonl";
    let start = file_name.strip_prefix(prefix)?;
    let date = start.strip_suffix(suffix)?;
    if date.len() == 10 && date.as_bytes()[4] == b'-' && date.as_bytes()[7] == b'-' {
        Some(date.to_string())
    } else {
        None
    }
}
