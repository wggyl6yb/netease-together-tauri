import { useEffect, useRef, useState } from 'react';
import { api } from './api';
import type {
  AdbDevice,
  ApiResult,
  CaptureState,
  ControlCheck,
  DevicesPayload,
  LinkInfo,
  LogEntry,
  QrStatus,
  Settings,
} from './types/api';

interface ToastItem {
  id: number;
  message: string;
  kind: 'info' | 'ok' | 'error';
}

const AUDIO_LABELS: Record<Settings['audio']['mode'], string> = {
  phone: '音频：仅手机',
  both: '音频：手机 + PC',
  pc: '音频：仅 PC',
};

const VIDEO_LABELS: Record<Settings['video']['mode'], string> = {
  mirror: '视频：手机 + PC',
  'pc-only': '视频：仅 PC',
  off: '视频：已关闭',
};

const COLLAPSE_KEY = 'ntt:collapsed-cards';

function loadCollapsed(): Set<string> {
  try {
    const raw = localStorage.getItem(COLLAPSE_KEY);
    const parsed = raw ? JSON.parse(raw) : [];
    return new Set(Array.isArray(parsed) ? parsed : []);
  } catch {
    return new Set();
  }
}

function saveCollapsed(set: Set<string>) {
  try {
    localStorage.setItem(COLLAPSE_KEY, JSON.stringify(Array.from(set)));
  } catch {
    /* ignore */
  }
}

function shortenUrl(url: string): string {
  try {
    const parsed = new URL(url);
    const text = `${parsed.hostname}${parsed.pathname}`;
    return text.length > 42 ? `${text.slice(0, 42)}…` : text;
  } catch {
    return url.slice(0, 42);
  }
}

export default function App() {
  const [settings, setSettings] = useState<Settings | null>(null);
  const [devices, setDevices] = useState<AdbDevice[]>([]);
  const [device, setDevice] = useState<AdbDevice | null>(null);
  const [capture, setCapture] = useState<CaptureState>({
    running: false,
    pid: null,
    args: [],
    embed: 'idle',
    title: null,
    error: null,
    audioMode: null,
    videoMode: null,
    aspect: null,
  });
  const [embedSupported, setEmbedSupported] = useState(true);
  const [pathsText, setPathsText] = useState('');
  const [logFilePath, setLogFilePath] = useState('');
  const [versionText, setVersionText] = useState('—');
  const [control, setControl] = useState<ControlCheck | null>(null);
  const [qrStatus, setQrStatus] = useState<QrStatus>({
    active: false,
    phase: 'idle',
    message: '',
    dataUrl: null,
    address: null,
  });
  const [wifiAddress, setWifiAddress] = useState('');
  const [wifiMethod, setWifiMethod] = useState<'address' | 'qr' | 'pair'>('address');
  const [adbBusy, setAdbBusy] = useState<null | 'address' | 'tcpip' | 'pair' | 'qr'>(null);
  const [pairAddress, setPairAddress] = useState('');
  const [pairCode, setPairCode] = useState('');
  const [linkInput, setLinkInput] = useState('');
  const [linkInfo, setLinkInfo] = useState<LinkInfo | null>(null);
  const [pendingRestart, setPendingRestart] = useState(false);
  const [focusMode, setFocusMode] = useState(false);
  const [logExpanded, setLogExpanded] = useState(false);
  const [logs, setLogs] = useState<LogEntry[]>([]);
  const [toasts, setToasts] = useState<ToastItem[]>([]);
  const [collapsed, setCollapsed] = useState<Set<string>>(() => loadCollapsed());

  const videoPaneRef = useRef<HTMLDivElement | null>(null);
  const logLinesRef = useRef<HTMLDivElement | null>(null);
  const wifiInputFocusedRef = useRef(false);
  const toastSeqRef = useRef(1);
  const lastCaptureErrRef = useRef<string | null>(null);
  const captureRunningRef = useRef(false);
  captureRunningRef.current = capture.running;

  const toast = (message: string, kind: ToastItem['kind'] = 'info', timeout = 3600) => {
    const id = toastSeqRef.current++;
    setToasts((prev) => [...prev, { id, message, kind }]);
    window.setTimeout(() => {
      setToasts((prev) => prev.filter((item) => item.id !== id));
    }, timeout);
  };

  async function call<T>(
    promise: Promise<ApiResult<T>>,
    opts?: { silent?: boolean; success?: string },
  ): Promise<T | null> {
    try {
      const res = await promise;
      if (!res || !res.ok || res.data === null) {
        if (!opts?.silent) toast(res?.error ?? '操作失败', 'error');
        return null;
      }
      if (opts?.success) toast(opts.success, 'ok');
      return res.data;
    } catch (e) {
      if (!opts?.silent) toast(String(e), 'error');
      return null;
    }
  }

  const reportPane = () => {
    const el = videoPaneRef.current;
    if (!el) return;
    const rect = el.getBoundingClientRect();
    if (rect.width < 8 || rect.height < 8) return;
    void api.video.setPane(
      { x: rect.x, y: rect.y, width: rect.width, height: rect.height },
      window.devicePixelRatio || 1,
    );
  };

  const applyDevices = (payload: DevicesPayload) => {
    setDevices(payload.devices ?? []);
    setDevice(payload.device ?? null);
    if (payload.device?.control) {
      setControl(payload.device.control);
    }
  };

  const inspectLink = async (text: string) => {
    const data = await call(api.link.inspect(text), { silent: true });
    setLinkInfo(data);
  };

  const patchSettings = async (patch: Record<string, unknown>, restartSensitive = false) => {
    const next = await call(api.settings.patch(patch));
    if (!next) return;
    setSettings(next);
    if (restartSensitive) {
      if (captureRunningRef.current) {
        setPendingRestart(true);
        toast('设置已保存，请点击「重启投屏」使新设置生效', 'info', 4200);
      } else {
        toast('设置已保存，下次开始投屏时生效', 'info', 2600);
      }
    }
  };

  const toggleCard = (id: string) => {
    setCollapsed((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      saveCollapsed(next);
      return next;
    });
  };

  // 初始化与事件订阅
  useEffect(() => {
    const unlisteners: Array<() => void> = [];
    let mounted = true;

    const setup = async () => {
      const subs = await Promise.all([
        api.on<DevicesPayload>('device:status', (payload) => {
          if (mounted) applyDevices(payload);
        }),
        api.on<ControlCheck>('device:control', (payload) => {
          if (mounted) setControl(payload);
        }),
        api.on<CaptureState>('capture:status', (payload) => {
          if (!mounted) return;
          if (payload.error && payload.error !== lastCaptureErrRef.current) {
            toast(payload.error, 'error', 6000);
          }
          lastCaptureErrRef.current = payload.error;
          setCapture(payload);
          window.setTimeout(reportPane, 40);
        }),
        api.on<Settings>('settings:changed', (next) => {
          if (mounted) setSettings(next);
        }),
        api.on<QrStatus>('adb:qr-status', (payload) => {
          if (!mounted) return;
          setQrStatus(payload);
          if (payload.address && !wifiInputFocusedRef.current) {
            setWifiAddress(payload.address);
          }
          if (payload.phase === 'connected' && payload.address) {
            toast(`扫码连接成功：${payload.address}`, 'ok', 4200);
          }
        }),
        api.on<LogEntry>('log', (entry) => {
          if (!mounted) return;
          setLogs((prev) => {
            const next = [...prev, entry];
            return next.length > 300 ? next.slice(next.length - 300) : next;
          });
        }),
      ]);
      unlisteners.push(...subs);

      const snap = await call(api.snapshot());
      if (snap && mounted) {
        setSettings(snap.settings);
        setDevices(snap.devices ?? []);
        setDevice(snap.device ?? null);
        setCapture(snap.capture);
        setEmbedSupported(snap.embed.supported);
        setPathsText(snap.paths.scrcpyDir);
        setLogFilePath(snap.logFilePath ?? '');
        setVersionText(`Tauri ${snap.versions.tauri} · Rust · 系统 WebView2`);
        setControl(snap.device?.control ?? null);
        setWifiAddress(snap.settings.connection.wirelessAddress || snap.device?.wifiIp || '');
      }

      const hist = await call(api.logs(), { silent: true });
      if (hist && mounted) {
        setLogs(hist);
      }

      window.setTimeout(reportPane, 80);
    };

    void setup();
    return () => {
      mounted = false;
      for (const un of unlisteners) un();
    };
  }, []);

  // 日志自动滚动到底部
  useEffect(() => {
    const el = logLinesRef.current;
    if (!el) return;
    if (el.scrollHeight - el.scrollTop - el.clientHeight < 60) {
      el.scrollTop = el.scrollHeight;
    }
  }, [logs, logExpanded]);

  // 链接识别防抖
  useEffect(() => {
    const timer = window.setTimeout(() => {
      if (linkInput.trim()) {
        void inspectLink(linkInput);
      } else {
        setLinkInfo(null);
      }
    }, 200);
    return () => window.clearTimeout(timer);
  }, [linkInput, device?.serial]);

  // 同步 wifiAddress（当未聚焦时）
  useEffect(() => {
    if (!wifiInputFocusedRef.current && settings) {
      const next = settings.connection.wirelessAddress || device?.wifiIp || '';
      if (next && !wifiAddress) setWifiAddress(next);
    }
  }, [settings?.connection.wirelessAddress, device?.wifiIp]);

  // 监听右侧画面容器尺寸变化
  useEffect(() => {
    const el = videoPaneRef.current;
    if (!el) return;
    let timer: number | null = null;
    const schedule = () => {
      if (timer) window.clearTimeout(timer);
      timer = window.setTimeout(() => {
        timer = null;
        reportPane();
      }, 50);
    };
    const observer = new ResizeObserver(schedule);
    observer.observe(el);
    window.addEventListener('resize', schedule);
    return () => {
      observer.disconnect();
      window.removeEventListener('resize', schedule);
      if (timer) window.clearTimeout(timer);
    };
  }, []);

  // 计算 ADB 状态胶囊
  const adbPill = (() => {
    if (!device) {
      if (devices.some((d) => d.state === 'unauthorized')) {
        return { cls: 'warn', text: '未授权' };
      }
      if (devices.length > 0) {
        return { cls: 'warn', text: '设备不可用' };
      }
      return { cls: '', text: '未连接' };
    }
    if (device.state === 'device') return { cls: 'ok', text: '已连接' };
    if (device.state === 'unauthorized') return { cls: 'warn', text: '未授权' };
    return { cls: 'err', text: device.stateLabel || '离线' };
  })();

  const isDeviceReady = device?.state === 'device';
  const isEmbedded = capture.running && capture.embed === 'embedded';
  const qrBusy = ['waiting', 'pairing', 'connecting'].includes(qrStatus.phase);
  const adbBusyAny = adbBusy !== null || qrBusy;

  const selectWifiMethod = async (method: 'address' | 'qr' | 'pair') => {
    if (adbBusyAny || method === wifiMethod) return;
    if (qrStatus.phase !== 'idle') {
      const stopped = await call(api.adb.qrStop(), { silent: true });
      if (stopped) setQrStatus(stopped);
    }
    setWifiMethod(method);
  };

  const handleStartStop = async () => {
    if (capture.running) {
      await call(api.capture.stop());
      return;
    }
    setPendingRestart(false);
    await call(api.capture.start());
    window.setTimeout(reportPane, 80);
  };

  const handleRestart = async () => {
    setPendingRestart(false);
    await call(api.capture.restart());
    window.setTimeout(reportPane, 80);
  };

  return (
    <div id="app" className={focusMode ? 'focus-mode' : ''}>
      <aside id="sidebar">
        <div className="brand">
          <div className="logo">♪</div>
          <div className="brand-text">
            <h1>PC 网易云一起听</h1>
            <p>Rust + Tauri 2 · 系统 WebView2</p>
          </div>
        </div>

        <div className="cards">
          {/* 卡片 1：ADB 连接 */}
          <section className={`card ${collapsed.has('card-adb') ? 'collapsed' : ''}`}>
            <header className="card-head collapsible" onClick={() => toggleCard('card-adb')} title="点击折叠/展开">
              <div className="card-title-group">
                <span className="collapse-chevron" aria-hidden="true" />
                <h2>ADB 连接</h2>
              </div>
              <span className={`pill ${adbPill.cls}`}>
                <i className="dot" />
                <span>{adbPill.text}</span>
              </span>
            </header>

            <div className="card-body">
              <div className="field-row">
                <select
                  className="select"
                  aria-label="选择设备"
                  value={device?.serial ?? ''}
                  onChange={async (e) => {
                    const serial = e.target.value;
                    if (!serial) return;
                    const data = await call(api.device.select(serial));
                    if (data) applyDevices(data);
                  }}
                >
                  {devices.length === 0 ? (
                    <option value="">没有检测到设备</option>
                  ) : (
                    devices.map((item) => (
                      <option key={item.serial} value={item.serial}>
                        {(item.modelName || item.serial) + ' · ' + item.stateLabel}
                      </option>
                    ))
                  )}
                </select>
                <button
                  className="icon-btn"
                  title="刷新设备列表"
                  onClick={async () => {
                    const data = await call(api.adb.refresh(), { success: '设备列表已刷新' });
                    if (data) applyDevices(data);
                  }}
                >
                  ⟳
                </button>
              </div>

              <div className="kv">
                <span>型号</span>
                <b>{device ? [device.brand, device.modelName].filter(Boolean).join(' ') || '—' : '—'}</b>
              </div>
              <div className="kv">
                <span>系统</span>
                <b>
                  {device?.android
                    ? `Android ${device.android}${device.sdk ? `（API ${device.sdk}）` : ''}`
                    : '—'}
                </b>
              </div>
              <div className="kv">
                <span>无线地址</span>
                <b>{device?.wifiIp ?? '—'}</b>
              </div>

              <div className="seg">
                <button
                  type="button"
                  className={settings?.connection.mode !== 'wifi' ? 'active' : ''}
                  disabled={adbBusyAny}
                  onClick={() => {
                    void patchSettings({ connection: { mode: 'usb' } });
                    void api.adb.qrStop();
                    setQrStatus({
                      active: false,
                      phase: 'idle',
                      message: '',
                      dataUrl: null,
                      address: null,
                    });
                  }}
                >
                  USB 有线
                </button>
                <button
                  type="button"
                  className={settings?.connection.mode === 'wifi' ? 'active' : ''}
                  disabled={adbBusyAny}
                  onClick={() => void patchSettings({ connection: { mode: 'wifi' } })}
                >
                  无线
                </button>
              </div>

              {settings?.connection.mode === 'wifi' && (
                <div className="wifi-panel">
                  <div className="seg wifi-methods" role="tablist" aria-label="无线 ADB 连接方式">
                    <button
                      type="button"
                      role="tab"
                      aria-selected={wifiMethod === 'address'}
                      className={wifiMethod === 'address' ? 'active' : ''}
                      disabled={adbBusyAny && wifiMethod !== 'address'}
                      onClick={() => void selectWifiMethod('address')}
                    >
                      调试地址
                    </button>
                    <button
                      type="button"
                      role="tab"
                      aria-selected={wifiMethod === 'qr'}
                      className={wifiMethod === 'qr' ? 'active' : ''}
                      disabled={adbBusyAny && wifiMethod !== 'qr'}
                      onClick={() => void selectWifiMethod('qr')}
                    >
                      扫码连接
                    </button>
                    <button
                      type="button"
                      role="tab"
                      aria-selected={wifiMethod === 'pair'}
                      className={wifiMethod === 'pair' ? 'active' : ''}
                      disabled={adbBusyAny && wifiMethod !== 'pair'}
                      onClick={() => void selectWifiMethod('pair')}
                    >
                      配对码
                    </button>
                  </div>

                  {wifiMethod === 'address' && (
                    <div className="wifi-method-panel" role="tabpanel">
                      <label className="field">
                        <span>调试地址（手机「无线调试」页面显示的 IP:端口）</span>
                        <input
                          className="input"
                          placeholder="192.168.1.168:5555"
                          spellCheck={false}
                          disabled={adbBusyAny}
                          value={wifiAddress}
                          onFocus={() => {
                            wifiInputFocusedRef.current = true;
                          }}
                          onBlur={() => {
                            wifiInputFocusedRef.current = false;
                          }}
                          onChange={(e) => setWifiAddress(e.target.value)}
                        />
                      </label>
                      <div className="btn-row">
                        <button
                          className="btn"
                          disabled={adbBusyAny || !wifiAddress.trim()}
                          onClick={async () => {
                            setAdbBusy('address');
                            try {
                              const data = await call(api.adb.connect(wifiAddress.trim()), {
                                success: '无线连接成功',
                              });
                              if (data) applyDevices(data);
                            } finally {
                              setAdbBusy(null);
                            }
                          }}
                        >
                          连接
                        </button>
                        <button
                          className="btn ghost"
                          title="需要先用 USB 连接，把 USB 调试切换为无线调试"
                          disabled={adbBusyAny}
                          onClick={async () => {
                            setAdbBusy('tcpip');
                            try {
                              const data = await call(api.adb.tcpip(5555), {
                                success: '已切换为无线调试',
                              });
                              if (data) {
                                setWifiAddress(data.address);
                                applyDevices(data);
                              }
                            } finally {
                              setAdbBusy(null);
                            }
                          }}
                        >
                          USB 转无线
                        </button>
                      </div>
                    </div>
                  )}

                  {wifiMethod === 'qr' && (
                    <div className="wifi-method-panel" role="tabpanel">
                      {qrStatus.phase === 'idle' ? (
                        <>
                          <p className="wifi-hint">
                            适用于 Android 11+：用手机「开发者选项 → 无线调试 → 使用二维码配对设备」扫描后自动配对并连接。
                          </p>
                          <button
                            className="btn"
                            disabled={adbBusyAny}
                            onClick={async () => {
                              setAdbBusy('qr');
                              try {
                                const data = await call(api.adb.qrStart());
                                if (data) setQrStatus(data);
                              } finally {
                                setAdbBusy(null);
                              }
                            }}
                          >
                            生成二维码并开始扫码配对
                          </button>
                        </>
                      ) : (
                        <div className="qr-panel">
                          <div className="qr-frame">
                            {qrStatus.dataUrl && (
                              <img src={qrStatus.dataUrl} alt="ADB 无线调试配对二维码" />
                            )}
                          </div>
                          <p
                            className={`qr-status ${
                              qrStatus.phase === 'connected' || qrStatus.phase === 'paired'
                                ? 'ok'
                                : qrStatus.phase === 'error' || qrStatus.phase === 'timeout'
                                  ? 'err'
                                  : ''
                            }`}
                          >
                            {qrStatus.message}
                          </p>
                          <div className="btn-row">
                            <button
                              className="btn ghost"
                              type="button"
                              disabled={adbBusyAny}
                              onClick={async () => {
                                setAdbBusy('qr');
                                try {
                                  const data = await call(api.adb.qrStart());
                                  if (data) setQrStatus(data);
                                } finally {
                                  setAdbBusy(null);
                                }
                              }}
                            >
                              重新生成
                            </button>
                            <button
                              className="btn ghost"
                              type="button"
                              onClick={async () => {
                                const data = await call(api.adb.qrStop());
                                if (data) setQrStatus(data);
                              }}
                            >
                              关闭
                            </button>
                          </div>
                        </div>
                      )}
                    </div>
                  )}

                  {wifiMethod === 'pair' && (
                    <div className="wifi-method-panel" role="tabpanel">
                      <label className="field">
                        <span>配对地址（「使用配对码配对设备」中显示的 IP:端口）</span>
                        <input
                          className="input"
                          placeholder="192.168.1.168:37123"
                          spellCheck={false}
                          disabled={adbBusyAny}
                          value={pairAddress}
                          onChange={(e) => setPairAddress(e.target.value)}
                        />
                      </label>
                      <label className="field">
                        <span>配对码（6 位数字）</span>
                        <input
                          className="input"
                          placeholder="6 位数字"
                          inputMode="numeric"
                          spellCheck={false}
                          disabled={adbBusyAny}
                          value={pairCode}
                          onChange={(e) => setPairCode(e.target.value)}
                        />
                      </label>
                      <button
                        className="btn"
                        disabled={adbBusyAny || !pairAddress.trim() || !pairCode.trim()}
                        onClick={async () => {
                          setAdbBusy('pair');
                          try {
                            const data = await call(
                              api.adb.pair(pairAddress.trim(), pairCode.trim()),
                              { success: '配对成功，请切到「调试地址」填写无线调试的 IP:端口并连接' },
                            );
                            if (data) {
                              setWifiMethod('address');
                            }
                          } finally {
                            setAdbBusy(null);
                          }
                        }}
                      >
                        配对
                      </button>
                    </div>
                  )}
                </div>
              )}

              <div className="btn-row">
                <button
                  className="btn ghost danger"
                  onClick={async () => {
                    await call(api.adb.disconnect(device?.wireless ? device.serial : undefined), {
                      success: '已断开',
                    });
                    const data = await call(api.adb.refresh(), { silent: true });
                    if (data) applyDevices(data);
                  }}
                >
                  断开连接
                </button>
              </div>
            </div>
          </section>

          {/* 卡片 2：一起听链接 */}
          <section className={`card ${collapsed.has('card-link') ? 'collapsed' : ''}`}>
            <header className="card-head collapsible" onClick={() => toggleCard('card-link')} title="点击折叠/展开">
              <div className="card-title-group">
                <span className="collapse-chevron" aria-hidden="true" />
                <h2>一起听链接</h2>
              </div>
              <span className="hint">粘贴分享文案即可</span>
            </header>

            <div className="card-body">
              <textarea
                className="input textarea"
                rows={2}
                placeholder="https://st.music.163.com/listen-together/multishare/index.html?roomId=…&inviterUid=…&isFLT=false"
                spellCheck={false}
                value={linkInput}
                onChange={(e) => setLinkInput(e.target.value)}
              />

              <div
                className={`link-status ${linkInfo ? (linkInfo.ok ? 'ok' : 'err') : ''}`}
              >
                {!linkInfo
                  ? '还没有识别到链接'
                  : linkInfo.ok
                    ? `${linkInfo.netease ? '✅' : 'ℹ️'} ${linkInfo.message}`
                    : linkInfo.message}
              </div>

              {linkInfo?.ok && linkInfo.url && (
                <>
                  <div className="link-url" title={linkInfo.url}>
                    {linkInfo.url}
                  </div>
                  <details className="command-box">
                    <summary>查看实际执行的 adb 命令</summary>
                    <pre className="command">{linkInfo.command ?? '（先连接设备）'}</pre>
                  </details>
                </>
              )}

              <div className="btn-row">
                <button
                  className="btn primary"
                  disabled={!linkInfo?.ok || !linkInfo.url || !isDeviceReady}
                  onClick={async () => {
                    if (!linkInfo?.url) return;
                    await call(api.link.openInPhone(linkInfo.url), { success: '已在手机上打开' });
                  }}
                >
                  在手机上打开
                </button>
                <button
                  className="btn ghost"
                  disabled={!linkInfo?.ok || !linkInfo.url}
                  onClick={async () => {
                    if (!linkInfo?.url) return;
                    await call(api.link.openInBrowser(linkInfo.url), { success: '已在默认浏览器打开' });
                  }}
                >
                  在电脑浏览器打开
                </button>
              </div>

              {settings && settings.link.history.length > 0 && (
                <div className="history">
                  {settings.link.history.slice(0, 5).map((item) => (
                    <button
                      key={item.url}
                      className="chip"
                      title={item.url}
                      onClick={() => setLinkInput(item.url)}
                    >
                      {shortenUrl(item.url)}
                    </button>
                  ))}
                </div>
              )}
            </div>
          </section>

          {/* 卡片 3：设置 */}
          <section className={`card ${collapsed.has('card-settings') ? 'collapsed' : ''}`}>
            <header
              className="card-head collapsible"
              onClick={() => toggleCard('card-settings')}
              title="点击折叠/展开"
            >
              <div className="card-title-group">
                <span className="collapse-chevron" aria-hidden="true" />
                <h2>设置</h2>
              </div>
              <span className="hint">改动需重启投屏生效</span>
            </header>

            <div className="card-body">
              {capture.running && pendingRestart && (
                <div className="restart-banner">
                  <span>投屏参数已修改，需重启投屏后生效</span>
                  <button className="btn primary compact-btn" type="button" onClick={handleRestart}>
                    立即重启
                  </button>
                </div>
              )}

              <div className="setting-block">
                <div className="setting-title">音频输出</div>
                <div className="seg vertical">
                  <button
                    type="button"
                    className={settings?.audio.mode === 'phone' ? 'active' : ''}
                    onClick={() => void patchSettings({ audio: { mode: 'phone' } }, true)}
                  >
                    <b>仅手机</b>
                    <small>不采集声音，声音只从手机出（推荐）</small>
                  </button>
                  <button
                    type="button"
                    className={settings?.audio.mode === 'both' ? 'active' : ''}
                    onClick={() => void patchSettings({ audio: { mode: 'both' } }, true)}
                  >
                    <b>手机 + PC 同时</b>
                    <small>手机和电脑同时出声，需 Android 11+</small>
                  </button>
                  <button
                    type="button"
                    className={settings?.audio.mode === 'pc' ? 'active' : ''}
                    onClick={() => void patchSettings({ audio: { mode: 'pc' } }, true)}
                  >
                    <b>仅 PC</b>
                    <small>手机会被静音，声音只从电脑出</small>
                  </button>
                </div>
              </div>

              <div className="setting-block">
                <div className="setting-title">视频画面</div>
                <div className="seg vertical">
                  <button
                    type="button"
                    className={settings?.video.mode === 'mirror' ? 'active' : ''}
                    onClick={() => void patchSettings({ video: { mode: 'mirror' } }, true)}
                  >
                    <b>手机 + PC 同步显示</b>
                    <small>手机屏幕保持点亮，PC 同步镜像</small>
                  </button>
                  <button
                    type="button"
                    className={settings?.video.mode === 'pc-only' ? 'active' : ''}
                    onClick={() => void patchSettings({ video: { mode: 'pc-only' } }, true)}
                  >
                    <b>仅 PC 显示</b>
                    <small>启动后关闭手机屏幕，只留电脑画面</small>
                  </button>
                  <button
                    type="button"
                    className={settings?.video.mode === 'off' ? 'active' : ''}
                    onClick={() => void patchSettings({ video: { mode: 'off' } }, true)}
                  >
                    <b>关闭视频</b>
                    <small>不投屏，只处理音频</small>
                  </button>
                </div>
              </div>

              <div className="setting-block">
                <div className="setting-title">手机行为</div>
                <label className="switch-row">
                  <span>
                    阻止手机休眠
                    <small>投屏期间保持屏幕常亮</small>
                  </span>
                  <input
                    type="checkbox"
                    className="switch"
                    checked={settings?.device.stayAwake ?? true}
                    onChange={(e) =>
                      void patchSettings({ device: { stayAwake: e.target.checked } }, true)
                    }
                  />
                </label>
                <label className="switch-row">
                  <span>
                    画面内嵌到窗口
                    <small>关闭则用 scrcpy 独立窗口</small>
                  </span>
                  <input
                    type="checkbox"
                    className="switch"
                    disabled={!embedSupported}
                    checked={settings?.window.embed ?? true}
                    onChange={(e) =>
                      void patchSettings({ window: { embed: e.target.checked } }, true)
                    }
                  />
                </label>

                <div className="inline-row">
                  <label className="field compact">
                    <span>分辨率上限</span>
                    <select
                      className="select"
                      value={settings?.device.maxSize ?? 0}
                      onChange={(e) =>
                        void patchSettings({ device: { maxSize: Number(e.target.value) } }, true)
                      }
                    >
                      <option value={0}>原始</option>
                      <option value={1920}>1920</option>
                      <option value={1080}>1080</option>
                      <option value={720}>720</option>
                    </select>
                  </label>
                  <label className="field compact">
                    <span>帧率上限</span>
                    <select
                      className="select"
                      value={settings?.device.maxFps ?? 0}
                      onChange={(e) =>
                        void patchSettings({ device: { maxFps: Number(e.target.value) } }, true)
                      }
                    >
                      <option value={0}>默认</option>
                      <option value={60}>60</option>
                      <option value={30}>30</option>
                    </select>
                  </label>
                </div>
              </div>

              <div className="setting-block">
                <div className="setting-title">屏幕操作权限</div>
                <p
                  className={`control-status ${control ? (control.allowed ? 'ok' : 'err') : ''}`}
                >
                  {!control
                    ? '尚未检测。检测会向手机发送一个无副作用的空按键事件。'
                    : `${control.allowed ? '✅ 有操作权限：' : '⛔ 没有操作权限：'}${control.reason}`}
                </p>
                <button
                  className="btn ghost"
                  onClick={async () => {
                    if (!isDeviceReady) {
                      toast('请先连接设备', 'error');
                      return;
                    }
                    const data = await call(api.device.checkControl(device?.serial));
                    if (data) setControl(data);
                  }}
                >
                  检测手机是否允许操作屏幕
                </button>
              </div>
            </div>
          </section>
        </div>

        <footer className="sidebar-foot">
          <span title={`scrcpy 目录：${pathsText}`}>{versionText}</span>
          <button
            className="link-btn"
            type="button"
            onClick={async () => {
              try {
                await navigator.clipboard.writeText(pathsText);
                toast('已复制 scrcpy 目录路径', 'ok');
              } catch {
                toast('复制失败', 'error');
              }
            }}
          >
            复制路径
          </button>
        </footer>
      </aside>

      <main id="stage">
        <header id="stage-head">
          <div className="stage-device">
            <i
              className="dot"
              style={{ background: isDeviceReady ? 'var(--ok)' : 'var(--muted-2)' }}
            />
            <span id="stage-device-text">
              {device
                ? `${device.modelName ?? device.serial}${device.android ? ` · Android ${device.android}` : ''}`
                : '未连接设备'}
            </span>
            {settings && (
              <span className="mode-chips">
                <span className="mode-chip">{AUDIO_LABELS[settings.audio.mode]}</span>
                <span className="mode-chip">{VIDEO_LABELS[settings.video.mode]}</span>
              </span>
            )}
          </div>
          <div className="stage-actions">
            <button
              className={`btn ${capture.running ? 'ghost danger' : 'primary'}`}
              disabled={!capture.running && !isDeviceReady}
              onClick={handleStartStop}
            >
              {capture.running ? '停止投屏' : '开始投屏'}
            </button>
            <button
              className={`btn ghost ${capture.running && pendingRestart ? 'needs-restart' : ''}`}
              disabled={!capture.running}
              onClick={handleRestart}
            >
              {capture.running && pendingRestart ? '重启投屏 •' : '重启投屏'}
            </button>
            <button
              className="icon-btn"
              title="专注模式（隐藏左侧栏）"
              onClick={() => {
                setFocusMode((v) => !v);
                window.setTimeout(reportPane, 120);
              }}
            >
              ⤢
            </button>
          </div>
        </header>

        <div id="stage-body">
          <div
            id="video-pane"
            ref={videoPaneRef}
            className={isEmbedded ? 'embedded' : ''}
          >
            <div className={`video-placeholder ${isEmbedded ? 'hidden' : ''}`}>
              {!capture.running ? (
                <>
                  <div className="ph-icon">📱</div>
                  <h3>还没有开始投屏</h3>
                  <p>点右上角「开始投屏」，手机画面会显示在这里；声音按左侧「音频输出」设置播放。</p>
                </>
              ) : capture.embed === 'audio-only' ? (
                <>
                  <div className="ph-icon">🎧</div>
                  <h3>仅音频模式运行中</h3>
                  <p>当前已关闭视频画面，只按左侧「音频输出」设置转发音频。</p>
                </>
              ) : capture.embed === 'external' ? (
                <>
                  <div className="ph-icon">🪟</div>
                  <h3>已用独立窗口显示画面</h3>
                  <p>{capture.error || '当前环境无法把 scrcpy 窗口内嵌进来，画面在单独的 scrcpy 窗口里。'}</p>
                </>
              ) : (
                <>
                  <div className="ph-icon">⏳</div>
                  <h3>正在启动 scrcpy…</h3>
                  <p>首次连接会向手机推送 scrcpy-server 并启动采集，通常需要 1–3 秒。</p>
                </>
              )}
            </div>
            {capture.running && (
              <div className="video-badge">
                {capture.embed === 'embedded' ? 'scrcpy 已内嵌（Owned）' : 'scrcpy 画面'}
              </div>
            )}
          </div>
        </div>

        <footer id="logbar" className={logExpanded ? 'expanded' : ''}>
          <div className="log-head">
            <span title={logFilePath || undefined}>运行日志（{logs.length}）</span>
            <div className="log-actions">
              <label className="log-file-toggle" title={logFilePath || '实时写入 logs/app.log'}>
                <input
                  type="checkbox"
                  checked={settings?.advanced.logToFile ?? false}
                  onChange={(e) =>
                    void patchSettings({ advanced: { logToFile: e.target.checked } })
                  }
                />
                <span>写入文件</span>
              </label>
              <button
                className="link-btn"
                type="button"
                title={logFilePath ? `导出到 ${logFilePath}` : '导出当前日志到文件'}
                onClick={async () => {
                  const p = await call(api.exportLogFile(), { success: '日志已导出到文件' });
                  if (p) setLogFilePath(p);
                }}
              >
                导出文件
              </button>
              <button
                className="link-btn"
                type="button"
                title="打开日志文件所在目录"
                onClick={() => void call(api.openLogDir())}
              >
                打开目录
              </button>
              <button
                className="link-btn"
                type="button"
                onClick={() => setLogExpanded((v) => !v)}
              >
                {logExpanded ? '收起' : '展开'}
              </button>
              <button className="link-btn" type="button" onClick={() => setLogs([])}>
                清空
              </button>
            </div>
          </div>
          <div className="log-lines" ref={logLinesRef}>
            {logs.map((entry, idx) => (
              <div key={`${entry.time}-${idx}`} className={`log-line ${entry.level}`}>
                <time>
                  {new Date(entry.time).toLocaleTimeString('zh-CN', { hour12: false })}
                </time>
                <span className="scope">{entry.scope}</span>
                <span>{entry.message}</span>
              </div>
            ))}
          </div>
        </footer>
      </main>

      <div id="toasts">
        {toasts.map((item) => (
          <div key={item.id} className={`toast ${item.kind}`}>
            {item.message}
          </div>
        ))}
      </div>
    </div>
  );
}
