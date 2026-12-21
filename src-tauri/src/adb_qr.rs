use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use qrcode::render::svg;
use qrcode::QrCode;
use rand::Rng;
use tauri::{AppHandle, Emitter};

use crate::adb;
use crate::logger::Logger;
use crate::models::QrStatus;

const SESSION_TIMEOUT: Duration = Duration::from_secs(120);
const CONNECT_DISCOVERY_TIMEOUT: Duration = Duration::from_secs(12);
const POLL_INTERVAL: Duration = Duration::from_secs(1);

fn random_token(len: usize, alphabet: &[u8]) -> String {
    let mut rng = rand::thread_rng();
    (0..len)
        .map(|_| alphabet[rng.gen_range(0..alphabet.len())] as char)
        .collect()
}

fn generate_qr_data_url(payload: &str) -> Result<String, String> {
    let code = QrCode::new(payload.as_bytes()).map_err(|e| format!("生成二维码失败：{}", e))?;
    let svg_xml = code
        .render::<svg::Color>()
        .min_dimensions(210, 210)
        .quiet_zone(true)
        .dark_color(svg::Color("#0b0d12"))
        .light_color(svg::Color("#ffffff"))
        .build();
    Ok(format!(
        "data:image/svg+xml;utf8,{}",
        url_encode_svg(&svg_xml)
    ))
}

fn url_encode_svg(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 64);
    for b in s.bytes() {
        match b {
            b'#' => out.push_str("%23"),
            b'<' => out.push_str("%3C"),
            b'>' => out.push_str("%3E"),
            b'"' => out.push_str("%22"),
            b'\n' | b'\r' => {}
            _ => out.push(b as char),
        }
    }
    out
}

pub struct QrPairManager {
    current: Mutex<QrStatus>,
    cancel_flag: Mutex<Option<Arc<AtomicBool>>>,
}

impl QrPairManager {
    pub fn new() -> Self {
        Self {
            current: Mutex::new(QrStatus::default()),
            cancel_flag: Mutex::new(None),
        }
    }

    #[allow(dead_code)]
    pub fn state(&self) -> QrStatus {
        self.current
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn stop(&self, app: Option<&AppHandle>, silent: bool) -> QrStatus {
        if let Ok(mut flag) = self.cancel_flag.lock() {
            if let Some(f) = flag.take() {
                f.store(true, Ordering::SeqCst);
            }
        }
        let idle = QrStatus::default();
        if let Ok(mut cur) = self.current.lock() {
            *cur = idle.clone();
        }
        if !silent {
            if let Some(a) = app {
                let _ = a.emit("adb:qr-status", idle.clone());
            }
        }
        idle
    }

    pub fn start(
        self: &Arc<Self>,
        app: AppHandle,
        logger: Arc<Logger>,
        on_connected: impl Fn(String) + Send + 'static,
    ) -> Result<QrStatus, String> {
        self.stop(Some(&app), true);

        let service_name = format!("studio-{}", random_token(10, b"abcdefghijklmnopqrstuvwxyz0123456789"));
        let password = random_token(
            12,
            b"ABCDEFGHJKLMNPQRSTUVWXYZabcdefghjkmnpqrstuvwxyz23456789",
        );
        let payload = format!("WIFI:T:ADB;S:{};P:{};;", service_name, password);
        let data_url = generate_qr_data_url(&payload)?;

        let initial = QrStatus {
            active: true,
            phase: "waiting".to_string(),
            message: "请用手机「开发者选项 → 无线调试 → 使用二维码配对设备」扫描上方二维码".to_string(),
            data_url: Some(data_url.clone()),
            address: None,
        };

        {
            let mut cur = self.current.lock().unwrap();
            *cur = initial.clone();
        }

        let cancel = Arc::new(AtomicBool::new(false));
        {
            let mut slot = self.cancel_flag.lock().unwrap();
            *slot = Some(cancel.clone());
        }

        logger.info("adb-qr", format!("开始扫码配对（服务名 {}）", service_name));
        let _ = app.emit("adb:qr-status", initial.clone());

        let manager = Arc::clone(self);
        tauri::async_runtime::spawn(async move {
            let deadline = Instant::now() + SESSION_TIMEOUT;
            let mut phase = "waiting";
            let mut paired_host: Option<String> = None;
            let mut connect_deadline: Option<Instant> = None;

            let emit_status = |m: &QrPairManager, a: &AppHandle, st: QrStatus| {
                if let Ok(mut cur) = m.current.lock() {
                    *cur = st.clone();
                }
                let _ = a.emit("adb:qr-status", st);
            };

            loop {
                tokio::time::sleep(POLL_INTERVAL).await;
                if cancel.load(Ordering::SeqCst) {
                    return;
                }

                if Instant::now() > deadline {
                    logger.warn("adb-qr", "扫码配对已超时");
                    emit_status(
                        &manager,
                        &app,
                        QrStatus {
                            active: false,
                            phase: "timeout".into(),
                            message: "二维码已超时，请点击「重新生成」再试。".into(),
                            data_url: Some(data_url),
                            address: None,
                        },
                    );
                    return;
                }

                let services = adb::mdns_services().await;
                if cancel.load(Ordering::SeqCst) {
                    return;
                }

                if phase == "waiting" {
                    let found = services.iter().find(|s| {
                        s.service_type.contains("_adb-tls-pairing._tcp") && s.name == service_name
                    });
                    let Some(pair_svc) = found else {
                        continue;
                    };

                    logger.info("adb-qr", format!("发现配对广播：{}", pair_svc.address));
                    emit_status(
                        &manager,
                        &app,
                        QrStatus {
                            active: true,
                            phase: "pairing".into(),
                            message: format!("已发现手机（{}），正在配对…", pair_svc.address),
                            data_url: Some(data_url.clone()),
                            address: Some(pair_svc.address.clone()),
                        },
                    );

                    match adb::pair(&pair_svc.address, &password).await {
                        Ok(_) => {
                            paired_host = Some(pair_svc.host.clone());
                            phase = "connecting";
                            connect_deadline = Some(Instant::now() + CONNECT_DISCOVERY_TIMEOUT);
                            logger.info(
                                "adb-qr",
                                format!("配对成功（{}），等待连接服务广播", pair_svc.address),
                            );
                            emit_status(
                                &manager,
                                &app,
                                QrStatus {
                                    active: true,
                                    phase: "connecting".into(),
                                    message: "配对成功！正在自动发现无线调试端口并连接…".into(),
                                    data_url: Some(data_url.clone()),
                                    address: Some(pair_svc.address.clone()),
                                },
                            );
                        }
                        Err(err) => {
                            logger.error("adb-qr", format!("自动配对失败：{}", err));
                            emit_status(
                                &manager,
                                &app,
                                QrStatus {
                                    active: false,
                                    phase: "error".into(),
                                    message: format!("配对失败：{}", err),
                                    data_url: Some(data_url),
                                    address: None,
                                },
                            );
                            return;
                        }
                    }
                } else if phase == "connecting" {
                    let connect_svc = services
                        .iter()
                        .find(|s| {
                            s.service_type.contains("_adb-tls-connect._tcp")
                                && paired_host.as_deref() == Some(s.host.as_str())
                        })
                        .or_else(|| {
                            services
                                .iter()
                                .find(|s| s.service_type.contains("_adb-tls-connect._tcp"))
                        });

                    if let Some(svc) = connect_svc {
                        match adb::connect(&svc.address).await {
                            Ok(_) => {
                                logger.info("adb-qr", format!("扫码连接成功：{}", svc.address));
                                emit_status(
                                    &manager,
                                    &app,
                                    QrStatus {
                                        active: false,
                                        phase: "connected".into(),
                                        message: format!("扫码连接成功：{}", svc.address),
                                        data_url: Some(data_url),
                                        address: Some(svc.address.clone()),
                                    },
                                );
                                on_connected(svc.address.clone());
                            }
                            Err(err) => {
                                logger.warn("adb-qr", format!("自动连接失败：{}", err));
                                emit_status(
                                    &manager,
                                    &app,
                                    QrStatus {
                                        active: false,
                                        phase: "paired".into(),
                                        message: format!(
                                            "配对已完成，但自动连接 {} 失败，请在上方点「连接」。",
                                            svc.address
                                        ),
                                        data_url: Some(data_url),
                                        address: Some(svc.address.clone()),
                                    },
                                );
                            }
                        }
                        return;
                    }

                    if let Some(cd) = connect_deadline {
                        if Instant::now() > cd {
                            logger.warn("adb-qr", "配对成功，但未发现无线调试连接端口");
                            emit_status(
                                &manager,
                                &app,
                                QrStatus {
                                    active: false,
                                    phase: "paired".into(),
                                    message: "配对已成功！未自动发现无线调试端口，请将手机「无线调试」页面显示的 IP:端口 填到上方点击「连接」。".into(),
                                    data_url: Some(data_url),
                                    address: None,
                                },
                            );
                            return;
                        }
                    }
                }
            }
        });

        Ok(initial)
    }
}
