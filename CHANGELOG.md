# Changelog (`CHANGELOG.md`)

All notable changes to Orbit are documented in this file.

## [0.3.0] - 2026-12-17
### Added
- 14 granular API & capability states (`NOT_CONFIGURED` through `UNSUPPORTED_CAPABILITY`) and WinHTTP credential/model pre-validation (`clients/ui-core/src/settings.rs`, `clients/windows-app/src/secrets.rs`).
- Provider capability registry (`Text`, `Vision`, `Streaming`, `Structured`, `Tools`, `Local`) plus `LM Studio` and `Local OpenAI-Compatible` endpoints.
- Background async worker thread (`spawn_bg_worker`) with monotonic generation tokens across UI validation, session events, brain readiness polling, and update checks.
- Orbit robot companion mode rendered in Direct2D (`D2dRenderer::draw_robot_companion`) with toggle setting (`Settings.robot_companion`).
- Orbit v0.3.0 Dark/Light theme, press-and-hold popover mic button, splash banner, Diagnostics settings pane, and Clear History action (`clients/windows-app/ui/`).
- Telugu (`te`) and English India (`en-IN`) language entries in Settings > Voice.
- Portable Windows x64 bundler (`clients/windows/packaging/build-portable.ps1`) and `THIRD-PARTY-NOTICES.txt`.

### Fixed
- Prevented overwriting saved keys before validation (`ISSUE 01` & `02`).
- Moved blocking network/update/brain-poll calls off the STA UI thread (`ISSUE 03`).
- Fail-closed Private Mode capture gate (`ISSUE 04`).
- Updated Python update feed repository to `trayayukticore/Orbit` with `Orbit-update-check` User-Agent (`ISSUE 05`).
- Wired live press-and-hold capture on the UI mic button (`ISSUE 06`) and removed duplicate `input.audio.end` emission (`ISSUE 07`).
- Removed all inline `<style>` tags and `style` DOM assignments blocked by CSP (`ISSUE 08`), guarded by unit test.
- Fixed `speed` and `cursor_speed` patching mismatch (`ISSUE 09`).
- Disposed stale sessions when privacy, confirmation, drawing visibility, voice, or provider settings change (`ISSUE 10`).
- Resolved `rustc` 2024 reserved-keyword compilation issues (`r#gen` -> `job_gen`) and bundled `pywin32.pth` for isolated `freefall.cli` imports.

## [0.2.0] - 2026-12-16
- Initial Orbit rebrand and baseline Windows x64 release derived from Freefall (`5ec62e4`).
