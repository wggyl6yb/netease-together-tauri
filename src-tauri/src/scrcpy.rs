use std::io::{BufRead, BufReader};
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::Notify;

use crate::embedder::ScreenRect;
use crate::logger::Logger;
use crate::paths::{create_hidden_command, resolve_server_path, resolve_tool, scrcpy_dir};

pub struct CaptureOptions {
    pub serial: String,
    pub audio_mode: String, // "phone" | "both" | "pc"
    pub video_mode: String, // "mirror" | "pc-only" | "off"
    pub stay_awake: bool,
    pub max_size: u32,
    pub max_fps: u32,
    pub window_title: Option<String>,
    pub borderless: bool,
    pub initial_rect: Option<ScreenRect>,
    pub extra_args: Vec<String>,
}

pub struct ScrcpyStartInfo {
    pub pid: u32,
    pub args: Vec<String>,
}

struct RunningProcess {
    child: Child,
    pid: u32,
    #[allow(dead_code)]
    video_ready: Arc<AtomicBool>,
    video_notify: Arc<Notify>,
    exited: Arc<AtomicBool>,
}

pub struct ScrcpyManager {
    proc: Mutex<Option<RunningProcess>>,
}

impl ScrcpyManager {
    pub fn new() -> Self {
        Self {
            proc: Mutex::new(None),
        }
    }

    pub fn is_running(&self) -> bool {
        let guard = self.proc.lock().unwrap();
        match guard.as_ref() {
            Some(p) => !p.exited.load(Ordering::SeqCst),
            None => false,
        }
    }

    #[allow(dead_code)]
    pub fn current_pid(&self) -> Option<u32> {
        let guard = self.proc.lock().unwrap();
        guard
            .as_ref()
            .filter(|p| !p.exited.load(Ordering::SeqCst))
            .map(|p| p.pid)
    }

    pub fn build_args(opts: &CaptureOptions) -> Result<Vec<String>, String> {
        if !matches!(opts.audio_mode.as_str(), "phone" | "both" | "pc") {
            return Err(format!("未知音频模式：{}", opts.audio_mode));
        }
        if !matches!(opts.video_mode.as_str(), "mirror" | "pc-only" | "off") {
            return Err(format!("未知视频模式：{}", opts.video_mode));
        }

        let mut args = vec!["-s".to_string(), opts.serial.clone()];

        if opts.video_mode == "off" {
            args.push("--no-video".to_string());
        } else if opts.video_mode == "pc-only" {
            args.push("--turn-screen-off".to_string());
        }

        match opts.audio_mode.as_str() {
            "phone" => args.push("--no-audio".to_string()),
            "both" => {
                args.push("--audio-source=playback".to_string());
                args.push("--audio-dup".to_string());
            }
            "pc" => {
                args.push("--audio-source=output".to_string());
                args.push("--require-audio".to_string());
            }
            _ => {}
        }

        if opts.stay_awake {
            args.push("--stay-awake".to_string());
        }
        if opts.max_size > 0 {
            args.push("--max-size".to_string());
            args.push(opts.max_size.to_string());
        }
        if opts.max_fps > 0 {
            args.push("--max-fps".to_string());
            args.push(opts.max_fps.to_string());
        }

        if opts.video_mode != "off" {
            if let Some(ref title) = opts.window_title {
                args.push("--window-title".to_string());
                args.push(title.clone());
            }
            if opts.borderless {
                args.push("--window-borderless".to_string());
            }
            if let Some(rect) = opts.initial_rect {
                args.push("--window-x".to_string());
                args.push(rect.x.to_string());
                args.push("--window-y".to_string());
                args.push(rect.y.to_string());
                args.push("--window-width".to_string());
                args.push(rect.width.max(200).to_string());
                args.push("--window-height".to_string());
                args.push(rect.height.max(200).to_string());
            }
        }

        for extra in &opts.extra_args {
            let trimmed = extra.trim();
            if !trimmed.is_empty() {
                args.push(trimmed.to_string());
            }
        }

        Ok(args)
    }

    pub fn start(
        &self,
        opts: &CaptureOptions,
        logger: Arc<Logger>,
        on_exit: impl Fn(u32, Option<i32>) + Send + 'static,
    ) -> Result<(ScrcpyStartInfo, Arc<AtomicBool>, Arc<Notify>, Arc<AtomicBool>), String> {
        // 单进程管控：先检查并清理残留句柄
        self.stop_sync(&logger);

        let args = Self::build_args(opts)?;
        let scrcpy_path = resolve_tool("scrcpy");
        let adb_path = resolve_tool("adb");
        let server_path = resolve_server_path();
        let cwd = scrcpy_dir();

        logger.info("scrcpy", format!("启动：scrcpy {}", args.join(" ")));

        let mut cmd = create_hidden_command(&scrcpy_path);
        cmd.args(&args)
            .current_dir(&cwd)
            .env("ADB", &adb_path)
            .env("SCRCPY_SERVER_PATH", &server_path)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("无法启动 scrcpy（{}）：{}", scrcpy_path.display(), e))?;

        let pid = child.id();
        let video_ready = Arc::new(AtomicBool::new(false));
        let video_notify = Arc::new(Notify::new());
        let exited = Arc::new(AtomicBool::new(false));

        if let Some(stdout) = child.stdout.take() {
            spawn_log_reader(
                stdout,
                Arc::clone(&logger),
                Arc::clone(&video_ready),
                Arc::clone(&video_notify),
            );
        }
        if let Some(stderr) = child.stderr.take() {
            spawn_log_reader(
                stderr,
                Arc::clone(&logger),
                Arc::clone(&video_ready),
                Arc::clone(&video_notify),
            );
        }

        let exited_watch = Arc::clone(&exited);
        let notify_watch = Arc::clone(&video_notify);
        let logger_watch = Arc::clone(&logger);

        // 将 child 放进 Mutex，另起轻量轮询线程监控退出
        {
            let mut guard = self.proc.lock().unwrap();
            *guard = Some(RunningProcess {
                child,
                pid,
                video_ready: Arc::clone(&video_ready),
                video_notify: Arc::clone(&video_notify),
                exited: Arc::clone(&exited),
            });
        }

        std::thread::spawn(move || {
            let exit_code: Option<i32> = loop {
                std::thread::sleep(Duration::from_millis(120));
                if exited_watch.load(Ordering::SeqCst) {
                    return;
                }
                if let Some(code) = check_process_exited(pid) {
                    break code;
                }
            };
            if !exited_watch.swap(true, Ordering::SeqCst) {
                logger_watch.info(
                    "scrcpy",
                    format!(
                        "进程退出（pid={}, code={}）",
                        pid,
                        exit_code
                            .map(|c| c.to_string())
                            .unwrap_or_else(|| "unknown".into())
                    ),
                );
                notify_watch.notify_waiters();
                on_exit(pid, exit_code);
            }
        });

        Ok((
            ScrcpyStartInfo { pid, args },
            video_ready,
            video_notify,
            exited,
        ))
    }

    pub async fn wait_for_video_ready(
        video_ready: &Arc<AtomicBool>,
        video_notify: &Arc<Notify>,
        exited: &Arc<AtomicBool>,
        timeout_ms: u64,
    ) -> bool {
        if video_ready.load(Ordering::SeqCst) {
            return true;
        }
        if exited.load(Ordering::SeqCst) {
            return false;
        }
        let deadline = tokio::time::Instant::now() + Duration::from_millis(timeout_ms);
        loop {
            if video_ready.load(Ordering::SeqCst) {
                return true;
            }
            if exited.load(Ordering::SeqCst) {
                return false;
            }
            if tokio::time::Instant::now() >= deadline {
                return !exited.load(Ordering::SeqCst);
            }
            tokio::select! {
                _ = video_notify.notified() => {},
                _ = tokio::time::sleep(Duration::from_millis(150)) => {},
            }
        }
    }

    pub fn stop_sync(&self, logger: &Logger) {
        let taken = {
            let mut guard = self.proc.lock().unwrap();
            guard.take()
        };
        let Some(mut p) = taken else {
            return;
        };

        p.exited.store(true, Ordering::SeqCst);
        p.video_notify.notify_waiters();

        let pid = p.pid;
        #[cfg(target_os = "windows")]
        {
            let _ = create_hidden_command("taskkill")
                .args(["/PID", &pid.to_string(), "/T", "/F"])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
        let _ = p.child.kill();
        let _ = p.child.wait();
        logger.info("scrcpy", format!("已停止投屏进程（pid={}）", pid));
    }
}

fn spawn_log_reader<R: std::io::Read + Send + 'static>(
    reader: R,
    logger: Arc<Logger>,
    video_ready: Arc<AtomicBool>,
    video_notify: Arc<Notify>,
) {
    std::thread::spawn(move || {
        let buf = BufReader::new(reader);
        for line in buf.lines().map_while(Result::ok) {
            let text = line.trim();
            if text.is_empty() {
                continue;
            }
            logger.info("scrcpy", text);
            if !video_ready.load(Ordering::SeqCst) && text.contains("INFO: Texture:") {
                video_ready.store(true, Ordering::SeqCst);
                video_notify.notify_waiters();
            }
        }
    });
}

#[cfg(target_os = "windows")]
fn check_process_exited(pid: u32) -> Option<Option<i32>> {
    use windows_sys::Win32::Foundation::{CloseHandle, STILL_ACTIVE};
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return Some(Some(0));
        }
        let mut exit_code: u32 = 0;
        let ok = GetExitCodeProcess(handle, &mut exit_code);
        CloseHandle(handle);
        if ok != 0 && exit_code == STILL_ACTIVE as u32 {
            None
        } else {
            Some(Some(exit_code as i32))
        }
    }
}

#[cfg(not(target_os = "windows"))]
fn check_process_exited(_pid: u32) -> Option<Option<i32>> {
    None
}
