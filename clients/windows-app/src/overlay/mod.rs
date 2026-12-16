//! Companion overlay ("the Drop"), confirmation pill, Draw layer renderer,
//! and UIA live announcements (§6.7).

pub mod hit;
#[cfg(windows)]
pub mod render;
#[cfg(windows)]
pub mod window;

use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;

use freefall_ui_core::buddy::BuddyState;
use freefall_ui_core::draw::DrawBoard;
use freefall_ui_core::flight::Point;
use freefall_ui_core::theme::buddy::Speed;

#[derive(Debug, Clone)]
pub enum OverlayCommand {
    SetState {
        state: BuddyState,
        detail: Option<String>,
    },
    SetMicLevel(f64),
    SetVisible(bool),
    SetFollowCursor(bool),
    SetSpeed(Speed),
    SetVisibleToModel(bool),
    FlyTo {
        target: Point,
        speed: Speed,
    },
    RippleAt(Point),
    Say {
        text: String,
        is_transcript: bool,
    },
    ClearBubble,
    AskConfirm {
        id: String,
        summary: String,
        total_s: f64,
    },
    ResolveConfirm,
    UpdateDrawBoard(DrawBoard),
    Shutdown,
}

#[derive(Debug, Clone)]
pub enum OverlayEvent {
    ConfirmReply { id: String, approved: bool },
    Stop,
    DismissDrawing(String),
    ClearDrawings,
    Error(String),
}

pub struct OverlayController {
    tx: Option<Sender<OverlayCommand>>,
    rx: Receiver<OverlayEvent>,
    thread: Option<JoinHandle<()>>,
}

impl OverlayController {
    pub fn start() -> Self {
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (evt_tx, evt_rx) = mpsc::channel();
        #[cfg(windows)]
        let thread = Some(
            std::thread::Builder::new()
                .name("freefall-overlay".into())
                .spawn(move || window::run_overlay_thread(cmd_rx, evt_tx))
                .expect("spawn overlay thread"),
        );
        #[cfg(not(windows))]
        let thread = {
            let _ = (cmd_rx, evt_tx);
            None
        };
        Self {
            tx: Some(cmd_tx),
            rx: evt_rx,
            thread,
        }
    }

    pub fn send(&self, cmd: OverlayCommand) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(cmd);
        }
    }

    pub fn try_recv(&self) -> Option<OverlayEvent> {
        self.rx.try_recv().ok()
    }

    pub fn stop(&mut self) {
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(OverlayCommand::Shutdown);
        }
        if let Some(h) = self.thread.take() {
            let _ = h.join();
        }
    }
}

impl Drop for OverlayController {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Announces companion & confirmation state changes to Narrator / UIA listeners
/// throttled to 1.5 s unless high-priority (§6.7).
pub struct UiaNotifier {
    throttle: hit::UiaAnnouncementThrottle,
}

impl Default for UiaNotifier {
    fn default() -> Self {
        Self::new()
    }
}

impl UiaNotifier {
    pub fn new() -> Self {
        Self {
            throttle: hit::UiaAnnouncementThrottle::default(),
        }
    }

    pub fn announce(
        &mut self,
        #[cfg_attr(not(windows), allow(unused_variables))] hwnd_raw: isize,
        message: &str,
        now_s: f64,
        high_priority: bool,
    ) {
        if !self.throttle.should_announce(message, now_s, high_priority) {
            return;
        }
        #[cfg(windows)]
        {
            use windows::Win32::Foundation::HWND;
            use windows::Win32::UI::Accessibility::{
                NotificationKind_ActionCompleted, NotificationKind_Other,
                NotificationProcessing_ImportantMostRecent, NotificationProcessing_MostRecent,
                UiaClientsAreListening, UiaHostProviderFromHwnd, UiaRaiseNotificationEvent,
            };
            use windows::core::BSTR;

            if hwnd_raw == 0 || unsafe { !UiaClientsAreListening().as_bool() } {
                return;
            }
            let hwnd = HWND(hwnd_raw as *mut _);
            if let Ok(provider) = unsafe { UiaHostProviderFromHwnd(hwnd) } {
                let text = BSTR::from(message);
                let act = BSTR::from("freefall.overlay");
                let kind = if high_priority {
                    NotificationKind_ActionCompleted
                } else {
                    NotificationKind_Other
                };
                let proc = if high_priority {
                    NotificationProcessing_ImportantMostRecent
                } else {
                    NotificationProcessing_MostRecent
                };
                let _ = unsafe { UiaRaiseNotificationEvent(&provider, kind, proc, &text, &act) };
            }
        }
    }
}
