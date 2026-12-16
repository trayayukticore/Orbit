//! Notification-area tray icon (`Shell_NotifyIconW`, `NOTIFYICON_VERSION_4`)
//! using `(hWnd, uID)` identity, `TaskbarCreated` re-registration, native context
//! menu, and programmatic light/dark state icons (idle/listening/working/paused/error).

use freefall_ui_core::buddy::BuddyState;

#[cfg(windows)]
mod imp {
    use super::*;
    use std::ffi::c_void;
    use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
    use windows::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection,
        DIB_RGB_COLORS, DeleteDC, DeleteObject, GetMonitorInfoW, HBITMAP, HDC,
        MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, MonitorFromRect, SelectObject,
    };
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_READ, RegCloseKey, RegOpenKeyExW, RegQueryValueExW,
    };
    use windows::Win32::UI::Shell::{
        ABM_GETTASKBARPOS, ABE_LEFT, ABE_RIGHT, ABE_TOP, APPBARDATA, NIF_ICON, NIF_MESSAGE,
        NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION,
        NOTIFYICON_VERSION_4, NOTIFYICONDATAW, NOTIFYICONIDENTIFIER, SHAppBarMessage,
        Shell_NotifyIconGetRect, Shell_NotifyIconW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreateIconIndirect, CreatePopupMenu, DestroyIcon, DestroyMenu, GetCursorPos,
        HICON, ICONINFO, MF_SEPARATOR, MF_STRING, RegisterWindowMessageW, SetForegroundWindow,
        TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RETURNCMD, TrackPopupMenu,
    };
    use windows::core::PCWSTR;

    use crate::popover::{PixelRect, TaskbarEdge};

    pub const TRAY_ID: u32 = 1;
    pub const WM_TRAY_CALLBACK: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 10;

    pub const MENU_OPEN: u32 = 1001;
    pub const MENU_UPDATE: u32 = 1002;
    pub const MENU_SETTINGS: u32 = 1003;
    pub const MENU_HISTORY: u32 = 1004;
    pub const MENU_QUIT: u32 = 1005;

    fn wide_z(s: &str) -> Vec<u16> {
        let mut v: Vec<u16> = s.encode_utf16().collect();
        v.push(0);
        v
    }

    pub fn register_taskbar_created() -> u32 {
        let name = wide_z("TaskbarCreated");
        // SAFETY: constant valid string.
        unsafe { RegisterWindowMessageW(PCWSTR(name.as_ptr())) }
    }

    pub fn system_uses_light_theme() -> bool {
        let sub = wide_z(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
        let val = wide_z("SystemUsesLightTheme");
        let mut hkey = HKEY::default();
        // SAFETY: read-only HKCU query; closed cleanly.
        unsafe {
            if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(sub.as_ptr()), Some(0), KEY_READ, &mut hkey).is_err() {
                return false;
            }
            let mut data = 0u32;
            let mut size = size_of::<u32>() as u32;
            let ok = RegQueryValueExW(
                hkey,
                PCWSTR(val.as_ptr()),
                None,
                None,
                Some(&mut data as *mut u32 as *mut u8),
                Some(&mut size),
            )
            .is_ok();
            let _ = RegCloseKey(hkey);
            ok && data != 0
        }
    }

    fn icon_color(state: BuddyState, light_taskbar: bool) -> (u8, u8, u8) {
        match state {
            BuddyState::Idle | BuddyState::Done => {
                if light_taskbar {
                    (0x15, 0x17, 0x1C) // crisp ink on light taskbar
                } else {
                    (0xFF, 0x72, 0x46) // canopy on dark taskbar
                }
            }
            BuddyState::Listening | BuddyState::Thinking | BuddyState::Working => (0xFF, 0x62, 0x33),
            BuddyState::Waiting | BuddyState::Paused => (0xF2, 0xA6, 0x00),
            BuddyState::Error => (0xE3, 0x36, 0x5A),
        }
    }

    /// Embedded 32x32 straight-alpha BGRA pixels for the Orbit tray emblem.
    const TRAY_LOGO_BGRA: &[u8] = include_bytes!("../assets/orbit-tray-32.bgra");

    /// Generates an anti-aliased 32x32 ARGB Orbit tray icon with a state indicator dot.
    fn build_state_icon(state: BuddyState, light_taskbar: bool) -> Option<HICON> {
        let size = 32i32;
        let (cr, cg, cb) = icon_color(state, light_taskbar);
        let show_badge = !matches!(state, BuddyState::Idle | BuddyState::Done);
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size,
                biHeight: -size,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut color_bits: *mut c_void = std::ptr::null_mut();
        let mut mask_bits: *mut c_void = std::ptr::null_mut();
        // SAFETY: creates two top-down 32x32 DIBs, renders Orbit logo + optional state dot, builds HICON, cleans up DIBs.
        unsafe {
            let hdc: HDC = CreateCompatibleDC(None);
            let hbm_color: HBITMAP = CreateDIBSection(
                Some(hdc),
                &bmi,
                DIB_RGB_COLORS,
                &mut color_bits,
                None,
                0,
            )
            .ok()?;
            let hbm_mask: HBITMAP = CreateDIBSection(
                Some(hdc),
                &bmi,
                DIB_RGB_COLORS,
                &mut mask_bits,
                None,
                0,
            )
            .ok()?;
            let prev = SelectObject(hdc, hbm_color.into());
            let pixels = std::slice::from_raw_parts_mut(
                color_bits as *mut u8,
                (size * size * 4) as usize,
            );
            for y in 0..size {
                for x in 0..size {
                    let idx = ((y * size + x) * 4) as usize;
                    let mut b = TRAY_LOGO_BGRA[idx] as f32;
                    let mut g = TRAY_LOGO_BGRA[idx + 1] as f32;
                    let mut r = TRAY_LOGO_BGRA[idx + 2] as f32;
                    let mut a = TRAY_LOGO_BGRA[idx + 3] as f32 / 255.0;

                    if show_badge {
                        let dist = (x as f32 - 25.0).hypot(y as f32 - 25.0);
                        let ring_a = (6.3 - dist).clamp(0.0, 1.0);
                        let fill_a = (4.6 - dist).clamp(0.0, 1.0);
                        if ring_a > 0.0 {
                            // Dark border ring then bright state dot on top.
                            let bg_r = r * a * (1.0 - ring_a) + 14.0 * ring_a;
                            let bg_g = g * a * (1.0 - ring_a) + 18.0 * ring_a;
                            let bg_b = b * a * (1.0 - ring_a) + 28.0 * ring_a;
                            a = a.max(ring_a);
                            r = (bg_r * (1.0 - fill_a) + cr as f32 * fill_a) / a.max(1e-4);
                            g = (bg_g * (1.0 - fill_a) + cg as f32 * fill_a) / a.max(1e-4);
                            b = (bg_b * (1.0 - fill_a) + cb as f32 * fill_a) / a.max(1e-4);
                        }
                    }

                    // Premultiplied BGRA for layered HICON.
                    pixels[idx] = (b * a).clamp(0.0, 255.0) as u8;
                    pixels[idx + 1] = (g * a).clamp(0.0, 255.0) as u8;
                    pixels[idx + 2] = (r * a).clamp(0.0, 255.0) as u8;
                    pixels[idx + 3] = (255.0 * a).clamp(0.0, 255.0) as u8;
                }
            }
            let _ = SelectObject(hdc, prev);
            let _ = DeleteDC(hdc);

            let info = ICONINFO {
                fIcon: true.into(),
                xHotspot: 0,
                yHotspot: 0,
                hbmMask: hbm_mask,
                hbmColor: hbm_color,
            };
            let icon = CreateIconIndirect(&info).ok();
            let _ = DeleteObject(hbm_color.into());
            let _ = DeleteObject(hbm_mask.into());
            icon
        }
    }

    pub struct TrayIcon {
        hwnd: HWND,
        state: BuddyState,
        icon: Option<HICON>,
    }

    impl TrayIcon {
        pub fn new(hwnd: HWND) -> Self {
            Self {
                hwnd,
                state: BuddyState::Idle,
                icon: None,
            }
        }

        pub fn add(&mut self, state: BuddyState, tooltip: &str) {
            self.state = state;
            self.replace_icon();
            let mut nid = self.base_nid(tooltip);
            nid.uFlags |= NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP;
            nid.uCallbackMessage = WM_TRAY_CALLBACK;
            nid.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            // SAFETY: valid NOTIFYICONDATAW pointing to our main HWND and current icon.
            unsafe {
                let _ = Shell_NotifyIconW(NIM_ADD, &nid);
                let _ = Shell_NotifyIconW(NIM_SETVERSION, &nid);
            }
        }

        pub fn update(&mut self, state: BuddyState, tooltip: &str) {
            self.state = state;
            self.replace_icon();
            let mut nid = self.base_nid(tooltip);
            nid.uFlags |= NIF_ICON | NIF_TIP | NIF_SHOWTIP;
            // SAFETY: valid NOTIFYICONDATAW.
            unsafe {
                let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
            }
        }

        pub fn remove(&mut self) {
            let nid = NOTIFYICONDATAW {
                cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: self.hwnd,
                uID: TRAY_ID,
                ..Default::default()
            };
            // SAFETY: valid HWND + uID pair.
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
                if let Some(h) = self.icon.take() {
                    let _ = DestroyIcon(h);
                }
            }
        }

        fn replace_icon(&mut self) {
            let light = system_uses_light_theme();
            let new_icon = build_state_icon(self.state, light);
            // SAFETY: destroys previous icon after replacement.
            unsafe {
                if let Some(old) = self.icon.take() {
                    let _ = DestroyIcon(old);
                }
            }
            self.icon = new_icon;
        }

        fn base_nid(&self, tooltip: &str) -> NOTIFYICONDATAW {
            let mut nid = NOTIFYICONDATAW {
                cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: self.hwnd,
                uID: TRAY_ID,
                hIcon: self.icon.unwrap_or_default(),
                ..Default::default()
            };
            let wide: Vec<u16> = tooltip.encode_utf16().take(127).collect();
            nid.szTip[..wide.len()].copy_from_slice(&wide);
            nid
        }

        pub fn anchor_geometry(&self) -> (PixelRect, PixelRect, TaskbarEdge) {
            let id = NOTIFYICONIDENTIFIER {
                cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
                hWnd: self.hwnd,
                uID: TRAY_ID,
                ..Default::default()
            };
            // SAFETY: Shell_NotifyIconGetRect + GetMonitorInfoW + SHAppBarMessage.
            unsafe {
                let icon_rect = match Shell_NotifyIconGetRect(&id) {
                    Ok(r) => r,
                    Err(_) => {
                        let mut pt = POINT::default();
                        let _ = GetCursorPos(&mut pt);
                        RECT {
                            left: pt.x - 12,
                            top: pt.y - 12,
                            right: pt.x + 12,
                            bottom: pt.y + 12,
                        }
                    }
                };
                let hmon = MonitorFromRect(&icon_rect, MONITOR_DEFAULTTONEAREST);
                let mut mi = MONITORINFO {
                    cbSize: size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                let work = if GetMonitorInfoW(hmon, &mut mi).as_bool() {
                    PixelRect::new(
                        mi.rcWork.left,
                        mi.rcWork.top,
                        mi.rcWork.right,
                        mi.rcWork.bottom,
                    )
                } else {
                    PixelRect::new(0, 0, 1920, 1032)
                };

                let mut abd = APPBARDATA {
                    cbSize: size_of::<APPBARDATA>() as u32,
                    ..Default::default()
                };
                let edge = if SHAppBarMessage(ABM_GETTASKBARPOS, &mut abd) != 0 {
                    match abd.uEdge {
                        ABE_TOP => TaskbarEdge::Top,
                        ABE_LEFT => TaskbarEdge::Left,
                        ABE_RIGHT => TaskbarEdge::Right,
                        _ => TaskbarEdge::Bottom,
                    }
                } else {
                    TaskbarEdge::Bottom
                };
                (
                    PixelRect::new(
                        icon_rect.left,
                        icon_rect.top,
                        icon_rect.right,
                        icon_rect.bottom,
                    ),
                    work,
                    edge,
                )
            }
        }

        pub fn show_context_menu(&self) -> Option<u32> {
            // SAFETY: creates a short-lived Win32 popup menu, tracks selection cleanly, destroys menu.
            unsafe {
                let menu = CreatePopupMenu().ok()?;
                let append = |id: u32, label: &str| {
                    let w = wide_z(label);
                    let _ = AppendMenuW(menu, MF_STRING, id as usize, PCWSTR(w.as_ptr()));
                };
                append(MENU_OPEN, "Open Orbit");
                append(MENU_UPDATE, "Check for Updates…");
                append(MENU_SETTINGS, "Settings…");
                append(MENU_HISTORY, "History");
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
                append(MENU_QUIT, "Quit Orbit");

                let mut pt = POINT::default();
                let _ = GetCursorPos(&mut pt);
                let _ = SetForegroundWindow(self.hwnd);
                let chosen = TrackPopupMenu(
                    menu,
                    TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RETURNCMD,
                    pt.x,
                    pt.y,
                    Some(0),
                    self.hwnd,
                    None,
                );
                let _ = DestroyMenu(menu);
                let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                    Some(self.hwnd),
                    windows::Win32::UI::WindowsAndMessaging::WM_NULL,
                    windows::Win32::Foundation::WPARAM(0),
                    LPARAM(0),
                );
                let _ = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
                if chosen.0 > 0 {
                    Some(chosen.0 as u32)
                } else {
                    None
                }
            }
        }
    }

    impl Drop for TrayIcon {
        fn drop(&mut self) {
            self.remove();
        }
    }
}

#[cfg(windows)]
pub use imp::*;
