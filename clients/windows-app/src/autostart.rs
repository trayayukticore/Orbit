//! HKCU Run autostart management honoring Windows `StartupApproved\Run`.

pub const RUN_KEY_PATH: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
pub const STARTUP_APPROVED_PATH: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
pub const VALUE_NAME: &str = "Orbit";

pub fn run_command_line(exe_path: &str) -> String {
    format!("\"{exe_path}\" --background")
}

/// Windows Task Manager stores a 12-byte blob in `StartupApproved\Run`;
/// byte 0 == 2 (or even values < 4) means enabled, 3/7/odd means disabled.
pub fn startup_approved_enabled(blob: &[u8]) -> bool {
    blob.first().is_none_or(|&b| b == 0x02 || b == 0x00 || b % 2 == 0)
}

#[cfg(windows)]
mod imp {
    use super::*;
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_BINARY, REG_SZ, RegCloseKey,
        RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    };
    use windows::core::PCWSTR;

    fn wide_z(s: &str) -> Vec<u16> {
        let mut v: Vec<u16> = s.encode_utf16().collect();
        v.push(0);
        v
    }

    pub fn is_enabled(exe_path: &str) -> bool {
        let expected = run_command_line(exe_path);
        let sub = wide_z(RUN_KEY_PATH);
        let val = wide_z(VALUE_NAME);
        let mut hkey = HKEY::default();
        // SAFETY: registry handle opened and closed within function.
        unsafe {
            if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(sub.as_ptr()), Some(0), KEY_READ, &mut hkey).is_err() {
                return false;
            }
            let mut buf = vec![0u16; 512];
            let mut bytes = (buf.len() * 2) as u32;
            let ok = RegQueryValueExW(
                hkey,
                PCWSTR(val.as_ptr()),
                None,
                None,
                Some(buf.as_mut_ptr() as *mut u8),
                Some(&mut bytes),
            )
            .is_ok();
            let _ = RegCloseKey(hkey);
            if !ok {
                return false;
            }
            let len = (bytes as usize / 2).saturating_sub(1);
            let stored = String::from_utf16_lossy(&buf[..len]);
            if !stored.eq_ignore_ascii_case(&expected) {
                return false;
            }
            let app_sub = wide_z(STARTUP_APPROVED_PATH);
            let mut app_key = HKEY::default();
            if RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(app_sub.as_ptr()),
                Some(0),
                KEY_READ,
                &mut app_key,
            )
            .is_ok()
            {
                let mut blob = [0u8; 32];
                let mut blen = blob.len() as u32;
                let has_blob = RegQueryValueExW(
                    app_key,
                    PCWSTR(val.as_ptr()),
                    None,
                    None,
                    Some(blob.as_mut_ptr()),
                    Some(&mut blen),
                )
                .is_ok();
                let _ = RegCloseKey(app_key);
                if has_blob {
                    return startup_approved_enabled(&blob[..blen as usize]);
                }
            }
            true
        }
    }

    pub fn set_enabled(enabled: bool, exe_path: &str) -> Result<(), String> {
        let sub = wide_z(RUN_KEY_PATH);
        let val = wide_z(VALUE_NAME);
        let mut hkey = HKEY::default();
        // SAFETY: HKCU\...\Run exists on Windows; opened with KEY_SET_VALUE and closed cleanly.
        unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(sub.as_ptr()),
                Some(0),
                KEY_SET_VALUE,
                &mut hkey,
            )
            .ok()
            .map_err(|e| format!("autostart key: {e}"))?;
            let res = if enabled {
                let cmd_w = wide_z(&run_command_line(exe_path));
                let raw = std::slice::from_raw_parts(cmd_w.as_ptr() as *const u8, cmd_w.len() * 2);
                RegSetValueExW(hkey, PCWSTR(val.as_ptr()), Some(0), REG_SZ, Some(raw))
                    .ok()
                    .map_err(|e| format!("autostart set: {e}"))
            } else {
                let _ = RegDeleteValueW(hkey, PCWSTR(val.as_ptr()));
                Ok(())
            };
            let _ = RegCloseKey(hkey);
            if enabled {
                let app_sub = wide_z(STARTUP_APPROVED_PATH);
                let mut app_key = HKEY::default();
                if RegOpenKeyExW(
                    HKEY_CURRENT_USER,
                    PCWSTR(app_sub.as_ptr()),
                    Some(0),
                    KEY_SET_VALUE,
                    &mut app_key,
                )
                .is_ok()
                {
                    let enabled_blob: [u8; 12] = [2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
                    let _ = RegSetValueExW(
                        app_key,
                        PCWSTR(val.as_ptr()),
                        Some(0),
                        REG_BINARY,
                        Some(&enabled_blob),
                    );
                    let _ = RegCloseKey(app_key);
                }
            }
            res
        }
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn is_enabled(_exe_path: &str) -> bool {
        false
    }
    pub fn set_enabled(_enabled: bool, _exe_path: &str) -> Result<(), String> {
        Ok(())
    }
}

pub use imp::{is_enabled, set_enabled};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_background_autostart_and_checks_startup_approved() {
        assert_eq!(
            run_command_line(r"C:\Program Files\Orbit\Orbit.exe"),
            r#""C:\Program Files\Orbit\Orbit.exe" --background"#
        );
        assert!(startup_approved_enabled(&[2, 0, 0, 0]));
        assert!(!startup_approved_enabled(&[3, 0, 0, 0]));
    }
}
