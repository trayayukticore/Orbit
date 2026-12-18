//! One client session with the brain: send frames and element tables, run the
//! brain's commands through the mode gate, answer confirmations and queries.
//!
//! Defaults are the safe ones: dry-run mode (plan, post nothing), full-screen
//! capture unless the user picks Private mode, confirmations denied by a
//! client without UI, Esc twice stops everything.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{Value, json};

use crate::backend::{AxAction, Backends, CaptureStream, CapturedFrame};
use crate::lines::{self, Line};
use crate::media::{self, MediaKind};
use crate::plan::{self, Mapping};
use crate::privacy::{self, CaptureScope, FrameGuard, TargetBinding};
use crate::protocol::*;
use crate::safety::{self, ConfirmPolicy, Decision, InputArbiter, UserEvent};
use crate::transport::{Incoming, Transport};

#[derive(Debug, Clone)]
pub struct ClientConfig {
    /// `client` in session.create, e.g. "freefall-windows/0.1".
    pub client_name: String,
    pub mode: Mode,
    pub scope: CaptureScope,
    pub drive_consent: bool,
    pub confirm: ConfirmPolicy,
    /// `platform` in session.create (macos, windows, linux): the brain plans
    /// ctrl shortcuts on Windows and Linux. From the client name by default.
    pub platform: Option<String>,
    /// Additional capabilities appended after the core AX defaults (e.g. `draw`, `draw.visible`, `voice.out`, `live`).
    pub extra_capabilities: Vec<String>,
    pub confirmations: Option<bool>,
    pub app_notes: Option<bool>,
    pub capture: Option<String>,
}

impl ClientConfig {
    pub fn new(client_name: &str) -> Self {
        ClientConfig {
            client_name: client_name.to_string(),
            mode: Mode::DryRun,
            scope: CaptureScope::FullScreen { display: 1 },
            drive_consent: false,
            confirm: ConfirmPolicy::Deny,
            platform: platform_of(client_name).map(str::to_string),
            extra_capabilities: Vec::new(),
            confirmations: None,
            app_notes: None,
            capture: None,
        }
    }
}

/// UI notifications emitted by the session thread.
#[derive(Debug, Clone, PartialEq)]
pub enum UiEvent {
    Connected(SessionCreated),
    Disconnected(Option<String>),
    Label {
        state: String,
        detail: Option<String>,
    },
    Say {
        text: String,
    },
    TaskUpdated(TaskUpdated),
    Confirm {
        id: String,
        cmd_id: Option<String>,
        summary: String,
        countdown_s: f64,
    },
    Commands(Commands),
    CommandResults(CommandResults),
    Nack {
        scope: NackScope,
        released: Vec<String>,
    },
    Ink(InkDraw),
    Draw {
        cmd_id: String,
        line: String,
        mapping: Option<Mapping>,
        element: Option<Box<AxElement>>,
    },
    ClockReport(ClockReport),
    SafetyStarted(SafetyEvent),
    SafetyFinished(SafetyEvent),
    Error(ErrorEvent),
    LiveState(LiveState),
    LiveTranscript(LiveTranscript),
    LiveActivity(LiveActivity),
    VoiceOut {
        ts: f64,
        seq: u32,
        pcm16: Vec<u8>,
    },
    FlyTarget {
        x: f64,
        y: f64,
    },
}

/// Destination for session UI updates.
pub trait UiSink: Send {
    fn emit(&mut self, event: UiEvent);
}

/// Optional synchronous handler for draw-verb lines when `"draw"` capability is enabled.
pub type DrawHandler = Box<dyn FnMut(&WireCommand, Option<Mapping>, Option<AxElement>) -> Result<(), String> + Send>;

/// Commands sent from the UI/tray/voice/hotkey layers into the session loop.
#[derive(Debug, Clone, PartialEq)]
pub enum UiCommand {
    SendText {
        text: String,
        replay: bool,
    },
    AudioChunk {
        ts: f64,
        seq: u32,
        pcm16: Vec<u8>,
    },
    AudioEnd,
    SetMode {
        mode: Mode,
        drive_consent: bool,
    },
    SetCaptureScope(CaptureScope),
    Stop,
    ConfirmReply {
        id: String,
        approved: bool,
    },
    TalkDown {
        pointer: Point,
    },
    TalkUp {
        pointer: Point,
    },
    TaskActivate {
        task_id: Value,
    },
    TaskDismiss {
        task_id: Value,
    },
    TaskFinish {
        task_id: Value,
    },
    SetLive(Option<LiveStart>),
    DrawEvent(DrawEvent),
    SetDriveConsent(bool),
    SetMemory(String),
    AnswerInsert(String),
    StateUpdate {
        held: Vec<String>,
        pointer: Point,
        frontmost: Option<TargetBinding>,
        ax_focus: Option<AxFocus>,
    },
}

struct PendingConfirm {
    confirm_id: String,
    deadline: Instant,
}

/// Drains the user's input since the last call (the OS monitor).
pub type UserMonitor = Box<dyn FnMut() -> Vec<UserEvent>>;

const KEEP_FRAMES: usize = 16;
const KEEP_TABLES: usize = 8;

pub struct Client<T: Transport> {
    pub cfg: ClientConfig,
    t: T,
    b: Backends,
    started: Instant,
    ids: u64,
    pub session: Option<String>,
    seq: u32,
    frames: VecDeque<(u32, Mapping)>,
    guard: FrameGuard,
    tables: VecDeque<(String, Vec<AxElement>)>,
    last_table: Option<(Vec<AxElement>, [u32; 2])>,
    table_serial: u32,
    arbiter: InputArbiter,
    in_flight: Vec<String>,
    stopped: bool,
    pending_confirm: Option<PendingConfirm>,
    ui_sink: Option<Box<dyn UiSink>>,
    draw_handler: Option<DrawHandler>,
    /// The OS user-input monitor (low-level hooks on Windows), polled between
    /// brain messages and before every command, so takeover and Esc twice
    /// fire while a batch runs.
    monitor: Option<UserMonitor>,
    /// Local-only notes (never sent to the brain or a model).
    pub log: Vec<String>,
    pub said: Vec<String>,
    pub labels: Vec<String>,
    pub results: Vec<CommandResult>,
}

impl<T: Transport> Client<T> {
    pub fn new(cfg: ClientConfig, t: T, b: Backends) -> Self {
        let guard = FrameGuard::new(&cfg.scope);
        Client {
            cfg,
            t,
            b,
            started: Instant::now(),
            ids: 0,
            session: None,
            seq: 0,
            frames: VecDeque::new(),
            guard,
            tables: VecDeque::new(),
            last_table: None,
            table_serial: 0,
            arbiter: InputArbiter::new(),
            in_flight: Vec::new(),
            stopped: false,
            pending_confirm: None,
            ui_sink: None,
            draw_handler: None,
            monitor: None,
            log: Vec::new(),
            said: Vec::new(),
            labels: Vec::new(),
            results: Vec::new(),
        }
    }

    pub fn set_ui_sink(&mut self, sink: Box<dyn UiSink>) {
        self.ui_sink = Some(sink);
    }

    pub fn set_draw_handler(&mut self, handler: DrawHandler) {
        self.draw_handler = Some(handler);
    }

    pub fn has_pending_confirm(&self) -> bool {
        self.pending_confirm.is_some()
    }

    fn emit_ui(&mut self, event: UiEvent) {
        if let Some(sink) = self.ui_sink.as_mut() {
            sink.emit(event);
        }
    }

    pub fn now(&self) -> f64 {
        self.started.elapsed().as_secs_f64()
    }

    pub fn stopped(&self) -> bool {
        self.stopped
    }

    fn send(&mut self, kind: &str, data: &impl Serialize) -> Result<(), String> {
        self.ids += 1;
        let text = encode(kind, self.session.as_deref(), self.now(), self.ids, data);
        self.t.send_text(text)
    }

    fn binding(&self) -> Option<TargetBinding> {
        self.cfg.scope.binding()
    }

    /// Send `session.create` and wait for `session.created`.
    pub fn start(&mut self, timeout: Duration) -> Result<SessionCreated, String> {
        let mut modes = vec![Mode::DryRun];
        if self.cfg.mode != Mode::DryRun {
            modes.push(self.cfg.mode);
        }
        let target_app = match &self.cfg.scope {
            CaptureScope::Private { name, .. } => Some(name.clone()),
            CaptureScope::FullScreen { .. } => None,
        };
        let mut capabilities = vec![CAPABILITIES[0].to_string()];
        if target_app.is_some() {
            capabilities.push(CAPABILITIES[1].to_string()); // element tables need a bound target
        }
        for cap in &self.cfg.extra_capabilities {
            if !capabilities.contains(cap) {
                capabilities.push(cap.clone());
            }
        }
        // The brain uses the first display until the frame metadata arrives.
        let mut displays = self.b.capture.displays();
        if self.cfg.platform.as_deref() == Some("windows")
            && let CaptureScope::Private { display, .. } = self.cfg.scope
            && let Some(index) = displays.iter().position(|d| d.id == display)
        {
            displays[..=index].rotate_right(1);
        }
        let create = SessionCreate {
            client: self.cfg.client_name.clone(),
            displays,
            modes,
            mode: self.cfg.mode,
            input_backend: if self.cfg.mode.posts_nothing() {
                "dry-run".into()
            } else {
                self.b.input.name().into()
            },
            target_app,
            capabilities,
            drive_consent: (self.cfg.mode == Mode::Drive).then_some(self.cfg.drive_consent),
            capture: self.cfg.capture.clone(),
            confirmations: self.cfg.confirmations,
            platform: self.cfg.platform.clone(),
            app_notes: self.cfg.app_notes,
        };
        self.send(ev::SESSION_CREATE, &create)?;
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if let Some(BrainEvent::SessionCreated(c)) = self.pump(deadline - Instant::now())? {
                return Ok(c);
            }
        }
        Err("no session.created from the brain".into())
    }

    pub fn send_text(&mut self, text: &str) -> Result<(), String> {
        self.send_text_with_replay(text, false)
    }

    pub fn send_text_with_replay(&mut self, text: &str, replay: bool) -> Result<(), String> {
        let payload = InputTextAppend {
            text: text.to_string(),
            replay: replay.then_some(true),
        };
        self.send(ev::INPUT_TEXT_APPEND, &payload)
    }

    /// Push one frame yielded by a [`CaptureStream`] through `FrameGuard`,
    /// binary + metadata framing, `KEEP_FRAMES`, and Private `ax.elements`.
    pub fn send_stream_frame(&mut self, captured: CapturedFrame) -> Result<bool, String> {
        if self.stopped || self.guard.tripped().is_some() {
            return Ok(false);
        }
        if !self.guard.allow(captured.frame.owner, self.b.probe.as_ref()) {
            self.log
                .push(format!("capture stopped: {}", self.guard.tripped().unwrap_or("guard")));
            return Ok(false);
        }
        self.seq += 1;
        let seq = self.seq;
        let size = [captured.frame.width, captured.frame.height];
        self.t.send_binary(media::encode(
            MediaKind::ScreenFrame,
            self.now(),
            seq,
            &captured.frame.jpeg,
        ))?;
        let private = matches!(self.cfg.scope, CaptureScope::Private { .. });
        let meta = FrameMeta {
            seq,
            width: captured.frame.width,
            height: captured.frame.height,
            display: captured.display,
            scale: captured.frame.width as f64 / captured.region[2].max(1.0),
            changed_rect: captured.changed_rect,
            region: private.then_some(captured.region),
            windows: captured.windows,
        };
        self.send(ev::FRAME_META, &meta)?;
        self.frames.push_back((
            seq,
            Mapping {
                region: captured.region,
                frame: size,
            },
        ));
        while self.frames.len() > KEEP_FRAMES {
            self.frames.pop_front();
        }
        if let Some(target) = self.binding() {
            self.send_table(target, seq, captured.region, size)?;
        }
        Ok(true)
    }

    /// Poll a continuous [`CaptureStream`] and transmit the next gated frame, if any.
    pub fn poll_stream(&mut self, stream: &mut dyn CaptureStream) -> Result<bool, String> {
        if let Some(frame) = stream.next_frame()? {
            self.send_stream_frame(frame)
        } else {
            Ok(false)
        }
    }

    /// Capture and send one frame if the scope allows it, then the target's
    /// element table (Private mode). Returns whether a frame was sent.
    pub fn capture_once(&mut self) -> Result<bool, String> {
        if self.stopped || self.guard.tripped().is_some() {
            return Ok(false);
        }
        let display = self.cfg.scope.display();
        let bounds = self.b.capture.display_bounds(display).ok_or("unknown display")?;
        let windows = self.b.capture.windows();
        let plan = match privacy::plan_capture(&self.cfg.scope, bounds, &windows) {
            Ok(p) => p,
            Err(why) => {
                self.log.push(format!("no frame: {why:?}"));
                return Ok(false);
            }
        };
        let frame = self.b.capture.grab(display, &plan)?;
        if !self.guard.allow(frame.owner, self.b.probe.as_ref()) {
            self.log
                .push(format!("capture stopped: {}", self.guard.tripped().unwrap_or("guard")));
            return Ok(false);
        }
        self.seq += 1;
        let seq = self.seq;
        let size = [frame.width, frame.height];
        self.t
            .send_binary(media::encode(MediaKind::ScreenFrame, self.now(), seq, &frame.jpeg))?;
        let private = plan.keep.is_some();
        let meta = FrameMeta {
            seq,
            width: frame.width,
            height: frame.height,
            display,
            scale: frame.width as f64 / plan.region[2],
            changed_rect: None,
            region: private.then_some(plan.region),
            windows: plan.windows,
        };
        self.send(ev::FRAME_META, &meta)?;
        self.frames.push_back((
            seq,
            Mapping {
                region: plan.region,
                frame: size,
            },
        ));
        while self.frames.len() > KEEP_FRAMES {
            self.frames.pop_front();
        }
        if let Some(target) = self.binding() {
            self.send_table(target, seq, plan.region, size)?;
        }
        Ok(true)
    }

    fn send_table(&mut self, target: TargetBinding, seq: u32, region: [f64; 4], size: [u32; 2]) -> Result<(), String> {
        let tree = self.b.ax.tree(target, region, size)?;
        let (elements, truncated) = privacy::element_table(&tree, target, size);
        if self.last_table.as_ref() == Some(&(elements.clone(), size))
            && let Some((table, _)) = self.tables.back()
        {
            let table = table.clone();
            return self.send(
                ev::AX_ELEMENTS,
                &AxElements {
                    table,
                    frame_seq: seq,
                    frame: size,
                    elements: None,
                    truncated: None,
                    unchanged: Some(true),
                },
            );
        }
        self.table_serial += 1;
        let table = format!("t{}", self.table_serial);
        self.tables.push_back((table.clone(), elements.clone()));
        while self.tables.len() > KEEP_TABLES {
            self.tables.pop_front();
        }
        self.last_table = Some((elements.clone(), size));
        self.send(
            ev::AX_ELEMENTS,
            &AxElements {
                table,
                frame_seq: seq,
                frame: size,
                elements: Some(elements),
                truncated: truncated.then_some(true),
                unchanged: None,
            },
        )
    }

    pub fn report_disconnected(&mut self, reason: String) {
        self.emit_ui(UiEvent::Disconnected(Some(reason)));
    }

    /// Check whether a pending confirmation has exceeded `countdown_s + 1s`.
    /// Timeout always denies implicitly.
    pub fn poll_confirm_timeout(&mut self) -> Result<bool, String> {
        let expired = self
            .pending_confirm
            .as_ref()
            .is_some_and(|p| Instant::now() >= p.deadline);
        if !expired {
            return Ok(false);
        }
        let Some(p) = self.pending_confirm.take() else {
            return Ok(false);
        };
        self.log.push(format!("confirm timed out (denied): {}", p.confirm_id));
        self.send(
            ev::CONFIRM_REPLY,
            &ConfirmReply {
                confirm_id: p.confirm_id,
                approved: false,
            },
        )?;
        Ok(true)
    }

    fn deny_pending_confirm(&mut self, reason: &str) -> Result<(), String> {
        if let Some(p) = self.pending_confirm.take() {
            self.log.push(format!("confirm denied ({reason}): {}", p.confirm_id));
            self.send(
                ev::CONFIRM_REPLY,
                &ConfirmReply {
                    confirm_id: p.confirm_id,
                    approved: false,
                },
            )?;
        }
        Ok(())
    }

    /// Apply one UI command from the desktop shell/voice/hotkey layers.
    pub fn handle_ui_command(&mut self, cmd: UiCommand) -> Result<(), String> {
        match cmd {
            UiCommand::SendText { text, replay } => {
                self.send_text_with_replay(&text, replay)?;
            }
            UiCommand::AudioChunk { ts, seq, pcm16 } => {
                self.t.send_binary(media::encode(MediaKind::AudioIn, ts, seq, &pcm16))?;
            }
            UiCommand::AudioEnd => {
                self.send(ev::INPUT_AUDIO_END, &json!({}))?;
            }
            UiCommand::SetMode { mode, drive_consent } => {
                self.cfg.mode = mode;
                self.cfg.drive_consent = drive_consent;
            }
            UiCommand::SetCaptureScope(scope) => {
                self.cfg.scope = scope;
                self.guard = FrameGuard::new(&self.cfg.scope);
                self.last_table = None;
            }
            UiCommand::Stop => {
                self.stopped = true;
                self.deny_pending_confirm("stop")?;
                let released = self.release_input();
                let nack = InputNack {
                    scope: NackScope::Escape,
                    cmd_ids: self.in_flight.clone(),
                    released: released.clone(),
                };
                self.send(ev::INPUT_NACK, &nack)?;
                self.emit_ui(UiEvent::Nack {
                    scope: NackScope::Escape,
                    released,
                });
            }
            UiCommand::ConfirmReply { id, approved } => {
                if let Some(pending) = self.pending_confirm.take() {
                    if pending.confirm_id == id {
                        let final_approved = approved && !self.stopped;
                        self.send(
                            ev::CONFIRM_REPLY,
                            &ConfirmReply {
                                confirm_id: pending.confirm_id,
                                approved: final_approved,
                            },
                        )?;
                    } else {
                        // Ignore stale reply but keep current pending confirm active.
                        self.pending_confirm = Some(pending);
                    }
                }
            }
            UiCommand::TalkDown { pointer } => {
                self.send_state(self.b.input.held(), pointer, None)?;
            }
            UiCommand::TalkUp { pointer } => {
                self.send_state(self.b.input.held(), pointer, None)?;
                self.send(ev::INPUT_AUDIO_END, &json!({}))?;
            }
            UiCommand::TaskActivate { task_id } => {
                self.send(ev::TASK_ACTIVATE, &json!({ "task_id": task_id }))?;
            }
            UiCommand::TaskDismiss { task_id } => {
                self.send(ev::TASK_DISMISS, &json!({ "task_id": task_id }))?;
            }
            UiCommand::TaskFinish { task_id } => {
                self.send(ev::TASK_FINISH, &json!({ "task_id": task_id }))?;
            }
            UiCommand::SetLive(Some(start)) => {
                self.send(ev::LIVE_START, &start)?;
            }
            UiCommand::SetLive(None) => {
                self.send(ev::LIVE_STOP, &json!({}))?;
            }
            UiCommand::DrawEvent(ev_data) => {
                self.send(ev::DRAW_EVENT, &ev_data)?;
            }
            UiCommand::SetDriveConsent(consent) => {
                self.cfg.drive_consent = consent;
            }
            UiCommand::SetMemory(text) => {
                self.send(ev::MEMORY_SET, &MemorySet { text })?;
            }
            UiCommand::AnswerInsert(text) => {
                self.send(ev::ANSWER_INSERT, &AnswerInsert { text })?;
            }
            UiCommand::StateUpdate {
                held,
                pointer,
                frontmost,
                ax_focus,
            } => {
                self.send_state_with_focus(held, pointer, frontmost, ax_focus)?;
            }
        }
        Ok(())
    }

    /// Receive and handle at most one message, while checking confirm timeouts.
    pub fn pump(&mut self, timeout: Duration) -> Result<Option<BrainEvent>, String> {
        self.poll_confirm_timeout()?;
        let incoming = match self.t.recv(timeout) {
            Ok(v) => v,
            Err(e) => {
                let _ = self.deny_pending_confirm("disconnect");
                self.emit_ui(UiEvent::Disconnected(Some(e.clone())));
                return Err(e);
            }
        };
        let text = match incoming {
            None => return Ok(None),
            Some(Incoming::Binary(bytes)) => {
                if let Ok((kind, ts, seq, payload)) = media::decode(&bytes)
                    && kind == MediaKind::VoiceOut
                {
                    self.emit_ui(UiEvent::VoiceOut {
                        ts,
                        seq,
                        pcm16: payload.to_vec(),
                    });
                }
                return Ok(None);
            }
            Some(Incoming::Closed) => {
                let _ = self.deny_pending_confirm("closed");
                self.emit_ui(UiEvent::Disconnected(Some("brain closed the session".into())));
                return Err("brain closed the session".into());
            }
            Some(Incoming::Text(t)) => t,
        };
        let event = BrainEvent::parse(&text)?;
        self.handle(&event)?;
        Ok(Some(event))
    }

    fn handle(&mut self, event: &BrainEvent) -> Result<(), String> {
        match event {
            BrainEvent::SessionCreated(c) => {
                self.session = Some(c.session.clone());
                self.emit_ui(UiEvent::Connected(c.clone()));
            }
            BrainEvent::Label(l) => {
                self.labels.push(l.label.clone());
                self.emit_ui(UiEvent::Label {
                    state: l.label.clone(),
                    detail: l.detail.clone(),
                });
            }
            BrainEvent::Say(s) => {
                self.said.push(s.text.clone());
                self.emit_ui(UiEvent::Say { text: s.text.clone() });
            }
            BrainEvent::Error(e) => {
                self.log.push(format!("brain error {}: {}", e.code, e.message));
                self.emit_ui(UiEvent::Error(e.clone()));
            }
            BrainEvent::Commands(c) => {
                self.emit_ui(UiEvent::Commands(c.clone()));
                let mut results: Vec<CommandResult> = Vec::new();
                for (i, cmd) in c.cmds.iter().enumerate() {
                    // In flight: this command and the ones after it.
                    self.in_flight = c.cmds[i..].iter().map(|c| c.cmd_id.clone()).collect();
                    // The user moves first: a takeover or Esc twice since the
                    // last command NACKs the rest, which then never run.
                    if self.poll_user()? != Decision::Ignore {
                        let at = self.now();
                        results.extend(c.cmds[i..].iter().map(|c| CommandResult {
                            cmd_id: c.cmd_id.clone(),
                            ok: false,
                            at,
                            error: Some("bad_command: interrupted by the user".into()),
                            observed: None,
                        }));
                        break;
                    }
                    results.push(self.execute(cmd));
                }
                self.in_flight.clear();
                self.results.extend(results.iter().cloned());
                self.emit_ui(UiEvent::CommandResults(CommandResults {
                    results: results.clone(),
                }));
                self.send(ev::COMMAND_RESULTS, &CommandResults { results })?;
            }
            BrainEvent::ConfirmRequest(r) => {
                if self.cfg.confirm == ConfirmPolicy::Ask && !self.stopped && self.ui_sink.is_some() {
                    // Deny any lingering prior confirm so none stays orphaned.
                    self.deny_pending_confirm("superseded")?;
                    self.log.push(format!("confirm ask: {}", r.summary));
                    let wait = Duration::from_secs_f64((r.countdown_s + 1.0).max(0.1));
                    self.pending_confirm = Some(PendingConfirm {
                        confirm_id: r.confirm_id.clone(),
                        deadline: Instant::now() + wait,
                    });
                    self.emit_ui(UiEvent::Confirm {
                        id: r.confirm_id.clone(),
                        cmd_id: r.cmd_id.clone(),
                        summary: r.summary.clone(),
                        countdown_s: r.countdown_s,
                    });
                } else {
                    let approved = self.cfg.confirm == ConfirmPolicy::Approve && !self.stopped;
                    self.log.push(format!("confirm {:?}: {}", approved, r.summary));
                    self.send(
                        ev::CONFIRM_REPLY,
                        &ConfirmReply {
                            confirm_id: r.confirm_id.clone(),
                            approved,
                        },
                    )?;
                }
            }
            BrainEvent::AxQuery(q) => {
                // Only the bound target's elements; without one, nothing (no other app is read).
                let (elements, frame) = match (self.binding(), self.frames.back().map(|(_, m)| *m)) {
                    (Some(target), Some(m)) => {
                        let tree = self.b.ax.tree(target, m.region, m.frame)?;
                        (privacy::element_table(&tree, target, m.frame).0, Some(m.frame))
                    }
                    _ => (Vec::new(), None),
                };
                let app = match &self.cfg.scope {
                    CaptureScope::Private { name, .. } => Some(name.clone()),
                    CaptureScope::FullScreen { .. } => None,
                };
                self.send(
                    ev::AX_RESULT,
                    &AxResult {
                        query_id: q.query_id.clone(),
                        app,
                        elements,
                        windows: None,
                        frame,
                    },
                )?;
            }
            BrainEvent::TaskUpdated(t) => self.emit_ui(UiEvent::TaskUpdated(t.clone())),
            BrainEvent::SafetyStarted(s) => self.emit_ui(UiEvent::SafetyStarted(s.clone())),
            BrainEvent::SafetyFinished(s) => self.emit_ui(UiEvent::SafetyFinished(s.clone())),
            BrainEvent::InkDraw(i) => self.emit_ui(UiEvent::Ink(i.clone())),
            BrainEvent::ClockReport(r) => self.emit_ui(UiEvent::ClockReport(r.clone())),
            BrainEvent::LiveState(l) => self.emit_ui(UiEvent::LiveState(l.clone())),
            BrainEvent::LiveTranscript(t) => self.emit_ui(UiEvent::LiveTranscript(t.clone())),
            BrainEvent::LiveActivity(a) => self.emit_ui(UiEvent::LiveActivity(a.clone())),
            BrainEvent::Other(_) => {}
        }
        Ok(())
    }

    fn execute(&mut self, c: &WireCommand) -> CommandResult {
        let outcome = self.run(c);
        let at = self.now();
        match outcome {
            Ok(observed) => CommandResult {
                cmd_id: c.cmd_id.clone(),
                ok: true,
                at,
                error: None,
                observed: Some(observed),
            },
            Err(error) => CommandResult {
                cmd_id: c.cmd_id.clone(),
                ok: false,
                at,
                error: Some(error),
                observed: None,
            },
        }
    }

    fn is_draw_verb(line_str: &str) -> bool {
        let word = line_str
            .trim_start()
            .split(|c: char| c.is_whitespace() || c == ',')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        matches!(
            word.as_str(),
            "box"
                | "rect"
                | "rectangle"
                | "highlight"
                | "circle"
                | "ellipse"
                | "oval"
                | "line"
                | "arrow"
                | "stroke"
                | "polyline"
                | "step"
                | "badge"
                | "label"
                | "card"
                | "callout"
                | "text"
                | "pen"
                | "marker"
                | "highlighter"
                | "erase"
                | "eraser"
                | "clear"
                | "answer"
        )
    }

    fn run(&mut self, c: &WireCommand) -> Result<Value, String> {
        if self.stopped {
            return Err("bad_command: stopped by the user".into());
        }
        if self.cfg.extra_capabilities.iter().any(|x| x == "draw") && Self::is_draw_verb(&c.line) {
            let seq = c.frame_seq.or(c.seq);
            let mapping = seq.and_then(|s| self.frames.iter().find(|(id, _)| *id == s).map(|(_, m)| *m));
            let element = c.element.as_ref().and_then(|er| {
                self.tables
                    .iter()
                    .find(|(t, _)| *t == er.table)
                    .and_then(|(_, els)| els.iter().find(|e| e.n == Some(er.n)).cloned())
            });
            if let Some(handler) = self.draw_handler.as_mut() {
                handler(c, mapping, element)?;
            } else {
                self.emit_ui(UiEvent::Draw {
                    cmd_id: c.cmd_id.clone(),
                    line: c.line.clone(),
                    mapping,
                    element: element.map(Box::new),
                });
            }
            return Ok(json!({ "via": "overlay" }));
        }
        let line = lines::parse(&c.line).map_err(|e| format!("bad_command: {e}"))?;
        if !line.posts_input() {
            return Ok(json!({ "via": "noop" }));
        }
        if self.pending_confirm.is_some() {
            return Err("bad_command: confirmation pending".into());
        }
        let target = self.binding();
        safety::check_mode(self.cfg.mode, c.mode, self.cfg.drive_consent, target.is_some())?;
        if line.is_element() {
            return self.run_element(c, &line);
        }
        if matches!(&line, Line::Release { key } if key == "all") {
            if self.cfg.mode == Mode::DryRun {
                return Ok(json!({ "via": "dry-run", "planned": ["release all"] }));
            }
            // The brain's own `release all` ends a drag where the pointer is.
            let released = self.release(false);
            return Ok(json!({ "via": "hid-events", "released": released }));
        }
        if let Line::Open { target } = &line {
            return self.open(target);
        }
        let seq = c.frame_seq.or(c.seq).ok_or("no_frame_mapping")?;
        let mapping = self
            .frames
            .iter()
            .find(|(s, _)| *s == seq)
            .map(|(_, m)| *m)
            .ok_or("no_frame_mapping")?;
        let events = plan::plan(&line, &mapping)?;
        if let Some((fx, fy)) = events.iter().find_map(|ev| match ev {
            plan::PlannedEvent::MouseMove { x, y } => Some((*x, *y)),
            _ => None,
        }) {
            self.emit_ui(UiEvent::FlyTarget { x: fx, y: fy });
        }
        if self.cfg.mode == Mode::DryRun {
            let planned: Vec<String> = events.iter().map(ToString::to_string).collect();
            return Ok(json!({ "via": "dry-run", "planned": planned }));
        }
        match self.b.input.post(&events, self.cfg.mode, target) {
            Ok(via) => Ok(json!({ "via": via })),
            Err(e) => {
                // Part of the events may have gone out: let go of anything
                // the agent still holds before reporting the failure.
                let released = self.release_input();
                if !released.is_empty() {
                    self.log.push(format!("released after a failed post: {released:?}"));
                }
                Err(e)
            }
        }
    }

    /// Let go of every key and button the agent holds (drive mode), as a stop
    /// does: a held mouse button goes back to where it went down first.
    /// Returns the names released; a failure is logged, never fatal.
    pub fn release_input(&mut self) -> Vec<String> {
        self.release(true)
    }

    fn release(&mut self, back: bool) -> Vec<String> {
        if self.cfg.mode.posts_nothing() {
            return Vec::new();
        }
        let res = if back {
            self.b.input.let_go()
        } else {
            self.b.input.release_all()
        };
        match res {
            Ok(names) => names,
            Err(e) => {
                self.log.push(format!("release failed: {e}"));
                Vec::new()
            }
        }
    }

    /// The OS user-input monitor, polled between brain messages and before
    /// every command.
    pub fn set_user_monitor(&mut self, monitor: UserMonitor) {
        self.monitor = Some(monitor);
    }

    /// Feed everything the user did since the last poll to the session.
    /// Returns the strongest decision (KillAll over Interrupt over Ignore).
    pub fn poll_user(&mut self) -> Result<Decision, String> {
        let events = match self.monitor.as_mut() {
            Some(m) => m(),
            None => return Ok(Decision::Ignore),
        };
        let mut strongest = Decision::Ignore;
        for e in events {
            match self.on_user_event(e)? {
                Decision::KillAll => strongest = Decision::KillAll,
                Decision::Interrupt if strongest == Decision::Ignore => strongest = Decision::Interrupt,
                _ => {}
            }
        }
        Ok(strongest)
    }

    /// `open "name"`: launches an application or user folder safely via the backend.
    fn open(&mut self, name: &str) -> Result<Value, String> {
        let app = |s: &str| s.trim().to_lowercase().trim_end_matches(".exe").to_string();
        if let CaptureScope::Private { name: target, .. } = &self.cfg.scope
            && app(name) != app(target)
        {
            return Err("off_target_app".into());
        }
        if self.cfg.mode == Mode::DryRun {
            return Ok(json!({ "via": "dry-run", "planned": ["open"] }));
        }
        if self.cfg.mode == Mode::Guide {
            return Err("bad_command: nothing is posted in this mode".into());
        }
        let via = self.b.input.open_target(name)?;
        Ok(json!({ "via": via, "target": name }))
    }

    fn run_element(&mut self, c: &WireCommand, line: &Line) -> Result<Value, String> {
        let target = self.binding().ok_or("no_target_app")?;
        let r = c.element.as_ref().ok_or("bad_command: element line without a table")?;
        let n = match line {
            Line::PressElement { n } | Line::TypeElement { n, .. } | Line::FocusElement { n } => *n,
            _ => unreachable!(),
        };
        if n != r.n {
            return Err("bad_command: element id differs from the table reference".into());
        }
        let (_, table) = self.tables.iter().find(|(t, _)| *t == r.table).ok_or("stale_target")?;
        let el = table.iter().find(|e| e.n == Some(n)).cloned().ok_or("stale_target")?;
        // Re-read: the element must still be there with the same role, name and frame.
        let m = self.frames.back().map(|(_, m)| *m).ok_or("no_frame_mapping")?;
        let tree = self.b.ax.tree(target, m.region, m.frame)?;
        let (now, _) = privacy::element_table(&tree, target, m.frame);
        let same = |e: &AxElement| {
            e.role == el.role
                && (
                    e.title.as_ref(),
                    e.label.as_ref(),
                    e.placeholder.as_ref(),
                    e.id.as_ref(),
                ) == (
                    el.title.as_ref(),
                    el.label.as_ref(),
                    el.placeholder.as_ref(),
                    el.id.as_ref(),
                )
                && (e.x - el.x).abs() <= 1
                && (e.y - el.y).abs() <= 1
                && (e.w - el.w).abs() <= 1
                && (e.h - el.h).abs() <= 1
        };
        let current = now.into_iter().find(same).ok_or("stale_target")?;
        let action = match line {
            Line::PressElement { .. } => AxAction::Press,
            Line::FocusElement { .. } => AxAction::Focus,
            Line::TypeElement { text, .. } => AxAction::Insert(text.clone()),
            _ => unreachable!(),
        };
        if current.enabled == Some(false) && action != AxAction::Focus {
            return Err("element_disabled".into());
        }
        let read_back = json!({ "role": current.role, "title": current.title, "label": current.label });
        if self.cfg.mode == Mode::DryRun {
            let verb = match action {
                AxAction::Press => "press",
                AxAction::Focus => "focus",
                AxAction::Insert(_) => "insert",
            };
            return Ok(json!({ "via": "dry-run", "planned": [format!("ax {verb} #{n}")], "element": read_back }));
        }
        let via = self.b.ax.act(target, &current, &action)?;
        Ok(json!({ "via": via, "element": read_back }))
    }

    /// Feed one user input event from the OS monitor. Esc twice stops the
    /// session for good; other user input NACKs what is in flight.
    ///
    /// Takeover follows the macOS client: it applies while commands are in
    /// flight or the agent holds a key or button, and not in background or
    /// guide mode (the user keeps working elsewhere there). Esc twice applies
    /// in every mode. Both let go of whatever the agent holds.
    pub fn on_user_event(&mut self, e: UserEvent) -> Result<Decision, String> {
        let interrupts = !matches!(self.cfg.mode, Mode::Background | Mode::Guide);
        let busy = interrupts && (!self.in_flight.is_empty() || !self.b.input.held().is_empty());
        let d = self.arbiter.observe(e, busy);
        let scope = match d {
            Decision::Ignore => return Ok(d),
            Decision::Interrupt => NackScope::UserInput,
            Decision::KillAll => {
                self.stopped = true;
                self.deny_pending_confirm("escape")?;
                NackScope::Escape
            }
        };
        let released = self.release_input();
        let nack = InputNack {
            scope,
            cmd_ids: self.in_flight.clone(),
            released: released.clone(),
        };
        self.send(ev::INPUT_NACK, &nack)?;
        self.emit_ui(UiEvent::Nack { scope, released });
        Ok(d)
    }

    /// `client.state` with the pointer and held keys. `frontmost` is the
    /// frontmost app instance; only the target's name is ever sent.
    pub fn send_state(
        &mut self,
        held: Vec<String>,
        pointer: Point,
        frontmost: Option<TargetBinding>,
    ) -> Result<(), String> {
        self.send_state_with_focus(held, pointer, frontmost, None)
    }

    pub fn send_state_with_focus(
        &mut self,
        held: Vec<String>,
        pointer: Point,
        frontmost: Option<TargetBinding>,
        ax_focus: Option<AxFocus>,
    ) -> Result<(), String> {
        let state = ClientState {
            held,
            frontmost_app: privacy::frontmost_for_wire(frontmost, &self.cfg.scope),
            pointer,
            drive_consent: (self.cfg.mode == Mode::Drive).then_some(self.cfg.drive_consent),
            ax_focus,
        };
        self.send(ev::CLIENT_STATE, &state)
    }
}

/// Exit, an error or a panic: never leave a key or button down.
impl<T: Transport> Drop for Client<T> {
    fn drop(&mut self) {
        let _ = self.deny_pending_confirm("drop");
        let _ = self.release_input();
    }
}
