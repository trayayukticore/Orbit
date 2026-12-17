//! Windows Credential Manager secret storage (`Orbit/<ENV_NAME>`), private
//! `%LOCALAPPDATA%\Orbit\` folder ACLs, and host-side API key verification.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use freefall_ui_core::settings::brain_launch;
#[cfg(windows)]
use freefall_ui_core::settings::key_check::{self, ApiDiagnostic, ApiState, Verdict};

pub const CRED_PREFIX: &str = "Orbit/";
pub const MAX_SECRET_BYTES: usize = 2560;

pub fn target_name(account: &str) -> String {
    format!("{CRED_PREFIX}{account}")
}

/// Zeroes a String/Vec buffer in place using volatile writes so keys do not linger in freed heap memory.
pub fn wipe_bytes(buf: &mut [u8]) {
    for b in buf.iter_mut() {
        // SAFETY: `b` points to valid owned mutable memory inside `buf`.
        unsafe { std::ptr::write_volatile(b as *mut u8, 0) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

pub fn local_app_dir() -> PathBuf {
    if let Ok(local) = std::env::var("LOCALAPPDATA")
        && !local.trim().is_empty()
    {
        return PathBuf::from(local).join("Orbit");
    }
    std::env::temp_dir().join("Orbit")
}

pub fn parse_models_response(provider: &str, body: &str) -> Vec<String> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(body) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if let Some(arr) = v.get("data").and_then(|d| d.as_array()) {
        for item in arr {
            if let Some(id) = item.get("id").and_then(|x| x.as_str()) {
                out.push(id.to_string());
            }
        }
    }
    if let Some(arr) = v.get("models").and_then(|m| m.as_array()) {
        for item in arr {
            if let Some(name) = item.get("name").and_then(|x| x.as_str()) {
                let clean = if provider.eq_ignore_ascii_case("Gemini") {
                    name.strip_prefix("models/").unwrap_or(name)
                } else {
                    name
                };
                out.push(clean.to_string());
            }
        }
    }
    out
}

pub fn check_model_in_list(model: &str, listed: &[String]) -> Option<bool> {
    let m = model.trim();
    if m.is_empty() || listed.is_empty() {
        return None;
    }
    Some(
        listed
            .iter()
            .any(|cand| cand.eq_ignore_ascii_case(m) || cand.trim_end_matches(":latest").eq_ignore_ascii_case(m)),
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedEndpoint {
    pub https: bool,
    pub host: String,
    pub port: u16,
    pub base_path: String,
}

pub fn parse_http_endpoint(raw: &str, default_port: u16) -> Option<ParsedEndpoint> {
    let trimmed = raw.trim().trim_end_matches('/');
    let (https, rest) = if let Some(r) = trimmed.strip_prefix("https://") {
        (true, r)
    } else {
        (false, trimmed.strip_prefix("http://")?)
    };
    let (host_port, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, ""),
    };
    if host_port.is_empty() {
        return None;
    }
    let (host, port) = if let Some(colon) = host_port.rfind(':') {
        let p = host_port[colon + 1..].parse::<u16>().ok()?;
        (&host_port[..colon], p)
    } else {
        (host_port, if https { 443 } else { default_port })
    };
    Some(ParsedEndpoint {
        https,
        host: host.to_string(),
        port,
        base_path: path.to_string(),
    })
}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::ffi::c_void;
    use windows::Win32::Foundation::{CloseHandle, ERROR_NOT_FOUND, GetLastError, HANDLE, HLOCAL, LocalFree};
    use windows::Win32::Networking::WinHttp::{
        WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
        WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders, WinHttpReadData,
        WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetTimeouts,
    };
    use windows::Win32::Security::Authorization::{
        ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1, SE_FILE_OBJECT,
        SetNamedSecurityInfoW,
    };
    use windows::Win32::Security::Credentials::{
        CRED_MAX_CREDENTIAL_BLOB_SIZE, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW,
        CredFree, CredReadW, CredWriteW,
    };
    use windows::Win32::Security::{
        ACL, DACL_SECURITY_INFORMATION, GetSecurityDescriptorDacl, GetTokenInformation,
        PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, TOKEN_QUERY, TOKEN_USER, TokenUser,
    };
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    use windows::core::{BOOL, HSTRING, PCWSTR, PWSTR};

    fn wide_z(s: &str) -> Vec<u16> {
        let mut v: Vec<u16> = s.encode_utf16().collect();
        v.push(0);
        v
    }

    pub fn write_secret(account: &str, secret: &str) -> Result<(), String> {
        let trimmed = secret.trim();
        let bytes = trimmed.as_bytes();
        if bytes.len() > CRED_MAX_CREDENTIAL_BLOB_SIZE as usize {
            return Err(format!(
                "Key is too long for Windows Credential Manager (max {} bytes).",
                CRED_MAX_CREDENTIAL_BLOB_SIZE
            ));
        }
        let target_w = wide_z(&target_name(account));
        let user_w = wide_z(account);
        let mut blob = bytes.to_vec();
        let cred = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            TargetName: PWSTR(target_w.as_ptr() as *mut u16),
            CredentialBlobSize: blob.len() as u32,
            CredentialBlob: blob.as_mut_ptr(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            UserName: PWSTR(user_w.as_ptr() as *mut u16),
            ..Default::default()
        };
        // SAFETY: all pointers remain valid across CredWriteW.
        let res = unsafe { CredWriteW(&cred, 0) };
        wipe_bytes(&mut blob);
        res.map_err(|e| format!("Credential Manager write failed: {e}"))
    }

    pub fn read_secret(account: &str) -> Result<Option<String>, String> {
        let target_w = wide_z(&target_name(account));
        let mut ptr: *mut CREDENTIALW = std::ptr::null_mut();
        // SAFETY: target_w is null-terminated; ptr is freed via CredFree.
        match unsafe { CredReadW(PCWSTR(target_w.as_ptr()), CRED_TYPE_GENERIC, None, &mut ptr) } {
            Ok(()) => {}
            Err(e) if e.code() == ERROR_NOT_FOUND.to_hresult() => return Ok(None),
            Err(e) => return Err(format!("Credential Manager read failed: {e}")),
        }
        // SAFETY: CredReadW succeeded, so `ptr` points to a valid CREDENTIALW.
        let out = unsafe {
            let cred = &*ptr;
            let len = cred.CredentialBlobSize as usize;
            let raw = if len == 0 || cred.CredentialBlob.is_null() {
                String::new()
            } else {
                let slice = std::slice::from_raw_parts(cred.CredentialBlob, len);
                String::from_utf8_lossy(slice).into_owned()
            };
            CredFree(ptr as *const c_void);
            raw
        };
        Ok(Some(out))
    }

    pub fn delete_secret(account: &str) -> Result<(), String> {
        let target_w = wide_z(&target_name(account));
        // SAFETY: valid target name.
        match unsafe { CredDeleteW(PCWSTR(target_w.as_ptr()), CRED_TYPE_GENERIC, None) } {
            Ok(()) => Ok(()),
            Err(e) if e.code() == ERROR_NOT_FOUND.to_hresult() => Ok(()),
            Err(e) => Err(format!("Credential Manager delete failed: {e}")),
        }
    }

    pub fn has_secret(account: &str) -> bool {
        matches!(read_secret(account), Ok(Some(v)) if !v.is_empty())
    }

    pub fn masked_suffix(account: &str) -> Option<String> {
        let Ok(Some(mut val)) = read_secret(account) else {
            return None;
        };
        let suffix = crate::ipc::mask_key_suffix(&val);
        // SAFETY: clears underlying UTF-8 bytes of temporary secret String before drop.
        unsafe { wipe_bytes(val.as_bytes_mut()) };
        (!suffix.is_empty()).then_some(suffix)
    }

    pub fn keys_for(accounts: &[&str]) -> BTreeMap<String, String> {
        let mut out = BTreeMap::new();
        for &acct in accounts {
            if let Ok(Some(val)) = read_secret(acct)
                && !val.is_empty()
            {
                out.insert(acct.to_string(), val);
            }
        }
        out
    }

    fn current_user_sid_string() -> Result<String, String> {
        // SAFETY: standard process token query; token and LocalFree cleaned up.
        unsafe {
            let mut token = HANDLE::default();
            OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)
                .map_err(|e| format!("OpenProcessToken: {e}"))?;
            let mut needed = 0u32;
            let _ = GetTokenInformation(token, TokenUser, None, 0, &mut needed);
            let mut buf = vec![0u8; needed.max(64) as usize];
            let res = GetTokenInformation(
                token,
                TokenUser,
                Some(buf.as_mut_ptr() as *mut c_void),
                buf.len() as u32,
                &mut needed,
            );
            let _ = CloseHandle(token);
            res.map_err(|e| format!("GetTokenInformation: {e}"))?;
            let tu = &*(buf.as_ptr() as *const TOKEN_USER);
            let mut sid_pwstr = PWSTR::null();
            ConvertSidToStringSidW(tu.User.Sid, &mut sid_pwstr).map_err(|e| format!("ConvertSidToStringSidW: {e}"))?;
            let sid_str = sid_pwstr.to_string().unwrap_or_default();
            let _ = LocalFree(Some(HLOCAL(sid_pwstr.0 as *mut c_void)));
            Ok(sid_str)
        }
    }

    pub fn ensure_private_dir(dir: &Path) -> Result<(), String> {
        std::fs::create_dir_all(dir).map_err(|e| format!("create dir {}: {e}", dir.display()))?;
        let sid = current_user_sid_string()?;
        let sddl = format!("D:P(A;OICI;FA;;;{sid})");
        let sddl_w = wide_z(&sddl);
        let path_w = wide_z(&dir.to_string_lossy());
        // SAFETY: converts valid SDDL string, extracts its DACL, applies protected DACL, and frees SD.
        unsafe {
            let mut sd = PSECURITY_DESCRIPTOR::default();
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                PCWSTR(sddl_w.as_ptr()),
                SDDL_REVISION_1,
                &mut sd,
                None,
            )
            .map_err(|e| format!("SDDL parse: {e}"))?;
            let mut present = BOOL(0);
            let mut defaulted = BOOL(0);
            let mut pdacl: *mut ACL = std::ptr::null_mut();
            let dacl_res = GetSecurityDescriptorDacl(sd, &mut present, &mut pdacl, &mut defaulted);
            let set_err = if dacl_res.is_ok() && present.as_bool() {
                let err = SetNamedSecurityInfoW(
                    PCWSTR(path_w.as_ptr()),
                    SE_FILE_OBJECT,
                    DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                    None,
                    None,
                    Some(pdacl as *const ACL),
                    None,
                );
                if err.0 != 0 {
                    Some(format!("SetNamedSecurityInfoW error {}", err.0))
                } else {
                    None
                }
            } else {
                Some("GetSecurityDescriptorDacl failed".into())
            };
            let _ = LocalFree(Some(HLOCAL(sd.0)));
            if let Some(msg) = set_err {
                return Err(msg);
            }
        }
        Ok(())
    }

    pub fn check_api_key_http(provider: &str, key: &str) -> Verdict {
        let (diag, _) = validate_provider_http(provider, "", key, "http://127.0.0.1:11434/v1");
        match diag.state {
            ApiState::Ready | ApiState::Authenticated | ApiState::ModelAvailable | ApiState::UnsupportedCapability => {
                Verdict::Valid
            }
            ApiState::RateLimited | ApiState::QuotaExceeded => Verdict::Limited,
            ApiState::InvalidKey | ApiState::AccessDenied => Verdict::Refused,
            _ => Verdict::Unreachable,
        }
    }

    pub fn validate_provider_http(
        provider: &str,
        model: &str,
        key: &str,
        local_endpoint: &str,
    ) -> (ApiDiagnostic, Vec<String>) {
        let info = brain_launch::provider(provider);
        let caps = brain_launch::capabilities(info.name, model);
        if info.scripted() {
            return (
                ApiDiagnostic {
                    state: ApiState::Ready,
                    title: "Demo mode ready".into(),
                    detail: "Offline scripted fixture active; no network or API key used.".into(),
                    recommendation: String::new(),
                    http_status: None,
                },
                vec!["demo".into()],
            );
        }
        if info.vendor == "chatgpt" {
            return (
                ApiDiagnostic {
                    state: ApiState::Authenticated,
                    title: "ChatGPT Codex CLI plan selected".into(),
                    detail: "Uses your local `codex login` session without storing a separate API key.".into(),
                    recommendation: String::new(),
                    http_status: None,
                },
                vec![info.default_model.into()],
            );
        }

        let is_local = matches!(info.vendor, "ollama" | "lmstudio" | "openai-compatible");
        if is_local {
            let def_port = if info.vendor == "lmstudio" { 1234 } else { 11434 };
            let ep = parse_http_endpoint(local_endpoint, def_port).unwrap_or(ParsedEndpoint {
                https: false,
                host: "127.0.0.1".into(),
                port: def_port,
                base_path: if info.vendor == "ollama" {
                    String::new()
                } else {
                    "/v1".into()
                },
            });
            let probe_path = if info.vendor == "ollama" && ep.base_path != "/v1" {
                format!("{}/api/tags", ep.base_path)
            } else if ep.base_path.ends_with("/v1") {
                format!("{}/models", ep.base_path)
            } else {
                format!("{}/v1/models", ep.base_path)
            };
            let k = key.trim();
            let header = if k.is_empty() {
                String::new()
            } else {
                format!("Authorization: Bearer {k}\r\n")
            };
            return match winhttp_get_full(ep.https, &ep.host, ep.port, &probe_path, &header) {
                Ok((status, body)) => {
                    let models = parse_models_response(info.name, &body);
                    let found = if (200..=299).contains(&status) {
                        check_model_in_list(model, &models)
                    } else {
                        None
                    };
                    let diag = key_check::classify(Some(status), None, &body, found, caps.image_understanding);
                    (diag, models)
                }
                Err(err_code) => (
                    key_check::classify(None, Some(err_code), "", None, caps.image_understanding),
                    Vec::new(),
                ),
            };
        }

        let k = key.trim();
        if k.is_empty() {
            return (
                ApiDiagnostic {
                    state: ApiState::NotConfigured,
                    title: "API key not configured".into(),
                    detail: format!("No key provided for {}.", info.name),
                    recommendation: info.key_hint.into(),
                    http_status: None,
                },
                Vec::new(),
            );
        }
        let (host, path, header) = match info.name {
            "OpenAI" => ("api.openai.com", "/v1/models", format!("Authorization: Bearer {k}\r\n")),
            "Anthropic" => (
                "api.anthropic.com",
                "/v1/models",
                format!("x-api-key: {k}\r\nanthropic-version: 2023-06-01\r\n"),
            ),
            "Gemini" => (
                "generativelanguage.googleapis.com",
                "/v1beta/models",
                format!("x-goog-api-key: {k}\r\n"),
            ),
            "OpenRouter" => ("openrouter.ai", "/api/v1/key", format!("Authorization: Bearer {k}\r\n")),
            "DeepSeek" => ("api.deepseek.com", "/models", format!("Authorization: Bearer {k}\r\n")),
            _ => {
                return (
                    key_check::classify(None, None, "", None, caps.image_understanding),
                    Vec::new(),
                );
            }
        };
        match winhttp_get_full(true, host, 443, path, &header) {
            Ok((status, body)) => {
                let models = parse_models_response(info.name, &body);
                let found = if (200..=299).contains(&status) {
                    check_model_in_list(model, &models)
                } else {
                    None
                };
                let diag = key_check::classify(Some(status), None, &body, found, caps.image_understanding);
                (diag, models)
            }
            Err(err_code) => (
                key_check::classify(None, Some(err_code), "", None, caps.image_understanding),
                Vec::new(),
            ),
        }
    }

    fn winhttp_get_full(https: bool, host: &str, port: u16, path: &str, headers: &str) -> Result<(u16, String), u32> {
        let agent = HSTRING::from("Orbit/0.3");
        let host_h = HSTRING::from(host);
        let method_h = HSTRING::from("GET");
        let path_h = HSTRING::from(path);
        let headers_w: Vec<u16> = headers.encode_utf16().collect();
        // SAFETY: WinHTTP session/connect/request handles are bounded by timeouts and closed on every path.
        unsafe {
            let session = WinHttpOpen(
                &agent,
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            );
            if session.is_null() {
                return Err(GetLastError().0);
            }
            let _ = WinHttpSetTimeouts(session, 3000, 4000, 5000, 6000);
            let conn = WinHttpConnect(session, &host_h, port, 0);
            if conn.is_null() {
                let e = GetLastError().0;
                let _ = WinHttpCloseHandle(session);
                return Err(e);
            }
            let flags = if https {
                WINHTTP_FLAG_SECURE
            } else {
                windows::Win32::Networking::WinHttp::WINHTTP_OPEN_REQUEST_FLAGS(0)
            };
            let req = WinHttpOpenRequest(
                conn,
                &method_h,
                &path_h,
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                flags,
            );
            if req.is_null() {
                let e = GetLastError().0;
                let _ = WinHttpCloseHandle(conn);
                let _ = WinHttpCloseHandle(session);
                return Err(e);
            }
            let opt_headers = if headers_w.is_empty() {
                None
            } else {
                Some(headers_w.as_slice())
            };
            let sent = WinHttpSendRequest(req, opt_headers, None, 0, 0, 0).is_ok()
                && WinHttpReceiveResponse(req, std::ptr::null_mut()).is_ok();
            let res = if sent {
                let mut code: u32 = 0;
                let mut size = size_of::<u32>() as u32;
                if WinHttpQueryHeaders(
                    req,
                    WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                    PCWSTR::null(),
                    Some(&mut code as *mut u32 as *mut c_void),
                    &mut size,
                    std::ptr::null_mut(),
                )
                .is_ok()
                {
                    let mut body_bytes = Vec::new();
                    let mut chunk = [0u8; 4096];
                    loop {
                        let mut read: u32 = 0;
                        if WinHttpReadData(req, chunk.as_mut_ptr() as *mut c_void, chunk.len() as u32, &mut read)
                            .is_err()
                            || read == 0
                        {
                            break;
                        }
                        body_bytes.extend_from_slice(&chunk[..read as usize]);
                        if body_bytes.len() >= 65_536 {
                            break;
                        }
                    }
                    Ok((code as u16, String::from_utf8_lossy(&body_bytes).into_owned()))
                } else {
                    Err(GetLastError().0)
                }
            } else {
                Err(GetLastError().0)
            };
            let _ = WinHttpCloseHandle(req);
            let _ = WinHttpCloseHandle(conn);
            let _ = WinHttpCloseHandle(session);
            res
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::*;
    pub fn write_secret(_account: &str, _secret: &str) -> Result<(), String> {
        Err("Credential Manager is only available on Windows".into())
    }
    pub fn read_secret(_account: &str) -> Result<Option<String>, String> {
        Ok(None)
    }
    pub fn delete_secret(_account: &str) -> Result<(), String> {
        Ok(())
    }
    pub fn has_secret(_account: &str) -> bool {
        false
    }
    pub fn masked_suffix(_account: &str) -> Option<String> {
        None
    }
    pub fn keys_for(_accounts: &[&str]) -> BTreeMap<String, String> {
        BTreeMap::new()
    }
    pub fn ensure_private_dir(dir: &Path) -> Result<(), String> {
        std::fs::create_dir_all(dir).map_err(|e| format!("create dir: {e}"))
    }
    pub fn check_api_key_http(_provider: &str, _key: &str) -> freefall_ui_core::settings::key_check::Verdict {
        freefall_ui_core::settings::key_check::Verdict::Unreachable
    }
    pub fn validate_provider_http(
        _provider: &str,
        _model: &str,
        _key: &str,
        _local_endpoint: &str,
    ) -> (freefall_ui_core::settings::key_check::ApiDiagnostic, Vec<String>) {
        (
            freefall_ui_core::settings::key_check::classify(None, None, "", None, true),
            Vec::new(),
        )
    }
}

pub use imp::{
    check_api_key_http, delete_secret, ensure_private_dir, has_secret, keys_for, masked_suffix, read_secret,
    validate_provider_http, write_secret,
};

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn credential_manager_round_trip_and_length_limit() {
        let acct = "__FREEFALL_TEST_DO_NOT_USE__";
        let _ = delete_secret(acct);
        assert!(!has_secret(acct));

        let too_big = "x".repeat(MAX_SECRET_BYTES + 10);
        assert!(write_secret(acct, &too_big).is_err());

        write_secret(acct, "sk-TEST-987654").unwrap();
        assert!(has_secret(acct));
        assert_eq!(masked_suffix(acct).as_deref(), Some("••••7654"));
        assert_eq!(read_secret(acct).unwrap().as_deref(), Some("sk-TEST-987654"));

        delete_secret(acct).unwrap();
        assert!(!has_secret(acct));
    }

    #[test]
    fn private_dir_acl_succeeds_for_current_user() {
        let dir = std::env::temp_dir().join("freefall-acl-smoke-test");
        ensure_private_dir(&dir).unwrap();
        assert!(dir.is_dir());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
