//! Logging and diagnostic reporting.

use chrono::Local;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use tracing_subscriber::filter::LevelFilter;
use tracing_subscriber::fmt::writer::MakeWriterExt;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::EnvFilter;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoggingConfig {
    #[serde(default = "default_level")]
    pub level: String,
    #[serde(default = "default_retention")]
    pub retention_days: u32,
    #[serde(default = "default_size_mb")]
    pub max_size_mb: u64,
    #[serde(default)]
    pub stderr: bool,
}

fn default_level() -> String {
    "info".into()
}
fn default_retention() -> u32 {
    14
}
fn default_size_mb() -> u64 {
    50
}

impl Default for LoggingConfig {
    fn default() -> Self {
        Self {
            level: default_level(),
            retention_days: default_retention(),
            max_size_mb: default_size_mb(),
            stderr: false,
        }
    }
}

/// Initialize tracing with a daily rolling JSON log file under `log_dir`.
///
/// Returns the log directory guard so callers can report its location.
pub fn init(log_dir: &Path, cfg: &LoggingConfig) -> anyhow::Result<PathBuf> {
    fs::create_dir_all(log_dir)?;
    cleanup_old_logs(log_dir, cfg.retention_days);

    let level = match cfg.level.as_str() {
        "trace" => LevelFilter::TRACE,
        "debug" => LevelFilter::DEBUG,
        "warn" => LevelFilter::WARN,
        "error" => LevelFilter::ERROR,
        _ => LevelFilter::INFO,
    };
    let filter = EnvFilter::builder()
        .with_default_directive(level.into())
        .from_env_lossy();

    let appender = tracing_appender::rolling::daily(log_dir, "agent.log");
    let (file_writer, guard) = tracing_appender::non_blocking(appender);
    // Leak the guard intentionally: the agent runs for the lifetime of the process.
    Box::leak(Box::new(guard));

    let file_layer = tracing_subscriber::fmt::layer()
        .json()
        .with_ansi(false)
        .with_writer(file_writer);

    let stderr_layer = tracing_subscriber::fmt::layer()
        .with_ansi(false)
        .with_writer(std::io::stderr.with_max_level(tracing::Level::WARN));

    let registry = tracing_subscriber::registry().with(filter).with(file_layer);
    if cfg.stderr {
        registry.with(stderr_layer).try_init().ok();
    } else {
        registry.try_init().ok();
    }
    Ok(log_dir.to_path_buf())
}

fn cleanup_old_logs(log_dir: &Path, retention_days: u32) {
    if retention_days == 0 {
        return;
    }
    let cutoff = Local::now() - chrono::Duration::days(retention_days as i64);
    if let Ok(entries) = fs::read_dir(log_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            // Files are named agent.log.YYYY-MM-DD
            let Some(date_part) = name.rsplit('.').next() else {
                continue;
            };
            if let Ok(date) = chrono::NaiveDate::parse_from_str(date_part, "%Y-%m-%d") {
                if date.and_hms_opt(0, 0, 0).map(|d| d.and_local_timezone(Local)).map(|d| d.single()).flatten()
                    .map(|d| d < cutoff)
                    .unwrap_or(false)
                {
                    let _ = fs::remove_file(path);
                }
            }
        }
    }
}

/// Tail the current log files, newest lines last.
pub fn tail_logs(log_dir: &Path, max_bytes: usize) -> Vec<String> {
    let mut files: Vec<(PathBuf, std::time::SystemTime)> = Vec::new();
    if let Ok(entries) = fs::read_dir(log_dir) {
        for entry in entries.flatten() {
            if entry.metadata().map(|m| m.is_file()).unwrap_or(false) {
                files.push((entry.path(), entry.metadata().unwrap().modified().unwrap_or(std::time::UNIX_EPOCH)));
            }
        }
    }
    files.sort_by_key(|(_, t)| *t);
    let mut collected: Vec<String> = Vec::new();
    let mut budget = max_bytes;
    for (path, _) in files.iter().rev() {
        if budget == 0 {
            break;
        }
        if let Ok(mut f) = fs::File::open(path) {
            let len = f.metadata().map(|m| m.len()).unwrap_or(0);
            let start = len.saturating_sub(budget as u64);
            if f.seek(SeekFrom::Start(start)).is_ok() {
                let mut buf = String::new();
                let _ = f.read_to_string(&mut buf);
                // Drop a possibly half line at the start.
                let body = buf.split_once('\n').map(|(_, b)| b).unwrap_or(&buf);
                budget = budget.saturating_sub(body.len());
                let mut lines: Vec<String> = body.lines().map(|s| s.to_string()).collect();
                lines.append(&mut collected);
                collected = lines;
            }
        }
    }
    collected
}

/// Filesystem / process facts included in a support report.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuntimeFacts {
    pub pid: u32,
    pub version: String,
    pub os: String,
    pub arch: String,
    pub port: u16,
    pub data_dir: String,
    pub log_dir: String,
    pub web_root: Option<String>,
    pub started_at: chrono::DateTime<Local>,
    pub session_count: usize,
    pub provider_count: usize,
    pub local_only: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SupportReport {
    pub generated_at: chrono::DateTime<Local>,
    #[serde(flatten)]
    pub facts: RuntimeFacts,
    pub notes: Vec<String>,
}

pub fn build_report(facts: RuntimeFacts, notes: Vec<String>) -> SupportReport {
    SupportReport {
        generated_at: Local::now(),
        facts,
        notes,
    }
}

/// Keep the last `max_bytes` of a growing file (used for apply-trace).
pub struct TraceLog {
    path: PathBuf,
    max_bytes: u64,
    lock: Mutex<()>,
}

impl TraceLog {
    pub fn new(path: impl Into<PathBuf>, max_bytes: u64) -> Self {
        Self {
            path: path.into(),
            max_bytes,
            lock: Mutex::new(()),
        }
    }

    pub fn append(&self, line: &str) {
        let _guard = self.lock.lock();
        if let Some(parent) = self.path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let _ = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .and_then(|mut f| {
                use std::io::Write;
                writeln!(f, "{line}")
            });
        if let Ok(meta) = fs::metadata(&self.path) {
            if meta.len() > self.max_bytes {
                if let Ok(content) = fs::read(&self.path) {
                    let keep_from = content.len().saturating_sub(self.max_bytes as usize / 2);
                    let mut start = keep_from;
                    while start < content.len() && content[start] != b'\n' {
                        start += 1;
                    }
                    let _ = fs::write(&self.path, &content[start..]);
                }
            }
        }
    }
}