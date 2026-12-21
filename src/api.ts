import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import type {
  ApiResult,
  AppSnapshot,
  CaptureState,
  ControlCheck,
  DevicesPayload,
  LinkInfo,
  LogEntry,
  QrStatus,
  Settings,
  TcpipResult,
} from './types/api';

export const api = {
  snapshot: () => invoke<ApiResult<AppSnapshot>>('app_snapshot'),
  logs: () => invoke<ApiResult<LogEntry[]>>('log_history'),
  exportLogFile: () => invoke<ApiResult<string>>('log_export_file'),
  openLogDir: () => invoke<ApiResult<string>>('log_open_file'),

  adb: {
    refresh: () => invoke<ApiResult<DevicesPayload>>('adb_refresh'),
    connect: (address: string) => invoke<ApiResult<DevicesPayload>>('adb_connect', { address }),
    disconnect: (address?: string) => invoke<ApiResult<string>>('adb_disconnect', { address: address ?? null }),
    pair: (address: string, code: string) =>
      invoke<ApiResult<{ address: string; output: string }>>('adb_pair', { address, code }),
    qrStart: () => invoke<ApiResult<QrStatus>>('adb_qr_start'),
    qrStop: () => invoke<ApiResult<QrStatus>>('adb_qr_stop'),
    tcpip: (port = 5555) => invoke<ApiResult<TcpipResult>>('adb_tcpip', { port }),
  },

  device: {
    select: (serial: string) => invoke<ApiResult<DevicesPayload>>('device_select', { serial }),
    checkControl: (serial?: string) =>
      invoke<ApiResult<ControlCheck>>('device_control', { serial: serial ?? null }),
  },

  settings: {
    patch: (patch: Record<string, unknown>) => invoke<ApiResult<Settings>>('settings_patch', { patch }),
  },

  capture: {
    start: () => invoke<ApiResult<CaptureState>>('capture_start'),
    stop: () => invoke<ApiResult<CaptureState>>('capture_stop'),
    restart: () => invoke<ApiResult<CaptureState>>('capture_restart'),
  },

  video: {
    setPane: (pane: { x: number; y: number; width: number; height: number }, scale: number) =>
      invoke<ApiResult<boolean>>('video_set_pane', { pane, scale }),
  },

  link: {
    inspect: (text: string) => invoke<ApiResult<LinkInfo>>('link_inspect', { text }),
    command: (url: string) =>
      invoke<ApiResult<{ url: string; command: string; args: string[] }>>('link_command', { url }),
    openInBrowser: (url: string) => invoke<ApiResult<string>>('link_open_browser', { url }),
    openInPhone: (url: string) =>
      invoke<ApiResult<{ command: string; output: string }>>('link_open_phone', { url }),
  },

  on: <T>(event: string, cb: (payload: T) => void): Promise<UnlistenFn> =>
    listen<T>(event, (e) => cb(e.payload)),
};
