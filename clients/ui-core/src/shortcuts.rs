//! Windows global shortcut model, defaults, CJK/toggle layout conflicts, and hook matching.

use serde::{Deserialize, Serialize};

pub const VK_TAB: u16 = 0x09;
pub const VK_RETURN: u16 = 0x0D;
pub const VK_ESCAPE: u16 = 0x1B;
pub const VK_SPACE: u16 = 0x20;
pub const VK_PRIOR: u16 = 0x21;
pub const VK_NEXT: u16 = 0x22;
pub const VK_END: u16 = 0x23;
pub const VK_HOME: u16 = 0x24;
pub const VK_LEFT: u16 = 0x25;
pub const VK_UP: u16 = 0x26;
pub const VK_RIGHT: u16 = 0x27;
pub const VK_DOWN: u16 = 0x28;
pub const VK_DELETE: u16 = 0x2E;
pub const VK_BACK: u16 = 0x08;
pub const VK_F1: u16 = 0x70;
pub const VK_F12: u16 = 0x7B;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct ShortcutSettings {
    pub talk: Shortcut,
    pub open: Option<Shortcut>,
}

impl Default for ShortcutSettings {
    fn default() -> Self {
        Self {
            talk: Shortcut::DEFAULT_TALK,
            open: Some(Shortcut::DEFAULT_OPEN),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct Modifiers {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
}

impl Modifiers {
    pub const NONE: Self = Self {
        ctrl: false,
        alt: false,
        shift: false,
        win: false,
    };
    pub const CTRL: Self = Self {
        ctrl: true,
        alt: false,
        shift: false,
        win: false,
    };
    pub const CTRL_ALT: Self = Self {
        ctrl: true,
        alt: true,
        shift: false,
        win: false,
    };
    pub const CTRL_SHIFT: Self = Self {
        ctrl: true,
        alt: false,
        shift: true,
        win: false,
    };
    pub const ALT_SHIFT: Self = Self {
        ctrl: false,
        alt: true,
        shift: true,
        win: false,
    };

    pub const fn has_strong(self) -> bool {
        self.ctrl || self.alt || self.win
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Shortcut {
    pub vk: u16,
    pub modifiers: Modifiers,
}

impl Shortcut {
    pub const DEFAULT_TALK: Self = Self {
        vk: VK_SPACE,
        modifiers: Modifiers::CTRL,
    };
    pub const CJK_DEFAULT_TALK: Self = Self {
        vk: VK_SPACE,
        modifiers: Modifiers::CTRL_ALT,
    };
    pub const DEFAULT_OPEN: Self = Self {
        vk: VK_SPACE,
        modifiers: Modifiers::CTRL_SHIFT,
    };

    pub const fn new(vk: u16, modifiers: Modifiers) -> Self {
        Self { vk, modifiers }
    }

    pub fn default_talk(cjk_ime_installed: bool) -> Self {
        if cjk_ime_installed {
            Self::CJK_DEFAULT_TALK
        } else {
            Self::DEFAULT_TALK
        }
    }

    pub fn is_function_key(self) -> bool {
        (VK_F1..=0x87).contains(&self.vk)
    }

    pub fn key_name(vk: u16) -> String {
        match vk {
            VK_SPACE => "Space".into(),
            VK_RETURN => "Enter".into(),
            VK_TAB => "Tab".into(),
            VK_BACK => "Backspace".into(),
            VK_ESCAPE => "Esc".into(),
            VK_DELETE => "Delete".into(),
            VK_HOME => "Home".into(),
            VK_END => "End".into(),
            VK_PRIOR => "Page Up".into(),
            VK_NEXT => "Page Down".into(),
            VK_LEFT => "Left".into(),
            VK_UP => "Up".into(),
            VK_RIGHT => "Right".into(),
            VK_DOWN => "Down".into(),
            0x70..=0x87 => format!("F{}", vk - 0x70 + 1),
            0x30..=0x39 | 0x41..=0x5A => (vk as u8 as char).to_string(),
            0xC0 => "`".into(),
            0xBD => "-".into(),
            0xBB => "=".into(),
            0xDB => "[".into(),
            0xDD => "]".into(),
            0xDC => "\\".into(),
            0xBA => ";".into(),
            0xDE => "'".into(),
            0xBC => ",".into(),
            0xBE => ".".into(),
            0xBF => "/".into(),
            _ => format!("Key {vk}"),
        }
    }

    /// `"Ctrl+Space"`, `"Ctrl+Shift+Space"`.
    pub fn display(self) -> String {
        let mut parts: Vec<String> = Vec::new();
        if self.modifiers.ctrl {
            parts.push("Ctrl".into());
        }
        if self.modifiers.alt {
            parts.push("Alt".into());
        }
        if self.modifiers.shift {
            parts.push("Shift".into());
        }
        if self.modifiers.win {
            parts.push("Win".into());
        }
        parts.push(Self::key_name(self.vk));
        parts.join("+")
    }

    /// Screen-reader friendly words: `"Control and Space"`, `"Control, Shift and Space"`.
    pub fn words(self) -> String {
        let mut parts: Vec<String> = Vec::new();
        if self.modifiers.ctrl {
            parts.push("Control".into());
        }
        if self.modifiers.alt {
            parts.push("Alt".into());
        }
        if self.modifiers.shift {
            parts.push("Shift".into());
        }
        if self.modifiers.win {
            parts.push("Windows".into());
        }
        parts.push(Self::key_name(self.vk));
        match parts.len() {
            0 => String::new(),
            1 => parts[0].clone(),
            n => format!("{} and {}", parts[..n - 1].join(", "), parts[n - 1]),
        }
    }
}

/// `HKCU\Keyboard Layout\Toggle` -> `Hotkey` value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LayoutToggleHotkey {
    AltShift,
    CtrlShift,
    #[default]
    None,
}

impl LayoutToggleHotkey {
    pub fn from_registry_value(val: &str) -> Self {
        match val.trim() {
            "1" => Self::AltShift,
            "2" => Self::CtrlShift,
            _ => Self::None,
        }
    }

    pub fn matches_chord(self, s: Shortcut) -> bool {
        // Layout toggle is a modifier-only chord in Windows, or modifier+Space in some setups;
        // refuse any chord whose modifiers equal the layout toggle when paired with Space,
        // or the exact toggle chord itself.
        match self {
            Self::AltShift => s.modifiers == Modifiers::ALT_SHIFT && s.vk == VK_SPACE,
            Self::CtrlShift => s.modifiers == Modifiers::CTRL_SHIFT && s.vk == VK_SPACE,
            Self::None => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShortcutConflict {
    pub message: String,
    pub blocking: bool,
}

pub fn check_conflict(
    s: Shortcut,
    others: &[Shortcut],
    toggle: LayoutToggleHotkey,
    cjk_ime: bool,
) -> Option<ShortcutConflict> {
    if s.vk == VK_ESCAPE {
        return Some(ShortcutConflict {
            message: "Esc is reserved for stopping: Esc twice always stops everything.".into(),
            blocking: true,
        });
    }
    if others.contains(&s) {
        return Some(ShortcutConflict {
            message: format!("{} is already assigned to another Orbit shortcut.", s.display()),
            blocking: true,
        });
    }
    if !s.modifiers.has_strong() && !s.is_function_key() {
        return Some(ShortcutConflict {
            message: "Add Ctrl, Alt or Win so normal typing never triggers it.".into(),
            blocking: true,
        });
    }
    if s.modifiers.win {
        return Some(ShortcutConflict {
            message: format!(
                "{} uses the Windows key, which Windows reserves for system shortcuts.",
                s.display()
            ),
            blocking: true,
        });
    }
    let m = s.modifiers;
    if (m.alt && !m.ctrl && !m.win && (s.vk == VK_TAB || s.vk == (0x73/* F4 */)))
        || (m.ctrl && m.alt && s.vk == VK_DELETE)
        || (m.ctrl && m.shift && !m.alt && s.vk == VK_ESCAPE)
    {
        return Some(ShortcutConflict {
            message: format!("{} is reserved by Windows.", s.display()),
            blocking: true,
        });
    }
    if toggle.matches_chord(s) {
        return Some(ShortcutConflict {
            message: format!(
                "{} conflicts with your Windows keyboard layout toggle hotkey.",
                s.display()
            ),
            blocking: true,
        });
    }
    if cjk_ime && s == Shortcut::DEFAULT_TALK {
        return Some(ShortcutConflict {
            message: "Ctrl+Space toggles your Chinese, Japanese or Korean IME.".into(),
            blocking: false,
        });
    }
    None
}

pub fn is_allowed(s: Shortcut, others: &[Shortcut], toggle: LayoutToggleHotkey, cjk_ime: bool) -> bool {
    !check_conflict(s, others, toggle, cjk_ime).is_some_and(|c| c.blocking)
}

/// Tracks key swallow state on the `WH_KEYBOARD_LL` hook thread so the
/// non-modifier trigger key (down, auto-repeat, up) never leaks to Word/IDEs,
/// while modifiers pass through normally.
#[derive(Debug, Default)]
pub struct HookKeyTracker {
    swallowed_down_vk: Option<u16>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookAction {
    Pass,
    SwallowAndTriggerTalkDown,
    SwallowOnly,
    SwallowAndTriggerTalkUp,
    PassAndTriggerOpen,
}

impl HookKeyTracker {
    pub fn on_key_event(
        &mut self,
        is_down: bool,
        vk: u16,
        modifiers: Modifiers,
        talk: Shortcut,
        open: Option<Shortcut>,
    ) -> HookAction {
        if is_modifier_vk(vk) {
            // Never swallow modifiers; if talk was held and a modifier goes up, release talk.
            if !is_down && self.swallowed_down_vk == Some(talk.vk) && !modifiers_match(modifiers, talk.modifiers) {
                self.swallowed_down_vk = None;
                return HookAction::SwallowAndTriggerTalkUp;
            }
            return HookAction::Pass;
        }
        if is_down {
            if self.swallowed_down_vk == Some(vk) {
                // Auto-repeat while held.
                return HookAction::SwallowOnly;
            }
            if vk == talk.vk && modifiers == talk.modifiers {
                self.swallowed_down_vk = Some(vk);
                return HookAction::SwallowAndTriggerTalkDown;
            }
            if let Some(op) = open
                && vk == op.vk
                && modifiers == op.modifiers
            {
                return HookAction::PassAndTriggerOpen;
            }
            HookAction::Pass
        } else if self.swallowed_down_vk == Some(vk) {
            self.swallowed_down_vk = None;
            HookAction::SwallowAndTriggerTalkUp
        } else {
            HookAction::Pass
        }
    }
}

fn modifiers_match(current: Modifiers, target: Modifiers) -> bool {
    (!target.ctrl || current.ctrl)
        && (!target.alt || current.alt)
        && (!target.shift || current.shift)
        && (!target.win || current.win)
}

pub const fn is_modifier_vk(vk: u16) -> bool {
    matches!(vk, 0x10..=0x12 | 0x5B | 0x5C | 0xA0..=0xA5)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_and_words_match_spec() {
        assert_eq!(Shortcut::DEFAULT_TALK.display(), "Ctrl+Space");
        assert_eq!(Shortcut::DEFAULT_TALK.words(), "Control and Space");
        assert_eq!(Shortcut::DEFAULT_OPEN.display(), "Ctrl+Shift+Space");
        assert_eq!(Shortcut::DEFAULT_OPEN.words(), "Control, Shift and Space");
        assert_eq!(Shortcut::default_talk(true), Shortcut::CJK_DEFAULT_TALK);
        assert_eq!(Shortcut::default_talk(false), Shortcut::DEFAULT_TALK);
    }

    #[test]
    fn conflicts_refuse_system_bare_and_duplicate_chords() {
        let none = LayoutToggleHotkey::None;
        assert!(!is_allowed(Shortcut::new(VK_ESCAPE, Modifiers::CTRL), &[], none, false));
        assert!(!is_allowed(
            Shortcut::new(b'K' as u16, Modifiers::NONE),
            &[],
            none,
            false
        ));
        assert!(!is_allowed(
            Shortcut::new(
                b'L' as u16,
                Modifiers {
                    win: true,
                    ..Modifiers::NONE
                }
            ),
            &[],
            none,
            false
        ));
        assert!(!is_allowed(
            Shortcut::new(
                VK_TAB,
                Modifiers {
                    alt: true,
                    ..Modifiers::NONE
                }
            ),
            &[],
            none,
            false
        ));
        assert!(!is_allowed(
            Shortcut::new(
                0x73,
                Modifiers {
                    alt: true,
                    ..Modifiers::NONE
                }
            ),
            &[],
            none,
            false
        ));
        assert!(!is_allowed(
            Shortcut::DEFAULT_OPEN,
            &[],
            LayoutToggleHotkey::CtrlShift,
            false
        ));
        assert!(!is_allowed(
            Shortcut::DEFAULT_TALK,
            &[Shortcut::DEFAULT_TALK],
            none,
            false
        ));
        assert!(is_allowed(Shortcut::DEFAULT_TALK, &[], none, false));
        // CJK IME warns (non-blocking) on Ctrl+Space.
        let c = check_conflict(Shortcut::DEFAULT_TALK, &[], none, true).unwrap();
        assert!(!c.blocking);
    }

    #[test]
    fn hook_tracker_swallows_space_down_repeat_up_and_distinguishes_ctrl_shift_space() {
        let mut tracker = HookKeyTracker::default();
        let talk = Shortcut::DEFAULT_TALK;
        let open = Some(Shortcut::DEFAULT_OPEN);

        // Ctrl+Shift+Space opens command box, does NOT trigger talk.
        assert_eq!(
            tracker.on_key_event(true, VK_SPACE, Modifiers::CTRL_SHIFT, talk, open),
            HookAction::PassAndTriggerOpen
        );
        // Ctrl+Space triggers talk and swallows down, repeat, and up.
        assert_eq!(
            tracker.on_key_event(true, VK_SPACE, Modifiers::CTRL, talk, open),
            HookAction::SwallowAndTriggerTalkDown
        );
        assert_eq!(
            tracker.on_key_event(true, VK_SPACE, Modifiers::CTRL, talk, open),
            HookAction::SwallowOnly
        );
        assert_eq!(
            tracker.on_key_event(false, VK_SPACE, Modifiers::CTRL, talk, open),
            HookAction::SwallowAndTriggerTalkUp
        );
    }
}
