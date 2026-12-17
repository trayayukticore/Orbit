//! Disclosure copy, recipient calculation, and consent tracking (`Disclosure.swift` port, adapted for Windows PC).

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CaptureMode {
    #[default]
    Screen,
    App,
}

pub fn company(vendor: &str) -> Option<&'static str> {
    match vendor.to_ascii_lowercase().as_str() {
        "openrouter" => Some("OpenRouter"),
        "openai" | "openai-realtime" | "realtime" | "chatgpt" | "codex" => Some("OpenAI"),
        "anthropic" => Some("Anthropic"),
        "gemini" | "gemini-live" | "gemini-computer-use" => Some("Google"),
        "deepseek" => Some("DeepSeek"),
        "dashscope" | "qwen" | "qwen-omni" => Some("Alibaba Cloud"),
        _ => None,
    }
}

pub fn model_company(model: &str) -> Option<&'static str> {
    let prefix = model.split_once('/')?.0.to_ascii_lowercase();
    match prefix.as_str() {
        "google" => Some("Google"),
        "openai" => Some("OpenAI"),
        "anthropic" => Some("Anthropic"),
        "meta-llama" | "meta" => Some("Meta"),
        "mistralai" | "mistral" => Some("Mistral"),
        "qwen" => Some("Alibaba Cloud"),
        "x-ai" | "xai" => Some("xAI"),
        "deepseek" => Some("DeepSeek"),
        "moonshotai" => Some("Moonshot AI"),
        "z-ai" => Some("Zhipu AI"),
        "amazon" => Some("Amazon"),
        "microsoft" => Some("Microsoft"),
        "cohere" => Some("Cohere"),
        _ => None,
    }
}

pub fn planner_name(vendor: &str, model: Option<&str>) -> Option<String> {
    let co = company(vendor)?;
    if let Some(m) = model
        && let Some(routed) = model_company(m)
        && routed != co
    {
        return Some(format!("{co} ({routed} model)"));
    }
    Some(co.to_string())
}

pub fn is_loopback(host: &str) -> bool {
    let h = host.trim_matches(|c| c == '[' || c == ']').to_ascii_lowercase();
    if h == "localhost" || h == "::1" || h == "0:0:0:0:0:0:0:1" {
        return true;
    }
    let parts: Vec<&str> = h.split('.').collect();
    parts.len() == 4 && parts[0] == "127" && parts.iter().all(|p| p.parse::<u8>().is_ok())
}

pub fn local_server(base_url: Option<&str>) -> Option<String> {
    let raw = base_url?.trim();
    if raw.is_empty() {
        return None;
    }
    let after_scheme = raw.split_once("://").map_or(raw, |(_, rest)| rest);
    let authority = after_scheme.split('/').next().unwrap_or("");
    let host = if authority.starts_with('[') {
        authority.split(']').next().unwrap_or("").trim_start_matches('[')
    } else {
        authority.split(':').next().unwrap_or("")
    };
    if host.is_empty() {
        return Some(format!("the Ollama server at {raw}"));
    }
    if is_loopback(host) {
        None
    } else {
        Some(format!("the Ollama server at {host}"))
    }
}

pub fn recipients(
    vendor: &str,
    model: Option<&str>,
    live_provider: Option<&str>,
    openai_key: bool,
    local_base_url: Option<&str>,
    voice_local: bool,
) -> Vec<String> {
    let mut out = Vec::new();
    let mut add = |name: Option<String>| {
        if let Some(n) = name
            && !out.contains(&n)
        {
            out.push(n);
        }
    };
    add(planner_name(vendor, model));
    if vendor.eq_ignore_ascii_case("ollama") {
        add(local_server(local_base_url));
    }
    if !voice_local
        && let Some(live) = live_provider
        && let Some(lv) = live.split(':').next()
    {
        add(company(lv).map(str::to_string));
    }
    if openai_key {
        add(Some("OpenAI".into()));
    }
    out
}

pub fn list(names: &[String]) -> String {
    match names.len() {
        0 => String::new(),
        1 => names[0].clone(),
        n => format!("{} and {}", names[..n - 1].join(", "), names[n - 1]),
    }
}

pub const MEMORY_SENT: &str = "Memory is on: your requests also carry a short list of your recent tasks and stated preferences, kept only on this PC in %LOCALAPPDATA%\\Orbit.";
pub const MEMORY_LOCAL: &str =
    "Memory is on: your recent tasks and stated preferences stay on this PC in %LOCALAPPDATA%\\Orbit.";
pub const YELLOW_BORDER_NOTE: &str = "Windows draws a yellow border around what is shared.";
pub const PRIVATE_MODE_HINT: &str = "Private mode sends only the windows of one app you pick.";

pub fn first_run(recipients_list: &[String], voice_local: bool, memory_on: bool) -> String {
    if recipients_list.is_empty() {
        let base = "Orbit reads your screen, your voice and the text of the app you are using on this PC only, while it is running.";
        return if memory_on {
            format!("{base} {MEMORY_LOCAL}")
        } else {
            base.to_string()
        };
    }
    let who = list(recipients_list);
    let base = if voice_local {
        format!(
            "Orbit sends your screen and the text of the app you are using to {who}, while it is running. Your voice stays on this PC."
        )
    } else {
        format!(
            "Orbit sends your screen, your voice and the text of the app you are using to {who}, while it is running."
        )
    };
    if memory_on {
        format!("{base} {MEMORY_SENT}")
    } else {
        base
    }
}

pub fn menu_bar_title(
    capture: CaptureMode,
    target_app: Option<&str>,
    recipients_list: &[String],
    active: bool,
) -> String {
    let app = target_app.filter(|s| !s.is_empty());
    if capture == CaptureMode::App && app.is_none() {
        return "Private: no app picked".into();
    }
    if recipients_list.is_empty() {
        return "Stays on this PC".into();
    }
    if !active {
        return format!("Shared with {} when you ask", list(recipients_list));
    }
    let left = match capture {
        CaptureMode::Screen => "Screen",
        CaptureMode::App => app.unwrap_or(""),
    };
    format!("{left} → {}", recipients_list.join(", "))
}

pub fn indicator(
    capture: CaptureMode,
    target_app: Option<&str>,
    recipients_list: &[String],
    active: bool,
    voice_local: bool,
) -> String {
    let stays = if voice_local {
        "; your voice stays on this PC"
    } else {
        ""
    };
    match capture {
        CaptureMode::Screen => {
            if recipients_list.is_empty() {
                return "Your screen, voice and app text stay on this PC".into();
            }
            if voice_local {
                return if active {
                    format!("Sending your screen and app text to {}{stays}", list(recipients_list))
                } else {
                    format!(
                        "Shared with {} when you ask: your screen and app text{stays}",
                        list(recipients_list)
                    )
                };
            }
            if active {
                format!("Sending your screen, voice and app text to {}", list(recipients_list))
            } else {
                format!(
                    "Shared with {} when you ask: your screen, voice and app text",
                    list(recipients_list)
                )
            }
        }
        CaptureMode::App => {
            let Some(app) = target_app.filter(|s| !s.is_empty()) else {
                return "Private mode: pick an app to share in Settings".into();
            };
            if recipients_list.is_empty() {
                return format!("Private: only {app}, and it stays on this PC");
            }
            if active {
                format!("Private: sending only {app} to {}{stays}", list(recipients_list))
            } else {
                format!(
                    "Private: {app} only, shared with {} when you ask{stays}",
                    list(recipients_list)
                )
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Consent {
    pub accepted: Option<BTreeSet<String>>,
}

impl Consent {
    pub fn unaccepted(&self, recipients_list: &[String]) -> Vec<String> {
        let acc = self.accepted.as_ref();
        recipients_list
            .iter()
            .filter(|r| !acc.is_some_and(|s| s.contains(r.as_str())))
            .cloned()
            .collect()
    }

    pub fn covers(&self, recipients_list: &[String]) -> bool {
        self.accepted.is_some() && self.unaccepted(recipients_list).is_empty()
    }

    pub fn accept(&mut self, recipients_list: &[String]) {
        let set = self.accepted.get_or_insert_with(BTreeSet::new);
        for r in recipients_list {
            set.insert(r.clone());
        }
    }
}

pub fn new_recipients_line(new_list: &[String]) -> Option<String> {
    if new_list.is_empty() {
        None
    } else {
        Some(format!("New since you last agreed: {}.", list(new_list)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recipients_and_consent_cover_routed_and_live_models() {
        let r = recipients(
            "openrouter",
            Some("google/gemini-3.1-flash-lite"),
            Some("openai-realtime:x"),
            true,
            None,
            false,
        );
        assert_eq!(r, vec!["OpenRouter (Google model)".to_string(), "OpenAI".to_string()]);
        let mut c = Consent::default();
        assert!(!c.covers(&[]));
        c.accept(&r);
        assert!(c.covers(&r));
        assert!(!c.covers(&["OpenRouter (Google model)".into(), "Anthropic".into()]));
    }

    #[test]
    fn menu_line_matches_disclosure_strings() {
        let r = vec!["OpenAI".to_string()];
        assert_eq!(menu_bar_title(CaptureMode::Screen, None, &r, true), "Screen → OpenAI");
        assert_eq!(
            menu_bar_title(CaptureMode::Screen, None, &r, false),
            "Shared with OpenAI when you ask"
        );
        assert_eq!(
            menu_bar_title(CaptureMode::Screen, None, &[], false),
            "Stays on this PC"
        );
    }
}
