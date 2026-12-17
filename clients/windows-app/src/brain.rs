//! Supervised Python brain process launcher (`brain.rs`).
//!
//! - Uses `ws://127.0.0.1:8765/v1/session`. If a brain is already answering
//!   there, attaches without starting a second copy.
//! - Otherwise starts `python.exe -B -m freefall.cli serve ...` (with `-I -B -u`
//!   for bundled builds) inside a Windows Job Object with `KILL_ON_JOB_CLOSE`.
//! - Never puts API keys in argv; passes only minimal system vars plus
//!   `brain_key_accounts()` keys in the explicit child environment block.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use freefall_client_core::transport::WsTransport;
use freefall_ui_core::settings::brain_launch;

use crate::secrets;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BrainStatus {
    Stopped,
    Starting,
    Ready { external: bool },
    Failed(String),
}

/// Computes crash-restart backoff per Section 7.8:
/// `delay_n = min(30 s, 0.5 s * 2^n) * U(0.5, 1.0)`.
pub fn reconnect_backoff_s(attempt: u32, jitter_0_to_1: f64) -> f64 {
    let base = (0.5f64 * 2.0f64.powi(attempt.min(10) as i32)).min(30.0);
    let factor = 0.5 + 0.5 * jitter_0_to_1.clamp(0.0, 1.0);
    base * factor
}

/// Builds the clean child environment map containing minimal system environment
/// variables plus Credential Manager keys (never all process env vars unless needed by system).
pub fn build_child_env(
    system_env: &BTreeMap<String, String>,
    keys: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    const KEEP_SYSTEM: &[&str] = &[
        "SYSTEMROOT",
        "WINDIR",
        "SYSTEMDRIVE",
        "COMSPEC",
        "TEMP",
        "TMP",
        "LOCALAPPDATA",
        "APPDATA",
        "USERPROFILE",
        "HOMEPATH",
        "HOMEDRIVE",
        "PATH",
        "PATHEXT",
        "NUMBER_OF_PROCESSORS",
        "PROCESSOR_ARCHITECTURE",
        "PROGRAMDATA",
        // Proxy settings must reach the brain, or provider calls fail
        // "no internet" on proxy-required networks.
        "HTTP_PROXY",
        "HTTPS_PROXY",
        "ALL_PROXY",
        "NO_PROXY",
    ];
    let mut env = BTreeMap::new();
    for (k, v) in system_env {
        let upper = k.to_ascii_uppercase();
        if KEEP_SYSTEM.contains(&upper.as_str()) {
            env.insert(k.clone(), v.clone());
        }
    }
    let mut key_names = Vec::new();
    for (k, v) in keys {
        if !v.is_empty() {
            env.insert(k.clone(), v.clone());
            key_names.push(k.clone());
        }
    }
    key_names.sort();
    env.insert("FREEFALL_APP_KEYS".to_string(), key_names.join(","));
    env.insert("FREEFALL_EXIT_WITH_APP".to_string(), "1".to_string());
    env.insert("PYTHONUNBUFFERED".to_string(), "1".to_string());
    // Brain log is a file, not a console: force UTF-8 so non-ASCII task /
    // provider text cannot raise UnicodeEncodeError under a locale codepage.
    env.insert("PYTHONUTF8".to_string(), "1".to_string());
    env
}

pub fn format_env_block_utf16(env: &BTreeMap<String, String>) -> Vec<u16> {
    let mut block = Vec::new();
    for (k, v) in env {
        let entry = format!("{k}={v}");
        block.extend(entry.encode_utf16());
        block.push(0);
    }
    block.push(0);
    block
}

pub fn wipe_utf16(buf: &mut [u16]) {
    for c in buf.iter_mut() {
        // SAFETY: valid owned memory inside `buf`.
        unsafe { std::ptr::write_volatile(c as *mut u16, 0) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrainCommandPlan {
    pub python: PathBuf,
    pub flags: Vec<String>,
    pub bundled: bool,
}

/// Discovers bundled CPython first (`brain\python\python.exe`), then repo `.venv\Scripts\python.exe`,
/// then `FREEFALL_PYTHON`.
pub fn find_python_for_app(exe_dir: &Path) -> Option<BrainCommandPlan> {
    let bundled_candidates = [
        exe_dir.join("brain").join("python").join("python.exe"),
        exe_dir.join("..").join("brain").join("python").join("python.exe"),
    ];
    for c in bundled_candidates {
        if c.is_file() {
            return Some(BrainCommandPlan {
                python: c,
                flags: vec!["-I".into(), "-B".into(), "-u".into()],
                bundled: true,
            });
        }
    }
    if let Ok(explicit) = std::env::var("FREEFALL_PYTHON")
        && Path::new(&explicit).is_file()
    {
        return Some(BrainCommandPlan {
            python: PathBuf::from(explicit),
            flags: vec!["-B".into(), "-u".into()],
            bundled: false,
        });
    }
    // Walk up from exe_dir or cwd looking for `.venv\Scripts\python.exe` beside `pyproject.toml`.
    let mut roots = vec![exe_dir.to_path_buf()];
    if let Ok(cwd) = std::env::current_dir() {
        roots.push(cwd);
    }
    for mut dir in roots {
        for _ in 0..6 {
            let venv = dir.join(".venv").join("Scripts").join("python.exe");
            if dir.join("pyproject.toml").is_file() && venv.is_file() {
                return Some(BrainCommandPlan {
                    python: venv,
                    flags: vec!["-B".into(), "-u".into()],
                    bundled: false,
                });
            }
            if !dir.pop() {
                break;
            }
        }
    }
    None
}

/// Rotates `brain.log` when >= 5 MB (`brain.log` -> `.1` -> `.2` -> `.3`).
pub fn rotate_log_file(log_path: &Path) {
    const MAX_LOG_BYTES: u64 = 5 * 1024 * 1024;
    const KEEP_FILES: usize = 3;
    let Ok(meta) = std::fs::metadata(log_path) else {
        return;
    };
    if meta.len() < MAX_LOG_BYTES {
        return;
    }
    for idx in (1..=KEEP_FILES).rev() {
        let src = if idx == 1 {
            log_path.to_path_buf()
        } else {
            PathBuf::from(format!("{}.{}", log_path.display(), idx - 1))
        };
        let dst = PathBuf::from(format!("{}.{}", log_path.display(), idx));
        if dst.exists() {
            let _ = std::fs::remove_file(&dst);
        }
        if src.exists() {
            let _ = std::fs::rename(&src, &dst);
        }
    }
}

pub fn probe_port_listening(host: &str, port: u16) -> bool {
    let addr = format!("{host}:{port}");
    std::net::TcpStream::connect_timeout(
        &addr
            .parse()
            .unwrap_or_else(|_| std::net::SocketAddr::from(([127, 0, 0, 1], port))),
        Duration::from_millis(80),
    )
    .is_ok()
}

pub fn probe_ws_handshake(url: &str) -> bool {
    // Loopback refusal is instant; 150 ms is ample for a live brain to
    // accept + handshake, and keeps the readiness poll tight.
    WsTransport::connect(url, Duration::from_millis(150)).is_ok()
}

#[derive(Debug, Clone)]
pub struct BrainLaunchConfig {
    pub url: String,
    pub provider: String,
    pub model: String,
    pub live_provider: String,
    pub voice_local: bool,
    pub voice_language: String,
    pub speech_model: String,
}

#[cfg(windows)]
mod win_proc {
    use super::*;
    use windows::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE, STILL_ACTIVE};
    use windows::Win32::Security::SECURITY_ATTRIBUTES;
    use windows::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject,
    };
    use windows::Win32::System::Threading::{
        CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW, CREATE_UNICODE_ENVIRONMENT, CreateProcessW,
        GetExitCodeProcess, PROCESS_INFORMATION, STARTF_USESTDHANDLES, STARTUPINFOW,
        TerminateProcess, WaitForSingleObject,
    };
    use windows::core::{PCWSTR, PWSTR};

    use std::os::windows::io::IntoRawHandle;

    pub struct SupervisedProcess {
        job: HANDLE,
        process: HANDLE,
        pub log_path: PathBuf,
        pub bundled: bool,
        pub started_at: Instant,
    }

    // SAFETY: Windows kernel HANDLEs wrapped inside SupervisedProcess are thread-safe to transfer & drop once.
    unsafe impl Send for SupervisedProcess {}

    impl SupervisedProcess {
        pub fn is_alive(&self) -> bool {
            let mut code = 0u32;
            // SAFETY: valid process handle.
            unsafe { GetExitCodeProcess(self.process, &mut code) }.is_ok() && code == STILL_ACTIVE.0 as u32
        }

        pub fn stop(&mut self) {
            // SAFETY: terminates process and closes owned job/process handles cleanly.
            unsafe {
                let _ = TerminateProcess(self.process, 0);
                let _ = WaitForSingleObject(self.process, 1500);
            }
        }
    }

    impl Drop for SupervisedProcess {
        fn drop(&mut self) {
            self.stop();
            // SAFETY: owned handles closed once.
            unsafe {
                let _ = CloseHandle(self.process);
                let _ = CloseHandle(self.job);
            }
        }
    }

    pub fn spawn_supervised(
        cfg: &BrainLaunchConfig,
        host: &str,
        port: u16,
    ) -> Result<SupervisedProcess, String> {
        let exe = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
        let exe_dir = exe.parent().unwrap_or_else(|| Path::new("."));
        let plan = find_python_for_app(exe_dir).ok_or_else(|| {
            "Python brain not found. Install Orbit MSI or run `uv pip install -e .` in the repo.".to_string()
        })?;

        let base_dir = secrets::local_app_dir();
        secrets::ensure_private_dir(&base_dir)?;
        let logs_dir = base_dir.join("logs");
        let runs_dir = base_dir.join("runs");
        secrets::ensure_private_dir(&logs_dir)?;
        secrets::ensure_private_dir(&runs_dir)?;

        let log_path = logs_dir.join("brain.log");
        rotate_log_file(&log_path);
        let log_file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log_path)
            .map_err(|e| format!("open {}: {e}", log_path.display()))?;
        let log_err = log_file
            .try_clone()
            .map_err(|e| format!("clone log handle: {e}"))?;

        let spec = brain_launch::spec(&cfg.provider, &cfg.model);
        let mut args: Vec<String> = plan.flags.clone();
        args.extend([
            "-m".into(),
            "freefall.cli".into(),
            "serve".into(),
            "--host".into(),
            host.into(),
            "--port".into(),
            port.to_string(),
            "--provider".into(),
            spec,
            "--runs-dir".into(),
            runs_dir.to_string_lossy().into_owned(),
        ]);
        args.extend(brain_launch::serve_voice_args(
            cfg.voice_local,
            &cfg.voice_language,
            &cfg.speech_model,
        ));

        let cmdline = build_win32_cmdline(&plan.python, &args);
        let mut cmdline_w: Vec<u16> = cmdline.encode_utf16().chain(std::iter::once(0)).collect();

        let needed_accounts = brain_launch::brain_key_accounts(&cfg.provider, &cfg.live_provider);
        let mut key_map = secrets::keys_for(&needed_accounts);
        let sys_env: BTreeMap<String, String> = std::env::vars().collect();
        let child_env = build_child_env(&sys_env, &key_map);
        let mut env_block = format_env_block_utf16(&child_env);

        for v in key_map.values_mut() {
            // SAFETY: overwrite credential bytes before drop.
            unsafe { secrets::wipe_bytes(v.as_bytes_mut()) };
        }
        drop(key_map);

        // SAFETY: creates Job Object with KILL_ON_JOB_CLOSE and spawns brain child with inherited log handle.
        unsafe {
            let job = CreateJobObjectW(None, PCWSTR::null())
                .map_err(|e| format!("CreateJobObjectW: {e}"))?;
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const _,
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
            .map_err(|e| {
                let _ = CloseHandle(job);
                format!("SetInformationJobObject: {e}")
            })?;

            let mut sa = SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: std::ptr::null_mut(),
                bInheritHandle: true.into(),
            };
            let _ = &mut sa;
            let raw_out = HANDLE(log_file.into_raw_handle() as *mut _);
            let raw_err = HANDLE(log_err.into_raw_handle() as *mut _);
            // Make log handles inheritable via SetHandleInformation.
            let _ = windows::Win32::Foundation::SetHandleInformation(
                raw_out,
                1,
                windows::Win32::Foundation::HANDLE_FLAGS(1),
            );
            let _ = windows::Win32::Foundation::SetHandleInformation(
                raw_err,
                1,
                windows::Win32::Foundation::HANDLE_FLAGS(1),
            );

            // stdin = the NUL device, NOT INVALID_HANDLE_VALUE: an invalid
            // handle makes Python set sys.stdin = None, which crashed the
            // brain at startup (exit_with_app read sys.stdin.buffer). A real
            // NUL handle gives the brain a valid, always-EOF stdin.
            let nul_in = std::fs::OpenOptions::new()
                .read(true)
                .open("NUL")
                .map(|f| HANDLE(f.into_raw_handle() as *mut _))
                .unwrap_or(INVALID_HANDLE_VALUE);
            if nul_in != INVALID_HANDLE_VALUE {
                let _ = windows::Win32::Foundation::SetHandleInformation(
                    nul_in,
                    1,
                    windows::Win32::Foundation::HANDLE_FLAGS(1),
                );
            }
            let si = STARTUPINFOW {
                cb: size_of::<STARTUPINFOW>() as u32,
                dwFlags: STARTF_USESTDHANDLES,
                hStdInput: nul_in,
                hStdOutput: raw_out,
                hStdError: raw_err,
                ..Default::default()
            };
            let mut pi = PROCESS_INFORMATION::default();
            let app_w: Vec<u16> = plan
                .python
                .to_string_lossy()
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();

            let spawn_res = CreateProcessW(
                PCWSTR(app_w.as_ptr()),
                Some(PWSTR(cmdline_w.as_mut_ptr())),
                None,
                None,
                true,
                CREATE_NO_WINDOW | CREATE_UNICODE_ENVIRONMENT | CREATE_NEW_PROCESS_GROUP,
                Some(env_block.as_ptr() as *const _),
                PCWSTR::null(),
                &si,
                &mut pi,
            );
            wipe_utf16(&mut env_block);
            let _ = CloseHandle(raw_out);
            let _ = CloseHandle(raw_err);
            if nul_in != INVALID_HANDLE_VALUE {
                let _ = CloseHandle(nul_in);
            }

            if let Err(e) = spawn_res {
                let _ = CloseHandle(job);
                return Err(format!("Start brain failed: {e}"));
            }
            let _ = CloseHandle(pi.hThread);
            if let Err(e) = AssignProcessToJobObject(job, pi.hProcess) {
                let _ = TerminateProcess(pi.hProcess, 1);
                let _ = CloseHandle(pi.hProcess);
                let _ = CloseHandle(job);
                return Err(format!("AssignProcessToJobObject: {e}"));
            }
            Ok(SupervisedProcess {
                job,
                process: pi.hProcess,
                log_path,
                bundled: plan.bundled,
                started_at: Instant::now(),
            })
        }
    }

    fn build_win32_cmdline(exe: &Path, args: &[String]) -> String {
        let mut parts = Vec::with_capacity(args.len() + 1);
        parts.push(quote_arg(&exe.to_string_lossy()));
        for a in args {
            parts.push(quote_arg(a));
        }
        parts.join(" ")
    }

    fn quote_arg(s: &str) -> String {
        if !s.is_empty() && !s.contains([' ', '\t', '"']) {
            return s.to_string();
        }
        let mut out = String::from("\"");
        let mut backslashes = 0usize;
        for ch in s.chars() {
            match ch {
                '\\' => backslashes += 1,
                '"' => {
                    out.extend(std::iter::repeat_n('\\', backslashes * 2 + 1));
                    out.push('"');
                    backslashes = 0;
                }
                _ => {
                    out.extend(std::iter::repeat_n('\\', backslashes));
                    out.push(ch);
                    backslashes = 0;
                }
            }
        }
        out.extend(std::iter::repeat_n('\\', backslashes * 2));
        out.push('"');
        out
    }

    pub fn read_log_tail(path: &Path, max_bytes: usize) -> String {
        let Ok(data) = std::fs::read(path) else {
            return String::new();
        };
        let slice = if data.len() > max_bytes {
            &data[data.len() - max_bytes..]
        } else {
            &data
        };
        String::from_utf8_lossy(slice).into_owned()
    }
}

pub struct BrainSupervisor {
    #[cfg(windows)]
    child: Option<win_proc::SupervisedProcess>,
    pub status: BrainStatus,
    pub crash_count: u32,
}

impl Default for BrainSupervisor {
    fn default() -> Self {
        Self::new()
    }
}

impl BrainSupervisor {
    pub fn new() -> Self {
        Self {
            #[cfg(windows)]
            child: None,
            status: BrainStatus::Stopped,
            crash_count: 0,
        }
    }

    pub fn is_managing_child(&self) -> bool {
        #[cfg(windows)]
        {
            self.child.as_ref().is_some_and(|c| c.is_alive())
        }
        #[cfg(not(windows))]
        {
            false
        }
    }

    pub fn child_uptime(&self) -> Option<Duration> {
        #[cfg(windows)]
        {
            self.child
                .as_ref()
                .filter(|c| c.is_alive())
                .map(|c| c.started_at.elapsed())
        }
        #[cfg(not(windows))]
        {
            None
        }
    }

    pub fn maybe_reset_crash_backoff(&mut self) {
        if self
            .child_uptime()
            .is_some_and(|d| d >= Duration::from_secs(60))
        {
            self.crash_count = 0;
        }
    }

    pub fn stop(&mut self) {
        #[cfg(windows)]
        {
            self.child = None;
        }
        self.status = BrainStatus::Stopped;
    }

    /// Ensures a brain is reachable at `cfg.url` (attaching to an existing one or
    /// spawning and waiting up to 15 s for WebSocket readiness).
    pub fn ensure_ready(&mut self, cfg: &BrainLaunchConfig, auto_start: bool) -> BrainStatus {
        if probe_ws_handshake(&cfg.url) {
            let ext = !self.is_managing_child();
            self.status = BrainStatus::Ready { external: ext };
            return self.status.clone();
        }
        let Some((host, port)) = brain_launch::local_endpoint(&cfg.url) else {
            let msg = format!("Brain at {} is unreachable.", cfg.url);
            self.status = BrainStatus::Failed(msg);
            return self.status.clone();
        };
        if !auto_start {
            let msg = "No brain is running there. Turn on auto-start in Settings or start `freefall serve`.".to_string();
            self.status = BrainStatus::Failed(msg);
            return self.status.clone();
        }
        if probe_port_listening(&host, port) {
            // If the listener is our own hung child (previous spawn timed
            // out), kill it and fall through to a fresh spawn instead of
            // blaming "another program" forever.
            if self.is_managing_child() {
                self.stop();
                std::thread::sleep(Duration::from_millis(300));
            }
            if probe_port_listening(&host, port) {
                let msg = format!(
                    "Port {port} is taken by another program. Quit it, or change the brain URL in Settings."
                );
                self.status = BrainStatus::Failed(msg);
                return self.status.clone();
            }
        }

        #[cfg(windows)]
        {
            self.stop();
            self.status = BrainStatus::Starting;
            let proc = match win_proc::spawn_supervised(cfg, &host, port) {
                Ok(p) => p,
                Err(e) => {
                    self.status = BrainStatus::Failed(e);
                    return self.status.clone();
                }
            };
            let log_path = proc.log_path.clone();
            let bundled = proc.bundled;
            self.child = Some(proc);

            let deadline = Instant::now() + Duration::from_secs(15);
            while Instant::now() < deadline {
                // Cheap TCP gate first so we do not pay a full WS handshake
                // attempt against a port that is not listening yet.
                if probe_port_listening(&host, port) && probe_ws_handshake(&cfg.url) {
                    self.status = BrainStatus::Ready { external: false };
                    return self.status.clone();
                }
                if !self.is_managing_child() {
                    let tail = win_proc::read_log_tail(&log_path, 4096);
                    let p_info = brain_launch::provider(&cfg.provider);
                    let reason = if tail.is_empty()
                        && p_info.key_account.is_some_and(|a| !secrets::has_secret(a))
                    {
                        format!("{} needs an API key in Settings > Models.", p_info.name)
                    } else {
                        brain_launch::explain_failure(&tail, port, bundled)
                    };
                    self.status = BrainStatus::Failed(reason);
                    return self.status.clone();
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            let tail = win_proc::read_log_tail(&log_path, 4096);
            let reason = brain_launch::explain_failure(&tail, port, bundled);
            // Kill the hung child so the next Retry spawns fresh instead of
            // finding its own zombie holding the port.
            self.stop();
            self.status = BrainStatus::Failed(reason);
            self.status.clone()
        }
        #[cfg(not(windows))]
        {
            let _ = (host, port);
            self.status = BrainStatus::Failed("Brain supervisor runs on Windows only.".into());
            self.status.clone()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn child_env_filters_system_vars_and_never_drops_explicit_keys() {
        let mut sys = BTreeMap::new();
        sys.insert("SYSTEMROOT".into(), r"C:\Windows".into());
        sys.insert("SECRET_LEAK".into(), "must-not-inherit".into());

        let mut keys = BTreeMap::new();
        keys.insert("OPENAI_API_KEY".into(), "sk-TEST-12345678".into());
        keys.insert("EMPTY_KEY".into(), "".into());

        let child = build_child_env(&sys, &keys);
        assert_eq!(child.get("SYSTEMROOT").map(String::as_str), Some(r"C:\Windows"));
        assert!(!child.contains_key("SECRET_LEAK"));
        assert_eq!(
            child.get("OPENAI_API_KEY").map(String::as_str),
            Some("sk-TEST-12345678")
        );
        assert_eq!(child.get("FREEFALL_APP_KEYS").map(String::as_str), Some("OPENAI_API_KEY"));
        assert_eq!(child.get("FREEFALL_EXIT_WITH_APP").map(String::as_str), Some("1"));
    }

    #[test]
    fn backoff_matches_section_7_8() {
        assert!((reconnect_backoff_s(0, 0.0) - 0.25).abs() < 1e-6);
        assert!((reconnect_backoff_s(0, 1.0) - 0.50).abs() < 1e-6);
        assert!((reconnect_backoff_s(6, 1.0) - 30.0).abs() < 1e-6);
    }
}

/// Result of `freefall doctor --check-provider --json` (brain-side
/// connection test). `plain_reason` is shown to the user verbatim.
#[derive(Debug, Clone, PartialEq)]
pub struct ProviderCheck {
    pub ok: bool,
    pub code: String,
    pub internet: Option<bool>,
    pub key_valid: Option<bool>,
    pub model_reply: Option<String>,
    pub plain_reason: String,
    pub provider: String,
    pub latency_ms: Option<f64>,
}

impl ProviderCheck {
    pub fn failed(code: &str, reason: impl Into<String>, provider: &str) -> Self {
        Self {
            ok: false,
            code: code.to_string(),
            internet: None,
            key_valid: None,
            model_reply: None,
            plain_reason: reason.into(),
            provider: provider.to_string(),
            latency_ms: None,
        }
    }
}

/// Parses the doctor JSON (all fields always present per connection.py).
/// Tolerates leading log lines by taking the last JSON-object line.
pub fn parse_provider_check(stdout: &str, spec: &str) -> ProviderCheck {
    let line = stdout
        .lines()
        .map(str::trim)
        .rfind(|l| l.starts_with('{') && l.ends_with('}'));
    let Some(line) = line else {
        return ProviderCheck::failed(
            "error",
            "The connection test did not return a result. Try again.",
            spec,
        );
    };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
        return ProviderCheck::failed(
            "error",
            "The connection test returned something unreadable. Try again.",
            spec,
        );
    };
    ProviderCheck {
        ok: v.get("ok").and_then(|x| x.as_bool()).unwrap_or(false),
        code: v
            .get("code")
            .and_then(|x| x.as_str())
            .unwrap_or("error")
            .to_string(),
        internet: v.get("internet").and_then(|x| x.as_bool()),
        key_valid: v.get("key_valid").and_then(|x| x.as_bool()),
        model_reply: v
            .get("model_reply")
            .and_then(|x| x.as_str())
            .map(str::to_string),
        plain_reason: v
            .get("plain_reason")
            .and_then(|x| x.as_str())
            .unwrap_or("The connection test finished without a reason.")
            .to_string(),
        provider: v
            .get("provider")
            .and_then(|x| x.as_str())
            .unwrap_or(spec)
            .to_string(),
        latency_ms: v.get("latency_ms").and_then(|x| x.as_f64()),
    }
}

/// Runs the brain-side connection test with the SAME environment the brain
/// gets (minimal system vars + saved key vars), plus `typed_key` overriding
/// the provider's key var so an unsaved key can be tested. Blocking: call
/// off the UI thread. Hard timeout kills the child.
pub fn run_provider_check(
    provider: &str,
    model: &str,
    live_provider: &str,
    typed_key: Option<&str>,
    timeout: Duration,
) -> ProviderCheck {
    let spec = brain_launch::spec(provider, model);
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|p| p.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."));
    let Some(plan) = find_python_for_app(&exe_dir) else {
        return ProviderCheck::failed(
            "error",
            "Orbit's brain files were not found, so the connection test cannot run. Reinstall Orbit, then try again.",
            &spec,
        );
    };
    let needed = brain_launch::brain_key_accounts(provider, live_provider);
    let mut key_map = secrets::keys_for(&needed);
    if let (Some(acct), Some(key)) = (
        brain_launch::provider(provider).key_account,
        typed_key.map(str::trim).filter(|k| !k.is_empty()),
    ) {
        key_map.insert(acct.to_string(), key.to_string());
    }
    let sys_env: BTreeMap<String, String> = std::env::vars().collect();
    let child_env = build_child_env(&sys_env, &key_map);
    for v in key_map.values_mut() {
        // SAFETY: overwrite credential bytes before drop.
        unsafe { secrets::wipe_bytes(v.as_bytes_mut()) };
    }
    drop(key_map);

    let mut cmd = std::process::Command::new(&plan.python);
    cmd.args(&plan.flags)
        .args([
            "-m",
            "freefall.cli",
            "doctor",
            "--check-provider",
            "--json",
            "--provider",
            &spec,
        ])
        .env_clear()
        .envs(&child_env)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            return ProviderCheck::failed(
                "error",
                format!("The connection test could not start: {e}"),
                &spec,
            );
        }
    };
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(_status)) => break,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return ProviderCheck::failed(
                        "timeout",
                        "The connection test timed out. Check your internet connection, then try again.",
                        &spec,
                    );
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => {
                return ProviderCheck::failed(
                    "error",
                    format!("The connection test failed: {e}"),
                    &spec,
                );
            }
        }
    }
    use std::io::Read;
    let mut out = String::new();
    if let Some(mut stdout) = child.stdout.take() {
        let _ = stdout.read_to_string(&mut out);
    }
    parse_provider_check(&out, &spec)
}

#[cfg(test)]
mod provider_check_tests {
    use super::*;

    #[test]
    fn parses_doctor_json_and_shows_plain_reason() {
        let stdout = "some log line\n{\"ok\": false, \"code\": \"no_credits\", \"internet\": true, \"key_valid\": true, \"model_reply\": null, \"plain_reason\": \"OpenRouter says this account is out of credit.\", \"provider\": \"openrouter:nvidia/nemotron-3.5-super-vl:free\", \"latency_ms\": 812.0, \"first_token_ms\": null}\n";
        let r = parse_provider_check(stdout, "openrouter:x");
        assert!(!r.ok);
        assert_eq!(r.code, "no_credits");
        assert_eq!(r.internet, Some(true));
        assert_eq!(r.key_valid, Some(true));
        assert!(r.plain_reason.contains("out of credit"));
        let ok = parse_provider_check(
            "{\"ok\":true,\"code\":\"ok\",\"internet\":true,\"key_valid\":true,\"model_reply\":\"OK\",\"plain_reason\":\"Connected.\",\"provider\":\"openrouter:m\",\"latency_ms\":10.0,\"first_token_ms\":9.0}",
            "openrouter:m",
        );
        assert!(ok.ok && ok.model_reply.as_deref() == Some("OK"));
        assert_eq!(parse_provider_check("garbage", "s").code, "error");
    }
}
