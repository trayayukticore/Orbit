use std::env;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=manifest/Freefall.manifest");
    println!("cargo:rerun-if-changed=assets/orbit.rc");
    println!("cargo:rerun-if-changed=assets/orbit.ico");
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "windows" {
        return;
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let manifest = manifest_dir.join("manifest").join("Freefall.manifest");
    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if target_env == "msvc" {
        for bin in ["Orbit", "Orbit-Setup"] {
            println!("cargo:rustc-link-arg-bin={bin}=/MANIFEST:EMBED");
            println!("cargo:rustc-link-arg-bin={bin}=/MANIFESTINPUT:{}", manifest.display());
        }
    }

    // Compile the Win32 icon resource so Orbit.exe carries assets/orbit.ico in Explorer & Taskbar.
    if let Ok(out_dir) = env::var("OUT_DIR") {
        let rc_path = manifest_dir.join("assets").join("orbit.rc");
        let assets_dir = manifest_dir.join("assets");
        if target_env == "gnu" {
            let res_obj = PathBuf::from(&out_dir).join("orbit_res.o");
            if let Ok(status) = std::process::Command::new("windres")
                .args(["-I"])
                .arg(&assets_dir)
                .args(["-i"])
                .arg(&rc_path)
                .args(["-O", "coff", "-o"])
                .arg(&res_obj)
                .status()
                && status.success()
            {
                println!("cargo:rustc-link-arg-bin=Orbit={}", res_obj.display());
                println!("cargo:rustc-link-arg-bin=Orbit-Setup={}", res_obj.display());
            }
        } else if target_env == "msvc" {
            let res_file = PathBuf::from(&out_dir).join("orbit.res");
            if let Ok(status) = std::process::Command::new("rc.exe")
                .args(["/nologo", "/fo"])
                .arg(&res_file)
                .arg(&rc_path)
                .status()
                && status.success()
            {
                println!("cargo:rustc-link-arg-bin=Orbit={}", res_file.display());
                println!("cargo:rustc-link-arg-bin=Orbit-Setup={}", res_file.display());
            }
        }
    }

    // Copy WebView2Loader.dll beside the target output folder when targeting GNU (or local tests),
    // because webview2-com-sys links dynamically via WebView2Loader.dll on non-MSVC toolchains.
    if let (Ok(out_dir), Ok(target_arch)) = (env::var("OUT_DIR"), env::var("CARGO_CFG_TARGET_ARCH"))
        && let Some(arch_dir) = match target_arch.as_str() {
            "x86_64" => Some("x64"),
            "aarch64" => Some("arm64"),
            "x86" => Some("x86"),
            _ => None,
        }
    {
        let out_path = PathBuf::from(&out_dir);
        if let Some(profile_dir) = out_path.ancestors().nth(3) {
            for search in out_path.ancestors().take(4) {
                let candidate = search
                    .join("build")
                    .read_dir()
                    .ok()
                    .into_iter()
                    .flatten()
                    .flatten()
                    .map(|e| e.path().join("out").join(arch_dir).join("WebView2Loader.dll"))
                    .find(|p| p.is_file());
                if let Some(dll) = candidate {
                    let _ = std::fs::copy(&dll, profile_dir.join("WebView2Loader.dll"));
                    let deps_dir = profile_dir.join("deps");
                    if deps_dir.is_dir() {
                        let _ = std::fs::copy(&dll, deps_dir.join("WebView2Loader.dll"));
                    }
                    break;
                }
            }
        }
    }
}
