#[derive(Debug, Clone, Copy)]
pub struct ScreenRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Debug, Clone)]
pub struct AttachInfo {
    pub aspect: f64,
    #[allow(dead_code)]
    pub width: i32,
    #[allow(dead_code)]
    pub height: i32,
}

#[cfg(target_os = "windows")]
mod imp {
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM, RECT};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowLongW, GetWindowRect, GetWindowTextLengthW,
        GetWindowTextW, GetWindowThreadProcessId, IsWindow, SetWindowLongPtrW, SetWindowLongW,
        SetWindowPos, ShowWindow, GWL_EXSTYLE, GWL_STYLE, GWLP_HWNDPARENT, HWND_TOP,
        SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOZORDER, SWP_SHOWWINDOW, SW_HIDE,
        SW_SHOWNOACTIVATE, WS_CAPTION, WS_CHILD, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
        WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU, WS_THICKFRAME, WS_VISIBLE,
    };

    use super::{AttachInfo, ScreenRect};
    use crate::logger::Logger;

    struct EmbeddedState {
        hwnd: isize,
        visible: bool,
        last_rect: Option<ScreenRect>,
    }

    pub struct Win32Embedder {
        inner: Mutex<Option<EmbeddedState>>,
    }

    struct EnumSearch {
        target_title: String,
        target_pid: Option<u32>,
        found: isize,
    }

    unsafe extern "system" fn enum_windows_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let search = &mut *(lparam as *mut EnumSearch);

        let len = GetWindowTextLengthW(hwnd);
        if len > 0 {
            let mut buf = vec![0u16; (len + 1) as usize];
            let copied = GetWindowTextW(hwnd, buf.as_mut_ptr(), len + 1);
            if copied > 0 {
                let title = String::from_utf16_lossy(&buf[..copied as usize]);
                if title == search.target_title {
                    search.found = hwnd as isize;
                    return 0; // stop enumerating
                }
            }
        }

        if let Some(pid) = search.target_pid {
            let mut win_pid: u32 = 0;
            GetWindowThreadProcessId(hwnd, &mut win_pid);
            if win_pid == pid && len > 0 {
                let mut buf = vec![0u16; (len + 1) as usize];
                let copied = GetWindowTextW(hwnd, buf.as_mut_ptr(), len + 1);
                if copied > 0 {
                    let title = String::from_utf16_lossy(&buf[..copied as usize]);
                    if title.contains(&search.target_title) {
                        search.found = hwnd as isize;
                        return 0;
                    }
                }
            }
        }

        1 // continue enumerating
    }

    fn find_scrcpy_hwnd(title: &str, pid: Option<u32>) -> Option<HWND> {
        let mut search = EnumSearch {
            target_title: title.to_string(),
            target_pid: pid,
            found: 0,
        };
        unsafe {
            EnumWindows(
                Some(enum_windows_proc),
                &mut search as *mut EnumSearch as LPARAM,
            );
        }
        if search.found != 0 {
            Some(search.found as HWND)
        } else {
            None
        }
    }

    impl Win32Embedder {
        pub fn new() -> Self {
            Self {
                inner: Mutex::new(None),
            }
        }

        pub fn supported(&self) -> bool {
            true
        }

        pub fn is_attached(&self) -> bool {
            let guard = self.inner.lock().unwrap();
            if let Some(st) = guard.as_ref() {
                unsafe { IsWindow(st.hwnd as HWND) != 0 }
            } else {
                false
            }
        }

        /// 使用 EnumWindows 轮询等待 scrcpy 窗口句柄出现（最多 50 次，每次 100ms）
        pub fn wait_for_window(
            &self,
            title: &str,
            pid: Option<u32>,
            timeout: Duration,
            is_alive: impl Fn() -> bool,
        ) -> Option<isize> {
            let deadline = Instant::now() + timeout;
            while Instant::now() < deadline {
                if !is_alive() {
                    return None;
                }
                if let Some(hwnd) = find_scrcpy_hwnd(title, pid) {
                    return Some(hwnd as isize);
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            None
        }

        pub fn attach(
            &self,
            title: &str,
            pid: Option<u32>,
            parent_hwnd_raw: isize,
            screen_rect: ScreenRect,
            is_alive: impl Fn() -> bool,
            logger: &Logger,
        ) -> Result<AttachInfo, String> {
            let hwnd_raw = self
                .wait_for_window(title, pid, Duration::from_secs(12), is_alive)
                .ok_or_else(|| format!("在标题 {} 下没有找到 scrcpy 窗口（可能启动失败）", title))?;

            let hwnd = hwnd_raw as HWND;
            let parent = parent_hwnd_raw as HWND;

            let mut win_rect = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            unsafe {
                if GetWindowRect(hwnd, &mut win_rect) == 0 {
                    return Err("读取 scrcpy 窗口尺寸失败".to_string());
                }
            }
            let native_w = (win_rect.right - win_rect.left).max(1);
            let native_h = (win_rect.bottom - win_rect.top).max(1);
            let aspect = native_w as f64 / native_h as f64;

            attach_owned(hwnd, parent, screen_rect, logger);

            let mut guard = self.inner.lock().unwrap();
            *guard = Some(EmbeddedState {
                hwnd: hwnd_raw,
                visible: true,
                last_rect: Some(screen_rect),
            });

            Ok(AttachInfo {
                aspect,
                width: native_w,
                height: native_h,
            })
        }

        pub fn set_bounds(&self, rect: ScreenRect) {
            let mut guard = self.inner.lock().unwrap();
            let Some(st) = guard.as_mut() else {
                return;
            };
            let hwnd = st.hwnd as HWND;
            unsafe {
                if IsWindow(hwnd) == 0 {
                    *guard = None;
                    return;
                }
            }
            st.last_rect = Some(rect);

            let (x, y, w, h) = (rect.x, rect.y, rect.width.max(1), rect.height.max(1));

            let flags = if st.visible {
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW
            } else {
                SWP_NOZORDER | SWP_NOACTIVATE
            };

            unsafe {
                SetWindowPos(hwnd, std::ptr::null_mut(), x, y, w, h, flags);
            }
        }

        pub fn set_visible(&self, visible: bool) {
            let mut guard = self.inner.lock().unwrap();
            let Some(st) = guard.as_mut() else {
                return;
            };
            st.visible = visible;
            let hwnd = st.hwnd as HWND;
            unsafe {
                if IsWindow(hwnd) == 0 {
                    *guard = None;
                    return;
                }
                if visible {
                    ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                    if let Some(rect) = st.last_rect {
                        let (x, y, w, h) =
                            (rect.x, rect.y, rect.width.max(1), rect.height.max(1));
                        SetWindowPos(
                            hwnd,
                            std::ptr::null_mut(),
                            x,
                            y,
                            w,
                            h,
                            SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                        );
                    }
                } else {
                    ShowWindow(hwnd, SW_HIDE);
                }
            }
        }

        pub fn detach(&self, logger: &Logger) {
            let mut guard = self.inner.lock().unwrap();
            let Some(st) = guard.take() else {
                return;
            };
            let hwnd = st.hwnd as HWND;
            unsafe {
                if IsWindow(hwnd) != 0 {
                    // 先隐藏再解除 Owner 关系，避免退出瞬间窗口跳回屏幕中央闪烁
                    ShowWindow(hwnd, SW_HIDE);
                    SetWindowLongPtrW(hwnd, GWLP_HWNDPARENT, 0);
                    logger.info("embed", "已解除 scrcpy 窗口内嵌（Owned 贴合）");
                }
            }
        }
    }

    /// Owned 贴合：不调用跨进程 SetParent，只把 scrcpy 窗口设为无边框 Owned 窗口
    /// （GWLP_HWNDPARENT + WS_EX_TOOLWINDOW），由 Windows 保证其始终位于主窗口上方。
    fn attach_owned(
        hwnd: HWND,
        parent: HWND,
        screen_rect: ScreenRect,
        logger: &Logger,
    ) {
        unsafe {
            let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
            let stripped = style
                & !(WS_CAPTION
                    | WS_THICKFRAME
                    | WS_SYSMENU
                    | WS_MINIMIZEBOX
                    | WS_MAXIMIZEBOX
                    | WS_CHILD);
            let new_style = stripped | WS_POPUP | WS_VISIBLE;
            SetWindowLongW(hwnd, GWL_STYLE, new_style as i32);

            let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            let new_ex_style = (ex_style & !WS_EX_APPWINDOW) | WS_EX_TOOLWINDOW;
            SetWindowLongW(hwnd, GWL_EXSTYLE, new_ex_style as i32);

            SetWindowLongPtrW(hwnd, GWLP_HWNDPARENT, parent as isize);

            SetWindowPos(
                hwnd,
                HWND_TOP,
                screen_rect.x,
                screen_rect.y,
                screen_rect.width.max(1),
                screen_rect.height.max(1),
                SWP_NOACTIVATE | SWP_FRAMECHANGED | SWP_SHOWWINDOW,
            );

            let mut after_rect = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            GetWindowRect(hwnd, &mut after_rect);

            logger.info(
                "embed",
                format!(
                    "Owned 贴合 hwnd=0x{:X} parent=0x{:X} target=({},{},{}x{}) afterRect=({},{})-({},{})",
                    hwnd as usize,
                    parent as usize,
                    screen_rect.x,
                    screen_rect.y,
                    screen_rect.width,
                    screen_rect.height,
                    after_rect.left,
                    after_rect.top,
                    after_rect.right,
                    after_rect.bottom,
                ),
            );
        }

    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use std::time::Duration;

    use super::{AttachInfo, ScreenRect};
    use crate::logger::Logger;

    pub struct Win32Embedder;

    impl Win32Embedder {
        pub fn new() -> Self {
            Self
        }

        pub fn supported(&self) -> bool {
            false
        }

        pub fn is_attached(&self) -> bool {
            false
        }

        #[allow(dead_code)]
        pub fn wait_for_window(
            &self,
            _title: &str,
            _pid: Option<u32>,
            _timeout: Duration,
            _is_alive: impl Fn() -> bool,
        ) -> Option<isize> {
            None
        }

        pub fn attach(
            &self,
            _title: &str,
            _pid: Option<u32>,
            _parent_hwnd_raw: isize,
            _screen_rect: ScreenRect,
            _is_alive: impl Fn() -> bool,
            _logger: &Logger,
        ) -> Result<AttachInfo, String> {
            Err("当前操作系统不支持原生窗口内嵌".to_string())
        }

        pub fn set_bounds(&self, _rect: ScreenRect) {}
        pub fn set_visible(&self, _visible: bool) {}
        pub fn detach(&self, _logger: &Logger) {}
    }
}

pub use imp::Win32Embedder;
