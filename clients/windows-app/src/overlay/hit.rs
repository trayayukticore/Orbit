//! Pure OS-neutral overlay layout, hit-testing, idle pacing, and accessibility throttling.

use freefall_ui_core::buddy::{BuddyModel, BuddyState};
use freefall_ui_core::flight::Point;
use freefall_ui_core::theme::buddy as tb;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PointF {
    pub x: f32,
    pub y: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RectF {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl RectF {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }

    pub fn inset(&self, dx: f32, dy: f32) -> Self {
        Self {
            x: self.x + dx,
            y: self.y + dy,
            w: (self.w - 2.0 * dx).max(0.0),
            h: (self.h - 2.0 * dy).max(0.0),
        }
    }

    pub fn offset(&self, dx: f32, dy: f32) -> Self {
        Self {
            x: self.x + dx,
            y: self.y + dy,
            w: self.w,
            h: self.h,
        }
    }
}

/// Physical-pixel monitor rectangle paired with its current DPI (`96.0` = 100%).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MonitorRect {
    pub id: u32,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub dpi: f32,
}

impl MonitorRect {
    pub fn scale(&self) -> f32 {
        (self.dpi / 96.0).max(0.5)
    }

    pub fn contains_expanded(&self, gx: f64, gy: f64, margin_px: f64) -> bool {
        let min_x = self.x as f64 - margin_px;
        let min_y = self.y as f64 - margin_px;
        let max_x = (self.x + self.width) as f64 + margin_px;
        let max_y = (self.y + self.height) as f64 + margin_px;
        gx >= min_x && gx <= max_x && gy >= min_y && gy <= max_y
    }

    pub fn to_local(&self, gx: f64, gy: f64) -> PointF {
        PointF {
            x: (gx - self.x as f64) as f32,
            y: (gy - self.y as f64) as f32,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum PillLayout {
    None,
    Label {
        rect: RectF,
        stop_rect: RectF,
        state: BuddyState,
        text: String,
    },
    Confirm {
        rect: RectF,
        cancel_rect: RectF,
        now_rect: RectF,
        summary: String,
        remaining_s: f64,
        total_s: f64,
        hovering: bool,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct BubbleLayout {
    pub rect: RectF,
    pub tail_on_left: bool,
    pub shown_text: String,
    pub is_transcript: bool,
    pub opacity: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MonitorOverlayLayout {
    pub monitor: MonitorRect,
    pub buddy_on_screen: bool,
    pub buddy_box: RectF,
    pub buddy_center: PointF,
    pub bubble: Option<BubbleLayout>,
    pub pill: PillLayout,
    pub interactive_local: Vec<RectF>,
    pub interactive_global: Vec<RectF>,
}

const BUBBLE_BOX_WIDTH: f32 = 248.0;
const PILL_MAX_WIDTH: f32 = 600.0;

pub fn layout_for_monitor(
    model: &BuddyModel,
    monitor: MonitorRect,
    drawing_interactive_global: &[RectF],
) -> MonitorOverlayLayout {
    let s = monitor.scale();
    let pose = &model.pose;
    let time = pose.time_s;
    let tip_local = monitor.to_local(pose.tip.x, pose.tip.y);
    let margin = 60.0 * s as f64;
    let buddy_on_screen = model.visible && monitor.contains_expanded(pose.tip.x, pose.tip.y, margin);

    let tip_off_x = tb::TIP_X as f32 * s;
    let tip_off_y = tb::TIP_Y as f32 * s;
    let body_size = tb::SIZE as f32 * s;
    let tip_to_center_x = tb::TIP_TO_CENTER_W as f32 * s;
    let tip_to_center_y = tb::TIP_TO_CENTER_H as f32 * s;

    let buddy_box = RectF::new(
        tip_local.x - tip_off_x + pose.shake as f32 * s,
        tip_local.y - tip_off_y - 1.5 * pose.breath as f32 * s,
        body_size,
        body_size,
    );
    let buddy_center = PointF {
        x: tip_local.x + tip_to_center_x + pose.shake as f32 * s,
        y: tip_local.y + tip_to_center_y,
    };

    let mut interactive_local = Vec::new();
    let mut interactive_global = Vec::new();

    for r in drawing_interactive_global {
        let local = r.offset(-monitor.x as f32, -monitor.y as f32);
        if local.x + local.w >= 0.0
            && local.y + local.h >= 0.0
            && local.x <= monitor.width as f32
            && local.y <= monitor.height as f32
        {
            interactive_local.push(local);
            interactive_global.push(*r);
        }
    }

    let bubble = if buddy_on_screen {
        model.bubble.as_ref().and_then(|b| {
            let opacity = b.opacity(time) as f32;
            if opacity <= 0.01 {
                return None;
            }
            let shown_chars = b.visible_chars(time);
            let shown_text: String = b.text.chars().take(shown_chars).collect();
            let flip = buddy_center.x + 24.0 * s + 240.0 * s > monitor.width as f32;
            let bw = BUBBLE_BOX_WIDTH * s;
            let lines = shown_text.chars().count().max(1).div_ceil(28).clamp(1, 4) as f32;
            let bh = (lines * 18.0 + 20.0) * s;
            let bx = if flip {
                buddy_center.x - 16.0 * s - bw
            } else {
                buddy_center.x + 16.0 * s
            };
            let by = (buddy_center.y - bh * 0.5 - 4.0 * (1.0 - opacity) * s)
                .clamp(8.0 * s, (monitor.height as f32 - bh - 8.0 * s).max(8.0 * s));
            Some(BubbleLayout {
                rect: RectF::new(bx, by, bw, bh),
                tail_on_left: !flip,
                shown_text,
                is_transcript: b.style == freefall_ui_core::buddy::BubbleStyle::Transcript,
                opacity,
            })
        })
    } else {
        None
    };

    let pill = if buddy_on_screen {
        if let Some(c) = &model.confirm {
            let summary_w = ((c.summary.chars().count() as f32) * 7.2).clamp(90.0, 290.0);
            let pw = (summary_w + 215.0).min(PILL_MAX_WIDTH) * s;
            let ph = 34.0 * s;
            let raw_x = buddy_center.x - pw * 0.5;
            let px = raw_x.clamp(8.0 * s, (monitor.width as f32 - pw - 8.0 * s).max(8.0 * s));
            let py = (buddy_center.y + (tb::PILL_GAP as f32 + 15.0) * s - ph * 0.5)
                .clamp(8.0 * s, (monitor.height as f32 - ph - 8.0 * s).max(8.0 * s));
            let rect = RectF::new(px, py, pw, ph);
            let now_w = 50.0 * s;
            let cancel_w = 62.0 * s;
            let btn_h = 24.0 * s;
            let btn_y = py + (ph - btn_h) * 0.5;
            let now_rect = RectF::new(px + pw - 6.0 * s - now_w, btn_y, now_w, btn_h);
            let cancel_rect = RectF::new(now_rect.x - 6.0 * s - cancel_w, btn_y, cancel_w, btn_h);

            let hit = rect.inset(-2.0 * s, -2.0 * s);
            interactive_local.push(hit);
            interactive_global.push(hit.offset(monitor.x as f32, monitor.y as f32));

            PillLayout::Confirm {
                rect,
                cancel_rect,
                now_rect,
                summary: c.summary.clone(),
                remaining_s: c.remaining(time),
                total_s: c.total_s,
                hovering: c.hover_start_s.is_some(),
            }
        } else {
            let text = &model.label_text;
            if model.state != BuddyState::Idle && !text.is_empty() {
                let text_w = ((text.chars().count() as f32) * 7.0).clamp(48.0, 210.0);
                let pw = (text_w + 52.0) * s;
                let ph = 26.0 * s;
                let raw_x = buddy_center.x - pw * 0.5;
                let px = raw_x.clamp(8.0 * s, (monitor.width as f32 - pw - 8.0 * s).max(8.0 * s));
                let py = (buddy_center.y + (tb::PILL_GAP as f32 + 15.0) * s - ph * 0.5)
                    .clamp(8.0 * s, (monitor.height as f32 - ph - 8.0 * s).max(8.0 * s));
                let rect = RectF::new(px, py, pw, ph);
                let stop_sz = 20.0 * s;
                let stop_rect = RectF::new(
                    px + pw - 3.0 * s - stop_sz,
                    py + (ph - stop_sz) * 0.5,
                    stop_sz,
                    stop_sz,
                );
                let hit = stop_rect.inset(-3.0 * s, -3.0 * s);
                interactive_local.push(hit);
                interactive_global.push(hit.offset(monitor.x as f32, monitor.y as f32));

                PillLayout::Label {
                    rect,
                    stop_rect,
                    state: model.state,
                    text: text.clone(),
                }
            } else {
                PillLayout::None
            }
        }
    } else {
        PillLayout::None
    };

    MonitorOverlayLayout {
        monitor,
        buddy_on_screen,
        buddy_box,
        buddy_center,
        bubble,
        pill,
        interactive_local,
        interactive_global,
    }
}

#[derive(Debug, Default, Clone)]
pub struct HoverTracker {
    pub currently_interactive: bool,
}

impl HoverTracker {
    pub fn update(&mut self, pointer_global: Point, interactive_rects: &[RectF]) -> Option<bool> {
        let px = pointer_global.x as f32;
        let py = pointer_global.y as f32;
        let hit = interactive_rects.iter().any(|r| r.contains(px, py));
        if hit != self.currently_interactive {
            self.currently_interactive = hit;
            Some(hit)
        } else {
            None
        }
    }
}

#[derive(Debug, Default)]
pub struct IdlePacer {
    last_pointer: Option<Point>,
    idle_stable_frames: u32,
}

impl IdlePacer {
    pub fn next_interval_ms(
        &mut self,
        model: &BuddyModel,
        has_drawings: bool,
        pointer: Point,
        state_dirty: bool,
    ) -> u32 {
        let pointer_moved = self.last_pointer.is_none_or(|p| {
            (p.x - pointer.x).abs() > 0.5 || (p.y - pointer.y).abs() > 0.5
        });
        self.last_pointer = Some(pointer);

        let animating = model.state != BuddyState::Idle
            || model.flight.is_some()
            || model.ripple.is_some()
            || model.bubble.is_some()
            || model.confirm.is_some()
            || !model.ink.is_empty()
            || has_drawings
            || pointer_moved
            || state_dirty;

        if animating {
            self.idle_stable_frames = 0;
            16
        } else {
            self.idle_stable_frames = self.idle_stable_frames.saturating_add(1);
            if self.idle_stable_frames >= 120 {
                250
            } else {
                16
            }
        }
    }
}

#[derive(Debug, Default)]
pub struct UiaAnnouncementThrottle {
    last_sent_s: Option<f64>,
    last_message: String,
}

impl UiaAnnouncementThrottle {
    pub fn should_announce(&mut self, message: &str, now_s: f64, high_priority: bool) -> bool {
        if message.trim().is_empty() {
            return false;
        }
        if !high_priority {
            if let Some(prev) = self.last_sent_s
                && now_s - prev < 1.5
            {
                return false;
            }
            if message == self.last_message && self.last_sent_s.is_some_and(|p| now_s - p < 5.0) {
                return false;
            }
        }
        self.last_sent_s = Some(now_s);
        self.last_message = message.to_string();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn negative_x_monitor_and_200_percent_dpi_map_confirm_pill_and_hit_rects() {
        let mut model = BuddyModel::default();
        model.request_confirm("c1", "Send email to Alex", 5.0, 10.0);
        model.pose.tip = Point::new(-1000.0, 400.0);

        let left_monitor = MonitorRect {
            id: 2,
            x: -1920,
            y: 0,
            width: 1920,
            height: 1080,
            dpi: 192.0,
        };
        let layout = layout_for_monitor(&model, left_monitor, &[]);
        assert!(layout.buddy_on_screen);
        assert_eq!(layout.monitor.scale(), 2.0);
        assert!(matches!(layout.pill, PillLayout::Confirm { .. }));
        assert_eq!(layout.interactive_global.len(), 1);
        let pill_global = layout.interactive_global[0];
        assert!(pill_global.x < 0.0, "confirm pill global x must be on negative-x monitor");

        let mut hover = HoverTracker::default();
        let inside = Point::new(
            (pill_global.x + pill_global.w * 0.5) as f64,
            (pill_global.y + pill_global.h * 0.5) as f64,
        );
        assert_eq!(hover.update(inside, &layout.interactive_global), Some(true));
        assert_eq!(hover.update(inside, &layout.interactive_global), None);
        assert_eq!(
            hover.update(Point::new(100.0, 100.0), &layout.interactive_global),
            Some(false)
        );
    }

    #[test]
    fn idle_pacer_drops_to_4hz_after_idle_settle_and_wakes_on_move() {
        let mut pacer = IdlePacer::default();
        let model = BuddyModel::default();
        let ptr = Point::new(500.0, 500.0);
        assert_eq!(pacer.next_interval_ms(&model, false, ptr, false), 16);
        for _ in 0..125 {
            pacer.next_interval_ms(&model, false, ptr, false);
        }
        assert_eq!(pacer.next_interval_ms(&model, false, ptr, false), 250);
        assert_eq!(
            pacer.next_interval_ms(&model, false, Point::new(505.0, 500.0), false),
            16
        );
    }

    #[test]
    fn uia_throttle_limits_normal_events_to_1_5s_and_allows_high_priority() {
        let mut t = UiaAnnouncementThrottle::default();
        assert!(t.should_announce("Orbit is working", 1.0, false));
        assert!(!t.should_announce("Orbit is thinking", 2.0, false));
        assert!(t.should_announce("Orbit wants to click Send in 5 seconds", 2.0, true));
        assert!(!t.should_announce("Orbit is working", 3.0, false));
        assert!(t.should_announce("Orbit is working", 3.6, false));
    }
}
