use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{
        mpsc::{self, SyncSender},
        Arc, Mutex, RwLock,
    },
    thread::{self, JoinHandle},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

use super::redaction::{redact_text, REDACTION_VERSION};

const DEFAULT_RETENTION_DAYS: i64 = 14;
const MAX_SCAN_RECORDS: usize = 1_000;
const MAX_READ_BYTES: u64 = 2 * 1024 * 1024;
const LOG_QUEUE_CAPACITY: usize = 2_048;

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Trace,
    Debug,
    #[default]
    Info,
    Warn,
    Error,
}

impl LogLevel {
    fn rank(self) -> u8 {
        match self {
            Self::Trace => 0,
            Self::Debug => 1,
            Self::Info => 2,
            Self::Warn => 3,
            Self::Error => 4,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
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

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogSettings {
    pub level: LogLevel,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogQuery {
    pub level: Option<LogLevel>,
    pub target: Option<String>,
    pub query: Option<String>,
    pub limit: Option<usize>,
}

impl LogQuery {
    pub fn validated(mut self) -> Self {
        self.limit = Some(self.limit.unwrap_or(100).clamp(1, 200));
        self.target = self.target.take().filter(|value| value.len() <= 128);
        self.query = self.query.take().filter(|value| value.len() <= 256);
        self
    }

    fn matches(&self, record: &LogRecord) -> bool {
        if self.level.is_some_and(|level| record.level != level) {
            return false;
        }
        if self.target.as_ref().is_some_and(|target| {
            !record
                .target
                .to_ascii_lowercase()
                .contains(&target.to_ascii_lowercase())
        }) {
            return false;
        }
        if self.query.as_ref().is_some_and(|query| {
            let query = query.to_ascii_lowercase();
            ![
                Some(&record.message),
                record.correlation_id.as_ref(),
                record.error_code.as_ref(),
            ]
            .into_iter()
            .flatten()
            .any(|value| value.to_ascii_lowercase().contains(&query))
        }) {
            return false;
        }
        true
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogEntry {
    pub timestamp: String,
    pub level: LogLevel,
    pub target: String,
    pub message: String,
    pub correlation_id: Option<String>,
    pub provider: Option<String>,
    pub endpoint: Option<String>,
    pub status_code: Option<u16>,
    pub error_code: Option<String>,
}

impl From<LogRecord> for LogEntry {
    fn from(record: LogRecord) -> Self {
        Self {
            timestamp: record.timestamp,
            level: record.level,
            target: record.target,
            message: redact_text(&record.message),
            correlation_id: record.correlation_id,
            provider: record.provider,
            endpoint: record.endpoint,
            status_code: record.status_code,
            error_code: record.error_code,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogPage {
    pub entries: Vec<LogEntry>,
    pub scanned: usize,
    pub truncated: bool,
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

    pub fn read(&self, query: LogQuery) -> io::Result<LogPage> {
        let query = query.validated();
        let limit = query.limit.unwrap_or(100);
        let mut paths = self.log_paths()?;
        paths.sort_by(|left, right| right.cmp(left));

        let mut entries = Vec::new();
        let mut scanned = 0;
        let mut truncated = false;
        'files: for path in paths {
            for line in read_tail_lines(&path)?.into_iter().rev() {
                if scanned >= MAX_SCAN_RECORDS {
                    truncated = true;
                    break 'files;
                }
                scanned += 1;
                let Ok(record) = serde_json::from_str::<LogRecord>(&line) else {
                    continue;
                };
                if query.matches(&record) {
                    entries.push(LogEntry::from(record));
                    if entries.len() == limit {
                        break 'files;
                    }
                }
            }
        }

        Ok(LogPage {
            entries,
            scanned,
            truncated,
        })
    }

    fn log_paths(&self) -> io::Result<Vec<PathBuf>> {
        let mut paths = Vec::new();
        for entry in fs::read_dir(&self.directory)? {
            let entry = entry?;
            if entry.file_type()?.is_file()
                && log_file_date(&entry.file_name().to_string_lossy()).is_some()
            {
                paths.push(entry.path());
            }
        }
        Ok(paths)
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

fn read_tail_lines(path: &Path) -> io::Result<Vec<String>> {
    let mut file = File::open(path)?;
    let length = file.metadata()?.len();
    let start = length.saturating_sub(MAX_READ_BYTES);
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::new();
    file.take(MAX_READ_BYTES).read_to_end(&mut bytes)?;
    let content = String::from_utf8_lossy(&bytes);
    Ok(content
        .lines()
        .skip(usize::from(start > 0))
        .map(str::to_string)
        .collect())
}

#[derive(Debug)]
pub struct RuntimeLogger {
    logger: Arc<JsonLogger>,
    sender: Option<SyncSender<LogCommand>>,
    worker: Option<JoinHandle<()>>,
    settings_path: PathBuf,
    settings: RwLock<LogSettings>,
}

#[derive(Debug)]
enum LogCommand {
    Write(Box<LogRecord>),
    Flush(SyncSender<()>),
}

impl RuntimeLogger {
    pub fn new(directory: impl Into<PathBuf>) -> io::Result<Self> {
        let directory = directory.into();
        let logger = Arc::new(JsonLogger::new(&directory)?);
        let settings_path = directory.join("log-settings.json");
        let settings = fs::read(&settings_path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<LogSettings>(&bytes).ok())
            .unwrap_or_default();
        let (sender, receiver) = mpsc::sync_channel::<LogCommand>(LOG_QUEUE_CAPACITY);
        let worker_logger = Arc::clone(&logger);
        let worker = thread::Builder::new()
            .name("oaic-log-writer".to_string())
            .spawn(move || {
                while let Ok(command) = receiver.recv() {
                    match command {
                        LogCommand::Write(record) => {
                            let _ = worker_logger.log(&record);
                        }
                        LogCommand::Flush(completed) => {
                            let _ = completed.send(());
                        }
                    }
                }
            })?;
        Ok(Self {
            logger,
            sender: Some(sender),
            worker: Some(worker),
            settings_path,
            settings: RwLock::new(settings),
        })
    }

    pub fn settings(&self) -> LogSettings {
        *self
            .settings
            .read()
            .unwrap_or_else(|error| error.into_inner())
    }

    pub fn set_level(&self, level: LogLevel) -> io::Result<LogSettings> {
        let settings = LogSettings { level };
        let bytes = serde_json::to_vec(&settings).map_err(io::Error::other)?;
        fs::write(&self.settings_path, bytes)?;
        *self
            .settings
            .write()
            .unwrap_or_else(|error| error.into_inner()) = settings;
        let _ = self.info("settings", "runtime log level changed");
        Ok(settings)
    }

    pub fn info(&self, target: &str, message: &str) -> io::Result<()> {
        self.record(LogRecord::new(LogLevel::Info, target, message))
    }

    pub fn read(&self, query: LogQuery) -> io::Result<LogPage> {
        let (completed, wait) = mpsc::sync_channel(1);
        self.sender
            .as_ref()
            .expect("logger is available until drop")
            .send(LogCommand::Flush(completed))
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "log worker stopped"))?;
        wait.recv()
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "log worker stopped"))?;
        self.logger.read(query)
    }

    pub fn record(&self, mut record: LogRecord) -> io::Result<()> {
        if record.level.rank() < self.settings().level.rank() {
            return Ok(());
        }
        record.message = redact_text(&record.message);
        self.sender
            .as_ref()
            .expect("logger is available until drop")
            .try_send(LogCommand::Write(Box::new(record)))
            .map_err(|error| match error {
                mpsc::TrySendError::Full(_) => {
                    io::Error::new(io::ErrorKind::WouldBlock, "runtime log queue is full")
                }
                mpsc::TrySendError::Disconnected(_) => {
                    io::Error::new(io::ErrorKind::BrokenPipe, "log worker stopped")
                }
            })
    }
}

impl Drop for RuntimeLogger {
    fn drop(&mut self) {
        self.sender.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queued_records_are_flushed_and_redacted_before_reading() {
        let directory = project_root()
            .join(".agent/tmp")
            .join(format!("runtime-log-test-{}", std::process::id()));
        let logger = RuntimeLogger::new(&directory).expect("create runtime logger");
        for index in 0..100 {
            logger
                .record(LogRecord::new(
                    LogLevel::Info,
                    "test",
                    format!("record {index} Cookie: synthetic-secret"),
                ))
                .expect("queue log record");
        }
        let page = logger
            .read(LogQuery {
                level: None,
                target: Some("test".to_string()),
                query: None,
                limit: Some(100),
            })
            .expect("flush and read records");
        assert_eq!(page.entries.len(), 100);
        assert!(page
            .entries
            .iter()
            .all(|entry| !entry.message.contains("synthetic-secret")));
        drop(logger);
        fs::remove_file(directory.join(format!("oaic.log.{}.jsonl", current_date())))
            .expect("remove synthetic log");
        fs::remove_dir(&directory).expect("remove synthetic log directory");
    }

    fn project_root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("project root")
            .to_path_buf()
    }
}
