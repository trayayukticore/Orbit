//! Single-file self-extracting installer and uninstaller for Orbit (Windows x64).
//!
//! Trailer format (last 24 bytes of `Orbit-Setup-<ver>-x64.exe`):
//!   - `0..8`:   u64 little-endian `payload_offset` (also the standalone uninstaller stub size)
//!   - `8..16`:  u64 little-endian `payload_len` (compressed ZIP archive size)
//!   - `16..24`: magic bytes `b"ORBITSFX"`
//!
//! Double-clicking runs the GUI installer (`windows_subsystem = "windows"`).
//! Supports `--version`, `--silent`, `--dir <path>`, `--no-launch`, `--no-shortcuts`,
//! `--uninstall`, and `--purge`.

#![cfg_attr(not(test), windows_subsystem = "windows")]

use std::path::{Path, PathBuf};

pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const TRAILER_MAGIC: &[u8; 8] = b"ORBITSFX";
pub const TRAILER_LEN: usize = 24;
pub const UNINSTALL_REG_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Orbit";
pub const RUN_REG_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
pub const WEBVIEW2_CLIENT_GUID: &str = "{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SetupAction {
    Version,
    Install,
    Uninstall,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetupOptions {
    pub action: SetupAction,
    pub silent: bool,
    pub install_dir: Option<PathBuf>,
    pub launch: bool,
    pub shortcuts: bool,
    pub purge: bool,
}

impl Default for SetupOptions {
    fn default() -> Self {
        Self {
            action: SetupAction::Install,
            silent: false,
            install_dir: None,
            launch: true,
            shortcuts: true,
            purge: false,
        }
    }
}

pub fn parse_args<I>(args: I) -> Result<SetupOptions, String>
where
    I: IntoIterator,
    I::Item: AsRef<str>,
{
    let mut opts = SetupOptions::default();
    let mut it = args.into_iter();
    while let Some(raw) = it.next() {
        let arg = raw.as_ref();
        match arg {
            "--version" | "-V" => {
                opts.action = SetupAction::Version;
            }
            "--silent" | "/S" | "-S" | "/quiet" => {
                opts.silent = true;
            }
            "--no-launch" => {
                opts.launch = false;
            }
            "--no-shortcuts" => {
                opts.shortcuts = false;
            }
            "--uninstall" => {
                opts.action = SetupAction::Uninstall;
            }
            "--purge" => {
                opts.purge = true;
            }
            "--dir" => {
                let next = it.next().ok_or_else(|| "Missing path after --dir".to_string())?;
                let trimmed = next.as_ref().trim();
                if trimmed.is_empty() {
                    return Err("Empty path passed to --dir".into());
                }
                opts.install_dir = Some(PathBuf::from(trimmed));
            }
            other if other.starts_with("--dir=") => {
                let val = other.trim_start_matches("--dir=").trim();
                if val.is_empty() {
                    return Err("Empty path passed to --dir=".into());
                }
                opts.install_dir = Some(PathBuf::from(val));
            }
            other => {
                return Err(format!("Unknown installer option: {other}"));
            }
        }
    }
    Ok(opts)
}

pub fn encode_trailer(payload_offset: u64, payload_len: u64) -> [u8; TRAILER_LEN] {
    let mut buf = [0u8; TRAILER_LEN];
    buf[0..8].copy_from_slice(&payload_offset.to_le_bytes());
    buf[8..16].copy_from_slice(&payload_len.to_le_bytes());
    buf[16..24].copy_from_slice(TRAILER_MAGIC);
    buf
}

pub fn parse_trailer(file_len: u64, tail: &[u8]) -> Result<(u64, u64), String> {
    if tail.len() != TRAILER_LEN {
        return Err(format!("Expected {TRAILER_LEN}-byte trailer, got {}", tail.len()));
    }
    if &tail[16..24] != TRAILER_MAGIC {
        return Err("Installer payload trailer missing (run the packaged Orbit-Setup installer binary).".into());
    }
    let offset = u64::from_le_bytes(tail[0..8].try_into().map_err(|_| "bad offset".to_string())?);
    let len = u64::from_le_bytes(tail[8..16].try_into().map_err(|_| "bad len".to_string())?);
    if len == 0 {
        return Err("Embedded Orbit payload is empty.".into());
    }
    let expected_end = offset
        .checked_add(len)
        .and_then(|v| v.checked_add(TRAILER_LEN as u64))
        .ok_or_else(|| "Installer trailer arithmetic overflow.".to_string())?;
    if expected_end != file_len {
        return Err(format!(
            "Installer payload corruption detected (expected end {expected_end}, file length {file_len})."
        ));
    }
    Ok((offset, len))
}

pub fn default_install_dir(local_app_data: &str) -> PathBuf {
    Path::new(local_app_data).join("Programs").join("Orbit")
}

#[cfg(windows)]
mod win_impl {
    use super::*;
    use std::fs::File;
    use std::io::{Read, Seek, SeekFrom, Write};
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_SET_VALUE, KEY_WRITE, REG_DWORD,
        REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegDeleteValueW, RegOpenKeyExW,
        RegQueryValueExW, RegSetValueExW,
    };
    use windows::Win32::System::Threading::CREATE_NO_WINDOW;
    use windows::Win32::UI::WindowsAndMessaging::{
        IDCANCEL, IDNO, IDYES, MB_ICONERROR, MB_ICONINFORMATION, MB_ICONQUESTION, MB_OK, MB_OKCANCEL, MB_YESNO,
        MessageBoxW,
    };
    use windows::core::PCWSTR;

    fn wide_z(s: &str) -> Vec<u16> {
        let mut v: Vec<u16> = s.encode_utf16().collect();
        v.push(0);
        v
    }

    fn show_info(title: &str, body: &str) {
        let t = wide_z(title);
        let b = wide_z(body);
        unsafe {
            let _ = MessageBoxW(None, PCWSTR(b.as_ptr()), PCWSTR(t.as_ptr()), MB_OK | MB_ICONINFORMATION);
        }
    }

    fn show_error(title: &str, body: &str) {
        let t = wide_z(title);
        let b = wide_z(body);
        unsafe {
            let _ = MessageBoxW(None, PCWSTR(b.as_ptr()), PCWSTR(t.as_ptr()), MB_OK | MB_ICONERROR);
        }
    }

    fn ask_ok_cancel(title: &str, body: &str) -> bool {
        let t = wide_z(title);
        let b = wide_z(body);
        let ans = unsafe {
            MessageBoxW(
                None,
                PCWSTR(b.as_ptr()),
                PCWSTR(t.as_ptr()),
                MB_OKCANCEL | MB_ICONINFORMATION,
            )
        };
        ans != IDCANCEL
    }

    fn ask_yes_no(title: &str, body: &str) -> bool {
        let t = wide_z(title);
        let b = wide_z(body);
        let ans = unsafe { MessageBoxW(None, PCWSTR(b.as_ptr()), PCWSTR(t.as_ptr()), MB_YESNO | MB_ICONQUESTION) };
        ans == IDYES && ans != IDNO
    }

    fn read_reg_sz(root: HKEY, subkey: &str, value_name: &str) -> Option<String> {
        let sub = wide_z(subkey);
        let val = wide_z(value_name);
        let mut hkey = HKEY::default();
        unsafe {
            if RegOpenKeyExW(root, PCWSTR(sub.as_ptr()), Some(0), KEY_READ, &mut hkey).is_err() {
                return None;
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
            if !ok || bytes < 2 {
                return None;
            }
            let len = (bytes as usize / 2).saturating_sub(1);
            let s = String::from_utf16_lossy(&buf[..len]);
            (!s.trim().is_empty()).then_some(s)
        }
    }

    fn webview2_runtime_present() -> bool {
        let hkcu_key = format!(r"Software\Microsoft\EdgeUpdate\Clients\{WEBVIEW2_CLIENT_GUID}");
        let hklm_wow = format!(r"SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{WEBVIEW2_CLIENT_GUID}");
        let hklm_std = format!(r"SOFTWARE\Microsoft\EdgeUpdate\Clients\{WEBVIEW2_CLIENT_GUID}");
        read_reg_sz(HKEY_LOCAL_MACHINE, &hklm_wow, "pv").is_some()
            || read_reg_sz(HKEY_CURRENT_USER, &hkcu_key, "pv").is_some()
            || read_reg_sz(HKEY_LOCAL_MACHINE, &hklm_std, "pv").is_some()
    }

    fn reg_set_sz(hkey: HKEY, name: &str, value: &str) -> Result<(), String> {
        let name_w = wide_z(name);
        let val_w = wide_z(value);
        let bytes = unsafe { std::slice::from_raw_parts(val_w.as_ptr() as *const u8, val_w.len() * 2) };
        unsafe {
            RegSetValueExW(hkey, PCWSTR(name_w.as_ptr()), Some(0), REG_SZ, Some(bytes))
                .ok()
                .map_err(|e| format!("Failed writing registry value '{name}': {e}"))
        }
    }

    fn reg_set_dword(hkey: HKEY, name: &str, value: u32) -> Result<(), String> {
        let name_w = wide_z(name);
        let bytes = value.to_le_bytes();
        unsafe {
            RegSetValueExW(hkey, PCWSTR(name_w.as_ptr()), Some(0), REG_DWORD, Some(&bytes))
                .ok()
                .map_err(|e| format!("Failed writing registry dword '{name}': {e}"))
        }
    }

    fn stop_running_orbit() {
        let _ = Command::new("taskkill.exe")
            .args(["/IM", "Orbit.exe", "/F"])
            .creation_flags(CREATE_NO_WINDOW.0)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        std::thread::sleep(std::time::Duration::from_millis(250));
    }

    fn extract_zip_payload(zip_path: &Path, install_dir: &Path) -> Result<(), String> {
        std::fs::create_dir_all(install_dir).map_err(|e| format!("Could not create {}: {e}", install_dir.display()))?;

        let sys_tar = Path::new(r"C:\Windows\System32\tar.exe");
        let tar_cmd = if sys_tar.is_file() {
            sys_tar.as_os_str()
        } else {
            std::ffi::OsStr::new("tar.exe")
        };

        if let Ok(out) = Command::new(tar_cmd)
            .arg("-xf")
            .arg(zip_path)
            .arg("-C")
            .arg(install_dir)
            .creation_flags(CREATE_NO_WINDOW.0)
            .output()
            && out.status.success()
        {
            return Ok(());
        }

        // Fallback to PowerShell Expand-Archive on older Windows images without bsdtar.
        let escaped_zip = zip_path.to_string_lossy().replace('\'', "''");
        let escaped_dir = install_dir.to_string_lossy().replace('\'', "''");
        let script = format!("Expand-Archive -LiteralPath '{escaped_zip}' -DestinationPath '{escaped_dir}' -Force");
        let out = Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-WindowStyle",
                "Hidden",
                "-Command",
                &script,
            ])
            .creation_flags(CREATE_NO_WINDOW.0)
            .output()
            .map_err(|e| format!("Could not launch archive extractor: {e}"))?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            return Err(format!("Failed extracting Orbit archive: {err}"));
        }
        Ok(())
    }

    fn escape_ps_single(s: &str) -> String {
        s.replace('\'', "''")
    }

    fn create_shortcuts(install_dir: &Path) -> Result<(), String> {
        let exe_path = install_dir.join("Orbit.exe");
        let uninst_path = install_dir.join("Uninstall-Orbit.exe");
        let desktop = std::env::var("USERPROFILE")
            .map(|p| PathBuf::from(p).join("Desktop"))
            .unwrap_or_else(|_| install_dir.to_path_buf());
        let appdata = std::env::var("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|_| install_dir.to_path_buf());
        let start_menu = appdata.join(r"Microsoft\Windows\Start Menu\Programs\Orbit");
        let _ = std::fs::create_dir_all(&start_menu);

        let exe_s = escape_ps_single(&exe_path.to_string_lossy());
        let work_s = escape_ps_single(&install_dir.to_string_lossy());
        let uninst_s = escape_ps_single(&uninst_path.to_string_lossy());
        let desk_lnk = escape_ps_single(&desktop.join("Orbit.lnk").to_string_lossy());
        let sm_lnk = escape_ps_single(&start_menu.join("Orbit.lnk").to_string_lossy());
        let sm_uninst_lnk = escape_ps_single(&start_menu.join("Uninstall Orbit.lnk").to_string_lossy());

        let ps = format!(
            "$ws = New-Object -ComObject WScript.Shell; \
             $s1 = $ws.CreateShortcut('{desk_lnk}'); \
             $s1.TargetPath = '{exe_s}'; \
             $s1.WorkingDirectory = '{work_s}'; \
             $s1.IconLocation = '{exe_s},0'; \
             $s1.Description = 'Orbit — AI Desktop Assistant (Traya Yukti Core)'; \
             $s1.Save(); \
             $s2 = $ws.CreateShortcut('{sm_lnk}'); \
             $s2.TargetPath = '{exe_s}'; \
             $s2.WorkingDirectory = '{work_s}'; \
             $s2.IconLocation = '{exe_s},0'; \
             $s2.Description = 'Orbit — AI Desktop Assistant (Traya Yukti Core)'; \
             $s2.Save(); \
             $s3 = $ws.CreateShortcut('{sm_uninst_lnk}'); \
             $s3.TargetPath = '{uninst_s}'; \
             $s3.Arguments = '--uninstall'; \
             $s3.WorkingDirectory = '{work_s}'; \
             $s3.IconLocation = '{exe_s},0'; \
             $s3.Description = 'Uninstall Orbit'; \
             $s3.Save()"
        );

        let out = Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-WindowStyle",
                "Hidden",
                "-Command",
                &ps,
            ])
            .creation_flags(CREATE_NO_WINDOW.0)
            .output()
            .map_err(|e| format!("Failed creating shortcuts: {e}"))?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            return Err(format!("Shortcut creation failed: {err}"));
        }
        Ok(())
    }

    fn dir_size_kb(path: &Path) -> u32 {
        fn walk(p: &Path, acc: &mut u64) {
            if let Ok(rd) = std::fs::read_dir(p) {
                for entry in rd.flatten() {
                    let ep = entry.path();
                    if ep.is_dir() {
                        walk(&ep, acc);
                    } else if let Ok(m) = entry.metadata() {
                        *acc = acc.saturating_add(m.len());
                    }
                }
            }
        }
        let mut bytes = 0u64;
        walk(path, &mut bytes);
        ((bytes / 1024).min(u32::MAX as u64)) as u32
    }

    fn register_uninstall(install_dir: &Path) -> Result<(), String> {
        let sub = wide_z(UNINSTALL_REG_KEY);
        let mut hkey = HKEY::default();
        unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(sub.as_ptr()),
                Some(0),
                PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_WRITE,
                None,
                &mut hkey,
                None,
            )
            .ok()
            .map_err(|e| format!("Could not register Add/Remove Programs entry: {e}"))?;
        }
        let exe = install_dir.join("Orbit.exe");
        let uninst = install_dir.join("Uninstall-Orbit.exe");
        let uninstall_cmd = format!("\"{}\" --uninstall", uninst.display());
        let quiet_uninstall_cmd = format!("\"{}\" --uninstall --silent", uninst.display());
        let res = (|| {
            reg_set_sz(hkey, "DisplayName", "Orbit")?;
            reg_set_sz(hkey, "Publisher", "Traya Yukti Core")?;
            reg_set_sz(hkey, "DisplayVersion", APP_VERSION)?;
            reg_set_sz(hkey, "InstallLocation", &install_dir.to_string_lossy())?;
            reg_set_sz(hkey, "DisplayIcon", &format!("{},0", exe.display()))?;
            reg_set_sz(hkey, "UninstallString", &uninstall_cmd)?;
            reg_set_sz(hkey, "QuietUninstallString", &quiet_uninstall_cmd)?;
            reg_set_sz(hkey, "URLInfoAbout", "https://github.com/trayayukticore/Orbit")?;
            reg_set_dword(hkey, "NoModify", 1)?;
            reg_set_dword(hkey, "NoRepair", 1)?;
            reg_set_dword(hkey, "EstimatedSize", dir_size_kb(install_dir))?;
            Ok(())
        })();
        unsafe {
            let _ = RegCloseKey(hkey);
        }
        res
    }

    fn run_install(opts: &SetupOptions) -> Result<(), String> {
        let local_app = std::env::var("LOCALAPPDATA").unwrap_or_else(|_| r"C:\Users\Public".into());
        let install_dir = opts
            .install_dir
            .clone()
            .unwrap_or_else(|| default_install_dir(&local_app));

        if !opts.silent {
            let prompt = format!(
                "Install Orbit v{APP_VERSION} (Traya Yukti Core)?\n\n\
                 Install location:\n{}\n\n\
                 Includes: Desktop & Start Menu shortcuts, bundled Python AI runtime, and Add/Remove Programs uninstaller.",
                install_dir.display()
            );
            if !ask_ok_cancel("Orbit Setup", &prompt) {
                return Ok(());
            }
        }

        if !webview2_runtime_present() && !opts.silent {
            show_info(
                "Orbit Setup — WebView2 Notice",
                "Microsoft Edge WebView2 Runtime was not detected in the registry.\n\n\
                 Orbit will finish installing now; if UI windows do not appear on launch, install the Microsoft Edge WebView2 Evergreen Runtime.",
            );
        }

        let current_exe = std::env::current_exe().map_err(|e| format!("current_exe failed: {e}"))?;
        let mut self_file = File::open(&current_exe).map_err(|e| format!("Cannot open installer executable: {e}"))?;
        let file_len = self_file
            .metadata()
            .map_err(|e| format!("Cannot stat installer: {e}"))?
            .len();
        if file_len < TRAILER_LEN as u64 {
            return Err("Installer executable is incomplete (too small).".into());
        }

        self_file
            .seek(SeekFrom::End(-(TRAILER_LEN as i64)))
            .map_err(|e| format!("Seek failed: {e}"))?;
        let mut tail = [0u8; TRAILER_LEN];
        self_file
            .read_exact(&mut tail)
            .map_err(|e| format!("Trailer read failed: {e}"))?;
        let (payload_offset, payload_len) = parse_trailer(file_len, &tail)?;

        stop_running_orbit();

        // Stream stub + payload cleanly without holding huge buffers in RAM.
        std::fs::create_dir_all(&install_dir)
            .map_err(|e| format!("Could not create install directory {}: {e}", install_dir.display()))?;

        let temp_zip = std::env::temp_dir().join(format!("orbit-setup-{}.zip", std::process::id()));
        {
            self_file
                .seek(SeekFrom::Start(payload_offset))
                .map_err(|e| format!("Payload seek failed: {e}"))?;
            let mut zout = File::create(&temp_zip)
                .map_err(|e| format!("Could not create temp zip {}: {e}", temp_zip.display()))?;
            let mut limited = (&mut self_file).take(payload_len);
            let copied =
                std::io::copy(&mut limited, &mut zout).map_err(|e| format!("Could not unpack payload archive: {e}"))?;
            zout.flush().map_err(|e| format!("Temp zip flush failed: {e}"))?;
            if copied != payload_len {
                let _ = std::fs::remove_file(&temp_zip);
                return Err(format!("Incomplete payload copy ({copied} of {payload_len} bytes)."));
            }
        }

        let extract_res = extract_zip_payload(&temp_zip, &install_dir);
        let _ = std::fs::remove_file(&temp_zip);
        extract_res?;

        // Write pure uninstaller stub (without the multi-MB ZIP payload).
        let uninst_path = install_dir.join("Uninstall-Orbit.exe");
        {
            self_file
                .seek(SeekFrom::Start(0))
                .map_err(|e| format!("Stub seek failed: {e}"))?;
            let mut uout =
                File::create(&uninst_path).map_err(|e| format!("Could not create {}: {e}", uninst_path.display()))?;
            let mut stub_reader = (&mut self_file).take(payload_offset);
            std::io::copy(&mut stub_reader, &mut uout).map_err(|e| format!("Could not write uninstaller stub: {e}"))?;
            uout.flush().map_err(|e| format!("Uninstaller flush failed: {e}"))?;
        }

        if opts.shortcuts {
            let _ = create_shortcuts(&install_dir);
        }
        register_uninstall(&install_dir)?;

        let orbit_exe = install_dir.join("Orbit.exe");
        if opts.launch && orbit_exe.is_file() {
            let _ = Command::new(&orbit_exe).current_dir(&install_dir).spawn();
        }
        Ok(())
    }

    fn run_uninstall(opts: &SetupOptions) -> Result<(), String> {
        let local_app = std::env::var("LOCALAPPDATA").unwrap_or_else(|_| r"C:\Users\Public".into());
        let install_dir = opts
            .install_dir
            .clone()
            .or_else(|| read_reg_sz(HKEY_CURRENT_USER, UNINSTALL_REG_KEY, "InstallLocation").map(PathBuf::from))
            .unwrap_or_else(|| default_install_dir(&local_app));

        if !opts.silent {
            let prompt = format!(
                "Uninstall Orbit from:\n{}\n\nThis removes the Orbit application and shortcuts.",
                install_dir.display()
            );
            if !ask_yes_no("Uninstall Orbit", &prompt) {
                return Ok(());
            }
        }

        stop_running_orbit();

        // Remove Desktop & Start Menu shortcuts.
        if let Ok(profile) = std::env::var("USERPROFILE") {
            let _ = std::fs::remove_file(Path::new(&profile).join("Desktop").join("Orbit.lnk"));
        }
        if let Ok(appdata) = std::env::var("APPDATA") {
            let _ = std::fs::remove_dir_all(Path::new(&appdata).join(r"Microsoft\Windows\Start Menu\Programs\Orbit"));
        }

        // Clean registry Uninstall and Autostart Run keys.
        let uninst_w = wide_z(UNINSTALL_REG_KEY);
        unsafe {
            let _ = RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(uninst_w.as_ptr()));
        }
        let run_w = wide_z(RUN_REG_KEY);
        let val_w = wide_z("Orbit");
        let mut hkey = HKEY::default();
        unsafe {
            if RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(run_w.as_ptr()),
                Some(0),
                KEY_SET_VALUE,
                &mut hkey,
            )
            .is_ok()
            {
                let _ = RegDeleteValueW(hkey, PCWSTR(val_w.as_ptr()));
                let _ = RegCloseKey(hkey);
            }
        }

        let current_exe = std::env::current_exe().ok();
        if install_dir.is_dir() {
            if let Ok(entries) = std::fs::read_dir(&install_dir) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    if current_exe.as_ref().is_some_and(|cur| *cur == p) {
                        continue;
                    }
                    if p.is_dir() {
                        let _ = std::fs::remove_dir_all(&p);
                    } else {
                        let _ = std::fs::remove_file(&p);
                    }
                }
            }
            let dir_escaped = install_dir.to_string_lossy().replace('"', "");
            let _ = Command::new("cmd.exe")
                .args([
                    "/c",
                    &format!("ping 127.0.0.1 -n 3 > nul & rmdir /s /q \"{dir_escaped}\""),
                ])
                .creation_flags(CREATE_NO_WINDOW.0)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn();
        }

        if opts.purge {
            let data_dir = Path::new(&local_app).join("Orbit");
            if data_dir.is_dir() {
                let _ = std::fs::remove_dir_all(&data_dir);
            }
        }

        if !opts.silent {
            show_info("Orbit Uninstalled", "Orbit has been removed from your computer.");
        }
        Ok(())
    }

    pub fn entry() -> i32 {
        unsafe {
            let _ = AttachConsole(ATTACH_PARENT_PROCESS);
        }
        let opts = match parse_args(std::env::args().skip(1)) {
            Ok(o) => o,
            Err(e) => {
                eprintln!("{e}");
                show_error("Orbit Setup", &e);
                return 2;
            }
        };

        match opts.action {
            SetupAction::Version => {
                println!("Orbit-Setup {APP_VERSION}");
                0
            }
            SetupAction::Install => match run_install(&opts) {
                Ok(()) => 0,
                Err(e) => {
                    eprintln!("Orbit-Setup install error: {e}");
                    if !opts.silent {
                        show_error("Orbit Setup Failed", &e);
                    }
                    1
                }
            },
            SetupAction::Uninstall => match run_uninstall(&opts) {
                Ok(()) => 0,
                Err(e) => {
                    eprintln!("Orbit-Setup uninstall error: {e}");
                    if !opts.silent {
                        show_error("Orbit Uninstall Failed", &e);
                    }
                    1
                }
            },
        }
    }
}

fn main() {
    #[cfg(windows)]
    {
        let code = win_impl::entry();
        if code != 0 {
            std::process::exit(code);
        }
    }
    #[cfg(not(windows))]
    {
        println!("Orbit-Setup {APP_VERSION} (Windows only)");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trailer_round_trips_and_rejects_corruption() {
        let offset = 450_000u64;
        let len = 35_000_000u64;
        let encoded = encode_trailer(offset, len);
        let file_len = offset + len + TRAILER_LEN as u64;
        assert_eq!(parse_trailer(file_len, &encoded), Ok((offset, len)));
        assert!(parse_trailer(file_len + 1, &encoded).is_err());

        let mut bad_magic = encoded;
        bad_magic[20] = b'X';
        assert!(parse_trailer(file_len, &bad_magic).is_err());
        assert!(parse_trailer(offset + TRAILER_LEN as u64, &encode_trailer(offset, 0)).is_err());
    }

    #[test]
    fn cli_arg_parser_handles_silent_dir_and_uninstall_flags() {
        let ins = parse_args(["--silent", "--no-launch", "--no-shortcuts", "--dir", r"D:\Orbit"]).unwrap();
        assert_eq!(ins.action, SetupAction::Install);
        assert!(ins.silent);
        assert!(!ins.launch);
        assert!(!ins.shortcuts);
        assert_eq!(ins.install_dir, Some(PathBuf::from(r"D:\Orbit")));

        let un = parse_args(["--uninstall", "--silent", "--purge"]).unwrap();
        assert_eq!(un.action, SetupAction::Uninstall);
        assert!(un.silent);
        assert!(un.purge);

        let ver = parse_args(["--version"]).unwrap();
        assert_eq!(ver.action, SetupAction::Version);

        assert!(parse_args(["--dir"]).is_err());
        assert!(parse_args(["--unknown-flag"]).is_err());
    }

    #[test]
    fn default_install_dir_uses_per_user_programs_orbit() {
        let d = default_install_dir(r"C:\Users\Dev\AppData\Local");
        assert_eq!(d, PathBuf::from(r"C:\Users\Dev\AppData\Local\Programs\Orbit"));
    }
}
