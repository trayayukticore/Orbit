//! Application settings schema, brain launch config, model selection, secret
//! scrubbing, update verification state, task history, and local memory
//! (ports `AppState.swift`, `BrainLaunch.swift`, `ModelChoice.swift`,
//! `KeyCheck.swift`, `ChatGPTPlan.swift`, `Memory.swift`, and `UpdateCheck.swift`).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::disclosure::{CaptureMode, Consent};
use crate::shortcuts::ShortcutSettings;
use crate::theme::buddy::Speed as BuddySpeed;

pub const DEFAULT_BRAIN_URL: &str = "ws://127.0.0.1:8765/v1/session";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AppMode {
    /// Default mode on any fresh install (Invariant 1).
    #[default]
    DryRun,
    Background,
    Drive,
    Guide,
}

impl AppMode {
    pub const fn as_wire(self) -> &'static str {
        match self {
            Self::DryRun => "dry-run",
            Self::Background => "background",
            Self::Drive => "drive",
            Self::Guide => "guide",
        }
    }

    pub fn from_wire(s: &str) -> Option<Self> {
        match s {
            "dry-run" => Some(Self::DryRun),
            "background" => Some(Self::Background),
            "drive" => Some(Self::Drive),
            "guide" => Some(Self::Guide),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PointerTolerancePreset {
    Sensitive,
    #[default]
    Standard,
    Assistive,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SpeechEngineKind {
    #[default]
    System,
    #[serde(rename = "openai")]
    OpenAi,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub version: u32,
    pub mode: AppMode,
    pub brain_url: String,
    pub provider: String,
    pub model: String,
    pub drive_consent: bool,
    pub confirm_risky: bool,
    pub countdown: u8,
    pub show_buddy: bool,
    pub follow_cursor: bool,
    pub speed: f64,
    pub let_model_see_freefall: bool,
    pub drawing_on: bool,
    pub drawings_visible: bool,
    pub cursor_speed: BuddySpeed,
    pub onboarded: bool,
    pub onboarding_resume_step: Option<String>,
    pub capture_mode: CaptureMode,
    pub private_app: String,
    pub disclosure_recipients: Vec<String>,
    pub auto_start_brain: bool,
    pub open_at_login: bool,
    pub update_daily_check: bool,
    pub last_update_check_epoch_s: Option<u64>,
    pub voice_local: bool,
    pub voice_language: String,
    pub speech_model: String,
    pub live_provider: String,
    pub voice_on: bool,
    pub voice_engine: SpeechEngineKind,
    pub voice_name: String,
    pub voice_rate: f64,
    pub mic_device_id: Option<String>,
    pub pointer_tolerance: PointerTolerancePreset,
    pub memory_enabled: bool,
    pub app_notes_enabled: bool,
    pub shortcuts: ShortcutSettings,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            version: 1,
            mode: AppMode::DryRun,
            brain_url: DEFAULT_BRAIN_URL.to_string(),
            // Fresh installs default to OpenRouter + its free vision model so
            // "paste one key and it works" holds with zero credits. Saving a
            // key for another provider switches to that provider (see
            // provider_after_saving_key).
            provider: "OpenRouter".to_string(),
            model: "nvidia/nemotron-3.5-super-vl:free".to_string(),
            drive_consent: false,
            confirm_risky: true,
            countdown: 3,
            show_buddy: true,
            follow_cursor: true,
            speed: 0.5,
            let_model_see_freefall: false,
            drawing_on: true,
            drawings_visible: true,
            cursor_speed: BuddySpeed::Normal,
            onboarded: false,
            onboarding_resume_step: None,
            capture_mode: CaptureMode::Screen,
            private_app: String::new(),
            disclosure_recipients: Vec::new(),
            auto_start_brain: true,
            open_at_login: false,
            update_daily_check: false,
            last_update_check_epoch_s: None,
            voice_local: false,
            voice_language: String::new(),
            speech_model: String::new(),
            live_provider: live_providers::APP_DEFAULT.to_string(),
            voice_on: false,
            voice_engine: SpeechEngineKind::System,
            voice_name: String::new(),
            voice_rate: 0.5,
            mic_device_id: None,
            pointer_tolerance: PointerTolerancePreset::Standard,
            memory_enabled: false,
            app_notes_enabled: true,
            shortcuts: ShortcutSettings::default(),
        }
    }
}

impl Settings {
    pub fn clamp_in_place(&mut self) {
        self.countdown = self.countdown.clamp(1, 10);
        self.speed = self.speed.clamp(0.0, 1.0);
        self.voice_rate = self.voice_rate.clamp(0.0, 1.0);
        self.live_provider = live_providers::for_app(Some(&self.live_provider));
        if !self.speech_model.is_empty() && LocalSpeechModel::named(&self.speech_model).is_none() {
            self.speech_model.clear();
        }
        if !self.drive_consent && self.mode == AppMode::Drive {
            self.mode = AppMode::Background;
        }
    }

    pub fn from_json_str(raw: &str) -> Result<Self, serde_json::Error> {
        let val: serde_json::Value = serde_json::from_str(raw)?;
        let legacy_accepted = val
            .get("disclosureAccepted")
            .or_else(|| val.get("disclosure_accepted"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let mut s: Self = serde_json::from_value(val)?;
        if s.disclosure_recipients.is_empty() && legacy_accepted {
            let voice_local = s.voice_local || !s.speech_model.is_empty();
            let p = brain_launch::provider(&s.provider);
            let legacy = crate::disclosure::recipients(
                p.vendor,
                Some(&s.model),
                None,
                false,
                None,
                voice_local,
            );
            let mut consent = Consent::default();
            consent.accept(&legacy);
            s.disclosure_recipients = consent
                .accepted
                .map(|set| set.into_iter().collect())
                .unwrap_or_default();
        }
        s.clamp_in_place();
        Ok(s)
    }
}

pub mod live_providers {
    pub const APP_DEFAULT: &str = "gemini-live:gemini-4-live";
    pub const APP_VENDORS: &[&str] = &[
        "gemini-live",
        "gemini",
        "openai-realtime",
        "realtime",
        "openai",
    ];

    pub fn for_app(spec: Option<&str>) -> String {
        let Some(s) = spec else {
            return APP_DEFAULT.to_string();
        };
        let vendor = s.split(':').next().unwrap_or("").to_ascii_lowercase();
        if APP_VENDORS.contains(&vendor.as_str()) {
            s.to_string()
        } else {
            APP_DEFAULT.to_string()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalSpeechModel {
    pub id: &'static str,
    pub name: &'static str,
    pub size: &'static str,
    pub note: &'static str,
}

impl LocalSpeechModel {
    pub const DEFAULT_ID: &'static str = "parakeet:v3";

    pub const ALL: &'static [Self] = &[
        Self {
            id: "parakeet:v3",
            name: "Parakeet v3",
            size: "670 MB",
            note: "Recommended. Accurate and quick, 25 European languages.",
        },
        Self {
            id: "canary:180m-flash",
            name: "Canary 180M Flash",
            size: "580 MB",
            note: "Fastest, but misses more words. English, French, German or Spanish.",
        },
        Self {
            id: "whisper:small",
            name: "Whisper Small",
            size: "250 MB",
            note: "Smallest, 99 languages. Quick; weaker on single words.",
        },
        Self {
            id: "whisper:turbo",
            name: "Whisper Turbo",
            size: "1.1 GB",
            note: "Accurate, 99 languages. Slower on CPU; uses up to 4 GB of memory.",
        },
    ];

    pub fn named(id: &str) -> Option<&'static Self> {
        Self::ALL.iter().find(|m| m.id == id)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum SpeechModelState {
    Checking,
    Unavailable,
    Missing,
    Ready,
    Downloading(f64),
    Failed(String),
}

impl SpeechModelState {
    pub fn parse_line(line: &str) -> Option<Self> {
        let trimmed = line.trim();
        let (head, tail) = match trimmed.split_once(' ') {
            Some((h, t)) => (h, Some(t.trim())),
            None => (trimmed, None),
        };
        match head {
            "unavailable" => Some(Self::Unavailable),
            "missing" => Some(Self::Missing),
            "ready" => Some(Self::Ready),
            "progress" => {
                let p: f64 = tail?.parse().ok()?;
                Some(Self::Downloading(p.clamp(0.0, 1.0)))
            }
            "error" => Some(Self::Failed(
                tail.filter(|s| !s.is_empty())
                    .unwrap_or("The speech model could not be installed.")
                    .to_string(),
            )),
            _ => None,
        }
    }
}

pub mod brain_launch {
    use super::{AppMode, LocalSpeechModel};

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct Provider {
        pub name: &'static str,
        pub vendor: &'static str,
        pub key_account: Option<&'static str>,
        pub default_model: &'static str,
        pub key_hint: &'static str,
    }

    impl Provider {
        pub const fn scripted(self) -> bool {
            matches!(self.vendor.as_bytes(), b"fake")
        }
    }

    pub const CHATGPT_PLAN_PROVIDER: &str = "ChatGPT plan";
    pub const LOCAL_STT: &str = "whisper-local";
    pub const LOCAL_STT_URL: &str = "http://127.0.0.1:8178/v1";

    pub const PROVIDERS: &[Provider] = &[
        Provider {
            name: "OpenRouter",
            vendor: "openrouter",
            key_account: Some("OPENROUTER_API_KEY"),
            default_model: "nvidia/nemotron-3.5-super-vl:free",
            key_hint: "One key for many models: openrouter.ai/keys",
        },
        Provider {
            name: "OpenAI",
            vendor: "openai",
            key_account: Some("OPENAI_API_KEY"),
            default_model: "gpt-6-luna",
            key_hint: "platform.openai.com/api-keys",
        },
        Provider {
            name: "Anthropic",
            vendor: "anthropic",
            key_account: Some("ANTHROPIC_API_KEY"),
            default_model: "claude-haiku-5-5",
            key_hint: "console.anthropic.com/settings/keys",
        },
        Provider {
            name: "Gemini",
            vendor: "gemini",
            key_account: Some("GEMINI_API_KEY"),
            default_model: "gemini-3.1-flash-lite",
            key_hint: "aistudio.google.com/apikey",
        },
        Provider {
            name: "DeepSeek",
            vendor: "deepseek",
            key_account: Some("DEEPSEEK_API_KEY"),
            default_model: "deepseek-flash",
            key_hint: "platform.deepseek.com/api_keys",
        },
        Provider {
            name: "Local",
            vendor: "ollama",
            key_account: None,
            default_model: "qwen2.5vl:7b",
            key_hint: "Runs on this PC with Ollama, no key needed",
        },
        Provider {
            name: CHATGPT_PLAN_PROVIDER,
            vendor: "chatgpt",
            key_account: None,
            default_model: "default",
            key_hint: "Uses your own Codex CLI (codex login), no API key",
        },
        Provider {
            name: "Demo",
            vendor: "fake",
            key_account: None,
            default_model: "demo",
            key_hint: "A scripted model for a first look: no key, no network",
        },
    ];

    pub const LANGUAGES: &[(&str, &str)] = &[
        ("", "Detect automatically"),
        ("en", "English"),
        ("es", "Spanish"),
        ("fr", "French"),
        ("de", "German"),
        ("pt", "Portuguese (Brazil)"),
        ("ar", "Arabic"),
        ("hi", "Hindi"),
        ("zh", "Chinese"),
        ("ja", "Japanese"),
        ("ko", "Korean"),
        ("ru", "Russian"),
    ];

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum SettingsChange {
        Nothing,
        Reconnect,
        Restart,
    }

    pub fn settings_change(brain_running: bool, session_open: bool) -> SettingsChange {
        if brain_running {
            SettingsChange::Restart
        } else if session_open {
            SettingsChange::Reconnect
        } else {
            SettingsChange::Nothing
        }
    }

    pub fn provider(name: &str) -> Provider {
        PROVIDERS
            .iter()
            .copied()
            .find(|p| p.name.eq_ignore_ascii_case(name))
            .unwrap_or(PROVIDERS[0])
    }

    pub fn key_accounts() -> Vec<&'static str> {
        PROVIDERS.iter().filter_map(|p| p.key_account).collect()
    }

    pub fn effective_mode(requested: AppMode, provider_name: &str, drive_consent: bool) -> AppMode {
        if provider(provider_name).scripted() {
            return if requested == AppMode::Guide {
                AppMode::Guide
            } else {
                AppMode::DryRun
            };
        }
        if requested == AppMode::Drive && !drive_consent {
            // Never silently downgrade to Background: its input path needs a
            // bound target app and fails every command in full-screen mode,
            // which reads as "Orbit does nothing". DryRun is the honest
            // no-consent mode (plans, clicks nothing).
            return AppMode::DryRun;
        }
        requested
    }

    pub fn brain_key_accounts(provider_name: &str, live_provider: &str) -> Vec<&'static str> {
        let live_vendor = live_provider
            .split(':')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        let live_key = match live_vendor.as_str() {
            "gemini-live" | "gemini" => Some("GEMINI_API_KEY"),
            "openai-realtime" | "realtime" | "openai" => Some("OPENAI_API_KEY"),
            _ => None,
        };
        let mut out = Vec::new();
        for acct in [provider(provider_name).key_account, live_key, Some("OPENAI_API_KEY")]
            .into_iter()
            .flatten()
        {
            if !out.contains(&acct) {
                out.push(acct);
            }
        }
        out
    }

    pub fn spec(provider_name: &str, model: &str) -> String {
        let p = provider(provider_name);
        let m = model.trim();
        format!(
            "{}:{}",
            p.vendor,
            if m.is_empty() { p.default_model } else { m }
        )
    }

    pub fn serve_voice_args(local: bool, language: &str, model: &str) -> Vec<String> {
        let mut out = Vec::new();
        if let Some(m) = LocalSpeechModel::named(model) {
            out.push("--stt".to_string());
            out.push(m.id.to_string());
        } else if local {
            out.push("--stt".to_string());
            out.push(LOCAL_STT.to_string());
        }
        if !language.is_empty() && LANGUAGES.iter().any(|&(code, _)| code == language) {
            out.push("--stt-language".to_string());
            out.push(language.to_string());
        }
        out
    }

    /// Parses a loopback WebSocket endpoint (`host`, `port`) if local.
    pub fn local_endpoint(url_str: &str) -> Option<(String, u16)> {
        let trimmed = url_str.trim();
        let rest = trimmed
            .strip_prefix("ws://")
            .or_else(|| trimmed.strip_prefix("wss://"))?;
        let authority = rest.split('/').next().unwrap_or(rest);
        let (host, port_str) = if let Some(bracketed) = authority.strip_prefix('[') {
            let end = bracketed.find(']')?;
            let h = &bracketed[..end];
            let p = bracketed[end + 1..].strip_prefix(':');
            (h, p)
        } else if let Some((h, p)) = authority.rsplit_once(':') {
            (h, Some(p))
        } else {
            (authority, None)
        };
        let lower_host = host.to_ascii_lowercase();
        if !matches!(lower_host.as_str(), "127.0.0.1" | "localhost" | "::1") {
            return None;
        }
        let port = match port_str {
            Some(p) => p.parse::<u16>().ok().filter(|&v| v > 0)?,
            None => 8765,
        };
        let normalized = if lower_host == "localhost" {
            "127.0.0.1".to_string()
        } else {
            lower_host
        };
        Some((normalized, port))
    }

    pub fn is_valid_session_url(url_str: &str) -> bool {
        let trimmed = url_str.trim();
        if trimmed.contains('#') {
            return false;
        }
        let Some(rest) = trimmed
            .strip_prefix("ws://")
            .or_else(|| trimmed.strip_prefix("wss://"))
        else {
            return false;
        };
        let authority = rest.split('/').next().unwrap_or("");
        if authority.is_empty() {
            return false;
        }
        if let Some(after) = authority.strip_prefix('[') {
            let Some(end) = after.find(']') else {
                return false;
            };
            if end == 0 {
                return false;
            }
            if let Some(port) = after[end + 1..].strip_prefix(':') {
                return port.parse::<u16>().is_ok_and(|p| p > 0);
            }
            return after[end + 1..].is_empty();
        }
        if let Some((h, p)) = authority.rsplit_once(':') {
            !h.is_empty() && p.parse::<u16>().is_ok_and(|v| v > 0)
        } else {
            true
        }
    }

    pub fn external_brain_note(brain_url: &str, provider_name: &str, key_saved: bool) -> String {
        let p = provider(provider_name);
        let mut note = format!("Using the brain already running at {brain_url}.");
        if let Some(account) = p.key_account
            && key_saved
        {
            note.push_str(&format!(
                " Your {} key is saved in Orbit, but this brain was started outside the app and uses its own environment ({account}).",
                p.name
            ));
        }
        note
    }

    /// Scrubs known secret values and common token/key shapes from UI or log text.
    pub fn redact(text: &str, secrets: &[&str]) -> String {
        let mut t = text.to_string();
        for &s in secrets {
            if s.len() >= 8 {
                t = t.replace(s, "[redacted]");
            }
        }
        t = redact_prefix(&t, "sk-", 8, is_token_char);
        t = redact_prefix(&t, "AIza", 30, is_token_char);
        t = redact_auth_header(&t, "Bearer ");
        t = redact_auth_header(&t, "Basic ");
        t = redact_query_keys(&t);
        t
    }

    fn is_token_char(b: u8) -> bool {
        b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')
    }

    fn is_header_tok_char(b: u8) -> bool {
        b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'~' | b'+' | b'/' | b'=' | b'-')
    }

    fn redact_prefix(s: &str, prefix: &str, min_tail: usize, pred: fn(u8) -> bool) -> String {
        let mut out = String::with_capacity(s.len());
        let bytes = s.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if s[i..].starts_with(prefix) && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric()) {
                let mut j = i + prefix.len();
                while j < bytes.len() && pred(bytes[j]) {
                    j += 1;
                }
                if j - (i + prefix.len()) >= min_tail {
                    out.push_str("[redacted]");
                    i = j;
                    continue;
                }
            }
            let ch = s[i..].chars().next().expect("valid utf8 boundary");
            out.push(ch);
            i += ch.len_utf8();
        }
        out
    }

    fn redact_auth_header(s: &str, scheme: &str) -> String {
        let mut out = String::with_capacity(s.len());
        let bytes = s.as_bytes();
        let scheme_lower = scheme.to_ascii_lowercase();
        let lower = s.to_ascii_lowercase();
        let mut i = 0;
        while i < bytes.len() {
            if lower[i..].starts_with(&scheme_lower)
                && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric())
            {
                let after = i + scheme.len();
                let mut j = after;
                while j < bytes.len() && is_header_tok_char(bytes[j]) {
                    j += 1;
                }
                if j - after >= 6 {
                    out.push_str(&s[i..after]);
                    out.push_str("[redacted]");
                    i = j;
                    continue;
                }
            }
            let ch = s[i..].chars().next().expect("valid utf8 boundary");
            out.push(ch);
            i += ch.len_utf8();
        }
        out
    }

    fn redact_query_keys(s: &str) -> String {
        const PARAMS: &[&str] = &["key=", "api_key=", "api-key=", "access_token=", "token="];
        let mut out = String::with_capacity(s.len());
        let lower = s.to_ascii_lowercase();
        let bytes = s.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if (bytes[i] == b'?' || bytes[i] == b'&')
                && let Some(param) = PARAMS
                    .iter()
                    .find(|&&p| lower[i + 1..].starts_with(p))
            {
                let val_start = i + 1 + param.len();
                let mut j = val_start;
                while j < bytes.len()
                    && !matches!(bytes[j], b'&' | b'"' | b'\'')
                    && !bytes[j].is_ascii_whitespace()
                {
                    j += 1;
                }
                if j > val_start {
                    out.push_str(&s[i..val_start]);
                    out.push_str("[redacted]");
                    i = j;
                    continue;
                }
            }
            let ch = s[i..].chars().next().expect("valid utf8 boundary");
            out.push(ch);
            i += ch.len_utf8();
        }
        out
    }

    /// True when a brain's self-reported provider spec (`session.created`)
    /// matches what this app would launch. A mismatch means a stale brain
    /// from an earlier run/provider is holding the port and must not be
    /// silently adopted (its key environment is not ours). `None` (old
    /// brain that does not report) is accepted.
    pub fn provider_spec_matches(reported: Option<&str>, expected_spec: &str) -> bool {
        let Some(reported) = reported.map(str::trim).filter(|r| !r.is_empty()) else {
            return true;
        };
        let (rv, rm) = reported.split_once(':').unwrap_or((reported, ""));
        let (ev, em) = expected_spec.split_once(':').unwrap_or((expected_spec, ""));
        rv.eq_ignore_ascii_case(ev) && (rm.is_empty() || rm == em)
    }

    pub fn stale_brain_note(reported: &str, expected_spec: &str, brain_url: &str) -> String {
        format!(
            "A brain from an earlier run is already listening at {brain_url} using {reported}, but Orbit is set to {expected_spec}. Quit that brain (or the old Orbit), then press Retry so Orbit starts its own with your saved key."
        )
    }

    pub fn explain_failure(log_tail: &str, port: u16, bundled: bool) -> String {
        let t = log_tail;
        if bundled
            && (t.contains("No module named")
                || t.contains("ModuleNotFoundError")
                || t.contains("DLL load failed")
                || t.contains("code signature"))
        {
            return "Orbit's built-in brain is damaged. Download Orbit again and reinstall it.".to_string();
        }
        if t.contains("No module named") || t.contains("ModuleNotFoundError") {
            return "The brain's Python setup is incomplete. Reinstall Orbit or run the Python setup.".to_string();
        }
        if t.contains("already in use")
            || t.contains("Address already in use")
            || t.contains("Errno 10048")
            || t.contains("10048")
        {
            return format!(
                "Port {port} is taken by another program. Quit it, or change the brain URL in Settings."
            );
        }
        if t.contains("must be private") {
            return "The Orbit data folder has permissions open to other users. Fix folder permissions in Security properties.".to_string();
        }
        if t.contains("requires a different Python") || t.contains("SyntaxError") {
            return "The brain needs Python 3.11 or newer.".to_string();
        }
        if let Some(last) = t
            .lines()
            .map(str::trim)
            .rfind(|l| !l.is_empty())
        {
            let prefix: String = last.chars().take(160).collect();
            return format!("The brain stopped: {prefix}");
        }
        "The brain did not start. See %LOCALAPPDATA%\\Orbit\\logs\\brain.log".to_string()
    }
}

pub mod chatgpt_plan {
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum SignIn {
        Unchecked,
        Missing,
        ChatGpt,
        ApiKey,
        SignedOut,
        Unknown,
    }

    impl SignIn {
        pub const fn usable(self) -> bool {
            matches!(self, Self::ChatGpt)
        }

        pub const fn summary(self) -> &'static str {
            match self {
                Self::Unchecked => "Checking for the Codex CLI",
                Self::Missing => "Codex CLI not found. Install it, then run codex login.",
                Self::ChatGpt => "Codex CLI found, signed in with ChatGPT.",
                Self::ApiKey => {
                    "Codex is signed in with an API key, not a ChatGPT plan. Run codex login and pick ChatGPT."
                }
                Self::SignedOut => "Codex CLI found but not signed in. Run codex login.",
                Self::Unknown => "Codex CLI found; could not tell if it is signed in.",
            }
        }
    }

    pub fn classify(exit_code: i32, output: &str) -> SignIn {
        let t = output.to_ascii_lowercase();
        if exit_code != 0 || t.contains("not logged in") {
            SignIn::SignedOut
        } else if t.contains("chatgpt") {
            SignIn::ChatGpt
        } else if t.contains("api key") {
            SignIn::ApiKey
        } else {
            SignIn::Unknown
        }
    }
}

pub mod model_choice {
    use super::{brain_launch, chatgpt_plan};

    pub const DEMO_NOTICE: &str = "This is the Demo model. It is a scripted demo: it shows a plan and where it would act, but it never clicks or types. Pick a real model to get work done.";

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Offer {
        pub provider: Option<String>,
        pub title: String,
        pub note: String,
    }

    pub fn needs_real_model<F: Fn(&str) -> bool>(provider_name: &str, key_saved: F) -> bool {
        let p = brain_launch::provider(provider_name);
        if p.scripted() {
            return true;
        }
        p.key_account.is_some_and(|acct| !key_saved(acct))
    }

    pub fn offer<F: Fn(&str) -> bool>(
        provider_name: &str,
        chatgpt: chatgpt_plan::SignIn,
        key_saved: F,
    ) -> Option<Offer> {
        if !needs_real_model(provider_name, &key_saved) {
            return None;
        }
        let p = brain_launch::provider(provider_name);
        let why = if p.scripted() {
            DEMO_NOTICE.to_string()
        } else {
            format!("{} needs a key before it can work.", p.name)
        };
        if chatgpt.usable() {
            return Some(Offer {
                provider: Some(brain_launch::CHATGPT_PLAN_PROVIDER.to_string()),
                title: "Use my ChatGPT plan".to_string(),
                note: format!(
                    "{why} You are signed in to ChatGPT in the Codex CLI, so Orbit can use that plan with no API key."
                ),
            });
        }
        if let Some(ready) = brain_launch::PROVIDERS
            .iter()
            .find(|q| q.key_account.is_some_and(&key_saved))
        {
            return Some(Offer {
                provider: Some(ready.name.to_string()),
                title: format!("Use {}", ready.name),
                note: format!("{why} Your {} key is already saved.", ready.name),
            });
        }
        Some(Offer {
            provider: None,
            title: "Pick a real model".to_string(),
            note: if p.scripted() {
                why
            } else {
                format!("{why} Paste it in Settings > Models, or pick another model.")
            },
        })
    }

    pub fn provider_after_saving_key(current: &str, account: &str) -> Option<&'static str> {
        // Saving a key is the user saying "use this provider". Switch to it
        // unless it already is the active provider — otherwise the saved key
        // is excluded from the brain's environment (brain_key_accounts only
        // passes the active provider's key) and the app silently keeps
        // launching the old provider with no key. This was the first-run
        // break where an OpenRouter key saved in Settings never reached the
        // brain because the default provider stayed OpenAI.
        brain_launch::PROVIDERS
            .iter()
            .find(|p| p.key_account == Some(account))
            .map(|p| p.name)
            .filter(|name| *name != current)
    }

    pub fn provider_after_chatgpt_off(previous: Option<&str>) -> String {
        if let Some(prev) = previous
            && let Some(p) = brain_launch::PROVIDERS.iter().find(|p| p.name == prev)
            && !p.scripted()
            && p.name != brain_launch::CHATGPT_PLAN_PROVIDER
        {
            return prev.to_string();
        }
        "OpenAI".to_string()
    }
}

pub mod key_check {
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Verdict {
        Valid,
        Limited,
        Refused,
        Unreachable,
    }

    impl Verdict {
        pub const fn saves(self) -> bool {
            matches!(self, Self::Valid | Self::Limited)
        }

        pub const fn message(self) -> &'static str {
            match self {
                Self::Valid => "Key checked and saved in Credential Manager.",
                Self::Limited => {
                    "Key accepted and saved, but the company says it is over its limit or out of credit."
                }
                Self::Refused => "The company refused this key. Check it and paste it again.",
                Self::Unreachable => {
                    "Could not check the key (no connection?). Save it anyway, or try again."
                }
            }
        }
    }

    pub fn verdict(status: Option<u16>) -> Verdict {
        match status {
            Some(200..=299) => Verdict::Valid,
            Some(401 | 403 | 400) => Verdict::Refused,
            Some(402 | 429) => Verdict::Limited,
            _ => Verdict::Unreachable,
        }
    }

    /// Plain-language result of a real provider HTTPS check, distinguishing
    /// the failures a first-run user actually hits. `None` = no HTTP reply
    /// at all (offline, DNS, timeout, TLS).
    pub fn plain_message(status: Option<u16>, provider: &str) -> (Verdict, String) {
        let v = verdict(status);
        let msg = match status {
            Some(200..=299) => format!("Connected to {provider}. Your key works."),
            Some(401 | 403) => format!(
                "{provider} refused this key (HTTP {}). Check you pasted the whole key, then test again.",
                status.unwrap()
            ),
            Some(402) => format!(
                "{provider} says this account is out of credit (HTTP 402). Add credit, or pick a free model."
            ),
            Some(429) => format!(
                "{provider} is rate-limiting this key right now (HTTP 429). Wait a minute and test again."
            ),
            Some(400) => format!("{provider} rejected the request (HTTP 400). Check the model name and key."),
            Some(404) => format!("{provider} could not find that model or endpoint (HTTP 404). Check the model name."),
            Some(code @ 500..=599) => {
                format!("{provider} had a server error (HTTP {code}). Try again in a few minutes.")
            }
            Some(code) => format!("{provider} answered HTTP {code}. Try again, or check the key in Settings."),
            None => "No internet connection reached the provider. Check your connection, then test again.".to_string(),
        };
        (v, msg)
    }

    /// A real one-shot model-reply request (Step 3 "model reply" check).
    /// Headers carry the key; callers must not log them.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct TestRequest {
        pub host: &'static str,
        pub path: String,
        pub headers: String,
        pub body: String,
    }

    /// Builds the smallest chat request that proves the model answers.
    /// `None` for providers with no HTTPS key endpoint (Demo/Local/ChatGPT).
    pub fn test_request(provider: &str, model: &str, key: &str) -> Option<TestRequest> {
        let k = key.trim();
        let m = model.trim();
        if k.is_empty() || m.is_empty() {
            return None;
        }
        // Reasoning/free models can spend the whole budget thinking and
        // return empty content; give the ping real headroom.
        let max_tokens = if m.ends_with(":free") { 1024 } else { 64 };
        let chat_body = serde_json::json!({
            "model": m,
            "messages": [{"role": "user", "content": "Reply with the single word OK."}],
            "max_tokens": max_tokens,
        })
        .to_string();
        let bearer = format!("Authorization: Bearer {k}\r\nContent-Type: application/json\r\n");
        match provider {
            "OpenRouter" => Some(TestRequest {
                host: "openrouter.ai",
                path: "/api/v1/chat/completions".into(),
                headers: bearer,
                body: chat_body,
            }),
            "OpenAI" => Some(TestRequest {
                host: "api.openai.com",
                path: "/v1/chat/completions".into(),
                headers: bearer,
                body: chat_body,
            }),
            "DeepSeek" => Some(TestRequest {
                host: "api.deepseek.com",
                path: "/chat/completions".into(),
                headers: bearer,
                body: chat_body,
            }),
            "Anthropic" => Some(TestRequest {
                host: "api.anthropic.com",
                path: "/v1/messages".into(),
                headers: format!(
                    "x-api-key: {k}\r\nanthropic-version: 2023-06-01\r\nContent-Type: application/json\r\n"
                ),
                body: serde_json::json!({
                    "model": m,
                    "max_tokens": 64,
                    "messages": [{"role": "user", "content": "Reply with the single word OK."}],
                })
                .to_string(),
            }),
            "Gemini" => Some(TestRequest {
                host: "generativelanguage.googleapis.com",
                path: format!("/v1beta/models/{m}:generateContent"),
                headers: format!("x-goog-api-key: {k}\r\nContent-Type: application/json\r\n"),
                body: serde_json::json!({
                    "contents": [{"parts": [{"text": "Reply with the single word OK."}]}],
                    "generationConfig": {"maxOutputTokens": 64},
                })
                .to_string(),
            }),
            _ => None,
        }
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum ReplyOutcome {
        Replied,
        EmptyReply,
        Failed,
    }

    /// Classifies a model-reply HTTP result without echoing provider bodies
    /// (which can contain account detail) into the UI.
    pub fn classify_reply(status: Option<u16>, body: &str, provider: &str) -> (ReplyOutcome, String) {
        match status {
            Some(200..=299) => {
                let has_text = serde_json::from_str::<serde_json::Value>(body)
                    .map(|v| reply_text_present(&v))
                    .unwrap_or(false);
                if has_text {
                    (ReplyOutcome::Replied, "The model replied. You are connected.".into())
                } else {
                    (
                        ReplyOutcome::EmptyReply,
                        "The model answered but sent no text (reasoning models do this). Your key and connection work; try the check again.".into(),
                    )
                }
            }
            other => {
                let (_, msg) = plain_message(other, provider);
                (ReplyOutcome::Failed, msg)
            }
        }
    }

    fn reply_text_present(v: &serde_json::Value) -> bool {
        // OpenAI-compatible: choices[0].message.content (string or parts)
        if let Some(c) = v.pointer("/choices/0/message/content") {
            match c {
                serde_json::Value::String(s) => return !s.trim().is_empty(),
                serde_json::Value::Array(parts) => {
                    return parts.iter().any(|p| {
                        p.get("text").and_then(|t| t.as_str()).is_some_and(|t| !t.trim().is_empty())
                    });
                }
                _ => {}
            }
        }
        // Anthropic: content[0].text ; Gemini: candidates[0].content.parts[0].text
        for ptr in ["/content/0/text", "/candidates/0/content/parts/0/text"] {
            if v.pointer(ptr).and_then(|t| t.as_str()).is_some_and(|t| !t.trim().is_empty()) {
                return true;
            }
        }
        false
    }
}

pub mod update_check {
    use serde::{Deserialize, Serialize};

    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    pub struct Version {
        pub major: u32,
        pub minor: u32,
        pub patch: u32,
    }

    impl Version {
        pub fn parse(text: &str) -> Option<Self> {
            let trimmed = text.trim();
            let parts: Vec<&str> = trimmed.split('.').collect();
            if parts.len() != 3 {
                return None;
            }
            let mut nums = [0u32; 3];
            for (i, p) in parts.iter().enumerate() {
                if p.is_empty()
                    || p.len() > 6
                    || !p.bytes().all(|b| b.is_ascii_digit())
                    || (*p != "0" && p.starts_with('0'))
                {
                    return None;
                }
                nums[i] = p.parse().ok()?;
            }
            Some(Self {
                major: nums[0],
                minor: nums[1],
                patch: nums[2],
            })
        }
    }

    pub fn is_newer(candidate: &str, current: &str) -> bool {
        match (Version::parse(candidate), Version::parse(current)) {
            (Some(c), Some(cur)) => c > cur,
            _ => false,
        }
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Asset {
        pub name: String,
        pub size: u64,
        pub sha256: String,
        #[serde(default)]
        pub publisher: Option<String>,
        #[serde(default)]
        pub team_id: Option<String>,
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Offer {
        pub current: String,
        pub version: String,
        pub tag: String,
        pub notes_url: Option<String>,
        pub releases_url: Option<String>,
        pub asset: Asset,
        pub path: Option<String>,
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum Outcome {
        Available(Offer),
        Downloaded(Offer),
        UpToDate(String),
        NoKey {
            message: String,
            releases_url: Option<String>,
        },
        NoBuild(String),
        Failed {
            message: String,
            releases: Option<String>,
        },
    }

    #[derive(Deserialize)]
    struct Raw {
        status: String,
        version: Option<String>,
        tag: Option<String>,
        notes_url: Option<String>,
        releases_url: Option<String>,
        asset: Option<Asset>,
        path: Option<String>,
        message: Option<String>,
        error: Option<String>,
    }

    pub const UNREADABLE: &str =
        "Orbit could not read the update check's answer. Try again later.";

    pub fn parse(data: &[u8], current: &str) -> Outcome {
        let text = String::from_utf8_lossy(data);
        let Some(line) = text.lines().rfind(|l| l.trim_start().starts_with('{')) else {
            return Outcome::Failed {
                message: UNREADABLE.to_string(),
                releases: None,
            };
        };
        let Ok(raw) = serde_json::from_str::<Raw>(line.trim()) else {
            return Outcome::Failed {
                message: UNREADABLE.to_string(),
                releases: None,
            };
        };
        let releases = raw.releases_url.clone();
        match raw.status.as_str() {
            "up_to_date" => Outcome::UpToDate(
                raw.message
                    .unwrap_or_else(|| "Orbit is up to date.".to_string()),
            ),
            "no_key" => Outcome::NoKey {
                message: raw
                    .message
                    .unwrap_or_else(|| "This build cannot verify updates.".to_string()),
                releases_url: releases,
            },
            "no_build" => Outcome::NoBuild(
                raw.message
                    .unwrap_or_else(|| "There is no build for this PC.".to_string()),
            ),
            "error" => Outcome::Failed {
                message: raw.error.unwrap_or_else(|| UNREADABLE.to_string()),
                releases,
            },
            "available" | "downloaded" => {
                let (Some(v), Some(tag), Some(asset)) = (raw.version, raw.tag, raw.asset) else {
                    return Outcome::Failed {
                        message: UNREADABLE.to_string(),
                        releases,
                    };
                };
                if tag != format!("v{v}")
                    || asset.size == 0
                    || asset.sha256.len() != 64
                    || !asset.sha256.bytes().all(|b| b.is_ascii_hexdigit())
                {
                    return Outcome::Failed {
                        message: UNREADABLE.to_string(),
                        releases,
                    };
                }
                if !is_newer(&v, current) {
                    return Outcome::Failed {
                        message: format!(
                            "The update would not be newer than {current}, so it was refused."
                        ),
                        releases,
                    };
                }
                let offer = Offer {
                    current: current.to_string(),
                    version: v,
                    tag,
                    notes_url: raw.notes_url,
                    releases_url: releases.clone(),
                    asset,
                    path: raw.path.clone(),
                };
                if raw.status == "available" {
                    return Outcome::Available(offer);
                }
                let valid_abs_path = raw.path.as_deref().is_some_and(|p| {
                    let b = p.as_bytes();
                    p.starts_with('/')
                        || p.starts_with("\\\\")
                        || (b.len() >= 3
                            && b[0].is_ascii_alphabetic()
                            && b[1] == b':'
                            && (b[2] == b'\\' || b[2] == b'/'))
                });
                if !valid_abs_path {
                    return Outcome::Failed {
                        message: UNREADABLE.to_string(),
                        releases,
                    };
                }
                Outcome::Downloaded(offer)
            }
            _ => Outcome::Failed {
                message: UNREADABLE.to_string(),
                releases,
            },
        }
    }

    pub fn progress(line: &str) -> Option<(u64, u64)> {
        #[derive(Deserialize)]
        struct P {
            progress: u64,
            total: u64,
        }
        let p: P = serde_json::from_str(line.trim()).ok()?;
        (p.total > 0).then_some((p.progress, p.total))
    }

    pub fn check_arguments(current: &str, platform: &str) -> Vec<String> {
        vec![
            "-m".to_string(),
            "freefall.cli".to_string(),
            "update".to_string(),
            "check".to_string(),
            "--json".to_string(),
            "--current".to_string(),
            current.to_string(),
            "--platform".to_string(),
            platform.to_string(),
        ]
    }

    pub fn download_arguments(current: &str, platform: &str, to_dir: &str) -> Vec<String> {
        vec![
            "-m".to_string(),
            "freefall.cli".to_string(),
            "update".to_string(),
            "download".to_string(),
            "--json".to_string(),
            "--progress".to_string(),
            "--current".to_string(),
            current.to_string(),
            "--platform".to_string(),
            platform.to_string(),
            "--to".to_string(),
            to_dir.to_string(),
        ]
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Trigger {
        User,
        Daily,
    }

    pub fn should_check(
        trigger: Trigger,
        daily_opt_in: bool,
        last_check_s: Option<u64>,
        now_s: u64,
    ) -> bool {
        match trigger {
            Trigger::User => true,
            Trigger::Daily => {
                if !daily_opt_in {
                    return false;
                }
                match last_check_s {
                    None => true,
                    Some(last) => now_s < last || now_s - last >= 24 * 3600,
                }
            }
        }
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum Next {
        AskToDownload,
        NotifyOnly,
        TellUser(String),
        StayQuiet,
    }

    pub fn next_step(outcome: &Outcome, trigger: Trigger) -> Next {
        match (outcome, trigger) {
            (Outcome::Available(_), Trigger::User) => Next::AskToDownload,
            (Outcome::Available(_), Trigger::Daily) => Next::NotifyOnly,
            (Outcome::Downloaded(_), _) => Next::AskToDownload,
            (Outcome::UpToDate(m), Trigger::User)
            | (Outcome::NoBuild(m), Trigger::User)
            | (Outcome::Failed { message: m, .. }, Trigger::User)
            | (Outcome::NoKey { message: m, .. }, Trigger::User) => Next::TellUser(m.clone()),
            _ => Next::StayQuiet,
        }
    }

    pub const STOP_TASK_FIRST: &str =
        "Stop the current task first. Orbit restarts to install the update.";

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum InstallGate {
        Ready,
        WaitForTask(&'static str),
    }

    pub fn install_gate(task_running: bool) -> InstallGate {
        if task_running {
            InstallGate::WaitForTask(STOP_TASK_FIRST)
        } else {
            InstallGate::Ready
        }
    }
}

pub mod task_book {
    use serde::{Deserialize, Serialize};

    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "lowercase")]
    pub enum StepStatus {
        Done,
        Active,
        Waiting,
        Todo,
        Failed,
    }

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    pub struct TaskStep {
        pub id: String,
        pub line: String,
        pub text: String,
        pub status: StepStatus,
        pub ok: bool,
        pub via: String,
        pub see: Option<f64>,
        pub send: Option<f64>,
        pub think: Option<f64>,
        pub act: Option<f64>,
        pub app: Option<f64>,
        pub check: Option<f64>,
        pub waited_ms: Option<f64>,
    }

    impl TaskStep {
        pub fn total_ms(&self) -> f64 {
            [
                self.see, self.send, self.think, self.act, self.app, self.check,
            ]
            .into_iter()
            .flatten()
            .sum()
        }
    }

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    pub struct TaskRecord {
        pub id: String,
        pub run: Option<String>,
        pub title: String,
        pub state: String,
        pub started_epoch_ms: u64,
        pub ended_epoch_ms: Option<u64>,
        pub mode: String,
        #[serde(default)]
        pub notes: Vec<String>,
        #[serde(default)]
        pub steps: Vec<TaskStep>,
    }

    pub fn run_key(session: Option<&str>, task_id: &str) -> String {
        format!("{}/{task_id}", session.unwrap_or(""))
    }

    pub struct TaskUpdate<'a> {
        pub session: Option<&'a str>,
        pub task_id: &'a str,
        pub title: &'a str,
        pub state: &'a str,
        pub notes: Option<Vec<String>>,
        pub mode: &'a str,
        pub now_ms: u64,
    }

    pub fn update(
        tasks: &mut Vec<TaskRecord>,
        u: TaskUpdate<'_>,
        new_uuid: impl FnOnce() -> String,
    ) {
        let key = run_key(u.session, u.task_id);
        let ended = (u.state == "done" || u.state == "stopped").then_some(u.now_ms);
        if let Some(rec) = tasks.iter_mut().find(|r| r.run.as_deref() == Some(&key)) {
            rec.state = u.state.to_string();
            rec.title = u.title.to_string();
            if let Some(n) = u.notes {
                rec.notes = n;
            }
            if ended.is_some() && rec.ended_epoch_ms.is_none() {
                rec.ended_epoch_ms = ended;
            }
        } else {
            tasks.insert(
                0,
                TaskRecord {
                    id: new_uuid(),
                    run: Some(key),
                    title: u.title.to_string(),
                    state: u.state.to_string(),
                    started_epoch_ms: u.now_ms,
                    ended_epoch_ms: ended,
                    mode: u.mode.to_string(),
                    notes: u.notes.unwrap_or_default(),
                    steps: Vec::new(),
                },
            );
        }
    }

    pub fn active_index(session: Option<&str>, tasks: &[TaskRecord]) -> Option<usize> {
        let prefix = run_key(session, "");
        tasks
            .iter()
            .position(|t| t.state == "active" && t.run.as_deref().is_some_and(|r| r.starts_with(&prefix)))
    }

    pub fn record_step(step: TaskStep, session: Option<&str>, tasks: &mut [TaskRecord]) {
        let Some(i) = active_index(session, tasks) else {
            return;
        };
        if let Some(j) = tasks[i].steps.iter().position(|s| s.id == step.id) {
            tasks[i].steps[j] = step;
        } else {
            tasks[i].steps.push(step);
        }
    }

    pub fn step_index(cmd_id: &str, session: Option<&str>, tasks: &[TaskRecord]) -> Option<(usize, usize)> {
        let prefix = run_key(session, "");
        for (i, t) in tasks.iter().enumerate() {
            if t.run.as_deref().is_some_and(|r| r.starts_with(&prefix))
                && let Some(j) = t.steps.iter().position(|s| s.id == cmd_id)
            {
                return Some((i, j));
            }
        }
        None
    }
}

pub mod memory {
    use serde::{Deserialize, Serialize};

    pub const MAX_TASKS: usize = 12;
    pub const MAX_PREFERENCES: usize = 12;
    pub const MAX_ENTRY_CHARS: usize = 200;
    pub const MAX_CONTEXT_CHARS: usize = 1500;

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct MemoryEntry {
        pub text: String,
        pub at_iso: String,
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct MemoryContents {
        pub version: u32,
        pub tasks: Vec<MemoryEntry>,
        pub preferences: Vec<MemoryEntry>,
    }

    impl Default for MemoryContents {
        fn default() -> Self {
            Self {
                version: 1,
                tasks: Vec::new(),
                preferences: Vec::new(),
            }
        }
    }

    impl MemoryContents {
        pub fn is_empty(&self) -> bool {
            self.tasks.is_empty() && self.preferences.is_empty()
        }

        pub fn record(&mut self, task: &str, at_iso: &str) {
            let Some(clean_task) = clean_entry(task) else {
                return;
            };
            self.tasks
                .retain(|e| !e.text.eq_ignore_ascii_case(&clean_task));
            self.tasks.insert(
                0,
                MemoryEntry {
                    text: clean_task,
                    at_iso: at_iso.to_string(),
                },
            );
            self.tasks.truncate(MAX_TASKS);

            if let Some(pref) = stated_preference(task).and_then(clean_entry) {
                self.preferences
                    .retain(|e| !e.text.eq_ignore_ascii_case(&pref));
                self.preferences.insert(
                    0,
                    MemoryEntry {
                        text: pref,
                        at_iso: at_iso.to_string(),
                    },
                );
                self.preferences.truncate(MAX_PREFERENCES);
            }
        }

        pub fn context(&self) -> String {
            if self.is_empty() {
                return String::new();
            }
            let mut lines = Vec::new();
            if !self.preferences.is_empty() {
                let joined = self
                    .preferences
                    .iter()
                    .map(|p| p.text.as_str())
                    .collect::<Vec<_>>()
                    .join(" | ");
                lines.push(format!("Stated preferences: {joined}"));
            }
            if !self.tasks.is_empty() {
                let joined = self
                    .tasks
                    .iter()
                    .map(|t| t.text.as_str())
                    .collect::<Vec<_>>()
                    .join(" | ");
                lines.push(format!("Recent tasks (newest first): {joined}"));
            }
            lines
                .join("\n")
                .chars()
                .take(MAX_CONTEXT_CHARS)
                .collect()
        }
    }

    pub fn stated_preference(text: &str) -> Option<&str> {
        let t = text.trim();
        let lower = t.to_ascii_lowercase();
        for p in ["remember that ", "remember: ", "remember "] {
            if lower.starts_with(p) {
                return Some(&t[p.len()..]);
            }
        }
        for p in [
            "i prefer ",
            "i always ",
            "i never ",
            "i like ",
            "i use ",
            "call me ",
            "always ",
            "never ",
            "my name is ",
        ] {
            if lower.starts_with(p) {
                return Some(t);
            }
        }
        None
    }

    pub fn clean_entry(text: &str) -> Option<String> {
        let lower = text.to_ascii_lowercase();
        for kw in ["password", "passcode", "api key", "secret", "token"] {
            if lower.contains(kw) {
                return None;
            }
        }
        let words: Vec<&str> = text
            .split_whitespace()
            .filter(|w| !looks_secret(w))
            .collect();
        let joined = words.join(" ");
        if joined.is_empty() {
            return None;
        }
        Some(joined.chars().take(MAX_ENTRY_CHARS).collect())
    }

    pub fn looks_secret(w: &str) -> bool {
        let core = w.trim_matches(|c: char| !c.is_alphanumeric() && !matches!(c, '-' | '_' | '.' | '/' | '+' | '='));
        if core.len() < 20 {
            return false;
        }
        let all_allowed = core
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | '/' | '+' | '='));
        all_allowed && core.chars().any(|c| c.is_ascii_digit()) && core.chars().any(|c| c.is_alphabetic())
    }

    pub const fn remembers(started_by_user: bool, state: &str, memory_on: bool, first_run: bool) -> bool {
        memory_on && !first_run && started_by_user && matches!(state.as_bytes(), b"active")
    }
}

pub fn app_notes_choices(running: &[(&str, bool)], own: Option<&str>) -> Vec<String> {
    let mut seen = BTreeMap::<String, String>::new();
    for &(raw_name, regular) in running {
        if !regular {
            continue;
        }
        let name = raw_name.trim();
        if name.is_empty() || own == Some(name) {
            continue;
        }
        let key = name.to_ascii_lowercase();
        seen.entry(key).or_insert_with(|| name.to_string());
    }
    let mut out: Vec<String> = seen.into_values().collect();
    out.sort_by_cached_key(|s| s.to_ascii_lowercase());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_install_defaults_to_dry_run_and_migrates_legacy_consent() {
        let d = Settings::default();
        assert_eq!(d.mode, AppMode::DryRun);
        assert_eq!(d.countdown, 3);
        assert!(d.confirm_risky);
        assert!(!d.drive_consent);
        assert_eq!(d.brain_url, DEFAULT_BRAIN_URL);

        let migrated = Settings::from_json_str(
            r#"{"provider":"OpenAI","countdown":99,"disclosureAccepted":true}"#,
        )
        .unwrap();
        assert_eq!(migrated.countdown, 10);
        assert!(migrated.disclosure_recipients.contains(&"OpenAI".to_string()));
    }

    #[test]
    fn redact_scrubs_secrets_and_bearer_tokens() {
        let msg = "Failed Authorization: Bearer abcdef123456 with sk-secret123456789 and ?api_key=xyz999 and AIzaSyA123456789012345678901234567890";
        let clean = brain_launch::redact(msg, &["my-real-secret-value"]);
        assert!(!clean.contains("abcdef123456"));
        assert!(!clean.contains("sk-secret123456789"));
        assert!(!clean.contains("xyz999"));
        assert!(!clean.contains("AIzaSy"));
        assert!(clean.contains("[redacted]"));
    }

    #[test]
    fn effective_mode_gates_demo_and_unconsented_drive() {
        assert_eq!(
            brain_launch::effective_mode(AppMode::Background, "Demo", true),
            AppMode::DryRun
        );
        assert_eq!(
            brain_launch::effective_mode(AppMode::Guide, "Demo", false),
            AppMode::Guide
        );
        // d197616: Drive without consent downgrades to DryRun, never
        // Background (its input path reads as "does nothing" full-screen).
        assert_eq!(
            brain_launch::effective_mode(AppMode::Drive, "OpenAI", false),
            AppMode::DryRun
        );
        assert_eq!(
            brain_launch::effective_mode(AppMode::Drive, "OpenAI", true),
            AppMode::Drive
        );
    }

    #[test]
    fn model_choice_offers_chatgpt_then_saved_key_then_settings() {
        let o1 = model_choice::offer("Demo", chatgpt_plan::SignIn::ChatGpt, |_| true).unwrap();
        assert_eq!(o1.provider.as_deref(), Some("ChatGPT plan"));

        let o2 = model_choice::offer("Demo", chatgpt_plan::SignIn::Missing, |k| {
            k == "ANTHROPIC_API_KEY"
        })
        .unwrap();
        assert_eq!(o2.provider.as_deref(), Some("Anthropic"));

        let o3 = model_choice::offer("OpenAI", chatgpt_plan::SignIn::Missing, |_| false).unwrap();
        assert_eq!(o3.provider, None);

        assert_eq!(
            model_choice::provider_after_saving_key("Demo", "GEMINI_API_KEY"),
            Some("Gemini")
        );
        // Saving a key switches to its provider even from a real provider,
        // so the key is actually passed to the brain at spawn.
        assert_eq!(
            model_choice::provider_after_saving_key("OpenAI", "OPENROUTER_API_KEY"),
            Some("OpenRouter")
        );
        // Already on that provider: no switch (keeps the user's model).
        assert_eq!(
            model_choice::provider_after_saving_key("OpenRouter", "OPENROUTER_API_KEY"),
            None
        );
        assert_eq!(
            model_choice::provider_after_chatgpt_off(Some("Demo")),
            "OpenAI"
        );
    }

    #[test]
    fn update_check_parses_windows_offer_and_blocks_downgrades() {
        let json = br#"{"status":"available","version":"1.2.0","tag":"v1.2.0","asset":{"name":"Freefall-windows-x64.msi","size":1024,"sha256":"0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"}}"#;
        assert!(matches!(
            update_check::parse(json, "1.1.9"),
            update_check::Outcome::Available(_)
        ));
        assert!(matches!(
            update_check::parse(json, "1.2.0"),
            update_check::Outcome::Failed { .. }
        ));
        let dl = br#"{"status":"downloaded","version":"1.2.0","tag":"v1.2.0","path":"C:\\Users\\u\\AppData\\Local\\Freefall\\updates\\Freefall.msi","asset":{"name":"Freefall-windows-x64.msi","size":1024,"sha256":"0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"}}"#;
        assert!(matches!(
            update_check::parse(dl, "1.1.0"),
            update_check::Outcome::Downloaded(_)
        ));
    }

    #[test]
    fn task_book_isolates_sessions_with_same_task_id() {
        let mut tasks = Vec::new();
        let mut n = 0;
        let mut next_id = || {
            n += 1;
            format!("uuid-{n}")
        };
        task_book::update(
            &mut tasks,
            task_book::TaskUpdate {
                session: Some("s1"),
                task_id: "1",
                title: "Find Jev",
                state: "active",
                notes: None,
                mode: "background",
                now_ms: 100,
            },
            &mut next_id,
        );
        task_book::update(
            &mut tasks,
            task_book::TaskUpdate {
                session: Some("s1"),
                task_id: "1",
                title: "Find Jev",
                state: "done",
                notes: None,
                mode: "background",
                now_ms: 200,
            },
            &mut next_id,
        );
        task_book::update(
            &mut tasks,
            task_book::TaskUpdate {
                session: Some("s2"),
                task_id: "1",
                title: "Open Notepad",
                state: "active",
                notes: None,
                mode: "dry-run",
                now_ms: 300,
            },
            &mut next_id,
        );
        assert_eq!(tasks.len(), 2);
        assert_eq!(tasks[0].run.as_deref(), Some("s2/1"));
        assert_eq!(tasks[1].run.as_deref(), Some("s1/1"));
    }

    #[test]
    fn memory_records_preferences_and_drops_secrets() {
        let mut m = memory::MemoryContents::default();
        m.record("Always reply concisely", "2026-01-01T00:00:00Z");
        m.record("Use secret token abc1234567890123456789", "2026-01-01T00:01:00Z");
        assert_eq!(m.tasks.len(), 1);
        assert_eq!(m.preferences.len(), 1);
        assert!(m.context().contains("Always reply concisely"));
    }

    #[test]
    fn key_check_plain_messages_distinguish_401_402_and_offline() {
        assert_eq!(key_check::plain_message(Some(200), "OpenRouter").0, key_check::Verdict::Valid);
        let (v, m) = key_check::plain_message(Some(401), "OpenRouter");
        assert_eq!(v, key_check::Verdict::Refused);
        assert!(m.contains("401") && m.contains("refused"));
        let (v, m) = key_check::plain_message(Some(402), "OpenRouter");
        assert_eq!(v, key_check::Verdict::Limited);
        assert!(m.contains("out of credit"));
        let (v, m) = key_check::plain_message(None, "OpenRouter");
        assert_eq!(v, key_check::Verdict::Unreachable);
        assert!(m.contains("No internet"));
    }

    #[test]
    fn model_reply_request_and_classification() {
        let req = key_check::test_request("OpenRouter", "nvidia/nemotron-3.5-super-vl:free", "sk-test")
            .expect("openrouter request");
        assert_eq!(req.host, "openrouter.ai");
        assert!(req.body.contains("1024"), "free reasoning model needs token headroom");
        assert!(key_check::test_request("Demo", "demo", "x").is_none());
        assert!(key_check::test_request("OpenRouter", "m", "  ").is_none());

        let ok = r#"{"choices":[{"message":{"content":"OK"}}]}"#;
        assert_eq!(key_check::classify_reply(Some(200), ok, "OpenRouter").0, key_check::ReplyOutcome::Replied);
        let empty = r#"{"choices":[{"message":{"content":""}}]}"#;
        assert_eq!(key_check::classify_reply(Some(200), empty, "OpenRouter").0, key_check::ReplyOutcome::EmptyReply);
        assert_eq!(key_check::classify_reply(Some(402), "{}", "OpenRouter").0, key_check::ReplyOutcome::Failed);
        let gem = r#"{"candidates":[{"content":{"parts":[{"text":"OK"}]}}]}"#;
        assert_eq!(key_check::classify_reply(Some(200), gem, "Gemini").0, key_check::ReplyOutcome::Replied);
    }

    #[test]
    fn stale_brain_provider_spec_mismatch_is_detected() {
        let expected = brain_launch::spec("OpenRouter", "nvidia/nemotron-3.5-super-vl:free");
        assert!(brain_launch::provider_spec_matches(Some(&expected), &expected));
        assert!(brain_launch::provider_spec_matches(None, &expected));
        assert!(!brain_launch::provider_spec_matches(Some("openai:gpt-6-luna"), &expected));
        assert!(!brain_launch::provider_spec_matches(
            Some("openrouter:google/gemini-3.1-flash-lite"),
            &expected
        ));
        assert!(brain_launch::stale_brain_note("openai:gpt-6-luna", &expected, "ws://127.0.0.1:8765/v1/session")
            .contains("Retry"));
    }
}
