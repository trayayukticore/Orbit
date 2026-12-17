//! Companion ("the Drop") state machine and 60 Hz animation model (`BuddyModel.swift` port).

use serde::{Deserialize, Serialize};

use crate::flight::{Flight, Point, TrailSample};
use crate::theme::buddy::{self, Speed};
use crate::theme::motion;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BuddyState {
    #[default]
    Idle,
    Listening,
    Thinking,
    Working,
    Waiting,
    Paused,
    Error,
    Done,
}

impl BuddyState {
    pub fn from_label(label: &str) -> Self {
        match label {
            "Listening" => Self::Listening,
            "Thinking" => Self::Thinking,
            "Working" => Self::Working,
            "Paused" => Self::Paused,
            "Waiting for you" => Self::Waiting,
            _ => Self::Idle,
        }
    }

    pub const fn word(self) -> &'static str {
        match self {
            Self::Idle => "",
            Self::Listening => "Listening",
            Self::Thinking => "Thinking",
            Self::Working => "Working",
            Self::Waiting => "Waiting for you",
            Self::Paused => "Paused",
            Self::Error => "Error",
            Self::Done => "Done",
        }
    }

    pub const fn uses_canopy(self) -> bool {
        !matches!(self, Self::Waiting | Self::Paused | Self::Error)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Pose {
    pub tip: Point,
    pub tilt_deg: f64,
    pub scale: f64,
    pub breath: f64,
    pub trail: Vec<TrailSample>,
    pub shake: f64,
    pub time_s: f64,
}

impl Default for Pose {
    fn default() -> Self {
        Self {
            tip: Point::ZERO,
            tilt_deg: 0.0,
            scale: 1.0,
            breath: 0.0,
            trail: Vec::new(),
            shake: 0.0,
            time_s: 0.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BubbleStyle {
    Transcript,
    Say,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Bubble {
    pub text: String,
    pub style: BubbleStyle,
    pub start_s: f64,
}

impl Bubble {
    pub fn visible_chars(&self, time_s: f64) -> usize {
        let total = self.text.chars().count();
        if self.style != BubbleStyle::Say {
            return total;
        }
        let per = (0.022f64).min(0.9 / (total.max(1) as f64));
        let dt = (time_s - self.start_s).max(0.0);
        ((dt / per).floor() as usize).min(total)
    }

    pub fn opacity(&self, time_s: f64) -> f64 {
        if self.style != BubbleStyle::Say {
            return 1.0;
        }
        let n = self.text.chars().count() as f64;
        let typed = (0.022 * n).min(0.9);
        let words = self.text.split_whitespace().count() as f64;
        let fade_start = self.start_s + typed + 3.0 + 0.04 * words;
        if time_s < fade_start {
            1.0
        } else {
            (1.0 - (time_s - fade_start) / motion::DURATION_SLOW).max(0.0)
        }
    }

    pub fn expired(&self, time_s: f64) -> bool {
        if self.style != BubbleStyle::Say {
            return false;
        }
        let n = self.text.chars().count() as f64;
        let typed = (0.022 * n).min(0.9);
        let words = self.text.split_whitespace().count() as f64;
        time_s > self.start_s + typed + 3.0 + 0.04 * words + motion::DURATION_SLOW
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Confirm {
    pub id: String,
    pub summary: String,
    pub total_s: f64,
    pub start_s: f64,
    pub paused_for_s: f64,
    pub hover_start_s: Option<f64>,
}

impl Confirm {
    pub fn remaining(&self, time_s: f64) -> f64 {
        let paused = self.paused_for_s + self.hover_start_s.map_or(0.0, |h| (time_s - h).max(0.0));
        (self.total_s - (time_s - self.start_s - paused)).max(0.0)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub const ZERO: Self = Self {
        x: 0.0,
        y: 0.0,
        w: 0.0,
        h: 0.0,
    };

    pub const fn new(x: f64, y: f64, w: f64, h: f64) -> Self {
        Self { x, y, w, h }
    }

    pub fn inset_by(&self, dx: f64, dy: f64) -> Self {
        Self {
            x: self.x + dx,
            y: self.y + dy,
            w: (self.w - 2.0 * dx).max(0.0),
            h: (self.h - 2.0 * dy).max(0.0),
        }
    }

    pub fn offset_by(&self, dx: f64, dy: f64) -> Self {
        Self {
            x: self.x + dx,
            y: self.y + dy,
            w: self.w,
            h: self.h,
        }
    }

    pub fn contains(&self, p: Point) -> bool {
        p.x >= self.x && p.x <= self.x + self.w && p.y >= self.y && p.y <= self.y + self.h
    }

    pub fn mid_x(&self) -> f64 {
        self.x + self.w * 0.5
    }

    pub fn mid_y(&self) -> f64 {
        self.y + self.h * 0.5
    }

    pub fn max_x(&self) -> f64 {
        self.x + self.w
    }

    pub fn max_y(&self) -> f64 {
        self.y + self.h
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct LegacyInk {
    pub shape: String,
    pub rect: Rect,
    pub until_s: f64,
    pub text: Option<String>,
    pub end: Option<Point>,
    pub fade_s: f64,
}

impl LegacyInk {
    pub fn opacity(&self, t: f64) -> f64 {
        if self.fade_s <= 0.0 {
            if t < self.until_s { 1.0 } else { 0.0 }
        } else {
            ((self.until_s - t) / self.fade_s).clamp(0.0, 1.0)
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TracePath {
    pub points: Vec<Point>,
    pub start_s: f64,
    pub duration_s: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum BuddyOutput {
    ConfirmResolved { id: String, approved: bool },
    Announce { text: String, high: bool },
    Landed,
}

pub fn polyline_length(pts: &[Point]) -> f64 {
    pts.windows(2).map(|w| (w[1].x - w[0].x).hypot(w[1].y - w[0].y)).sum()
}

pub fn polyline_point(pts: &[Point], fraction: f64) -> Option<Point> {
    let first = pts.first().copied()?;
    let total = polyline_length(pts);
    if total <= 0.0 {
        return Some(first);
    }
    let mut left = fraction.clamp(0.0, 1.0) * total;
    for w in pts.windows(2) {
        let d = (w[1].x - w[0].x).hypot(w[1].y - w[0].y);
        if left <= d {
            let k = if d == 0.0 { 0.0 } else { left / d };
            return Some(Point::new(
                w[0].x + (w[1].x - w[0].x) * k,
                w[0].y + (w[1].y - w[0].y) * k,
            ));
        }
        left -= d;
    }
    pts.last().copied()
}

pub struct BuddyModel {
    pub state: BuddyState,
    pub label_text: String,
    pub pose: Pose,
    pub bubble: Option<Bubble>,
    pub confirm: Option<Confirm>,
    pub mic_level: f64,
    pub ink: Vec<LegacyInk>,
    pub visible: bool,
    pub robot_mode: bool,
    pub follow_pointer: bool,
    pub reduce_motion: bool,
    pub speed: Speed,
    pub burst_start_s: Option<f64>,
    pub ripple: Option<(Point, f64)>,
    pub hold_until_s: Option<f64>,
    pub flight: Option<Flight>,
    pub trace_path: Option<TracePath>,
    velocity: Point,
    last_advance_s: Option<f64>,
    last_state_change_s: f64,
    error_start_s: Option<f64>,
    state_reset_s: Option<f64>,
    raw_level: f64,
    landing_at_s: Vec<f64>,
    last_announce_s: f64,
}

impl Default for BuddyModel {
    fn default() -> Self {
        Self::new(Point::ZERO)
    }
}

impl BuddyModel {
    pub const GUIDE_INK_SECONDS: f64 = 6.0;

    pub fn new(initial_pointer: Point) -> Self {
        let pose = Pose {
            tip: Point::new(
                initial_pointer.x + buddy::REST_OFFSET_W,
                initial_pointer.y + buddy::REST_OFFSET_H,
            ),
            ..Pose::default()
        };
        Self {
            state: BuddyState::Idle,
            label_text: String::new(),
            pose,
            bubble: None,
            confirm: None,
            mic_level: 0.0,
            ink: Vec::new(),
            visible: true,
            robot_mode: true,
            follow_pointer: true,
            reduce_motion: false,
            speed: Speed::Normal,
            burst_start_s: None,
            ripple: None,
            hold_until_s: None,
            flight: None,
            trace_path: None,
            velocity: Point::ZERO,
            last_advance_s: None,
            last_state_change_s: 0.0,
            error_start_s: None,
            state_reset_s: None,
            raw_level: 0.0,
            landing_at_s: Vec::new(),
            last_announce_s: -10.0,
        }
    }

    pub fn set_label(&mut self, label: &str, detail: Option<&str>, now_s: f64) -> Vec<BuddyOutput> {
        let s = BuddyState::from_label(label);
        let text = if s == BuddyState::Working {
            detail.unwrap_or(label).chars().take(28).collect()
        } else if s == BuddyState::Idle {
            String::new()
        } else {
            label.to_string()
        };
        self.set_state(s, Some(text), now_s)
    }

    pub fn set_state(&mut self, s: BuddyState, text: Option<String>, now_s: f64) -> Vec<BuddyOutput> {
        let mut out = Vec::new();
        let changed = s != self.state;
        self.state = s;
        self.label_text = text.unwrap_or_else(|| s.word().to_string());
        if changed {
            self.last_state_change_s = now_s;
            let words = if self.label_text.is_empty() {
                "idle"
            } else {
                &self.label_text
            };
            if now_s - self.last_announce_s > 1.5 {
                self.last_announce_s = now_s;
                out.push(BuddyOutput::Announce {
                    text: format!("Orbit is {words}"),
                    high: false,
                });
            }
        }
        self.error_start_s = (s == BuddyState::Error).then_some(now_s);
        if s == BuddyState::Done {
            self.burst_start_s = Some(now_s);
        }
        self.state_reset_s = matches!(s, BuddyState::Error | BuddyState::Done).then_some(now_s + 4.0);
        if s != BuddyState::Waiting
            && let Some(c) = self.confirm.take()
        {
            out.push(BuddyOutput::ConfirmResolved {
                id: c.id,
                approved: false,
            });
        }
        out
    }

    pub fn show_error(&mut self, text: &str, now_s: f64) -> Vec<BuddyOutput> {
        let clipped: String = text.chars().take(40).collect();
        self.set_state(BuddyState::Error, Some(clipped), now_s)
    }

    pub fn say(&mut self, text: &str, now_s: f64) {
        self.bubble = Some(Bubble {
            text: text.to_string(),
            style: BubbleStyle::Say,
            start_s: now_s,
        });
    }

    pub fn transcript(&mut self, text: &str, now_s: f64) {
        self.bubble = Some(Bubble {
            text: text.to_string(),
            style: BubbleStyle::Transcript,
            start_s: now_s,
        });
    }

    pub fn request_confirm(&mut self, id: &str, summary: &str, countdown_s: f64, now_s: f64) -> Vec<BuddyOutput> {
        let total_s = countdown_s.max(1.0);
        self.confirm = Some(Confirm {
            id: id.to_string(),
            summary: summary.to_string(),
            total_s,
            start_s: now_s,
            paused_for_s: 0.0,
            hover_start_s: None,
        });
        let mut out = self.set_state(BuddyState::Waiting, Some("Waiting for you".into()), now_s);
        self.last_announce_s = now_s;
        out.push(BuddyOutput::Announce {
            text: format!(
                "Orbit wants to {} in {} seconds",
                summary.to_lowercase(),
                total_s as i64
            ),
            high: true,
        });
        out
    }

    pub fn answer_confirm(&mut self, approved: bool, now_s: f64) -> Vec<BuddyOutput> {
        let Some(c) = self.confirm.take() else {
            return Vec::new();
        };
        let mut out = vec![BuddyOutput::ConfirmResolved { id: c.id, approved }];
        out.extend(self.set_state(
            if approved {
                BuddyState::Working
            } else {
                BuddyState::Idle
            },
            None,
            now_s,
        ));
        out
    }

    pub fn hover_confirm(&mut self, inside: bool, now_s: f64) {
        let Some(c) = &mut self.confirm else { return };
        if inside && c.hover_start_s.is_none() {
            c.hover_start_s = Some(now_s);
        } else if !inside && let Some(h) = c.hover_start_s.take() {
            c.paused_for_s += (now_s - h).max(0.0);
        }
    }

    pub fn set_mic_level(&mut self, level: f64) {
        self.raw_level = level.clamp(0.0, 1.0);
    }

    pub fn draw_legacy(&mut self, item: LegacyInk) {
        self.ink.push(item);
        if self.ink.len() > 24 {
            let excess = self.ink.len() - 24;
            self.ink.drain(..excess);
        }
    }

    pub fn clear_ink(&mut self) {
        self.ink.clear();
        self.hold_until_s = None;
        self.trace_path = None;
    }

    pub fn fly(&mut self, target: Point, now_s: f64, with_landing: bool) {
        self.hold_until_s = None;
        if self.reduce_motion {
            self.pose.tip = target;
            self.flight = None;
            if with_landing {
                self.landing_at_s.push(now_s + 0.15);
            }
            return;
        }
        let f = Flight::plan(self.pose.tip, target, now_s, self.speed);
        if with_landing {
            self.landing_at_s.push(f.start_time + f.duration + 0.05);
        }
        self.flight = Some(f);
    }

    pub fn point(&mut self, target: Point, hold_s: f64, now_s: f64) {
        self.fly(target, now_s, false);
        let dur = self.flight.as_ref().map_or(0.0, |f| f.duration);
        self.hold_until_s = Some(now_s + hold_s + dur);
    }

    pub fn trace(&mut self, points: Vec<Point>, duration_s: f64, now_s: f64) -> f64 {
        let Some(&first) = points.first() else { return 0.0 };
        if self.reduce_motion {
            return 0.0;
        }
        self.fly(first, now_s, false);
        let begin = self.flight.as_ref().map_or(now_s, |f| f.start_time + f.duration) + 0.05;
        self.trace_path = Some(TracePath {
            points,
            start_s: begin,
            duration_s,
        });
        self.hold_until_s = Some(begin + duration_s + 1.5);
        begin - now_s
    }

    /// 60 Hz frame step (`BuddyModel.advance`).
    pub fn advance(&mut self, pointer: Point, t: f64) -> Vec<BuddyOutput> {
        let mut out = Vec::new();
        let dt = match self.last_advance_s {
            None => 1.0 / 60.0,
            Some(prev) => (t - prev).clamp(0.0, 0.05),
        };
        self.last_advance_s = Some(t);
        let mut p = self.pose.clone();
        p.time_s = t;

        // Mic level: 40 ms attack, 180 ms release.
        let tau = if self.raw_level > self.mic_level { 0.04 } else { 0.18 };
        let lv = self.mic_level + (self.raw_level - self.mic_level) * (1.0 - (-dt / tau).exp());
        if (lv - self.mic_level).abs() > 0.002 {
            self.mic_level = lv;
        }

        let flight_done = self.flight.as_ref().is_none_or(|f| f.finished(t));
        if let Some(tr) = self.trace_path.clone()
            && t >= tr.start_s
            && flight_done
        {
            self.flight = None;
            let done = t >= tr.start_s + tr.duration_s;
            if done {
                if let Some(&last) = tr.points.last() {
                    p.tip = last;
                }
                self.trace_path = None;
            } else if let Some(pt) = polyline_point(&tr.points, (t - tr.start_s) / tr.duration_s.max(0.01)) {
                p.tip = pt;
            }
            p.trail.clear();
            p.tilt_deg = 0.0;
            p.scale = 1.0;
        } else if let Some(f) = self.flight.clone() {
            let pz = f.pose(t);
            p.tip = pz.point;
            p.tilt_deg = pz.tilt_deg;
            p.scale = pz.scale;
            p.trail = f.trail(t);
            if f.finished(t) {
                self.flight = None;
                p.trail.clear();
                p.tilt_deg = 0.0;
                p.scale = 1.0;
                self.ripple = Some((f.end, t));
            }
        } else if self.follow_pointer
            && self.state != BuddyState::Working
            && self.state != BuddyState::Waiting
            && !self.hold_until_s.is_some_and(|h| t < h)
        {
            let target = Point::new(pointer.x + buddy::REST_OFFSET_W, pointer.y + buddy::REST_OFFSET_H);
            let k: f64 = 120.0;
            let damp = 2.0 * k.sqrt() * 0.72;
            let ax = k * (target.x - p.tip.x) - damp * self.velocity.x;
            let ay = k * (target.y - p.tip.y) - damp * self.velocity.y;
            self.velocity.x += ax * dt;
            self.velocity.y += ay * dt;
            p.tip.x += self.velocity.x * dt;
            p.tip.y += self.velocity.y * dt;
            p.trail.clear();
        }

        if !self.landing_at_s.is_empty() {
            let before = self.landing_at_s.len();
            self.landing_at_s.retain(|&due| due > t);
            for _ in 0..(before - self.landing_at_s.len()) {
                out.push(BuddyOutput::Landed);
            }
        }

        if !self.reduce_motion && self.flight.is_none() && t - self.last_state_change_s > 2.0 {
            p.breath = (1.0
                - (2.0 * std::f64::consts::PI * (t - self.last_state_change_s - 2.0) / buddy::BREATH_PERIOD).cos())
                / 2.0;
        } else {
            p.breath = 0.0;
        }

        if let Some(e) = self.error_start_s
            && t - e < 0.4
            && !self.reduce_motion
        {
            let k = (t - e) / 0.4;
            p.shake = 6.0 * (2.0 * std::f64::consts::PI * 3.0 * k).sin() * (1.0 - k);
        } else {
            p.shake = 0.0;
        }

        if let Some(r) = self.state_reset_s
            && t > r
        {
            self.state_reset_s = None;
            out.extend(self.set_state(BuddyState::Idle, Some(String::new()), t));
        }
        if self.bubble.as_ref().is_some_and(|b| b.expired(t)) {
            self.bubble = None;
        }
        if self.confirm.as_ref().is_some_and(|c| c.remaining(t) <= 0.0) {
            out.extend(self.answer_confirm(false, t));
        }
        self.ink.retain(|i| i.until_s >= t);
        if self.hold_until_s.is_some_and(|h| t >= h) {
            self.hold_until_s = None;
            self.velocity = Point::ZERO;
        }
        if self.ripple.is_some_and(|(_, rt)| t - rt > 0.6) {
            self.ripple = None;
        }
        if self.burst_start_s.is_some_and(|bt| t - bt > 0.7) {
            self.burst_start_s = None;
        }
        self.pose = p;
        out
    }

    pub fn is_animating(&self, pointer: Point) -> bool {
        self.flight.is_some()
            || self.trace_path.is_some()
            || self.ripple.is_some()
            || self.burst_start_s.is_some()
            || self.confirm.is_some()
            || self.bubble.is_some()
            || !self.ink.is_empty()
            || self.state != BuddyState::Idle
            || self.velocity.x.abs() > 0.05
            || self.velocity.y.abs() > 0.05
            || (self.follow_pointer
                && ((self.pose.tip.x - (pointer.x + buddy::REST_OFFSET_W)).abs() > 0.5
                    || (self.pose.tip.y - (pointer.y + buddy::REST_OFFSET_H)).abs() > 0.5))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn confirm_hover_pauses_countdown_and_timeout_denies() {
        let mut b = BuddyModel::default();
        b.request_confirm("k1", "Send email", 3.0, 10.0);
        assert_eq!(b.state, BuddyState::Waiting);
        b.hover_confirm(true, 11.0);
        assert!((b.confirm.as_ref().unwrap().remaining(15.0) - 2.0).abs() < 1e-9);
        b.hover_confirm(false, 15.0);
        let out = b.advance(Point::ZERO, 17.1);
        assert!(out.contains(&BuddyOutput::ConfirmResolved {
            id: "k1".into(),
            approved: false
        }));
        assert_eq!(b.state, BuddyState::Idle);
    }

    #[test]
    fn leaving_waiting_denies_pending_confirm() {
        let mut b = BuddyModel::default();
        b.request_confirm("k2", "Delete file", 5.0, 0.0);
        let out = b.set_state(BuddyState::Paused, None, 1.0);
        assert!(out.contains(&BuddyOutput::ConfirmResolved {
            id: "k2".into(),
            approved: false
        }));
    }

    #[test]
    fn spring_settles_near_pointer_plus_rest_offset() {
        let mut b = BuddyModel::new(Point::ZERO);
        for i in 1..=90 {
            b.advance(Point::new(200.0, 100.0), i as f64 / 60.0);
        }
        assert!((b.pose.tip.x - 224.0).abs() < 1.0);
        assert!((b.pose.tip.y - 120.0).abs() < 1.0);
    }

    #[test]
    fn pen_trace_moves_companion_along_polyline() {
        let mut b = BuddyModel::new(Point::ZERO);
        let pts = vec![Point::new(100.0, 100.0), Point::new(300.0, 100.0)];
        let delay = b.trace(pts, 1.0, 0.0);
        assert!(delay > 0.5);
        b.advance(Point::ZERO, delay + 0.5);
        assert!((b.pose.tip.x - 200.0).abs() < 2.0);
        b.advance(Point::ZERO, delay + 1.2);
        assert!((b.pose.tip.x - 300.0).abs() < 2.0);
    }
}
