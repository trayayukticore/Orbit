//! Onboarding state machine (`Onboarding.swift` port, adapted for Windows permissions).

use std::collections::BTreeSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum OnboardingStep {
    Agent = 0,
    Share = 1,
    Permissions = 2,
    Voice = 3,
    Practice = 4,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OnboardingTab {
    Agent = 0,
    Permissions = 1,
    Voice = 2,
}

impl OnboardingTab {
    pub const ALL: [Self; 3] = [Self::Agent, Self::Permissions, Self::Voice];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Agent => "Agent",
            Self::Permissions => "Permissions",
            Self::Voice => "Voice",
        }
    }

    pub const fn number(self) -> usize {
        self as usize + 1
    }
}

impl OnboardingStep {
    pub const ALL: [Self; 5] = [
        Self::Agent,
        Self::Share,
        Self::Permissions,
        Self::Voice,
        Self::Practice,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Agent => "Agent",
            Self::Share => "What is sent",
            Self::Permissions => "Permissions",
            Self::Voice => "Voice",
            Self::Practice => "Practice",
        }
    }

    pub const fn tab(self) -> Option<OnboardingTab> {
        match self {
            Self::Agent | Self::Share => Some(OnboardingTab::Agent),
            Self::Permissions => Some(OnboardingTab::Permissions),
            Self::Voice => Some(OnboardingTab::Voice),
            Self::Practice => None,
        }
    }

    pub const fn key(self) -> &'static str {
        match self {
            Self::Agent => "agent",
            Self::Share => "share",
            Self::Permissions => "permissions",
            Self::Voice => "voice",
            Self::Practice => "practice",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.key() == key)
    }

    /// Skip never moves past a gate.
    pub const fn is_gate(self) -> bool {
        matches!(self, Self::Share | Self::Permissions)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct OnboardingFacts {
    pub consent_covered: bool,
    pub permissions_granted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OnboardingFlow {
    pub step: OnboardingStep,
    pub seen: BTreeSet<OnboardingStep>,
    pub finished: bool,
}

impl Default for OnboardingFlow {
    fn default() -> Self {
        Self::new(OnboardingStep::Agent)
    }
}

impl OnboardingFlow {
    pub const TAB_COUNT: usize = 3;

    pub fn new(step: OnboardingStep) -> Self {
        let mut seen = BTreeSet::new();
        seen.insert(step);
        Self {
            step,
            seen,
            finished: false,
        }
    }

    pub fn position(&self) -> String {
        match self.step.tab() {
            Some(tab) => format!("Step {} of {}", tab.number(), Self::TAB_COUNT),
            None => "Practice, optional".into(),
        }
    }

    pub fn can_go_back(&self) -> bool {
        self.step != OnboardingStep::Agent && !self.finished
    }

    pub fn can_skip(&self) -> bool {
        matches!(self.step, OnboardingStep::Agent | OnboardingStep::Voice) && !self.finished
    }

    pub fn can_continue(&self, f: OnboardingFacts) -> bool {
        if self.finished {
            return false;
        }
        match self.step {
            OnboardingStep::Share => f.consent_covered,
            OnboardingStep::Practice => self.can_finish(f),
            _ => true,
        }
    }

    pub fn may_send(&self, f: OnboardingFacts) -> bool {
        f.consent_covered && self.seen.contains(&OnboardingStep::Share) && self.step > OnboardingStep::Share
    }

    pub fn can_finish(&self, f: OnboardingFacts) -> bool {
        f.consent_covered && self.seen.contains(&OnboardingStep::Share) && self.seen.contains(&OnboardingStep::Permissions)
    }

    pub fn can_enter(&self, s: OnboardingStep, f: OnboardingFacts) -> bool {
        s <= OnboardingStep::Share || (f.consent_covered && self.seen.contains(&OnboardingStep::Share))
    }

    fn go(&mut self, s: OnboardingStep) {
        self.step = s;
        self.seen.insert(s);
    }

    pub fn next(&mut self, f: OnboardingFacts) -> bool {
        if !self.can_continue(f) {
            return false;
        }
        let next_idx = self.step as usize + 1;
        let Some(mut n) = OnboardingStep::ALL.get(next_idx).copied() else {
            self.finished = true;
            return true;
        };
        if !self.can_enter(n, f) {
            return false;
        }
        if n == OnboardingStep::Permissions && f.permissions_granted {
            self.seen.insert(OnboardingStep::Permissions);
            n = OnboardingStep::Voice;
        }
        self.go(n);
        true
    }

    pub fn back(&mut self) -> bool {
        if !self.can_go_back() {
            return false;
        }
        let prev_idx = (self.step as usize).saturating_sub(1);
        self.go(OnboardingStep::ALL[prev_idx]);
        true
    }

    pub fn skip_target(&self) -> Option<OnboardingStep> {
        if !self.can_skip() {
            return None;
        }
        OnboardingStep::ALL
            .into_iter()
            .find(|&s| s > self.step && s.is_gate())
            .or(Some(OnboardingStep::Practice))
    }

    pub fn skip(&mut self, f: OnboardingFacts) -> bool {
        let Some(target) = self.skip_target() else {
            return false;
        };
        if !self.can_enter(target, f) {
            return false;
        }
        self.go(target);
        true
    }

    pub fn walked(to: OnboardingStep) -> Self {
        let mut f = Self::default();
        while f.step < to && f.next(OnboardingFacts { consent_covered: true, permissions_granted: false }) {}
        f
    }

    pub fn resume(saved: Option<&str>, f: OnboardingFacts) -> Self {
        let mut flow = Self::default();
        let Some(target) = saved.and_then(OnboardingStep::from_key) else {
            return flow;
        };
        while flow.step < target && flow.next(f) {}
        flow
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionFocus {
    Done,
    Current,
    Waiting,
}

impl PermissionFocus {
    /// Windows permission rows: Microphone, Emergency stop (Esc twice), Capture check.
    pub fn rows(granted: &[bool]) -> Vec<Self> {
        let first = granted.iter().position(|&g| !g);
        granted
            .iter()
            .enumerate()
            .map(|(i, &g)| {
                if g {
                    Self::Done
                } else if Some(i) == first {
                    Self::Current
                } else {
                    Self::Waiting
                }
            })
            .collect()
    }
}

/// Scripted practice stage animation phases (`GuidePhase`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GuidePhase {
    #[default]
    Idle,
    Asked,
    ClickField,
    Typing,
    PressSearch,
    Done,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn share_and_permissions_are_gates_that_skip_never_bypasses() {
        let mut flow = OnboardingFlow::default();
        let no_consent = OnboardingFacts {
            consent_covered: false,
            permissions_granted: false,
        };
        assert_eq!(flow.skip_target(), Some(OnboardingStep::Share));
        assert!(flow.skip(no_consent));
        assert_eq!(flow.step, OnboardingStep::Share);
        assert!(!flow.can_continue(no_consent));
        assert!(!flow.next(no_consent));

        let with_consent = OnboardingFacts {
            consent_covered: true,
            permissions_granted: false,
        };
        assert!(flow.next(with_consent));
        assert_eq!(flow.step, OnboardingStep::Permissions);
        assert!(!flow.can_skip());
        assert!(flow.next(with_consent));
        assert_eq!(flow.step, OnboardingStep::Voice);
        assert_eq!(flow.skip_target(), Some(OnboardingStep::Practice));
        assert!(flow.skip(with_consent));
        assert_eq!(flow.step, OnboardingStep::Practice);
        assert!(flow.next(with_consent));
        assert!(flow.finished);
    }

    #[test]
    fn resume_stops_at_share_without_consent_and_skips_granted_permissions() {
        let no_consent = OnboardingFacts::default();
        let resumed = OnboardingFlow::resume(Some("voice"), no_consent);
        assert_eq!(resumed.step, OnboardingStep::Share);

        let all_ok = OnboardingFacts {
            consent_covered: true,
            permissions_granted: true,
        };
        let resumed2 = OnboardingFlow::resume(Some("voice"), all_ok);
        assert_eq!(resumed2.step, OnboardingStep::Voice);
        assert!(resumed2.seen.contains(&OnboardingStep::Permissions));
    }

    #[test]
    fn permission_rows_focus_first_missing() {
        assert_eq!(
            PermissionFocus::rows(&[true, false, false]),
            vec![PermissionFocus::Done, PermissionFocus::Current, PermissionFocus::Waiting]
        );
    }
}

// ---------------------------------------------------------------------------
// First-run flow (3 steps): Permissions -> API setup -> Connected.
// This is what a fresh Orbit.exe launch shows full-window. The 5-step
// OnboardingFlow above remains for the legacy resume/selftest contract.
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FirstRunStep {
    #[default]
    Permissions,
    Api,
    Connected,
}

impl FirstRunStep {
    pub const ALL: [Self; 3] = [Self::Permissions, Self::Api, Self::Connected];

    pub const fn key(self) -> &'static str {
        match self {
            Self::Permissions => "fr-permissions",
            Self::Api => "fr-api",
            Self::Connected => "fr-connected",
        }
    }

    /// Maps a persisted resume key (new or legacy 5-step) to a first-run step.
    /// Legacy keys restart at Permissions so consent is re-shown, except a
    /// legacy Practice resume which had already passed consent + permissions.
    pub fn from_resume_key(key: Option<&str>) -> Self {
        match key {
            Some("fr-api") => Self::Api,
            Some("fr-connected") | Some("practice") => Self::Connected,
            _ => Self::Permissions,
        }
    }

    pub const fn number(self) -> usize {
        self as usize + 1
    }

    pub const fn next(self) -> Option<Self> {
        match self {
            Self::Permissions => Some(Self::Api),
            Self::Api => Some(Self::Connected),
            Self::Connected => None,
        }
    }

    pub const fn back(self) -> Option<Self> {
        match self {
            Self::Permissions => None,
            Self::Api => Some(Self::Permissions),
            Self::Connected => Some(Self::Api),
        }
    }
}

/// One live check row in the first-run UI (status tick).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CheckState {
    #[default]
    Pending,
    Checking,
    Ok,
    /// Usable, but the user should know (quiet mic, empty model reply, ...).
    Warn,
    Failed,
}

impl CheckState {
    pub const fn wire(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Checking => "checking",
            Self::Ok => "ok",
            Self::Warn => "warn",
            Self::Failed => "failed",
        }
    }

    pub const fn settled(self) -> bool {
        matches!(self, Self::Ok | Self::Warn | Self::Failed)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PermissionChecks {
    pub mic: CheckState,
    pub capture: CheckState,
    /// User ticked "share my screen / app text with the provider" (disclosure).
    pub share_consent: bool,
    /// User ticked "let Orbit control mouse/keyboard" (Drive consent).
    pub desktop_control: bool,
    pub esc_tested: bool,
}

impl PermissionChecks {
    /// Mic/capture problems never block typed tasks; only the Share consent
    /// gate blocks leaving step 1 (no frame may leave the PC before it).
    pub const fn can_continue(&self) -> bool {
        self.share_consent
    }

    /// Drive-ready at Start needs explicit desktop-control consent AND a
    /// passed Esc-twice emergency-stop test.
    pub const fn drive_ready(&self) -> bool {
        self.desktop_control && self.esc_tested
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ConnectedChecks {
    pub brain: CheckState,
    pub provider: CheckState,
    pub model_reply: CheckState,
}

impl ConnectedChecks {
    /// Start needs a live brain; provider/model rows may warn (e.g. free
    /// model rate-limited) but must not still be running or hard-failed
    /// without the user seeing it. A Failed provider row still allows Start
    /// only via the explicit "Start anyway" path in the UI, not here.
    pub const fn can_start(&self) -> bool {
        matches!(self.brain, CheckState::Ok)
            && !matches!(self.provider, CheckState::Checking | CheckState::Failed)
            && !matches!(self.model_reply, CheckState::Checking)
    }
}

#[cfg(test)]
mod first_run_tests {
    use super::*;

    #[test]
    fn first_run_steps_and_legacy_resume_keys() {
        assert_eq!(FirstRunStep::from_resume_key(None), FirstRunStep::Permissions);
        assert_eq!(FirstRunStep::from_resume_key(Some("share")), FirstRunStep::Permissions);
        assert_eq!(FirstRunStep::from_resume_key(Some("fr-api")), FirstRunStep::Api);
        assert_eq!(FirstRunStep::from_resume_key(Some("practice")), FirstRunStep::Connected);
        assert_eq!(FirstRunStep::Permissions.next(), Some(FirstRunStep::Api));
        assert_eq!(FirstRunStep::Connected.next(), None);
        assert_eq!(FirstRunStep::Connected.back(), Some(FirstRunStep::Api));
    }

    #[test]
    fn consent_gates_step1_but_mic_and_capture_do_not() {
        let mut p = PermissionChecks {
            mic: CheckState::Failed,
            capture: CheckState::Failed,
            ..Default::default()
        };
        assert!(!p.can_continue());
        p.share_consent = true;
        assert!(p.can_continue());
        assert!(!p.drive_ready());
        p.desktop_control = true;
        assert!(!p.drive_ready(), "Drive also needs the Esc test");
        p.esc_tested = true;
        assert!(p.drive_ready());
    }

    #[test]
    fn connected_start_needs_brain_and_no_failed_provider() {
        let mut c = ConnectedChecks {
            brain: CheckState::Checking,
            provider: CheckState::Ok,
            model_reply: CheckState::Warn,
        };
        assert!(!c.can_start());
        c.brain = CheckState::Ok;
        assert!(c.can_start());
        c.provider = CheckState::Failed;
        assert!(!c.can_start());
        c.provider = CheckState::Warn;
        c.model_reply = CheckState::Checking;
        assert!(!c.can_start());
    }
}
