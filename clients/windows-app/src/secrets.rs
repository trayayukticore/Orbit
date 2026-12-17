//! Windows Credential Manager secret storage (`Orbit/<ENV_NAME>`), private
//! `%LOCALAPPDATA%\Orbit\` folder ACLs, and host-side API key verification.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[cfg(windows)]
use freefall_ui_core::settings::key_check::{self, Verdict};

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

#[cfg(windows)]
mod imp {
    use super::*;
    use std::ffi::c_void;
    use windows::Win32::Foundation::{CloseHandle, ERROR_NOT_FOUND, HANDLE, HLOCAL, LocalFree};
    use windows::Win32::Networking::WinHttp::{
        WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE, WinHttpCloseHandle, WinHttpConnect,
        WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable, WinHttpQueryHeaders,
        WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetTimeouts,
        WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
    };
    use windows::Win32::Security::Authorization::{
        ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
        SE_FILE_OBJECT, SetNamedSecurityInfoW,
    };
    use windows::Win32::Security::Credentials::{
        CRED_MAX_CREDENTIAL_BLOB_SIZE, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW,
        CredDeleteW, CredFree, CredReadW, CredWriteW,
    };
    use windows::Win32::Security::{
        DACL_SECURITY_INFORMATION, GetSecurityDescriptorDacl, GetTokenInformation,
        PSECURITY_DESCRIPTOR, PROTECTED_DACL_SECURITY_INFORMATION, TOKEN_QUERY, TOKEN_USER,
        TokenUser, ACL,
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
            ConvertSidToStringSidW(tu.User.Sid, &mut sid_pwstr)
                .map_err(|e| format!("ConvertSidToStringSidW: {e}"))?;
            let sid_str = sid_pwstr.to_string().unwrap_or_default();
            let _ = LocalFree(Some(HLOCAL(sid_pwstr.0 as *mut c_void)));
            Ok(sid_str)
        }
    }

    pub fn ensure_private_dir(dir: &Path) -> Result<(), String> {
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("create dir {}: {e}", dir.display()))?;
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

    /// Hard ceiling for any provider HTTPS check so a dead network can
    /// never freeze first-run (callers also run this off the UI thread).
    pub const KEY_CHECK_TIMEOUT_MS: i32 = 8_000;
    pub const MODEL_REPLY_TIMEOUT_MS: i32 = 30_000;

    pub fn check_api_key_http(provider: &str, key: &str) -> Verdict {
        key_check::verdict(check_api_key_http_status(provider, key))
    }

    /// Real provider HTTPS key check returning the HTTP status (`None` =
    /// offline / DNS / timeout / TLS failure). Never logs the key.
    pub fn check_api_key_http_status(provider: &str, key: &str) -> Option<u16> {
        let k = key.trim();
        if k.is_empty() {
            return None;
        }
        let (host, path, header) = match provider {
            "OpenAI" => (
                "api.openai.com",
                "/v1/models",
                format!("Authorization: Bearer {k}\r\n"),
            ),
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
            "OpenRouter" => (
                "openrouter.ai",
                "/api/v1/key",
                format!("Authorization: Bearer {k}\r\n"),
            ),
            "DeepSeek" => (
                "api.deepseek.com",
                "/models",
                format!("Authorization: Bearer {k}\r\n"),
            ),
            _ => return None,
        };
        winhttp_request("GET", host, path, &header, None, KEY_CHECK_TIMEOUT_MS)
            .map(|(status, _)| status)
    }

    /// Real one-shot model-reply POST (first-run Step 3). Returns
    /// `(status, body-capped)`; `None` status = no HTTP reply at all.
    pub fn provider_model_reply(
        provider: &str,
        model: &str,
        key: &str,
    ) -> (Option<u16>, String) {
        let Some(req) = key_check::test_request(provider, model, key) else {
            return (None, String::new());
        };
        match winhttp_request(
            "POST",
            req.host,
            &req.path,
            &req.headers,
            Some(req.body.as_bytes()),
            MODEL_REPLY_TIMEOUT_MS,
        ) {
            Some((status, body)) => (Some(status), body),
            None => (None, String::new()),
        }
    }

    fn winhttp_request(
        method: &str,
        host: &str,
        path: &str,
        headers: &str,
        body: Option<&[u8]>,
        timeout_ms: i32,
    ) -> Option<(u16, String)> {
        let agent = HSTRING::from("Orbit/0.2");
        let host_h = HSTRING::from(host);
        let method_h = HSTRING::from(method);
        let path_h = HSTRING::from(path);
        let headers_w: Vec<u16> = headers.encode_utf16().collect();
        // SAFETY: WinHTTP handles opened and closed cleanly within this scope.
        unsafe {
            let session = WinHttpOpen(
                &agent,
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            );
            if session.is_null() {
                return None;
            }
            // Resolve/connect/send/receive all bounded: no indefinite hangs.
            let _ = WinHttpSetTimeouts(session, timeout_ms, timeout_ms, timeout_ms, timeout_ms);
            let conn = WinHttpConnect(session, &host_h, 443, 0);
            if conn.is_null() {
                let _ = WinHttpCloseHandle(session);
                return None;
            }
            let req = WinHttpOpenRequest(
                conn,
                &method_h,
                &path_h,
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                WINHTTP_FLAG_SECURE,
            );
            let mut result: Option<(u16, String)> = None;
            if !req.is_null() {
                let (data_ptr, data_len) = match body {
                    Some(b) => (Some(b.as_ptr() as *const c_void), b.len() as u32),
                    None => (None, 0),
                };
                if WinHttpSendRequest(req, Some(&headers_w), data_ptr, data_len, data_len, 0)
                    .is_ok()
                    && WinHttpReceiveResponse(req, std::ptr::null_mut()).is_ok()
                {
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
                        // Read at most 64 KiB: enough to classify the reply,
                        // never an unbounded provider body.
                        let mut buf: Vec<u8> = Vec::new();
                        loop {
                            if buf.len() >= 64 * 1024 {
                                break;
                            }
                            let mut available: u32 = 0;
                            if WinHttpQueryDataAvailable(req, &mut available).is_err()
                                || available == 0
                            {
                                break;
                            }
                            let want = (available as usize).min(64 * 1024 - buf.len());
                            let start = buf.len();
                            buf.resize(start + want, 0);
                            let mut read: u32 = 0;
                            if WinHttpReadData(
                                req,
                                buf[start..].as_mut_ptr() as *mut c_void,
                                want as u32,
                                &mut read,
                            )
                            .is_err()
                                || read == 0
                            {
                                buf.truncate(start);
                                break;
                            }
                            buf.truncate(start + read as usize);
                        }
                        result = Some((code as u16, String::from_utf8_lossy(&buf).into_owned()));
                    }
                }
                let _ = WinHttpCloseHandle(req);
            }
            let _ = WinHttpCloseHandle(conn);
            let _ = WinHttpCloseHandle(session);
            result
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
    pub fn check_api_key_http(
        _provider: &str,
        _key: &str,
    ) -> freefall_ui_core::settings::key_check::Verdict {
        freefall_ui_core::settings::key_check::Verdict::Unreachable
    }
    pub fn check_api_key_http_status(_provider: &str, _key: &str) -> Option<u16> {
        None
    }
    pub fn provider_model_reply(
        _provider: &str,
        _model: &str,
        _key: &str,
    ) -> (Option<u16>, String) {
        (None, String::new())
    }
}

pub use imp::{
    check_api_key_http, check_api_key_http_status, delete_secret, ensure_private_dir, has_secret,
    keys_for, masked_suffix, provider_model_reply, read_secret, write_secret,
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
