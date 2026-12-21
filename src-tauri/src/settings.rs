use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

use serde_json::Value;

use crate::logger::Logger;
use crate::models::{LinkHistoryItem, Settings};

pub struct SettingsStore {
    file_path: PathBuf,
    data: Mutex<Settings>,
}

impl SettingsStore {
    pub fn new(file_path: PathBuf) -> Self {
        Self {
            file_path,
            data: Mutex::new(Settings::default()),
        }
    }

    pub fn load(&self, logger: &Logger) -> Settings {
        match fs::read_to_string(&self.file_path) {
            Ok(raw) => match serde_json::from_str::<Value>(&raw) {
                Ok(val) => {
                    let s = merge_and_sanitize(&Settings::default(), &val);
                    if let Ok(mut guard) = self.data.lock() {
                        *guard = s.clone();
                    }
                    logger.info("settings", "已读取设置");
                    s
                }
                Err(e) => {
                    logger.warn("settings", format!("解析设置失败，使用默认值：{}", e));
                    Settings::default()
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Settings::default(),
            Err(e) => {
                logger.warn("settings", format!("读取设置失败，使用默认值：{}", e));
                Settings::default()
            }
        }
    }

    pub fn get(&self) -> Settings {
        self.data
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn patch(&self, patch: &Value, logger: &Logger) -> Settings {
        let next = {
            let mut guard = self.data.lock().unwrap();
            let merged = merge_and_sanitize(&guard, patch);
            *guard = merged.clone();
            merged
        };
        self.save(&next, logger);
        next
    }

    pub fn add_history(&self, url: &str, logger: &Logger) -> Settings {
        let next = {
            let mut guard = self.data.lock().unwrap();
            let mut history: Vec<LinkHistoryItem> = guard
                .link
                .history
                .iter()
                .filter(|item| item.url != url)
                .cloned()
                .collect();
            history.insert(
                0,
                LinkHistoryItem {
                    url: url.chars().take(2048).collect(),
                    time: chrono::Utc::now().timestamp_millis(),
                },
            );
            history.truncate(12);
            guard.link.history = history;
            guard.clone()
        };
        self.save(&next, logger);
        next
    }

    pub fn save(&self, settings: &Settings, logger: &Logger) {
        if let Some(parent) = self.file_path.parent() {
            if let Err(e) = fs::create_dir_all(parent) {
                logger.warn("settings", format!("创建配置目录失败：{}", e));
                return;
            }
        }
        let tmp = self.file_path.with_extension("json.tmp");
        match serde_json::to_string_pretty(settings) {
            Ok(json) => {
                if let Err(e) = fs::write(&tmp, json) {
                    logger.warn("settings", format!("写入临时设置文件失败：{}", e));
                    return;
                }
                if let Err(e) = fs::rename(&tmp, &self.file_path) {
                    // Windows 下目标文件存在时 rename 可能失败，回退为覆盖写入
                    let _ = fs::remove_file(&self.file_path);
                    if let Err(e2) = fs::rename(&tmp, &self.file_path) {
                        logger.warn("settings", format!("保存设置失败：{} / {}", e, e2));
                    }
                }
            }
            Err(e) => logger.warn("settings", format!("序列化设置失败：{}", e)),
        }
    }
}

fn deep_merge(base: &mut Value, patch: &Value) {
    match (base, patch) {
        (Value::Object(base_map), Value::Object(patch_map)) => {
            for (k, v) in patch_map {
                if v.is_null() {
                    if k == "serial" {
                        base_map.insert(k.clone(), Value::Null);
                    }
                    continue;
                }
                if let Some(existing) = base_map.get_mut(k) {
                    if existing.is_object() && v.is_object() {
                        deep_merge(existing, v);
                    } else {
                        *existing = v.clone();
                    }
                } else {
                    base_map.insert(k.clone(), v.clone());
                }
            }
        }
        (b, p) => {
            *b = p.clone();
        }
    }
}

fn merge_and_sanitize(base: &Settings, patch: &Value) -> Settings {
    let mut val = serde_json::to_value(base).unwrap_or(Value::Object(Default::default()));
    deep_merge(&mut val, patch);
    let mut s: Settings = serde_json::from_value(val).unwrap_or_else(|_| base.clone());

    if !matches!(s.connection.mode.as_str(), "usb" | "wifi") {
        s.connection.mode = "usb".to_string();
    }
    if !matches!(s.audio.mode.as_str(), "phone" | "both" | "pc") {
        s.audio.mode = "phone".to_string();
    }
    if !matches!(s.video.mode.as_str(), "mirror" | "pc-only" | "off") {
        s.video.mode = "mirror".to_string();
    }

    s.connection.wireless_address = s.connection.wireless_address.chars().take(64).collect();
    s.connection.serial = s
        .connection
        .serial
        .filter(|x| !x.is_empty())
        .map(|x| x.chars().take(128).collect());
    s.device.max_size = s.device.max_size.min(4096);
    s.device.max_fps = s.device.max_fps.min(240);
    s.window.width = s.window.width.clamp(1024, 5120);
    s.window.height = s.window.height.clamp(640, 2880);
    s.advanced.extra_scrcpy_args = s.advanced.extra_scrcpy_args.chars().take(500).collect();
    s.link.history.truncate(12);
    s.version = 2;
    s
}
