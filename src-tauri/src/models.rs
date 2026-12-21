use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiResult<T> {
    pub ok: bool,
    pub data: Option<T>,
    pub error: Option<String>,
}

impl<T> ApiResult<T> {
    pub fn ok(data: T) -> Self {
        Self {
            ok: true,
            data: Some(data),
            error: None,
        }
    }

    pub fn err(msg: impl Into<String>) -> Self {
        Self {
            ok: false,
            data: None,
            error: Some(msg.into()),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogEntry {
    pub time: i64,
    pub level: String,
    pub scope: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkHistoryItem {
    pub url: String,
    pub time: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionSettings {
    pub mode: String, // "usb" | "wifi"
    pub wireless_address: String,
    pub serial: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioSettings {
    pub mode: String, // "phone" | "both" | "pc"
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoSettings {
    pub mode: String, // "mirror" | "pc-only" | "off"
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceSettings {
    pub stay_awake: bool,
    pub max_size: u32,
    pub max_fps: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowSettings {
    pub embed: bool,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LinkSettings {
    pub history: Vec<LinkHistoryItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdvancedSettings {
    #[serde(default)]
    pub extra_scrcpy_args: String,
    #[serde(default)]
    pub log_to_file: bool,
}

impl Default for AdvancedSettings {
    fn default() -> Self {
        Self {
            extra_scrcpy_args: String::new(),
            log_to_file: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub version: u32,
    pub connection: ConnectionSettings,
    pub audio: AudioSettings,
    pub video: VideoSettings,
    pub device: DeviceSettings,
    pub window: WindowSettings,
    pub link: LinkSettings,
    pub advanced: AdvancedSettings,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            version: 2,
            connection: ConnectionSettings {
                mode: "usb".to_string(),
                wireless_address: String::new(),
                serial: None,
            },
            audio: AudioSettings {
                mode: "phone".to_string(),
            },
            video: VideoSettings {
                mode: "mirror".to_string(),
            },
            device: DeviceSettings {
                stay_awake: true,
                max_size: 0,
                max_fps: 0,
            },
            window: WindowSettings {
                embed: true,
                width: 1440,
                height: 900,
            },
            link: LinkSettings {
                history: Vec::new(),
            },
            advanced: AdvancedSettings::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceSize {
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ControlCheck {
    pub serial: String,
    pub allowed: bool,
    pub reason: String,
    pub raw: String,
    pub time: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdbDevice {
    pub serial: String,
    pub state: String,
    pub state_label: String,
    pub model: Option<String>,
    pub model_name: Option<String>,
    pub product: Option<String>,
    pub transport_id: Option<String>,
    pub wireless: bool,
    pub brand: Option<String>,
    pub android: Option<String>,
    pub sdk: Option<u32>,
    pub size: Option<DeviceSize>,
    pub wifi_ip: Option<String>,
    pub control: Option<ControlCheck>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DevicesPayload {
    pub devices: Vec<AdbDevice>,
    pub device: Option<AdbDevice>,
    pub adb_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureState {
    pub running: bool,
    pub pid: Option<u32>,
    pub args: Vec<String>,
    pub embed: String, // "idle" | "pending" | "embedded" | "external" | "audio-only"
    pub title: Option<String>,
    pub error: Option<String>,
    pub audio_mode: Option<String>,
    pub video_mode: Option<String>,
    pub aspect: Option<f64>,
}

impl Default for CaptureState {
    fn default() -> Self {
        Self {
            running: false,
            pid: None,
            args: Vec::new(),
            embed: "idle".to_string(),
            title: None,
            error: None,
            audio_mode: None,
            video_mode: None,
            aspect: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaneRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkInfo {
    pub ok: bool,
    pub url: Option<String>,
    pub netease: bool,
    pub message: String,
    pub command: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkCommandInfo {
    pub url: String,
    pub command: String,
    pub args: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenPhoneResult {
    pub command: String,
    pub output: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QrStatus {
    pub active: bool,
    pub phase: String, // "idle" | "waiting" | "pairing" | "connecting" | "connected" | "paired" | "error" | "timeout"
    pub message: String,
    pub data_url: Option<String>,
    pub address: Option<String>,
}

impl Default for QrStatus {
    fn default() -> Self {
        Self {
            active: false,
            phase: "idle".to_string(),
            message: String::new(),
            data_url: None,
            address: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolStatus {
    pub path: String,
    pub exists: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PathsInfo {
    pub scrcpy_dir: String,
    pub exists: bool,
    pub adb: ToolStatus,
    pub scrcpy: ToolStatus,
    pub server: ToolStatus,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmbedInfo {
    pub supported: bool,
    pub platform: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionsInfo {
    pub app: String,
    pub tauri: String,
    pub arch: String,
    pub os: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSnapshot {
    pub settings: Settings,
    pub device: Option<AdbDevice>,
    pub devices: Vec<AdbDevice>,
    pub adb_error: Option<String>,
    pub capture: CaptureState,
    pub embed: EmbedInfo,
    pub paths: PathsInfo,
    pub log_file_path: Option<String>,
    pub versions: VersionsInfo,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TcpipResult {
    pub address: String,
    pub devices: Vec<AdbDevice>,
    pub device: Option<AdbDevice>,
    pub adb_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairResult {
    pub address: String,
    pub output: String,
}
