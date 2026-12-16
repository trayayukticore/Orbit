#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use std::path::Path;

use freefall_windows_app::{app, diag};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version") {
        diag::print_version();
        return;
    }
    if args.iter().any(|a| a == "--selftest") {
        match diag::run_selftest() {
            Ok(notes) => {
                for n in notes {
                    println!("OK: {n}");
                }
                return;
            }
            Err(e) => {
                eprintln!("FAIL: {e}");
                std::process::exit(1);
            }
        }
    }
    if args.iter().any(|a| a == "--doctor") {
        println!("{}", diag::run_doctor());
        return;
    }
    if let Some(pos) = args.iter().position(|a| a == "--shots") {
        let dir = args.get(pos + 1).map(String::as_str).unwrap_or("shots");
        if let Err(e) = diag::export_ui_manifest(Path::new(dir)) {
            eprintln!("shots error: {e}");
            std::process::exit(1);
        }
        return;
    }

    let background = args.iter().any(|a| a == "--background");
    let fake = args.iter().any(|a| a == "--fake");
    let code = app::run_app(background, fake);
    if code != 0 {
        std::process::exit(code);
    }
}
