//! Strict versioned WebView2 IPC parser and allowlist validator (`{v:1, type, id, data}`).
//! OS-neutral so it can be unit-tested and fuzzed on any machine.

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const PROTOCOL_VERSION: u8 = 1;
pub const MAX_IPC_BYTES: usize = 32 * 1024;
pub const MAX_TEXT_LEN: usize = 2000;

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct RawEnvelope {
    pub v: u8,
    #[serde(rename = "type")]
    pub kind: String,
    pub id: String,
    #[serde(default)]
    pub data: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PageAction {
    Ready,
    Ask { text: String, replay: bool },
    ToggleTalk,
    RetryConnect,
    AcceptModelOffer,
    OpenWindow { window: String, pane: Option<String> },
    DismissShortcutNote,
    OpenUpdate,
    DismissUpdate,
    SetLive { enabled: bool },
    SetMode { mode: String },
    ConfirmReply { id: String, approved: bool },
    DismissAnswer,
    CopyAnswer,
    InsertAnswer,
    StopTask,
    Quit,
    AcceptDisclosure,
    SetPrivacy { capture_mode: String, private_app: String },
    SaveKey { provider: String, account: Option<String>, key: String },
    RemoveKey { account: String },
    UpdateSettings(Value),
    ClearMemory,
    CheckUpdates,
    OpenMicSettings,
    TestCapture,
    RunOnboardingPractice,
    OnboardingAction { action: String },
    /// Step 2 "Test connection": real provider HTTPS check. Empty key means
    /// "use the saved key for this provider".
    TestConnection { provider: String, model: String, key: String },
    /// Step 2 "Save & start brain": persist provider+model (+key if typed),
    /// switch to that provider and start the brain immediately.
    SaveApiSetup { provider: String, model: String, key: String },
    /// Step 1 consent ticks: Share (disclosure) + desktop control (Drive).
    SetShareConsent { share: bool, desktop_control: bool },
    /// Step 1 "Check again": re-run mic + capture live checks.
    RecheckPermissions,
    ReplayTask { title: String },
    CopyHistory { id: String },
    DeleteHistory { id: String },
}

pub fn parse_message(raw_json: &str) -> Result<PageAction, String> {
    if raw_json.len() > MAX_IPC_BYTES {
        return Err("ipc: message exceeds size limit".into());
    }
    let env: RawEnvelope = serde_json::from_str(raw_json).map_err(|e| format!("ipc: bad json: {e}"))?;
    if env.v != PROTOCOL_VERSION {
        return Err(format!("ipc: unsupported version {}", env.v));
    }
    if env.id.is_empty() || env.id.len() > 64 {
        return Err("ipc: invalid message id".into());
    }
    let d = &env.data;
    match env.kind.as_str() {
        "ready" => Ok(PageAction::Ready),
        "ask" => {
            let text = req_str(d, "text", MAX_TEXT_LEN)?;
            let replay = d.get("replay").and_then(Value::as_bool).unwrap_or(false);
            Ok(PageAction::Ask { text, replay })
        }
        "toggle_talk" => Ok(PageAction::ToggleTalk),
        "retry_connect" => Ok(PageAction::RetryConnect),
        "accept_model_offer" => Ok(PageAction::AcceptModelOffer),
        "open_window" => {
            let window = req_str(d, "window", 32)?;
            if !matches!(window.as_str(), "popover" | "settings" | "onboarding" | "history" | "share") {
                return Err(format!("ipc: unknown window {window}"));
            }
            let pane = d
                .get("pane")
                .and_then(Value::as_str)
                .map(|s| s.chars().take(32).collect());
            Ok(PageAction::OpenWindow { window, pane })
        }
        "dismiss_shortcut_note" => Ok(PageAction::DismissShortcutNote),
        "open_update" => Ok(PageAction::OpenUpdate),
        "dismiss_update" => Ok(PageAction::DismissUpdate),
        "set_live" => {
            let enabled = d
                .get("enabled")
                .and_then(Value::as_bool)
                .ok_or("ipc: set_live.enabled must be boolean")?;
            Ok(PageAction::SetLive { enabled })
        }
        "set_mode" => {
            let mode = req_str(d, "mode", 24)?;
            if !matches!(mode.as_str(), "dry-run" | "background" | "drive" | "guide") {
                return Err(format!("ipc: invalid mode {mode}"));
            }
            Ok(PageAction::SetMode { mode })
        }
        "confirm_reply" => {
            let id = req_str(d, "id", 128)?;
            let approved = d
                .get("approved")
                .and_then(Value::as_bool)
                .ok_or("ipc: confirm_reply.approved must be boolean")?;
            Ok(PageAction::ConfirmReply { id, approved })
        }
        "dismiss_answer" => Ok(PageAction::DismissAnswer),
        "copy_answer" => Ok(PageAction::CopyAnswer),
        "insert_answer" => Ok(PageAction::InsertAnswer),
        "stop_task" => Ok(PageAction::StopTask),
        "quit" => Ok(PageAction::Quit),
        "accept_disclosure" => Ok(PageAction::AcceptDisclosure),
        "set_privacy" => {
            let capture_mode = req_str(d, "capture_mode", 16)?;
            if !matches!(capture_mode.as_str(), "screen" | "app") {
                return Err("ipc: invalid capture_mode".into());
            }
            let private_app = d
                .get("private_app")
                .and_then(Value::as_str)
                .unwrap_or("")
                .chars()
                .take(256)
                .collect();
            Ok(PageAction::SetPrivacy {
                capture_mode,
                private_app,
            })
        }
        "save_key" => {
            let provider = req_str(d, "provider", 48)?;
            let account = d
                .get("account")
                .and_then(Value::as_str)
                .map(|s| s.chars().take(64).collect());
            let key = req_str(d, "key", 4096)?;
            Ok(PageAction::SaveKey {
                provider,
                account,
                key,
            })
        }
        "remove_key" => {
            let account = req_str(d, "account", 64)?;
            Ok(PageAction::RemoveKey { account })
        }
        "update_settings" => {
            if !d.is_object() {
                return Err("ipc: update_settings must be an object".into());
            }
            Ok(PageAction::UpdateSettings(d.clone()))
        }
        "clear_memory" => Ok(PageAction::ClearMemory),
        "check_updates" => Ok(PageAction::CheckUpdates),
        "open_mic_settings" => Ok(PageAction::OpenMicSettings),
        "test_capture" => Ok(PageAction::TestCapture),
        "run_onboarding_practice" => Ok(PageAction::RunOnboardingPractice),
        "onboarding_action" => {
            let action = req_str(d, "action", 16)?;
            if !matches!(action.as_str(), "back" | "skip" | "primary" | "next" | "start") {
                return Err("ipc: invalid onboarding action".into());
            }
            Ok(PageAction::OnboardingAction { action })
        }
        "test_connection" => Ok(PageAction::TestConnection {
            provider: req_str(d, "provider", 48)?,
            model: req_str(d, "model", 128)?,
            key: d.get("key").and_then(Value::as_str).unwrap_or("").chars().take(4096).collect(),
        }),
        "save_api_setup" => Ok(PageAction::SaveApiSetup {
            provider: req_str(d, "provider", 48)?,
            model: req_str(d, "model", 128)?,
            key: d.get("key").and_then(Value::as_str).unwrap_or("").chars().take(4096).collect(),
        }),
        "set_share_consent" => Ok(PageAction::SetShareConsent {
            share: d.get("share").and_then(Value::as_bool).ok_or("ipc: set_share_consent.share must be boolean")?,
            desktop_control: d.get("desktop_control").and_then(Value::as_bool).unwrap_or(false),
        }),
        "recheck_permissions" => Ok(PageAction::RecheckPermissions),
        "replay_task" => {
            let title = req_str(d, "title", MAX_TEXT_LEN)?;
            Ok(PageAction::ReplayTask { title })
        }
        "copy_history" => {
            let id = req_str(d, "id", 128)?;
            Ok(PageAction::CopyHistory { id })
        }
        "delete_history" => {
            let id = req_str(d, "id", 128)?;
            Ok(PageAction::DeleteHistory { id })
        }
        other => Err(format!("ipc: unknown message type '{other}'")),
    }
}

fn req_str(d: &Value, key: &str, max_len: usize) -> Result<String, String> {
    let s = d
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("ipc: missing string field {key}"))?;
    if s.chars().count() > max_len {
        return Err(format!("ipc: {key} exceeds {max_len} chars"));
    }
    Ok(s.to_string())
}

pub fn encode_host_message(kind: &str, data: &impl Serialize) -> String {
    serde_json::json!({
        "v": PROTOCOL_VERSION,
        "type": kind,
        "id": "host",
        "data": data,
    })
    .to_string()
}

/// Masks a secret down to its trailing 4 characters (`••••1234`), never returning the secret itself.
pub fn mask_key_suffix(key: &str) -> String {
    let trimmed = key.trim();
    let tail: String = trimmed
        .chars()
        .rev()
        .take(4)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    if tail.is_empty() {
        String::new()
    } else {
        format!("••••{tail}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_allowlist_and_rejects_unknown_messages() {
        assert_eq!(
            parse_message(r#"{"v":1,"type":"ask","id":"1","data":{"text":"hello"}}"#).unwrap(),
            PageAction::Ask {
                text: "hello".into(),
                replay: false
            }
        );
        assert!(parse_message(r#"{"v":2,"type":"ask","id":"1","data":{}}"#).is_err());
        assert!(parse_message(r#"{"v":1,"type":"eval_js","id":"1","data":{}}"#).is_err());
        assert!(
            parse_message(r#"{"v":1,"type":"open_window","id":"1","data":{"window":"evil"}}"#)
                .is_err()
        );
        assert_eq!(mask_key_suffix("sk-proj-abcd1234"), "••••1234");
        assert_eq!(
            parse_message(r#"{"v":1,"type":"test_connection","id":"2","data":{"provider":"OpenRouter","model":"nvidia/nemotron-3.5-super-vl:free","key":""}}"#).unwrap(),
            PageAction::TestConnection {
                provider: "OpenRouter".into(),
                model: "nvidia/nemotron-3.5-super-vl:free".into(),
                key: String::new(),
            }
        );
        assert_eq!(
            parse_message(r#"{"v":1,"type":"set_share_consent","id":"3","data":{"share":true,"desktop_control":true}}"#).unwrap(),
            PageAction::SetShareConsent { share: true, desktop_control: true }
        );
        assert!(parse_message(r#"{"v":1,"type":"onboarding_action","id":"4","data":{"action":"start"}}"#).is_ok());
        assert!(parse_message(r#"{"v":1,"type":"onboarding_action","id":"5","data":{"action":"finish-now"}}"#).is_err());
    }
}
