//! Extended takeover arbiter (`PointerTolerance`, AltGr filter, modifier state
//! equivalence) and push-to-talk state machine (`TalkHold`).

use serde::{Deserialize, Serialize};

use crate::flight::Point;

pub const EVENT_TAG: i64 = 0x05C7_D1FE;
pub const VK_ESCAPE: u16 = 0x1B;
pub const VK_LCONTROL: u16 = 0xA2;
pub const ALTGR_FAKE_CTRL_SCAN: u32 = 0x21D;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PointerTolerance {
    Sensitive,
    #[default]
    Standard,
    Assistive,
}

impl PointerTolerance {
    pub const ALL: [Self; 3] = [Self::Sensitive, Self::Standard, Self::Assistive];

    pub const fn move_threshold(self) -> usize {
        match self {
            Self::Sensitive => 2,
            Self::Standard | Self::Assistive => 3,
        }
    }

    pub const fn move_window_s(self) -> f64 {
        match self {
            Self::Sensitive | Self::Standard => 0.25,
            Self::Assistive => 0.5,
        }
    }

    pub const fn min_travel_px(self) -> f64 {
        match self {
            Self::Assistive => 48.0,
            Self::Sensitive | Self::Standard => 0.0,
        }
    }

    pub const fn title(self) -> &'static str {
        match self {
            Self::Sensitive => "Sensitive",
            Self::Standard => "Standard",
            Self::Assistive => "Assistive",
        }
    }

    pub const fn note(self) -> &'static str {
        match self {
            Self::Sensitive => "The smallest pointer move stops a task.",
            Self::Standard => "A short pointer move stops a task.",
            Self::Assistive => {
                "For gamepad, head and other assistive pointers: drift is ignored, a deliberate move still stops a task."
            }
        }
    }

    /// Background mode always uses Standard.
    pub const fn effective(self, is_background: bool) -> Self {
        if is_background { Self::Standard } else { self }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtendedInputKind {
    KeyDown,
    KeyUp,
    ModifierChange,
    MouseDown,
    MouseUp,
    MouseMove,
    Scroll,
    MouseDrag,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExtendedInput {
    pub kind: ExtendedInputKind,
    pub vk: u16,
    pub scan_code: u32,
    pub tag: i64,
    pub time_s: f64,
    pub x: Option<f64>,
    pub y: Option<f64>,
    /// Snapshot of logical modifier bits from `GetAsyncKeyState` at hook time.
    pub modifier_bits: Option<u32>,
}

impl ExtendedInput {
    pub fn is_ours(&self) -> bool {
        self.tag == EVENT_TAG
    }

    /// Keyboards with AltGr emit a fake LeftCtrl (`scan_code == 0x21D`) before RightAlt.
    pub fn is_altgr_fake_ctrl(&self) -> bool {
        self.vk == VK_LCONTROL && self.scan_code == ALTGR_FAKE_CTRL_SCAN
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArbiterDecision {
    Ignore,
    Interrupt,
    KillAll,
}

#[derive(Debug, Clone)]
pub struct ExtendedArbiter {
    pub tolerance: PointerTolerance,
    pub esc_window_s: f64,
    last_escape_s: Option<f64>,
    stopped: bool,
    moves: Vec<(f64, Option<f64>, Option<f64>)>,
    last_modifier_bits: u32,
    pub last_user_input_s: Option<f64>,
}

impl Default for ExtendedArbiter {
    fn default() -> Self {
        Self::new(PointerTolerance::Standard)
    }
}

impl ExtendedArbiter {
    pub fn new(tolerance: PointerTolerance) -> Self {
        Self {
            tolerance,
            esc_window_s: 1.0,
            last_escape_s: None,
            stopped: false,
            moves: Vec::new(),
            last_modifier_bits: 0,
            last_user_input_s: None,
        }
    }

    pub fn set_tolerance(&mut self, tolerance: PointerTolerance) {
        if self.tolerance != tolerance {
            self.tolerance = tolerance;
            self.moves.clear();
        }
    }

    pub fn reset_kill_switch(&mut self) {
        self.stopped = false;
        self.last_escape_s = None;
    }

    pub fn stopped(&self) -> bool {
        self.stopped
    }

    pub fn observe(&mut self, e: ExtendedInput, agent_busy: bool) -> ArbiterDecision {
        if e.is_ours() || e.is_altgr_fake_ctrl() {
            return ArbiterDecision::Ignore;
        }
        if e.kind == ExtendedInputKind::ModifierChange
            && let Some(bits) = e.modifier_bits
        {
            let unchanged = bits == self.last_modifier_bits;
            self.last_modifier_bits = bits;
            if unchanged {
                return ArbiterDecision::Ignore;
            }
        }
        if e.kind == ExtendedInputKind::KeyDown && e.vk == VK_ESCAPE {
            self.last_user_input_s = Some(e.time_s);
            if let Some(last) = self.last_escape_s
                && e.time_s >= last
                && e.time_s - last <= self.esc_window_s
            {
                self.stopped = true;
                self.last_escape_s = None;
                return ArbiterDecision::KillAll;
            }
            self.last_escape_s = Some(e.time_s);
            return if agent_busy {
                ArbiterDecision::Interrupt
            } else {
                ArbiterDecision::Ignore
            };
        }
        self.last_user_input_s = Some(e.time_s);
        if !agent_busy {
            return ArbiterDecision::Ignore;
        }
        match e.kind {
            ExtendedInputKind::KeyDown
            | ExtendedInputKind::MouseDown
            | ExtendedInputKind::Scroll
            | ExtendedInputKind::MouseDrag
            | ExtendedInputKind::ModifierChange => ArbiterDecision::Interrupt,
            ExtendedInputKind::MouseMove => {
                let win = self.tolerance.move_window_s();
                self.moves.retain(|(t, _, _)| e.time_s - *t <= win);
                self.moves.push((e.time_s, e.x, e.y));
                if self.moves.len() < self.tolerance.move_threshold() {
                    return ArbiterDecision::Ignore;
                }
                let min_travel = self.tolerance.min_travel_px();
                if min_travel > 0.0
                    && let (Some((_, Some(ax), Some(ay))), Some(bx), Some(by)) = (self.moves.first().copied(), e.x, e.y)
                {
                    return if (bx - ax).hypot(by - ay) >= min_travel {
                        ArbiterDecision::Interrupt
                    } else {
                        ArbiterDecision::Ignore
                    };
                }
                ArbiterDecision::Interrupt
            }
            ExtendedInputKind::KeyUp | ExtendedInputKind::MouseUp => ArbiterDecision::Ignore,
        }
    }
}

/// Push-to-talk state machine (`Idle -> Listening -> Thinking -> Working/Idle`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TalkPhase {
    #[default]
    Idle,
    Listening,
    Thinking,
    Working,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TalkAction {
    None,
    StartMic,
    FlushAndSendAudioEnd { pointer: Point },
    DiscardAudio,
}

#[derive(Debug, Clone, Default)]
pub struct TalkHold {
    pub phase: TalkPhase,
    pub pointer_at_release: Option<Point>,
}

impl TalkHold {
    pub fn on_talk_down(&mut self) -> TalkAction {
        if self.phase == TalkPhase::Listening {
            return TalkAction::None;
        }
        self.phase = TalkPhase::Listening;
        self.pointer_at_release = None;
        TalkAction::StartMic
    }

    pub fn on_talk_up(&mut self, pointer: Point) -> TalkAction {
        if self.phase != TalkPhase::Listening {
            return TalkAction::None;
        }
        self.phase = TalkPhase::Thinking;
        let rounded = Point::new(pointer.x.round(), pointer.y.round());
        self.pointer_at_release = Some(rounded);
        TalkAction::FlushAndSendAudioEnd { pointer: rounded }
    }

    pub fn on_escape(&mut self) -> TalkAction {
        if self.phase == TalkPhase::Listening {
            self.phase = TalkPhase::Idle;
            self.pointer_at_release = None;
            return TalkAction::DiscardAudio;
        }
        TalkAction::None
    }

    pub fn on_brain_label(&mut self, label: &str) {
        if self.phase == TalkPhase::Listening {
            return;
        }
        self.phase = match label {
            "Working" => TalkPhase::Working,
            "Thinking" => TalkPhase::Thinking,
            "Listening" => TalkPhase::Listening,
            _ => TalkPhase::Idle,
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mv(t: f64, x: f64, y: f64) -> ExtendedInput {
        ExtendedInput {
            kind: ExtendedInputKind::MouseMove,
            vk: 0,
            scan_code: 0,
            tag: 0,
            time_s: t,
            x: Some(x),
            y: Some(y),
            modifier_bits: None,
        }
    }

    #[test]
    fn tolerance_presets_match_spec() {
        // Assistive: 3 moves in 0.5 s, >= 48 px straight-line travel.
        let mut a = ExtendedArbiter::new(PointerTolerance::Assistive);
        assert_eq!(a.observe(mv(0.0, 100.0, 100.0), true), ArbiterDecision::Ignore);
        assert_eq!(a.observe(mv(0.1, 115.0, 105.0), true), ArbiterDecision::Ignore);
        assert_eq!(a.observe(mv(0.2, 120.0, 100.0), true), ArbiterDecision::Ignore); // 20 px < 48 px
        assert_eq!(a.observe(mv(0.3, 160.0, 100.0), true), ArbiterDecision::Interrupt); // 60 px >= 48 px

        // Sensitive: 2 moves in 0.25 s.
        let mut s = ExtendedArbiter::new(PointerTolerance::Sensitive);
        assert_eq!(s.observe(mv(0.0, 0.0, 0.0), true), ArbiterDecision::Ignore);
        assert_eq!(s.observe(mv(0.1, 1.0, 0.0), true), ArbiterDecision::Interrupt);

        // Background mode always degrades to Standard.
        assert_eq!(PointerTolerance::Assistive.effective(true), PointerTolerance::Standard);
        assert_eq!(
            PointerTolerance::Assistive.effective(false),
            PointerTolerance::Assistive
        );
    }

    #[test]
    fn altgr_fake_ctrl_and_unchanged_modifier_are_ignored() {
        let mut a = ExtendedArbiter::new(PointerTolerance::Standard);
        let altgr_ctrl = ExtendedInput {
            kind: ExtendedInputKind::KeyDown,
            vk: VK_LCONTROL,
            scan_code: ALTGR_FAKE_CTRL_SCAN,
            tag: 0,
            time_s: 0.1,
            x: None,
            y: None,
            modifier_bits: None,
        };
        assert_eq!(a.observe(altgr_ctrl, true), ArbiterDecision::Ignore);

        let mod_same = ExtendedInput {
            kind: ExtendedInputKind::ModifierChange,
            vk: 0xA0,
            scan_code: 0x2A,
            tag: 0,
            time_s: 0.2,
            x: None,
            y: None,
            modifier_bits: Some(0),
        };
        assert_eq!(a.observe(mod_same, true), ArbiterDecision::Ignore);

        let mod_changed = ExtendedInput {
            modifier_bits: Some(1),
            time_s: 0.3,
            ..mod_same
        };
        assert_eq!(a.observe(mod_changed, true), ArbiterDecision::Interrupt);
    }

    #[test]
    fn talk_hold_transitions_and_records_release_pointer() {
        let mut t = TalkHold::default();
        assert_eq!(t.on_talk_down(), TalkAction::StartMic);
        assert_eq!(t.phase, TalkPhase::Listening);
        assert_eq!(t.on_talk_down(), TalkAction::None);
        assert_eq!(
            t.on_talk_up(Point::new(123.6, 456.2)),
            TalkAction::FlushAndSendAudioEnd {
                pointer: Point::new(124.0, 456.0)
            }
        );
        assert_eq!(t.phase, TalkPhase::Thinking);
        t.on_brain_label("Working");
        assert_eq!(t.phase, TalkPhase::Working);
        t.on_brain_label("Idle");
        assert_eq!(t.phase, TalkPhase::Idle);

        t.on_talk_down();
        assert_eq!(t.on_escape(), TalkAction::DiscardAudio);
        assert_eq!(t.phase, TalkPhase::Idle);
    }
}
