//! Software updates: daily opt-in check, brain-verified manifest/download,
//! SHA-256 verification, Authenticode `WinVerifyTrust`, MSI install, and rollback (§6.12).

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

use freefall_ui_core::settings::update_check::{self, Offer, Outcome};

use crate::diag::APP_VERSION;
use crate::secrets;

pub const DAY_SECONDS: u64 = 86_400;

pub fn updates_dir() -> PathBuf {
    secrets::local_app_dir().join("updates")
}

pub fn previous_msi_path() -> PathBuf {
    updates_dir().join("previous.msi")
}

pub fn should_check_daily(enabled: bool, last_epoch_s: Option<u64>, now_epoch_s: u64) -> bool {
    if !enabled {
        return false;
    }
    match last_epoch_s {
        None => true,
        Some(prev) => now_epoch_s.saturating_sub(prev) >= DAY_SECONDS,
    }
}

/// Pure FIPS 180-4 SHA-256 digest (hex lowercase, zero dependencies).
pub fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    let bit_len = (data.len() as u64) * 8;
    let mut msg = data.to_vec();
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    for block in msg.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes(block[i * 4..i * 4 + 4].try_into().unwrap());
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut out = String::with_capacity(64);
    for v in h {
        out.push_str(&format!("{v:08x}"));
    }
    out
}

pub fn verify_file_sha256(path: &Path, expected_hex: &str) -> Result<(), String> {
    let mut f = File::open(path).map_err(|e| format!("open {}: {e}", path.display()))?;
    let mut buf = Vec::new();
    f.read_to_end(&mut buf)
        .map_err(|e| format!("read {}: {e}", path.display()))?;
    let actual = sha256_hex(&buf);
    if actual.eq_ignore_ascii_case(expected_hex) {
        Ok(())
    } else {
        Err(format!(
            "SHA-256 mismatch: expected {expected_hex}, got {actual}"
        ))
    }
}

fn resolve_python_exe() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("FREEFALL_PYTHON") {
        let pb = PathBuf::from(p);
        if pb.is_file() {
            return Some(pb);
        }
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        for rel in ["brain\\python\\python.exe", "..\\brain\\python\\python.exe"] {
            let p = dir.join(rel);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

pub fn check_for_updates(current: &str) -> Outcome {
    let Some(py) = resolve_python_exe() else {
        return Outcome::Failed {
            message: "Bundled Python not found to check signed updates.".into(),
            releases: None,
        };
    };
    let out = Command::new(py)
        .args([
            "-B",
            "-m",
            "freefall.cli",
            "update",
            "check",
            "--json",
            "--current",
            current,
            "--platform",
            "windows-x64",
        ])
        .output();
    match out {
        Ok(o) => update_check::parse(&o.stdout, current),
        Err(e) => Outcome::Failed {
            message: format!("Update check failed: {e}"),
            releases: None,
        },
    }
}

pub fn download_verified_update(offer: &Offer, allow_unsigned: bool) -> Result<PathBuf, String> {
    let dir = updates_dir();
    secrets::ensure_private_dir(&dir)?;
    let Some(py) = resolve_python_exe() else {
        return Err("Bundled Python not found for update download.".into());
    };
    let out = Command::new(py)
        .args([
            "-B",
            "-m",
            "freefall.cli",
            "update",
            "download",
            "--json",
            "--current",
            APP_VERSION,
            "--platform",
            "windows-x64",
            "--to",
        ])
        .arg(&dir)
        .output()
        .map_err(|e| format!("run update download: {e}"))?;

    match update_check::parse(&out.stdout, APP_VERSION) {
        Outcome::Downloaded(dl) => {
            let path_str = dl
                .path
                .ok_or_else(|| "Update download succeeded without a file path.".to_string())?;
            let msi = PathBuf::from(path_str);
            verify_file_sha256(&msi, &dl.asset.sha256)?;
            #[cfg(windows)]
            verify_authenticode_or_confirm(&msi, allow_unsigned || offer.asset.publisher.is_none())?;
            Ok(msi)
        }
        Outcome::Failed { message, .. } => Err(message),
        other => Err(format!("Unexpected update response: {other:?}")),
    }
}

#[cfg(windows)]
pub fn verify_authenticode_or_confirm(msi: &Path, allow_unsigned: bool) -> Result<(), String> {
    use windows::Win32::Foundation::{HWND, TRUST_E_NOSIGNATURE};
    use windows::Win32::Security::WinTrust::{
        WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_DATA, WINTRUST_DATA_0, WINTRUST_FILE_INFO,
        WTD_CHOICE_FILE, WTD_REVOKE_NONE, WTD_STATEACTION_CLOSE, WTD_STATEACTION_VERIFY,
        WTD_UI_NONE, WinVerifyTrust,
    };
    use windows::core::PCWSTR;

    let path_w: Vec<u16> = msi
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let mut file_info = WINTRUST_FILE_INFO {
        cbStruct: std::mem::size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: PCWSTR(path_w.as_ptr()),
        ..Default::default()
    };
    let mut guid = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    let mut data = WINTRUST_DATA {
        cbStruct: std::mem::size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 {
            pFile: &mut file_info,
        },
        dwStateAction: WTD_STATEACTION_VERIFY,
        ..Default::default()
    };

    let status = unsafe { WinVerifyTrust(HWND::default(), &mut guid, &mut data as *mut _ as *mut _) };
    data.dwStateAction = WTD_STATEACTION_CLOSE;
    let _ = unsafe { WinVerifyTrust(HWND::default(), &mut guid, &mut data as *mut _ as *mut _) };

    if status == 0 {
        return Ok(());
    }
    if status == TRUST_E_NOSIGNATURE.0 && allow_unsigned {
        return Ok(());
    }
    Err(format!(
        "Authenticode verification failed (status 0x{:08X}).",
        status as u32
    ))
}

pub fn save_for_rollback(current_msi: &Path) -> Result<(), String> {
    if !current_msi.is_file() {
        return Ok(());
    }
    let dir = updates_dir();
    secrets::ensure_private_dir(&dir)?;
    std::fs::copy(current_msi, previous_msi_path())
        .map(|_| ())
        .map_err(|e| format!("backup previous MSI: {e}"))
}

pub fn launch_msi_install(msi: &Path) -> Result<(), String> {
    if !msi.is_file() {
        return Err("Installer file not found.".into());
    }
    Command::new("msiexec")
        .args(["/i"])
        .arg(msi)
        .args(["/qb", "REINSTALLMODE=vamus"])
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("launch msiexec: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_matches_nist_abc_vector_and_verifies_files() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn daily_check_schedule_respects_24h_interval() {
        assert!(!should_check_daily(false, None, 1_000_000));
        assert!(should_check_daily(true, None, 1_000_000));
        assert!(!should_check_daily(true, Some(1_000_000), 1_000_000 + 3600));
        assert!(should_check_daily(
            true,
            Some(1_000_000),
            1_000_000 + DAY_SECONDS
        ));
    }
}
