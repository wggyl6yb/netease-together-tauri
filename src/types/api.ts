export interface ApiResult<T> {
  ok: boolean;
  data: T | null;
  error: string | null;
}

export interface LogEntry {
  time: number;
  level: 'info' | 'warn' | 'error' | 'debug' | string;
  scope: string;
  message: string;
}

export interface LinkHistoryItem {
  url: string;
  time: number;
}

export interface Settings {
  version: number;
  connection: {
    mode: 'usb' | 'wifi';
    wirelessAddress: string;
    serial: string | null;
  };
  audio: {
    mode: 'phone' | 'both' | 'pc';
  };
  video: {
    mode: 'mirror' | 'pc-only' | 'off';
  };
  device: {
    stayAwake: boolean;
    maxSize: number;
    maxFps: number;
  };
  window: {
    embed: boolean;
    width: number;
    height: number;
  };
  link: {
    history: LinkHistoryItem[];
  };
  advanced: {
    extraScrcpyArgs: string;
    logToFile: boolean;
  };
}

export interface ControlCheck {
  serial: string;
  allowed: boolean;
  reason: string;
  raw: string;
  time: number;
}

export interface AdbDevice {
  serial: string;
  state: string;
  stateLabel: string;
  model: string | null;
  modelName: string | null;
  product: string | null;
  transportId: string | null;
  wireless: boolean;
  brand: string | null;
  android: string | null;
  sdk: number | null;
  size: { width: number; height: number } | null;
  wifiIp: string | null;
  control: ControlCheck | null;
}

export interface DevicesPayload {
  devices: AdbDevice[];
  device: AdbDevice | null;
  adbError: string | null;
}

export interface CaptureState {
  running: boolean;
  pid: number | null;
  args: string[];
  embed: 'idle' | 'pending' | 'embedded' | 'external' | 'audio-only' | string;
  title: string | null;
  error: string | null;
  audioMode: string | null;
  videoMode: string | null;
  aspect: number | null;
}

export interface LinkInfo {
  ok: boolean;
  url: string | null;
  netease: boolean;
  message: string;
  command: string | null;
}

export interface QrStatus {
  active: boolean;
  phase: 'idle' | 'waiting' | 'pairing' | 'connecting' | 'connected' | 'paired' | 'error' | 'timeout' | string;
  message: string;
  dataUrl: string | null;
  address: string | null;
}

export interface AppSnapshot {
  settings: Settings;
  device: AdbDevice | null;
  devices: AdbDevice[];
  adbError: string | null;
  capture: CaptureState;
  embed: { supported: boolean; platform: string };
  paths: {
    scrcpyDir: string;
    exists: boolean;
    adb: { path: string; exists: boolean };
    scrcpy: { path: string; exists: boolean };
    server: { path: string; exists: boolean };
  };
  logFilePath: string | null;
  versions: {
    app: string;
    tauri: string;
    arch: string;
    os: string;
  };
}

export interface TcpipResult extends DevicesPayload {
  address: string;
}
