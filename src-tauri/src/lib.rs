mod adb;
mod adb_qr;
mod embedder;
mod logger;
mod models;
mod netease_link;
mod paths;
mod scrcpy;
mod settings;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::Value;
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow, WindowEvent};

use crate::adb_qr::QrPairManager;
use crate::embedder::{ScreenRect, Win32Embedder};
use crate::logger::Logger;
use crate::models::{
    AdbDevice, ApiResult, AppSnapshot, CaptureState, ControlCheck, DevicesPayload, EmbedInfo,
    LinkCommandInfo, LinkInfo, LogEntry, OpenPhoneResult, PairResult, PaneRect, QrStatus,
    Settings, TcpipResult, VersionsInfo,
};
use crate::scrcpy::{CaptureOptions, ScrcpyManager};
use crate::settings::SettingsStore;

struct RuntimeState {
    devices: Vec<AdbDevice>,
    device: Option<AdbDevice>,
    adb_error: Option<String>,
    capture: CaptureState,
    pane: Option<(PaneRect, f64)>,
    control_check: Option<ControlCheck>,
    last_device_sig: String,
    capture_seq: u64,
}

impl Default for RuntimeState {
    fn default() -> Self {
        Self {
            devices: Vec::new(),
            device: None,
            adb_error: None,
            capture: CaptureState::default(),
            pane: None,
            control_check: None,
            last_device_sig: String::new(),
            capture_seq: 0,
        }
    }
}

pub struct AppState {
    logger: Arc<Logger>,
    settings: Arc<SettingsStore>,
    scrcpy: Arc<ScrcpyManager>,
    embedder: Arc<Win32Embedder>,
    qr_pair: Arc<QrPairManager>,
    rt: Arc<Mutex<RuntimeState>>,
}

fn to_screen_rect(window: &WebviewWindow, pane: &PaneRect, css_scale: f64) -> ScreenRect {
    let win_scale = window.scale_factor().unwrap_or(css_scale.max(1.0));
    let scale = if win_scale > 0.0 {
        win_scale
    } else {
        css_scale.max(1.0)
    };
    let origin = window
        .inner_position()
        .map(|p| (p.x, p.y))
        .unwrap_or((0, 0));

    ScreenRect {
        x: origin.0 + (pane.x * scale).round() as i32,
        y: origin.1 + (pane.y * scale).round() as i32,
        width: (pane.width * scale).round().max(1.0) as i32,
        height: (pane.height * scale).round().max(1.0) as i32,
    }
}

#[cfg(target_os = "windows")]
fn get_window_hwnd(window: &WebviewWindow) -> Result<isize, String> {
    window
        .hwnd()
        .map(|h| h.0 as isize)
        .map_err(|e| format!("获取主窗口句柄失败：{}", e))
}

#[cfg(not(target_os = "windows"))]
fn get_window_hwnd(_window: &WebviewWindow) -> Result<isize, String> {
    Err("当前平台不支持 Win32 窗口句柄".to_string())
}

fn sync_embed_bounds(app: &AppHandle, state: &AppState) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    if !state.embedder.is_attached() {
        return;
    }
    if window.is_minimized().unwrap_or(false) || !window.is_visible().unwrap_or(true) {
        return;
    }
    let pane_opt = state.rt.lock().unwrap().pane.clone();
    if let Some((pane, scale)) = pane_opt {
        state.embedder.set_bounds(to_screen_rect(&window, &pane, scale));
    }
}

async fn refresh_devices_inner(app: &AppHandle, state: &AppState) -> DevicesPayload {
    match adb::devices().await {
        Ok(list) => {
            let preferred = state.settings.get().connection.serial;
            let picked = adb::pick_device(&list, preferred.as_deref()).cloned();

            let (need_load, prev_control) = {
                let rt = state.rt.lock().unwrap();
                let need = match (&rt.device, &picked) {
                    (None, Some(_)) => true,
                    (Some(cur), Some(next)) => cur.serial != next.serial || cur.state != next.state,
                    _ => false,
                };
                (need, rt.control_check.clone())
            };

            let updated_device = if let Some(p) = picked {
                if need_load {
                    let mut details = adb::load_device_details(&p).await;
                    if let Some(ctrl) = prev_control {
                        if ctrl.serial == details.serial {
                            details.control = Some(ctrl);
                        }
                    }
                    if preferred.is_none() {
                        let patch = serde_json::json!({ "connection": { "serial": details.serial } });
                        state.settings.patch(&patch, &state.logger);
                    }
                    Some(details)
                } else {
                    let mut rt = state.rt.lock().unwrap();
                    if let Some(mut cur) = rt.device.take() {
                        cur.state = p.state;
                        cur.state_label = p.state_label;
                        Some(cur)
                    } else {
                        Some(p)
                    }
                }
            } else {
                None
            };

            let payload = DevicesPayload {
                devices: list.clone(),
                device: updated_device.clone(),
                adb_error: None,
            };

            let sig = serde_json::to_string(&payload).unwrap_or_default();
            let changed = {
                let mut rt = state.rt.lock().unwrap();
                rt.devices = list;
                rt.device = updated_device;
                rt.adb_error = None;
                if sig != rt.last_device_sig {
                    rt.last_device_sig = sig;
                    true
                } else {
                    false
                }
            };
            if changed {
                let _ = app.emit("device:status", payload.clone());
            }
            payload
        }
        Err(err) => {
            let (payload, changed) = {
                let mut rt = state.rt.lock().unwrap();
                rt.adb_error = Some(err.clone());
                let payload = DevicesPayload {
                    devices: rt.devices.clone(),
                    device: rt.device.clone(),
                    adb_error: Some(err.clone()),
                };
                let sig = format!("ERR:{}", err);
                let changed = sig != rt.last_device_sig;
                if changed {
                    rt.last_device_sig = sig;
                }
                (payload, changed)
            };
            if changed {
                state.logger.warn("adb", format!("刷新设备失败：{}", err));
                let _ = app.emit("device:status", payload.clone());
            }
            payload
        }
    }
}

fn emit_capture_status(app: &AppHandle, state: &AppState) {
    let cap = state.rt.lock().unwrap().capture.clone();
    let _ = app.emit("capture:status", cap);
}

async fn start_capture_inner(app: AppHandle, state: &AppState, attempt: u8) -> Result<CaptureState, String> {
    if state.scrcpy.is_running() {
        return Ok(state.rt.lock().unwrap().capture.clone());
    }

    let settings = state.settings.get();
    let device = state
        .rt
        .lock()
        .unwrap()
        .device
        .clone()
        .ok_or_else(|| "没有处于「已连接」状态的设备，请先连接手机".to_string())?;
    if device.state != "device" {
        return Err("没有处于「已连接」状态的设备，请先连接手机".to_string());
    }
    if settings.video.mode == "off" && settings.audio.mode == "phone" {
        return Err(
            "视频已关闭、音频又只走手机时，scrcpy 没有任何可采集的流；请把音频改成「手机+PC」或「仅 PC」"
                .to_string(),
        );
    }

    let window = app
        .get_webview_window("main")
        .ok_or_else(|| "主窗口不存在".to_string())?;

    let pane_opt = state.rt.lock().unwrap().pane.clone();
    let (pane, scale) = pane_opt.unwrap_or_else(|| {
        let sz = window.inner_size().unwrap_or(tauri::PhysicalSize::new(1440, 900));
        let sf = window.scale_factor().unwrap_or(1.0);
        let lw = sz.width as f64 / sf;
        let lh = sz.height as f64 / sf;
        (
            PaneRect {
                x: 416.0,
                y: 68.0,
                width: (lw - 432.0).max(360.0),
                height: (lh - 128.0).max(280.0),
            },
            sf,
        )
    });

    let embed_requested =
        settings.window.embed && state.embedder.supported() && settings.video.mode != "off";
    let initial_rect = if embed_requested {
        Some(to_screen_rect(&window, &pane, scale))
    } else {
        None
    };

    let seq = {
        let mut rt = state.rt.lock().unwrap();
        rt.capture_seq += 1;
        rt.capture_seq
    };

    let title = format!("NTT-{}", chrono::Utc::now().timestamp_millis());
    let extra_args: Vec<String> = settings
        .advanced
        .extra_scrcpy_args
        .split_whitespace()
        .map(|s| s.to_string())
        .collect();

    let opts = CaptureOptions {
        serial: device.serial.clone(),
        audio_mode: settings.audio.mode.clone(),
        video_mode: settings.video.mode.clone(),
        stay_awake: settings.device.stay_awake,
        max_size: settings.device.max_size,
        max_fps: settings.device.max_fps,
        window_title: Some(title.clone()),
        borderless: embed_requested,
        initial_rect,
        extra_args,
    };

    let app_exit = app.clone();
    let rt_exit = Arc::clone(&state.rt);
    let embedder_exit = Arc::clone(&state.embedder);
    let logger_exit = Arc::clone(&state.logger);

    let (started, video_ready, video_notify, exited) =
        state
            .scrcpy
            .start(&opts, Arc::clone(&state.logger), move |_pid, code| {
                let mut rt = rt_exit.lock().unwrap();
                if rt.capture_seq != seq {
                    return;
                }
                let was_running = rt.capture.running;
                let err_msg = if was_running && code.unwrap_or(0) != 0 {
                    Some(format!(
                        "scrcpy 已退出（退出码 {}），详情看日志",
                        code.unwrap_or(-1)
                    ))
                } else {
                    rt.capture.error.clone()
                };
                rt.capture = CaptureState {
                    error: err_msg,
                    ..CaptureState::default()
                };
                let cap_emit = rt.capture.clone();
                drop(rt);

                embedder_exit.detach(&logger_exit);
                let _ = app_exit.emit("capture:status", cap_emit);
            })?;

    let initial_cap = CaptureState {
        running: true,
        pid: Some(started.pid),
        args: started.args,
        embed: if settings.video.mode == "off" {
            "audio-only".to_string()
        } else if embed_requested {
            "pending".to_string()
        } else {
            "external".to_string()
        },
        title: Some(title.clone()),
        error: None,
        audio_mode: Some(settings.audio.mode),
        video_mode: Some(settings.video.mode),
        aspect: None,
    };

    {
        let mut rt = state.rt.lock().unwrap();
        rt.capture = initial_cap.clone();
    }
    emit_capture_status(&app, state);

    if embed_requested {
        let ready = ScrcpyManager::wait_for_video_ready(&video_ready, &video_notify, &exited, 5000).await;
        if !ready || !state.scrcpy.is_running() {
            if attempt < 1 {
                state
                    .logger
                    .warn("scrcpy", "启动阶段异常退出，自动重试一次…");
                tokio::time::sleep(Duration::from_millis(700)).await;
                return Box::pin(start_capture_inner(app, state, attempt + 1)).await;
            }
            return Ok(state.rt.lock().unwrap().capture.clone());
        }

        tokio::time::sleep(Duration::from_millis(120)).await;
        if !state.scrcpy.is_running() {
            return Ok(state.rt.lock().unwrap().capture.clone());
        }

        let parent_hwnd = get_window_hwnd(&window)?;
        let current_rect = {
            let pane_opt = state.rt.lock().unwrap().pane.clone();
            match pane_opt {
                Some((p, s)) => to_screen_rect(&window, &p, s),
                None => to_screen_rect(&window, &pane, scale),
            }
        };
        state.logger.info(
            "embed",
            format!(
                "准备内嵌（Owned 贴合）：winScale={:.2} rect=({},{},{}x{})",
                window.scale_factor().unwrap_or(1.0),
                current_rect.x,
                current_rect.y,
                current_rect.width,
                current_rect.height
            ),
        );

        let embedder = Arc::clone(&state.embedder);
        let logger = Arc::clone(&state.logger);
        let scrcpy = Arc::clone(&state.scrcpy);
        let title_clone = title.clone();
        let pid_opt = Some(started.pid);

        let attach_res = tokio::task::spawn_blocking(move || {
            embedder.attach(
                &title_clone,
                pid_opt,
                parent_hwnd,
                current_rect,
                || scrcpy.is_running(),
                &logger,
            )
        })
        .await
        .map_err(|e| format!("窗口内嵌任务异常：{}", e))?;

        if !state.scrcpy.is_running() {
            return Ok(state.rt.lock().unwrap().capture.clone());
        }

        match attach_res {
            Ok(info) => {
                {
                    let mut rt = state.rt.lock().unwrap();
                    rt.capture.embed = "embedded".to_string();
                    rt.capture.aspect = Some(info.aspect);
                }
                state.logger.info(
                    "embed",
                    format!(
                        "内嵌成功（Owned 贴合），画面比例 {:.3}",
                        info.aspect
                    ),
                );
                emit_capture_status(&app, state);
            }
            Err(err) => {
                {
                    let mut rt = state.rt.lock().unwrap();
                    rt.capture.embed = "external".to_string();
                    rt.capture.error = Some(err.clone());
                }
                state.logger.warn("embed", err);
                emit_capture_status(&app, state);
            }
        }
    }

    Ok(state.rt.lock().unwrap().capture.clone())
}

async fn stop_capture_inner(app: &AppHandle, state: &AppState) -> CaptureState {
    state.embedder.detach(&state.logger);
    let scrcpy = Arc::clone(&state.scrcpy);
    let logger = Arc::clone(&state.logger);
    let _ = tokio::task::spawn_blocking(move || scrcpy.stop_sync(&logger)).await;

    let empty = CaptureState::default();
    {
        let mut rt = state.rt.lock().unwrap();
        rt.capture_seq += 1;
        rt.capture = empty.clone();
    }
    let _ = app.emit("capture:status", empty.clone());
    empty
}

// ------------------------------------------------------------ Tauri Commands

#[tauri::command]
fn app_snapshot(state: State<'_, AppState>) -> ApiResult<AppSnapshot> {
    let rt = state.rt.lock().unwrap();
    ApiResult::ok(AppSnapshot {
        settings: state.settings.get(),
        device: rt.device.clone(),
        devices: rt.devices.clone(),
        adb_error: rt.adb_error.clone(),
        capture: rt.capture.clone(),
        embed: EmbedInfo {
            supported: state.embedder.supported(),
            platform: std::env::consts::OS.to_string(),
        },
        paths: paths::paths_info(),
        log_file_path: state
            .logger
            .file_path()
            .map(|p| p.to_string_lossy().to_string()),
        versions: VersionsInfo {
            app: env!("CARGO_PKG_VERSION").to_string(),
            tauri: tauri::VERSION.to_string(),
            arch: std::env::consts::ARCH.to_string(),
            os: std::env::consts::OS.to_string(),
        },
    })
}

#[tauri::command]
fn log_history(state: State<'_, AppState>) -> ApiResult<Vec<LogEntry>> {
    ApiResult::ok(state.logger.history())
}

#[tauri::command]
fn log_export_file(state: State<'_, AppState>) -> ApiResult<String> {
    match state.logger.export_history_to_file() {
        Ok(p) => {
            state.logger.info("log", format!("已导出当前日志到文件：{}", p));
            ApiResult::ok(p)
        }
        Err(e) => ApiResult::err(e),
    }
}

#[tauri::command]
fn log_open_file(state: State<'_, AppState>) -> ApiResult<String> {
    let Some(path) = state.logger.file_path() else {
        return ApiResult::err("未配置日志文件路径");
    };
    if !path.exists() {
        let _ = state.logger.export_history_to_file();
    }
    let target = path.parent().unwrap_or(&path);
    match open::that(target) {
        Ok(_) => ApiResult::ok(path.to_string_lossy().to_string()),
        Err(e) => ApiResult::err(format!("打开日志目录失败：{}", e)),
    }
}

#[tauri::command]
async fn adb_refresh(app: AppHandle, state: State<'_, AppState>) -> Result<ApiResult<DevicesPayload>, ()> {
    Ok(ApiResult::ok(refresh_devices_inner(&app, &state).await))
}

#[tauri::command]
async fn adb_connect(
    app: AppHandle,
    state: State<'_, AppState>,
    address: String,
) -> Result<ApiResult<DevicesPayload>, ()> {
    let normalized = match adb::normalize_wireless_address(&address) {
        Ok(a) => a,
        Err(e) => return Ok(ApiResult::err(e)),
    };
    if let Err(e) = adb::connect(&normalized).await {
        state.logger.error("adb", format!("无线连接失败：{}", e));
        return Ok(ApiResult::err(e));
    }
    state.logger.info("adb", format!("无线连接：{}", normalized));
    let patch = serde_json::json!({
        "connection": { "mode": "wifi", "wirelessAddress": normalized }
    });
    state.settings.patch(&patch, &state.logger);
    tokio::time::sleep(Duration::from_millis(800)).await;
    Ok(ApiResult::ok(refresh_devices_inner(&app, &state).await))
}

#[tauri::command]
async fn adb_disconnect(
    app: AppHandle,
    state: State<'_, AppState>,
    address: Option<String>,
) -> Result<ApiResult<String>, ()> {
    let target = match address {
        Some(a) if !a.trim().is_empty() => match adb::normalize_wireless_address(&a) {
            Ok(n) => Some(n),
            Err(e) => return Ok(ApiResult::err(e)),
        },
        _ => None,
    };
    match adb::disconnect(target.as_deref()).await {
        Ok(output) => {
            state.logger.info(
                "adb",
                format!("断开：{}", target.as_deref().unwrap_or("所有设备")),
            );
            tokio::time::sleep(Duration::from_millis(500)).await;
            let _ = refresh_devices_inner(&app, &state).await;
            Ok(ApiResult::ok(output))
        }
        Err(e) => Ok(ApiResult::err(e)),
    }
}

#[tauri::command]
async fn adb_pair(
    state: State<'_, AppState>,
    address: String,
    code: String,
) -> Result<ApiResult<PairResult>, ()> {
    let normalized = match adb::normalize_wireless_address(&address) {
        Ok(a) => a,
        Err(e) => return Ok(ApiResult::err(e)),
    };
    match adb::pair(&normalized, code.trim()).await {
        Ok(output) => {
            state.logger.info("adb", format!("配对成功：{}", normalized));
            Ok(ApiResult::ok(PairResult {
                address: normalized,
                output,
            }))
        }
        Err(e) => Ok(ApiResult::err(e)),
    }
}

#[tauri::command]
async fn adb_qr_start(app: AppHandle, state: State<'_, AppState>) -> Result<ApiResult<QrStatus>, ()> {
    let app_cb = app.clone();
    let settings_cb = Arc::clone(&state.settings);
    let logger_cb = Arc::clone(&state.logger);
    let rt_cb = Arc::clone(&state.rt);

    match state.qr_pair.start(app, Arc::clone(&state.logger), move |address| {
        let patch = serde_json::json!({
            "connection": { "mode": "wifi", "wirelessAddress": address }
        });
        settings_cb.patch(&patch, &logger_cb);
        let app2 = app_cb.clone();
        let settings2 = Arc::clone(&settings_cb);
        let logger2 = Arc::clone(&logger_cb);
        let rt2 = Arc::clone(&rt_cb);
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(Duration::from_millis(600)).await;
            // 触发前端刷新
            if let Ok(list) = adb::devices().await {
                let preferred = settings2.get().connection.serial;
                let picked = adb::pick_device(&list, preferred.as_deref()).cloned();
                let dev = if let Some(p) = picked {
                    Some(adb::load_device_details(&p).await)
                } else {
                    None
                };
                let payload = DevicesPayload {
                    devices: list.clone(),
                    device: dev.clone(),
                    adb_error: None,
                };
                let sig = serde_json::to_string(&payload).unwrap_or_default();
                {
                    let mut rt = rt2.lock().unwrap();
                    rt.devices = list;
                    rt.device = dev;
                    rt.adb_error = None;
                    rt.last_device_sig = sig;
                }
                logger2.info("adb-qr", format!("已刷新扫码设备状态：{}", address));
                let _ = app2.emit("device:status", payload);
            }
        });
    }) {
        Ok(st) => Ok(ApiResult::ok(st)),
        Err(e) => Ok(ApiResult::err(e)),
    }
}

#[tauri::command]
fn adb_qr_stop(app: AppHandle, state: State<'_, AppState>) -> ApiResult<QrStatus> {
    ApiResult::ok(state.qr_pair.stop(Some(&app), false))
}

#[tauri::command]
async fn adb_tcpip(
    app: AppHandle,
    state: State<'_, AppState>,
    port: Option<u16>,
) -> Result<ApiResult<TcpipResult>, ()> {
    let port = port.unwrap_or(5555);
    let device = { state.rt.lock().unwrap().device.clone() };
    let Some(device) = device.filter(|d| d.state == "device") else {
        return Ok(ApiResult::err("请先用 USB 连接手机，再执行「USB 转无线」"));
    };

    let ip = match device.wifi_ip {
        Some(ip) => ip,
        None => match adb::get_wifi_address(&device.serial).await {
            Some(ip) => ip,
            None => {
                return Ok(ApiResult::err(
                    "读不到手机的 Wi-Fi IP，请确认手机已连 Wi-Fi（USB 连着时再试一次）",
                ))
            }
        },
    };

    if let Err(e) = adb::tcpip(&device.serial, port).await {
        return Ok(ApiResult::err(e));
    }
    tokio::time::sleep(Duration::from_millis(1200)).await;
    let address = format!("{}:{}", ip, port);
    if let Err(e) = adb::connect(&address).await {
        return Ok(ApiResult::err(e));
    }
    let patch = serde_json::json!({
        "connection": { "mode": "wifi", "wirelessAddress": address }
    });
    state.settings.patch(&patch, &state.logger);
    tokio::time::sleep(Duration::from_millis(800)).await;
    let payload = refresh_devices_inner(&app, &state).await;
    Ok(ApiResult::ok(TcpipResult {
        address,
        devices: payload.devices,
        device: payload.device,
        adb_error: payload.adb_error,
    }))
}

#[tauri::command]
async fn device_select(
    app: AppHandle,
    state: State<'_, AppState>,
    serial: String,
) -> Result<ApiResult<DevicesPayload>, ()> {
    let target = {
        state
            .rt
            .lock()
            .unwrap()
            .devices
            .iter()
            .find(|d| d.serial == serial)
            .cloned()
    };
    let Some(target) = target else {
        return Ok(ApiResult::err("设备不存在，请刷新设备列表"));
    };
    let detailed = adb::load_device_details(&target).await;
    let patch = serde_json::json!({ "connection": { "serial": serial } });
    state.settings.patch(&patch, &state.logger);

    let payload = {
        let mut rt = state.rt.lock().unwrap();
        rt.device = Some(detailed);
        DevicesPayload {
            devices: rt.devices.clone(),
            device: rt.device.clone(),
            adb_error: rt.adb_error.clone(),
        }
    };
    let _ = app.emit("device:status", payload.clone());
    Ok(ApiResult::ok(payload))
}

#[tauri::command]
async fn device_control(
    app: AppHandle,
    state: State<'_, AppState>,
    serial: Option<String>,
) -> Result<ApiResult<ControlCheck>, ()> {
    let target = serial.or_else(|| {
        state
            .rt
            .lock()
            .unwrap()
            .device
            .as_ref()
            .map(|d| d.serial.clone())
    });
    let Some(serial) = target else {
        return Ok(ApiResult::err("没有已连接的设备"));
    };

    // 合并检查 MIUI/HyperOS 安全设置标记
    let props_cmd = "echo __MIUI__=$(getprop ro.miui.ui.version.name);echo __HYPER__=$(getprop ro.mi.os.version.name);echo __ADB__=$(getprop persist.security.adbinput)";
    let mut miui_ver = String::new();
    let mut hyper_ver = String::new();
    let mut adb_input = String::new();

    if let Ok(out) = adb::shell(&serial, vec![props_cmd.to_string()], 8_000).await {
        for line in out.stdout.lines() {
            let t = line.trim();
            if let Some(v) = t.strip_prefix("__MIUI__=") {
                miui_ver = v.trim().to_string();
            } else if let Some(v) = t.strip_prefix("__HYPER__=") {
                hyper_ver = v.trim().to_string();
            } else if let Some(v) = t.strip_prefix("__ADB__=") {
                adb_input = v.trim().to_string();
            }
        }
    }

    let is_miui = !miui_ver.is_empty() || !hyper_ver.is_empty();
    let now_ms = chrono::Utc::now().timestamp_millis();

    let payload = if is_miui && adb_input != "1" {
        let ver = if !miui_ver.is_empty() {
            miui_ver
        } else {
            hyper_ver
        };
        ControlCheck {
            serial: serial.clone(),
            allowed: false,
            reason: "检测到 MIUI / HyperOS 未开启「USB 调试（安全设置）」（persist.security.adbinput 未启用），只能观看画面，无法用鼠标/键盘操作手机。需在开发者选项中打开该开关（通常需先插 SIM 卡并登录小米账号）。".to_string(),
            raw: format!("miui={}, persist.security.adbinput={}", ver, if adb_input.is_empty() { "(empty)" } else { &adb_input }),
            time: now_ms,
        }
    } else {
        match adb::shell(
            &serial,
            vec!["input".into(), "keyevent".into(), "0".into()],
            10_000,
        )
        .await
        {
            Ok(res) => {
                let text = format!("{}\n{}", res.stdout, res.stderr).trim().to_string();
                let lower = text.to_ascii_lowercase();
                if lower.contains("inject_events")
                    || lower.contains("securityexception")
                    || lower.contains("permission denial")
                    || lower.contains("not allowed")
                {
                    ControlCheck {
                        serial: serial.clone(),
                        allowed: false,
                        reason: "系统拒绝注入按键事件（INJECT_EVENTS）。小米/红米需要在开发者选项里打开「USB 调试（安全设置）」，并且通常要先插 SIM 卡才能打开该开关。".to_string(),
                        raw: text.lines().take(3).collect::<Vec<_>>().join("\n"),
                        time: now_ms,
                    }
                } else if res.code != 0 {
                    ControlCheck {
                        serial: serial.clone(),
                        allowed: false,
                        reason: text
                            .lines()
                            .next()
                            .map(|s| s.to_string())
                            .unwrap_or_else(|| format!("adb 退出码 {}", res.code)),
                        raw: text.chars().take(400).collect(),
                        time: now_ms,
                    }
                } else {
                    ControlCheck {
                        serial: serial.clone(),
                        allowed: true,
                        reason: "可以注入按键 / 触摸事件，scrcpy 里可以直接用鼠标操作手机。".to_string(),
                        raw: String::new(),
                        time: now_ms,
                    }
                }
            }
            Err(err) => ControlCheck {
                serial: serial.clone(),
                allowed: false,
                reason: err.clone(),
                raw: err,
                time: now_ms,
            },
        }
    };

    {
        let mut rt = state.rt.lock().unwrap();
        rt.control_check = Some(payload.clone());
        if let Some(dev) = rt.device.as_mut() {
            if dev.serial == serial {
                dev.control = Some(payload.clone());
            }
        }
    }
    let _ = app.emit("device:control", payload.clone());
    Ok(ApiResult::ok(payload))
}

#[tauri::command]
fn settings_patch(
    app: AppHandle,
    state: State<'_, AppState>,
    patch: Value,
) -> ApiResult<Settings> {
    let next = state.settings.patch(&patch, &state.logger);
    state.logger.set_file_enabled(next.advanced.log_to_file);
    let _ = app.emit("settings:changed", next.clone());
    ApiResult::ok(next)
}

#[tauri::command]
async fn capture_start(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<ApiResult<CaptureState>, ()> {
    match start_capture_inner(app, &state, 0).await {
        Ok(cap) => Ok(ApiResult::ok(cap)),
        Err(e) => {
            state.logger.error("capture", &e);
            Ok(ApiResult::err(e))
        }
    }
}

#[tauri::command]
async fn capture_stop(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<ApiResult<CaptureState>, ()> {
    Ok(ApiResult::ok(stop_capture_inner(&app, &state).await))
}

#[tauri::command]
async fn capture_restart(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<ApiResult<CaptureState>, ()> {
    let _ = stop_capture_inner(&app, &state).await;
    tokio::time::sleep(Duration::from_millis(900)).await;
    match start_capture_inner(app, &state, 0).await {
        Ok(cap) => Ok(ApiResult::ok(cap)),
        Err(e) => {
            state.logger.error("capture", &e);
            Ok(ApiResult::err(e))
        }
    }
}

#[tauri::command]
fn video_set_pane(
    app: AppHandle,
    state: State<'_, AppState>,
    pane: PaneRect,
    scale: f64,
) -> ApiResult<bool> {
    let sf = if scale > 0.0 { scale } else { 1.0 };
    {
        let mut rt = state.rt.lock().unwrap();
        rt.pane = Some((pane.clone(), sf));
    }
    sync_embed_bounds(&app, &state);
    ApiResult::ok(true)
}

#[tauri::command]
fn link_inspect(state: State<'_, AppState>, text: String) -> ApiResult<LinkInfo> {
    let serial = state
        .rt
        .lock()
        .unwrap()
        .device
        .as_ref()
        .map(|d| d.serial.clone());
    ApiResult::ok(netease_link::inspect(&text, serial.as_deref()))
}

#[tauri::command]
fn link_command(state: State<'_, AppState>, url: String) -> ApiResult<LinkCommandInfo> {
    let serial = state
        .rt
        .lock()
        .unwrap()
        .device
        .as_ref()
        .map(|d| d.serial.clone());
    match netease_link::command_info(&url, serial.as_deref()) {
        Ok(info) => ApiResult::ok(info),
        Err(e) => ApiResult::err(e),
    }
}

#[tauri::command]
fn link_open_browser(
    app: AppHandle,
    state: State<'_, AppState>,
    url: String,
) -> ApiResult<String> {
    let lower = url.to_ascii_lowercase();
    if !lower.starts_with("http://") && !lower.starts_with("https://") {
        return ApiResult::err("只允许打开 http(s) 链接");
    }
    if let Err(e) = open::that(&url) {
        return ApiResult::err(format!("打开浏览器失败：{}", e));
    }
    let next = state.settings.add_history(&url, &state.logger);
    let _ = app.emit("settings:changed", next);
    state.logger.info("link", format!("在系统浏览器打开：{}", url));
    ApiResult::ok(url)
}

#[tauri::command]
async fn link_open_phone(
    app: AppHandle,
    state: State<'_, AppState>,
    url: String,
) -> Result<ApiResult<OpenPhoneResult>, ()> {
    let device = { state.rt.lock().unwrap().device.clone() };
    let Some(device) = device.filter(|d| d.state == "device") else {
        return Ok(ApiResult::err("没有已连接的设备，无法在手机上打开"));
    };
    let args = netease_link::build_open_args(&url);
    match adb::shell(&device.serial, args, 20_000).await {
        Ok(res) => {
            let output = format!("{}{}", res.stdout, res.stderr).trim().to_string();
            if res.code != 0 && !output.to_ascii_lowercase().contains("starting:") {
                return Ok(ApiResult::err(if output.is_empty() {
                    format!("在手机上打开失败（adb 退出码 {}）", res.code)
                } else {
                    output
                }));
            }
            let next = state.settings.add_history(&url, &state.logger);
            let _ = app.emit("settings:changed", next);
            state.logger.info("link", format!("在手机上打开：{}", url));
            Ok(ApiResult::ok(OpenPhoneResult {
                command: netease_link::build_command_preview(Some(&device.serial), &url),
                output,
            }))
        }
        Err(e) => Ok(ApiResult::err(e)),
    }
}

pub fn run() {
    let logger = Arc::new(Logger::new());

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.set_focus();
            }
        }))
        .setup(move |app| {
            let handle = app.handle().clone();
            logger.bind_app(handle.clone());

            let dir = paths::init_scrcpy_dir(&handle);
            let config_dir = handle
                .path()
                .app_config_dir()
                .unwrap_or_else(|_| std::env::temp_dir().join("netease-together-tauri"));
            let settings_file = config_dir.join("settings.json");
            let settings_store = Arc::new(SettingsStore::new(settings_file.clone()));
            let loaded_settings = settings_store.load(&logger);

            let exe_dir = std::env::current_exe()
                .ok()
                .map(paths::normalize_path)
                .and_then(|p| p.parent().map(|d| d.to_path_buf()));
            let log_dir = exe_dir
                .map(|d| d.join("logs"))
                .unwrap_or_else(|| config_dir.join("logs"));
            let log_file = log_dir.join("app.log");
            logger.configure_file(log_file.clone(), loaded_settings.advanced.log_to_file);

            let app_state = AppState {
                logger: Arc::clone(&logger),
                settings: Arc::clone(&settings_store),
                scrcpy: Arc::new(ScrcpyManager::new()),
                embedder: Arc::new(Win32Embedder::new()),
                qr_pair: Arc::new(QrPairManager::new()),
                rt: Arc::new(Mutex::new(RuntimeState::default())),
            };

            logger.info(
                "app",
                format!(
                    "启动 PC 网易云一起听 v{} (Tauri {})",
                    env!("CARGO_PKG_VERSION"),
                    tauri::VERSION
                ),
            );
            logger.info("app", format!("scrcpy 目录：{}", dir.display()));
            logger.info("app", format!("设置文件：{}", settings_file.display()));
            logger.info(
                "app",
                format!(
                    "日志文件：{}（实时写入={}）",
                    log_file.display(),
                    if loaded_settings.advanced.log_to_file {
                        "开"
                    } else {
                        "关"
                    }
                ),
            );

            app.manage(app_state);

            // 启动后台设备轮询（每 3 秒）
            let poll_app = handle.clone();
            tauri::async_runtime::spawn(async move {
                // 首次立即刷新
                if let Some(st) = poll_app.try_state::<AppState>() {
                    let _ = refresh_devices_inner(&poll_app, &st).await;
                }
                loop {
                    tokio::time::sleep(Duration::from_secs(3)).await;
                    if let Some(st) = poll_app.try_state::<AppState>() {
                        let _ = refresh_devices_inner(&poll_app, &st).await;
                    }
                }
            });

            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() != "main" {
                return;
            }
            let app = window.app_handle();
            let Some(state) = app.try_state::<AppState>() else {
                return;
            };
            match event {
                WindowEvent::Moved(_) | WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                    sync_embed_bounds(app, &state);
                }
                WindowEvent::Focused(true) => {
                    if !window.is_minimized().unwrap_or(false) {
                        state.embedder.set_visible(true);
                        sync_embed_bounds(app, &state);
                    }
                }
                WindowEvent::CloseRequested { .. } => {
                    state.qr_pair.stop(None, true);
                    state.embedder.detach(&state.logger);
                    state.scrcpy.stop_sync(&state.logger);
                }
                _ => {}
            }
        })
        .invoke_handler(tauri::generate_handler![
            app_snapshot,
            log_history,
            log_export_file,
            log_open_file,
            adb_refresh,
            adb_connect,
            adb_disconnect,
            adb_pair,
            adb_qr_start,
            adb_qr_stop,
            adb_tcpip,
            device_select,
            device_control,
            settings_patch,
            capture_start,
            capture_stop,
            capture_restart,
            video_set_pane,
            link_inspect,
            link_command,
            link_open_browser,
            link_open_phone,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
