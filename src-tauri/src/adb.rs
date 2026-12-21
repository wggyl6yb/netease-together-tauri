use std::io::Read;
use std::process::Stdio;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use regex::Regex;

use crate::models::{AdbDevice, DeviceSize};
use crate::paths::{create_hidden_command, resolve_tool};

static RE_MODEL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"model:(\S+)").unwrap());
static RE_PRODUCT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"product:(\S+)").unwrap());
static RE_TRANSPORT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"transport_id:(\d+)").unwrap());
static RE_IP_SRC: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"src\s+(\d{1,3}(?:\.\d{1,3}){3})").unwrap());
static RE_OVERRIDE_SIZE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"Override size:\s*(\d+)x(\d+)").unwrap());
static RE_PHYSICAL_SIZE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"Physical size:\s*(\d+)x(\d+)").unwrap());

#[derive(Debug, Clone)]
pub struct AdbOutput {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

#[derive(Debug, Clone)]
pub struct MdnsService {
    pub name: String,
    pub service_type: String,
    pub address: String,
    pub host: String,
    #[allow(dead_code)]
    pub port: Option<u16>,
}

pub fn state_label(state: &str) -> String {
    match state {
        "device" => "已连接",
        "offline" => "离线",
        "unauthorized" => "未授权",
        "recovery" => "Recovery",
        "bootloader" => "Bootloader",
        "no permissions" => "无权限",
        "authorizing" => "等待授权",
        "connecting" => "连接中",
        other => other,
    }
    .to_string()
}

pub fn run_adb_sync(args: &[String], timeout: Duration) -> Result<AdbOutput, String> {
    let adb_path = resolve_tool("adb");
    let mut child = create_hidden_command(&adb_path)
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("无法运行 adb（{}）：{}", adb_path.display(), e))?;

    let mut stdout_pipe = child.stdout.take();
    let mut stderr_pipe = child.stderr.take();

    let stdout_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(ref mut s) = stdout_pipe {
            let _ = s.read_to_end(&mut buf);
        }
        String::from_utf8_lossy(&buf).to_string()
    });
    let stderr_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(ref mut s) = stderr_pipe {
            let _ = s.read_to_end(&mut buf);
        }
        String::from_utf8_lossy(&buf).to_string()
    });

    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                if start.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!(
                        "adb 命令超时（{}ms）：adb {}",
                        timeout.as_millis(),
                        args.join(" ")
                    ));
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(e) => {
                return Err(format!("等待 adb 退出失败：{}", e));
            }
        }
    };

    let stdout = stdout_handle.join().unwrap_or_default();
    let stderr = stderr_handle.join().unwrap_or_default();
    Ok(AdbOutput {
        code: status.code().unwrap_or(-1),
        stdout,
        stderr,
    })
}

pub async fn run_adb(args: Vec<String>, timeout_ms: u64) -> Result<AdbOutput, String> {
    tokio::task::spawn_blocking(move || run_adb_sync(&args, Duration::from_millis(timeout_ms)))
        .await
        .map_err(|e| format!("adb 任务异常：{}", e))?
}

pub async fn devices() -> Result<Vec<AdbDevice>, String> {
    let out = run_adb(vec!["devices".into(), "-l".into()], 20_000).await?;
    if out.stdout.trim().is_empty() && out.code != 0 {
        let msg = out.stderr.trim();
        return Err(if msg.is_empty() {
            "adb devices 执行失败".to_string()
        } else {
            msg.to_string()
        });
    }
    Ok(parse_devices(&out.stdout))
}

pub fn parse_devices(stdout: &str) -> Vec<AdbDevice> {
    let mut list = Vec::new();
    for raw in stdout.lines() {
        let line = raw.trim();
        if line.is_empty()
            || line.to_ascii_lowercase().starts_with("list of devices attached")
            || line.starts_with('*')
        {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(serial) = parts.next() else {
            continue;
        };
        let Some(state) = parts.next() else {
            continue;
        };
        let rest: String = parts.collect::<Vec<_>>().join(" ");
        let model = RE_MODEL
            .captures(&rest)
            .and_then(|c| c.get(1))
            .map(|m| m.as_str().replace('_', " "));
        let product = RE_PRODUCT
            .captures(&rest)
            .and_then(|c| c.get(1))
            .map(|m| m.as_str().to_string());
        let transport_id = RE_TRANSPORT
            .captures(&rest)
            .and_then(|c| c.get(1))
            .map(|m| m.as_str().to_string());
        let wireless = serial.contains(':');

        list.push(AdbDevice {
            serial: serial.to_string(),
            state: state.to_string(),
            state_label: state_label(state),
            model_name: model.clone(),
            model,
            product,
            transport_id,
            wireless,
            brand: None,
            android: None,
            sdk: None,
            size: None,
            wifi_ip: None,
            control: None,
        });
    }
    list
}

pub fn pick_device<'a>(
    devices: &'a [AdbDevice],
    preferred_serial: Option<&str>,
) -> Option<&'a AdbDevice> {
    if devices.is_empty() {
        return None;
    }
    if let Some(pref) = preferred_serial {
        if let Some(found) = devices.iter().find(|d| d.serial == pref) {
            return Some(found);
        }
    }
    devices
        .iter()
        .find(|d| d.state == "device")
        .or_else(|| devices.first())
}

pub async fn shell(serial: &str, args: Vec<String>, timeout_ms: u64) -> Result<AdbOutput, String> {
    let mut full = vec!["-s".to_string(), serial.to_string(), "shell".to_string()];
    full.extend(args);
    run_adb(full, timeout_ms).await
}

/// 合并读取常用设备属性（借鉴 vivo 实践：把多次 adb shell getprop 合并成一次调用，显著降低进程创建开销）
pub async fn load_device_details(base: &AdbDevice) -> AdbDevice {
    let mut info = base.clone();
    if base.state != "device" {
        return info;
    }

    let script = concat!(
        "echo __BRAND__=$(getprop ro.product.brand);",
        "echo __MODEL__=$(getprop ro.product.model);",
        "echo __ANDROID__=$(getprop ro.build.version.release);",
        "echo __SDK__=$(getprop ro.build.version.sdk);",
        "echo __WMSIZE__;",
        "wm size;",
        "echo __IPROUTE__;",
        "ip route"
    );

    if let Ok(out) = shell(&base.serial, vec![script.to_string()], 10_000).await {
        let mut section = "";
        let mut wm_text = String::new();
        let mut ip_text = String::new();

        for raw in out.stdout.lines() {
            let line = raw.trim();
            if let Some(v) = line.strip_prefix("__BRAND__=") {
                let v = v.trim();
                if !v.is_empty() {
                    info.brand = Some(v.to_string());
                }
            } else if let Some(v) = line.strip_prefix("__MODEL__=") {
                let v = v.trim();
                if !v.is_empty() {
                    info.model_name = Some(v.to_string());
                }
            } else if let Some(v) = line.strip_prefix("__ANDROID__=") {
                let v = v.trim();
                if !v.is_empty() {
                    info.android = Some(v.to_string());
                }
            } else if let Some(v) = line.strip_prefix("__SDK__=") {
                if let Ok(num) = v.trim().parse::<u32>() {
                    info.sdk = Some(num);
                }
            } else if line == "__WMSIZE__" {
                section = "wm";
            } else if line == "__IPROUTE__" {
                section = "ip";
            } else if section == "wm" {
                wm_text.push_str(line);
                wm_text.push('\n');
            } else if section == "ip" {
                ip_text.push_str(line);
                ip_text.push('\n');
            }
        }

        if let Some(caps) = RE_OVERRIDE_SIZE
            .captures(&wm_text)
            .or_else(|| RE_PHYSICAL_SIZE.captures(&wm_text))
        {
            if let (Ok(w), Ok(h)) = (caps[1].parse::<u32>(), caps[2].parse::<u32>()) {
                info.size = Some(DeviceSize {
                    width: w,
                    height: h,
                });
            }
        }

        if let Some(caps) = RE_IP_SRC.captures(&ip_text) {
            info.wifi_ip = Some(caps[1].to_string());
        }
    }

    info
}

pub async fn get_wifi_address(serial: &str) -> Option<String> {
    let out = shell(serial, vec!["ip".into(), "route".into()], 10_000)
        .await
        .ok()?;
    if out.code != 0 {
        return None;
    }
    RE_IP_SRC
        .captures(&out.stdout)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_string())
}

pub async fn connect(address: &str) -> Result<String, String> {
    let out = run_adb(vec!["connect".into(), address.to_string()], 15_000).await?;
    let text = format!("{}{}", out.stdout, out.stderr).trim().to_string();
    let lower = text.to_ascii_lowercase();
    let ok = lower.contains("connected to")
        && !lower.contains("cannot")
        && !lower.contains("failed")
        && !lower.contains("unable");
    if !ok {
        return Err(if text.is_empty() {
            format!("无法连接到 {}", address)
        } else {
            text
        });
    }
    Ok(text)
}

pub async fn disconnect(address: Option<&str>) -> Result<String, String> {
    let mut args = vec!["disconnect".to_string()];
    if let Some(addr) = address {
        if !addr.is_empty() {
            args.push(addr.to_string());
        }
    }
    let out = run_adb(args, 10_000).await?;
    Ok(format!("{}{}", out.stdout, out.stderr).trim().to_string())
}

pub async fn pair(address: &str, code: &str) -> Result<String, String> {
    let out = run_adb(
        vec!["pair".into(), address.to_string(), code.to_string()],
        20_000,
    )
    .await?;
    let text = format!("{}{}", out.stdout, out.stderr).trim().to_string();
    if !text.to_ascii_lowercase().contains("successfully paired") {
        return Err(if text.is_empty() {
            "配对失败".to_string()
        } else {
            text
        });
    }
    Ok(text)
}

pub async fn tcpip(serial: &str, port: u16) -> Result<String, String> {
    let out = run_adb(
        vec![
            "-s".into(),
            serial.to_string(),
            "tcpip".into(),
            port.to_string(),
        ],
        15_000,
    )
    .await?;
    let text = format!("{}{}", out.stdout, out.stderr).trim().to_string();
    let lower = text.to_ascii_lowercase();
    if !lower.contains("restarting in tcp mode")
        && (lower.contains("no device") || lower.contains("device offline") || lower.contains("not found"))
    {
        return Err(text);
    }
    Ok(text)
}

pub async fn mdns_services() -> Vec<MdnsService> {
    let Ok(out) = run_adb(vec!["mdns".into(), "services".into()], 8_000).await else {
        return Vec::new();
    };
    parse_mdns_services(&out.stdout)
}

pub fn parse_mdns_services(stdout: &str) -> Vec<MdnsService> {
    let mut list = Vec::new();
    for raw in stdout.lines() {
        let line = raw.trim();
        if line.is_empty() || line.to_ascii_lowercase().starts_with("list of discovered mdns services")
        {
            continue;
        }
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() != 3 {
            continue;
        }
        let name = cols[0].to_string();
        let service_type = cols[1].trim_end_matches('.').to_string();
        let address = cols[2].to_string();
        let (host, port) = if let Some((h, p)) = address.rsplit_once(':') {
            (h.to_string(), p.parse::<u16>().ok())
        } else {
            (address.clone(), None)
        };
        list.push(MdnsService {
            name,
            service_type,
            address,
            host,
            port,
        });
    }
    list
}

pub fn normalize_wireless_address(input: &str) -> Result<String, String> {
    let text = input.trim();
    if text.is_empty() {
        return Err("请输入手机的调试地址，例如 192.168.1.168:5555".to_string());
    }
    if text.chars().all(|c| c.is_ascii_digit() || c == '.') {
        return Ok(format!("{}:5555", text));
    }
    if let Some((host, port)) = text.rsplit_once(':') {
        if !host.is_empty() && !port.is_empty() && port.chars().all(|c| c.is_ascii_digit()) {
            return Ok(text.to_string());
        }
    }
    Err("地址格式应为 IP:端口，例如 192.168.1.168:5555".to_string())
}
