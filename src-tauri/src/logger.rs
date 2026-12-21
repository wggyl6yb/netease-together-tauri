use std::collections::VecDeque;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

use chrono::Local;
use tauri::{AppHandle, Emitter};

use crate::models::LogEntry;

const MAX_ENTRIES: usize = 400;

pub struct Logger {
    entries: Mutex<VecDeque<LogEntry>>,
    app: Mutex<Option<AppHandle>>,
    file_path: Mutex<Option<PathBuf>>,
    file_enabled: Mutex<bool>,
}

impl Logger {
    pub fn new() -> Self {
        Self {
            entries: Mutex::new(VecDeque::with_capacity(MAX_ENTRIES)),
            app: Mutex::new(None),
            file_path: Mutex::new(None),
            file_enabled: Mutex::new(true),
        }
    }

    pub fn bind_app(&self, app: AppHandle) {
        if let Ok(mut slot) = self.app.lock() {
            *slot = Some(app);
        }
    }

    pub fn configure_file(&self, path: PathBuf, enabled: bool) {
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(mut fp) = self.file_path.lock() {
            *fp = Some(path);
        }
        if let Ok(mut en) = self.file_enabled.lock() {
            *en = enabled;
        }
    }

    pub fn set_file_enabled(&self, enabled: bool) {
        if let Ok(mut en) = self.file_enabled.lock() {
            *en = enabled;
        }
    }

    pub fn file_path(&self) -> Option<PathBuf> {
        self.file_path.lock().ok().and_then(|g| g.clone())
    }

    pub fn export_history_to_file(&self) -> Result<String, String> {
        let Some(path) = self.file_path() else {
            return Err("未配置日志文件路径".to_string());
        };
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("创建日志目录失败：{}", e))?;
        }
        let mut f = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&path)
            .map_err(|e| format!("打开日志文件失败：{}", e))?;
        let history = self.history();
        for entry in history {
            let dt = chrono::DateTime::from_timestamp_millis(entry.time)
                .map(|u| u.with_timezone(&Local).format("%Y-%m-%d %H:%M:%S%.3f").to_string())
                .unwrap_or_default();
            let line = format!(
                "[{}] {:<5} {}: {}\n",
                dt,
                entry.level.to_uppercase(),
                entry.scope,
                entry.message
            );
            let _ = f.write_all(line.as_bytes());
        }
        let _ = f.flush();
        Ok(path.to_string_lossy().to_string())
    }

    fn write_file_line(&self, level: &str, scope: &str, msg: &str) {
        let enabled = self.file_enabled.lock().map(|g| *g).unwrap_or(false);
        if !enabled {
            return;
        }
        let path_opt = self.file_path.lock().ok().and_then(|g| g.clone());
        let Some(path) = path_opt else {
            return;
        };
        if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&path) {
            let dt = Local::now().format("%Y-%m-%d %H:%M:%S%.3f");
            let _ = writeln!(f, "[{}] {:<5} {}: {}", dt, level.to_uppercase(), scope, msg);
        }
    }

    fn push(&self, level: &str, scope: &str, message: impl AsRef<str>) {
        let now_ms = chrono::Utc::now().timestamp_millis();
        let msg = message.as_ref().to_string();
        let entry = LogEntry {
            time: now_ms,
            level: level.to_string(),
            scope: scope.to_string(),
            message: msg.clone(),
        };

        let ts = Local::now().format("%H:%M:%S");
        println!("[{}] {:<5} {}: {}", ts, level.to_uppercase(), scope, msg);
        self.write_file_line(level, scope, &msg);

        if let Ok(mut buf) = self.entries.lock() {
            if buf.len() >= MAX_ENTRIES {
                buf.pop_front();
            }
            buf.push_back(entry.clone());
        }

        if let Ok(slot) = self.app.lock() {
            if let Some(app) = slot.as_ref() {
                let _ = app.emit("log", entry);
            }
        }
    }

    pub fn info(&self, scope: &str, message: impl AsRef<str>) {
        self.push("info", scope, message);
    }

    pub fn warn(&self, scope: &str, message: impl AsRef<str>) {
        self.push("warn", scope, message);
    }

    pub fn error(&self, scope: &str, message: impl AsRef<str>) {
        self.push("error", scope, message);
    }

    pub fn history(&self) -> Vec<LogEntry> {
        self.entries
            .lock()
            .map(|buf| buf.iter().cloned().collect())
            .unwrap_or_default()
    }
}
