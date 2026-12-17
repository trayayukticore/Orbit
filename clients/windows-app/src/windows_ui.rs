//! Win32 Chrome Windows (`Popover`, `Settings`, `Onboarding`, `History`, `Share`)
//! with Win 11 DWM rounded corners + Acrylic/Mica backdrop (falling back to solid
//! surface on Win 10, transparency-off, or High Contrast) and `WDA_EXCLUDEFROMCAPTURE`.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChromeKind {
    Popover,
    Settings,
    Onboarding,
    History,
    Share,
}

impl ChromeKind {
    pub const fn dip_size(self) -> (i32, i32) {
        match self {
            Self::Popover => (360, 560),
            Self::Settings => (700, 520),
            Self::Onboarding => (720, 700),
            Self::History => (780, 520),
            Self::Share => (480, 270),
        }
    }

    pub const fn html_page(self) -> &'static str {
        match self {
            Self::Popover => "popover.html",
            Self::Settings => "settings.html",
            Self::Onboarding => "onboarding.html",
            Self::History => "history.html",
            Self::Share => "share.html",
        }
    }

    pub const fn title(self) -> &'static str {
        match self {
            Self::Popover => "Orbit",
            Self::Settings => "Orbit Settings",
            Self::Onboarding => "Welcome to Orbit",
            Self::History => "Orbit History",
            Self::Share => "Before Orbit starts",
        }
    }
}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::ffi::c_void;
    use std::sync::mpsc::Sender;

    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::Graphics::Dwm::{
        DWM_SYSTEMBACKDROP_TYPE, DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_WINDOW_CORNER_PREFERENCE,
        DWMSBT_MAINWINDOW, DWMSBT_TRANSIENTWINDOW, DWMWCP_ROUND, DwmSetWindowAttribute,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_READ, RegCloseKey, RegOpenKeyExW, RegQueryValueExW,
    };
    use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
    };
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_USERDATA, GetWindowLongPtrW,
        HWND_TOPMOST, LoadIconW, RegisterClassW, SPI_GETHIGHCONTRAST, SW_HIDE, SW_SHOWNORMAL,
        SWP_NOACTIVATE, SetForegroundWindow, SetWindowDisplayAffinity, SetWindowLongPtrW,
        SetWindowPos, ShowWindow, SystemParametersInfoW, WA_INACTIVE, WDA_EXCLUDEFROMCAPTURE,
        WDA_NONE, WM_ACTIVATE, WM_CLOSE, WM_DPICHANGED, WM_SIZE, WNDCLASSW, WS_CAPTION,
        WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU,
    };
    use windows::core::PCWSTR;

    use crate::webview::WebViewHost;

    pub const WM_HOST_ACTION: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 20;
    pub const WM_POPOVER_DEACTIVATED: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 21;

    struct WindowUserData {
        kind: ChromeKind,
        main_hwnd: HWND,
        webview: Option<WebViewHost>,
    }

    pub struct ChromeWindow {
        pub hwnd: HWND,
        pub kind: ChromeKind,
    }

    impl ChromeWindow {
        pub fn create(
            kind: ChromeKind,
            main_hwnd: HWND,
            transparent_enabled: bool,
            let_model_see: bool,
            tx_actions: Sender<String>,
        ) -> Result<Self, String> {
            let class_name = register_chrome_class();
            let hinst = unsafe { GetModuleHandleW(None) }.unwrap_or_default();
            let (style, ex_style) = match kind {
                ChromeKind::Popover => (WS_POPUP, WS_EX_TOOLWINDOW | WS_EX_TOPMOST),
                _ => (
                    WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX,
                    Default::default(),
                ),
            };
            let (w_dip, h_dip) = kind.dip_size();
            let title_w = wide_z(kind.title());

            let state = Box::new(WindowUserData {
                kind,
                main_hwnd,
                webview: None,
            });
            let state_ptr = Box::into_raw(state);

            let hwnd = unsafe {
                CreateWindowExW(
                    ex_style,
                    PCWSTR(class_name.as_ptr()),
                    PCWSTR(title_w.as_ptr()),
                    style,
                    100,
                    100,
                    w_dip,
                    h_dip,
                    None,
                    None,
                    Some(hinst.into()),
                    Some(state_ptr as *const c_void),
                )
            }
            .map_err(|e| {
                // SAFETY: CreateWindowExW failed so WM_CREATE/WM_NCDESTROY won't free state_ptr unless we do.
                unsafe { drop(Box::from_raw(state_ptr)) };
                format!("CreateWindowExW({}): {e}", kind.title())
            })?;

            // Scale to current monitor DPI.
            let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96) as i32;
            let pw = (w_dip * dpi) / 96;
            let ph = (h_dip * dpi) / 96;
            unsafe {
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    0,
                    0,
                    pw,
                    ph,
                    SWP_NOACTIVATE | windows::Win32::UI::WindowsAndMessaging::SWP_NOMOVE | windows::Win32::UI::WindowsAndMessaging::SWP_NOZORDER,
                );
            }

            let solid = should_use_solid_surface() || !transparent_enabled;
            apply_dwm_chrome(hwnd, kind, solid);
            set_capture_visibility(hwnd, let_model_see);

            let wv = WebViewHost::create(hwnd, kind.html_page(), !solid, move |raw_json| {
                let _ = tx_actions.send(raw_json);
                unsafe {
                    let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                        Some(main_hwnd),
                        WM_HOST_ACTION,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
            })?;

            unsafe {
                let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut WindowUserData;
                if !ptr.is_null() {
                    (*ptr).webview = Some(wv);
                }
            }
            Ok(Self { hwnd, kind })
        }

        pub fn show_at(&self, x: i32, y: i32, w: i32, h: i32) {
            unsafe {
                let z = if self.kind == ChromeKind::Popover {
                    Some(HWND_TOPMOST)
                } else {
                    None
                };
                let _ = SetWindowPos(self.hwnd, z, x, y, w, h, Default::default());
                let _ = ShowWindow(self.hwnd, SW_SHOWNORMAL);
                let _ = SetForegroundWindow(self.hwnd);
                if let Some(wv) = self.webview_ref() {
                    wv.set_visible(true);
                    wv.resize_to_parent(self.hwnd);
                }
            }
        }

        pub fn show_centered(&self) {
            unsafe {
                // Actually center in the monitor work area (was: show at
                // wherever CreateWindowExW left it, 100,100).
                if let Some(work) = work_area(self.hwnd) {
                    let mut rc = windows::Win32::Foundation::RECT::default();
                    if windows::Win32::UI::WindowsAndMessaging::GetWindowRect(self.hwnd, &mut rc)
                        .is_ok()
                    {
                        let w = (rc.right - rc.left).min(work.right - work.left);
                        let h = (rc.bottom - rc.top).min(work.bottom - work.top);
                        let x = work.left + ((work.right - work.left - w) / 2).max(0);
                        let y = work.top + ((work.bottom - work.top - h) / 2).max(0);
                        let _ = SetWindowPos(self.hwnd, None, x, y, w, h, Default::default());
                    }
                }
                let _ = ShowWindow(self.hwnd, SW_SHOWNORMAL);
                let _ = SetForegroundWindow(self.hwnd);
                if let Some(wv) = self.webview_ref() {
                    wv.set_visible(true);
                    wv.resize_to_parent(self.hwnd);
                }
            }
        }

        /// Full-window show filling the monitor work area (first-run
        /// onboarding must be unmissable on first launch, not a tray popover).
        pub fn show_full(&self) {
            unsafe {
                if let Some(work) = work_area(self.hwnd) {
                    let _ = SetWindowPos(
                        self.hwnd,
                        None,
                        work.left,
                        work.top,
                        work.right - work.left,
                        work.bottom - work.top,
                        Default::default(),
                    );
                }
                let _ = ShowWindow(self.hwnd, SW_SHOWNORMAL);
                let _ = SetForegroundWindow(self.hwnd);
                if let Some(wv) = self.webview_ref() {
                    wv.set_visible(true);
                    wv.resize_to_parent(self.hwnd);
                }
            }
        }

        pub fn hide(&self) {
            unsafe {
                if let Some(wv) = self.webview_ref() {
                    wv.set_visible(false);
                }
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
        }

        pub fn send_json(&self, json: &str) {
            if let Some(wv) = self.webview_ref() {
                wv.post_json(json);
            }
        }

        pub fn set_visible_to_model(&self, allow: bool) {
            set_capture_visibility(self.hwnd, allow);
        }

        fn webview_ref(&self) -> Option<&WebViewHost> {
            unsafe {
                let ptr = GetWindowLongPtrW(self.hwnd, GWLP_USERDATA) as *mut WindowUserData;
                (!ptr.is_null())
                    .then(|| (*ptr).webview.as_ref())
                    .flatten()
            }
        }
    }

    impl Drop for ChromeWindow {
        fn drop(&mut self) {
            unsafe {
                let _ = DestroyWindow(self.hwnd);
            }
        }
    }

    pub fn should_use_solid_surface() -> bool {
        let mut hc = HIGHCONTRASTW {
            cbSize: size_of::<HIGHCONTRASTW>() as u32,
            ..Default::default()
        };
        let high_contrast = unsafe {
            SystemParametersInfoW(
                SPI_GETHIGHCONTRAST,
                hc.cbSize,
                Some(&mut hc as *mut _ as *mut c_void),
                Default::default(),
            )
            .is_ok()
                && (hc.dwFlags & HCF_HIGHCONTRASTON).0 != 0
        };
        if high_contrast {
            return true;
        }
        // Check Windows "Transparency effects" setting.
        let sub = wide_z(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
        let val = wide_z("EnableTransparency");
        let mut hkey = HKEY::default();
        unsafe {
            if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(sub.as_ptr()), Some(0), KEY_READ, &mut hkey).is_ok() {
                let mut d = 1u32;
                let mut sz = 4u32;
                let ok = RegQueryValueExW(
                    hkey,
                    PCWSTR(val.as_ptr()),
                    None,
                    None,
                    Some(&mut d as *mut u32 as *mut u8),
                    Some(&mut sz),
                )
                .is_ok();
                let _ = RegCloseKey(hkey);
                if ok && d == 0 {
                    return true;
                }
            }
        }
        false
    }

    fn apply_dwm_chrome(hwnd: HWND, kind: ChromeKind, solid: bool) {
        unsafe {
            let corner = DWMWCP_ROUND;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                &corner as *const _ as *const c_void,
                size_of_val(&corner) as u32,
            );
            if !solid {
                let backdrop: DWM_SYSTEMBACKDROP_TYPE = if kind == ChromeKind::Popover {
                    DWMSBT_TRANSIENTWINDOW
                } else {
                    DWMSBT_MAINWINDOW
                };
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_SYSTEMBACKDROP_TYPE,
                    &backdrop as *const _ as *const c_void,
                    size_of_val(&backdrop) as u32,
                );
            }
        }
    }

    fn set_capture_visibility(hwnd: HWND, allow: bool) {
        unsafe {
            let affinity = if allow { WDA_NONE } else { WDA_EXCLUDEFROMCAPTURE };
            let _ = SetWindowDisplayAffinity(hwnd, affinity);
        }
    }

    fn work_area(hwnd: HWND) -> Option<windows::Win32::Foundation::RECT> {
        unsafe {
            let mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            if mon.is_invalid() {
                return None;
            }
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            GetMonitorInfoW(mon, &mut info).as_bool().then_some(info.rcWork)
        }
    }

    fn register_chrome_class() -> Vec<u16> {
        static ONCE: std::sync::Once = std::sync::Once::new();
        let name = wide_z("OrbitChromeWindow");
        ONCE.call_once(|| {
            let hinst = unsafe { GetModuleHandleW(None) }.unwrap_or_default();
            let hicon = unsafe {
                LoadIconW(Some(hinst.into()), PCWSTR(std::ptr::without_provenance::<u16>(1)))
            }
            .unwrap_or_default();
            let wc = WNDCLASSW {
                lpfnWndProc: Some(chrome_wndproc),
                hInstance: hinst.into(),
                hIcon: hicon,
                lpszClassName: PCWSTR(name.as_ptr()),
                ..Default::default()
            };
            unsafe {
                RegisterClassW(&wc);
            }
        });
        name
    }

    unsafe extern "system" fn chrome_wndproc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        unsafe {
            match msg {
                windows::Win32::UI::WindowsAndMessaging::WM_NCCREATE => {
                    let cs = &*(lparam.0 as *const windows::Win32::UI::WindowsAndMessaging::CREATESTRUCTW);
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
                    LRESULT(1)
                }
                WM_SIZE => {
                    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut WindowUserData;
                    if !ptr.is_null()
                        && let Some(wv) = (*ptr).webview.as_ref()
                    {
                        wv.resize_to_parent(hwnd);
                    }
                    LRESULT(0)
                }
                WM_DPICHANGED => {
                    let suggested = &*(lparam.0 as *const windows::Win32::Foundation::RECT);
                    let _ = SetWindowPos(
                        hwnd,
                        None,
                        suggested.left,
                        suggested.top,
                        suggested.right - suggested.left,
                        suggested.bottom - suggested.top,
                        SWP_NOACTIVATE | windows::Win32::UI::WindowsAndMessaging::SWP_NOZORDER,
                    );
                    LRESULT(0)
                }
                WM_ACTIVATE => {
                    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut WindowUserData;
                    if !ptr.is_null()
                        && (*ptr).kind == ChromeKind::Popover
                        && (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE
                    {
                        let main = (*ptr).main_hwnd;
                        let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                            Some(main),
                            WM_POPOVER_DEACTIVATED,
                            WPARAM(0),
                            LPARAM(0),
                        );
                    }
                    DefWindowProcW(hwnd, msg, wparam, lparam)
                }
                WM_CLOSE => {
                    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut WindowUserData;
                    if !ptr.is_null()
                        && let Some(wv) = (*ptr).webview.as_ref()
                    {
                        wv.set_visible(false);
                    }
                    let _ = ShowWindow(hwnd, SW_HIDE);
                    LRESULT(0)
                }
                windows::Win32::UI::WindowsAndMessaging::WM_NCDESTROY => {
                    let ptr = SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) as *mut WindowUserData;
                    if !ptr.is_null() {
                        drop(Box::from_raw(ptr));
                    }
                    LRESULT(0)
                }
                _ => DefWindowProcW(hwnd, msg, wparam, lparam),
            }
        }
    }

    fn wide_z(s: &str) -> Vec<u16> {
        let mut v: Vec<u16> = s.encode_utf16().collect();
        v.push(0);
        v
    }
}

#[cfg(windows)]
pub use imp::*;
