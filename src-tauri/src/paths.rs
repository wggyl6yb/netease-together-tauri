use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use tauri::{AppHandle, Manager};

use crate::models::{PathsInfo, ToolStatus};

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[cfg(target_os = "windows")]
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

static SCRCPY_DIR_CACHE: OnceLock<PathBuf> = OnceLock::new();

pub fn create_hidden_command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd
}

pub fn init_scrcpy_dir(app: &AppHandle) -> PathBuf {
    SCRCPY_DIR_CACHE
        .get_or_init(|| resolve_scrcpy_dir(Some(app)))
        .clone()
}

pub fn scrcpy_dir() -> PathBuf {
    SCRCPY_DIR_CACHE
        .get()
        .cloned()
        .unwrap_or_else(|| resolve_scrcpy_dir(None))
}

/// 剥离 Windows 扩展长度路径前缀 `\\?\`（scrcpy/adb 等 C/MSYS 工具的 stat() 不识别该前缀）
pub fn normalize_path(path: PathBuf) -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        let s = path.to_string_lossy();
        if let Some(stripped) = s.strip_prefix(r"\\?\UNC\") {
            return PathBuf::from(format!(r"\\{}", stripped));
        }
        if let Some(stripped) = s.strip_prefix(r"\\?\") {
            return PathBuf::from(stripped);
        }
    }
    path
}

fn resolve_scrcpy_dir(app: Option<&AppHandle>) -> PathBuf {
    let mut candidates: Vec<PathBuf> = Vec::new();

    if let Some(handle) = app {
        if let Ok(res_dir) = handle.path().resource_dir() {
            let res_dir = normalize_path(res_dir);
            candidates.push(res_dir.join("resources").join("scrcpy"));
            candidates.push(res_dir.join("scrcpy"));
        }
    }

    if let Ok(exe_path) = std::env::current_exe() {
        let exe_path = normalize_path(exe_path);
        if let Some(exe_dir) = exe_path.parent() {
            candidates.push(exe_dir.join("resources").join("scrcpy"));
            candidates.push(exe_dir.join("scrcpy"));
            // cargo run / tauri dev: target/debug -> src-tauri/resources/scrcpy
            if let Some(parent1) = exe_dir.parent() {
                if let Some(parent2) = parent1.parent() {
                    candidates.push(parent2.join("resources").join("scrcpy"));
                }
            }
        }
    }

    candidates.push(PathBuf::from("src-tauri").join("resources").join("scrcpy"));
    candidates.push(PathBuf::from("resources").join("scrcpy"));

    for c in &candidates {
        if c.join(exe_name("scrcpy")).exists() || c.join(exe_name("adb")).exists() {
            return normalize_path(c.clone());
        }
    }

    normalize_path(
        candidates
            .into_iter()
            .next()
            .unwrap_or_else(|| PathBuf::from("resources/scrcpy")),
    )
}

pub fn exe_name(base: &str) -> String {
    if cfg!(windows) {
        format!("{}.exe", base)
    } else {
        base.to_string()
    }
}

pub fn resolve_tool(name: &str) -> PathBuf {
    let bundled = scrcpy_dir().join(exe_name(name));
    if bundled.exists() {
        bundled
    } else {
        PathBuf::from(exe_name(name))
    }
}

pub fn resolve_server_path() -> PathBuf {
    scrcpy_dir().join("scrcpy-server")
}

pub fn paths_info() -> PathsInfo {
    let dir = scrcpy_dir();
    let adb = resolve_tool("adb");
    let scrcpy = resolve_tool("scrcpy");
    let server = resolve_server_path();

    let to_status = |p: &Path| ToolStatus {
        path: p.to_string_lossy().to_string(),
        exists: p.exists(),
    };

    PathsInfo {
        scrcpy_dir: dir.to_string_lossy().to_string(),
        exists: dir.exists(),
        adb: to_status(&adb),
        scrcpy: to_status(&scrcpy),
        server: to_status(&server),
    }
}
