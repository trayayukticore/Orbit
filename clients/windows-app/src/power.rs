//! Power, session lock, and secure desktop (UAC / Ctrl+Alt+Del) monitoring.

pub const SECURE_DESKTOP_MESSAGE: &str =
    "Windows is showing a secure prompt. Orbit can't see or act there; take it from here.";

#[cfg(windows)]
mod imp {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::RemoteDesktop::{NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification};
    use windows::Win32::System::StationsAndDesktops::{CloseDesktop, DESKTOP_CONTROL_FLAGS, OpenInputDesktop};

    pub fn register_session_notifications(hwnd: HWND) {
        // SAFETY: valid top-level HWND.
        unsafe {
            let _ = WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION);
        }
    }

    /// Detects whether Windows switched to a secure desktop (UAC prompt, lock screen,
    /// Ctrl+Alt+Del): `OpenInputDesktop` fails for normal desktop processes there.
    pub fn is_secure_desktop() -> bool {
        // DESKTOP_READOBJECTS = 0x0001
        // SAFETY: opens and immediately closes the input desktop handle when accessible.
        unsafe {
            match OpenInputDesktop(
                DESKTOP_CONTROL_FLAGS(0),
                false,
                windows::Win32::System::StationsAndDesktops::DESKTOP_ACCESS_FLAGS(0x0001),
            ) {
                Ok(h) => {
                    let _ = CloseDesktop(h);
                    false
                }
                Err(_) => true,
            }
        }
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn is_secure_desktop() -> bool {
        false
    }
}

pub use imp::is_secure_desktop;
#[cfg(windows)]
pub use imp::register_session_notifications;
