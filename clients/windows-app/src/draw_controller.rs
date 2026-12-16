//! Draw layer controller (`§6.8`): parses & places `x-draw` commands, enforces
//! secure-field/pause/count limits, follows moving UIA elements/windows at 10 Hz,
//! and emits `draw.event` messages back to the brain.

use std::collections::HashMap;

use freefall_client_core::plan::Mapping;
use freefall_client_core::protocol::{AxElement, DrawEvent, DrawEventBy, DrawEventKind};
use freefall_ui_core::draw::{
    DisplayRect, DrawBoard, DrawCommand, DrawItem, DrawParseResult, DrawPlacement, DrawShape,
    DrawSpec, DrawTiming, Rect, ShotMapping, limits, parse_draw_line, place_draw, polyline_duration,
};
use freefall_ui_core::flight::Point;

#[derive(Debug, Clone, PartialEq)]
pub struct BoundTarget {
    pub last_rect: Rect,
    pub pid: Option<u32>,
    pub title_hint: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum DrawOutcome {
    Updated {
        trace_points: Option<(Vec<Point>, f64)>,
    },
    Rejected(String),
}

pub struct DrawController {
    pub board: DrawBoard,
    pub drawing_on: bool,
    pub paused: bool,
    bound: HashMap<String, BoundTarget>,
    last_element_poll_s: f64,
    next_id: u64,
}

impl Default for DrawController {
    fn default() -> Self {
        Self::new()
    }
}

impl DrawController {
    pub fn new() -> Self {
        Self {
            board: DrawBoard::new(),
            drawing_on: true,
            paused: false,
            bound: HashMap::new(),
            last_element_poll_s: 0.0,
            next_id: 1,
        }
    }

    pub fn handle_command(
        &mut self,
        cmd_id: &str,
        line: &str,
        mapping: Option<Mapping>,
        element: Option<&AxElement>,
        now_s: f64,
        default_display: Option<Rect>,
    ) -> DrawOutcome {
        if !self.drawing_on || self.paused {
            return DrawOutcome::Rejected("draw_paused: drawing on screen is turned off".into());
        }
        if let Some(el) = element
            && is_secure_element(el)
        {
            return DrawOutcome::Rejected(
                "draw_secure_field: Orbit never draws over password fields".into(),
            );
        }

        let shot_mapping = mapping.map(|m| ShotMapping {
            shot_w: m.frame[0].max(1) as i32,
            shot_h: m.frame[1].max(1) as i32,
            display: DisplayRect {
                id: 1,
                x: m.region[0],
                y: m.region[1],
                width_pt: m.region[2],
                height_pt: m.region[3],
                scale: 1.0,
            },
        });
        let (fw, fh) = mapping
            .map(|m| (Some(m.frame[0] as i32), Some(m.frame[1] as i32)))
            .unwrap_or((None, None));
        let in_bounds = |x: i32, y: i32| {
            let Some(m) = mapping else {
                return true;
            };
            x >= 0 && y >= 0 && x < m.frame[0] as i32 && y < m.frame[1] as i32
        };

        let spec = match parse_draw_line(line, fw, fh, in_bounds) {
            DrawParseResult::Command(DrawCommand::ClearInk) => {
                self.board.items.retain(|i| !i.spec.shape.is_ink());
                return DrawOutcome::Updated { trace_points: None };
            }
            DrawParseResult::Command(DrawCommand::Draw(s)) => s,
            DrawParseResult::Rejected(e) => return DrawOutcome::Rejected(format!("bad_command: {e}")),
            DrawParseResult::Prose => return DrawOutcome::Rejected("bad_command: invalid draw line".into()),
        };

        if spec.shape == DrawShape::Erase {
            return self.handle_erase(&spec, shot_mapping);
        }

        let el_rect = element.map(|e| {
            if let Some(sm) = shot_mapping {
                map_rect(sm, e.x as f64, e.y as f64, e.w as f64, e.h as f64)
            } else {
                Rect::new(e.x as f64, e.y as f64, e.w as f64, e.h as f64)
            }
        });
        let bounds = default_display.or_else(|| shot_mapping.map(|s| s.display.frame()));
        let Some(place) = place_draw(&spec, shot_mapping, el_rect, bounds) else {
            return DrawOutcome::Rejected("bad_command: could not place drawing".into());
        };

        let trace_points = if spec.shape == DrawShape::Pen || spec.shape == DrawShape::Marker {
            let speed = spec.speed.unwrap_or(limits::SPEED_NORMAL) as f64;
            let dur = polyline_duration(&place.points, speed);
            Some((place.points.clone(), dur))
        } else {
            None
        };

        let draw_time = trace_points.as_ref().map(|(_, d)| *d).unwrap_or(0.45);
        let item_id = if cmd_id.is_empty() {
            let n = self.next_id;
            self.next_id += 1;
            format!("d_{n}")
        } else {
            cmd_id.to_string()
        };

        let item = DrawItem::new(
            item_id.clone(),
            spec,
            place,
            DrawTiming {
                start: now_s,
                life: limits::LIFE_SECONDS,
                draw_time,
                window: None,
                on_element: element.is_some(),
            },
        );

        match self.board.add(item) {
            Ok(_) => {
                if let Some(r) = el_rect {
                    self.bound.insert(
                        item_id,
                        BoundTarget {
                            last_rect: r,
                            pid: None,
                            title_hint: element.and_then(|e| e.title.clone()),
                        },
                    );
                }
                DrawOutcome::Updated { trace_points }
            }
            Err(freefall_ui_core::draw::DrawBoardError::Limit(e)) => DrawOutcome::Rejected(e),
        }
    }

    fn handle_erase(&mut self, spec: &DrawSpec, shot_mapping: Option<ShotMapping>) -> DrawOutcome {
        if let Some(name) = spec.id.as_deref() {
            if let Some(rm) = self.board.erase_name(name) {
                self.bound.remove(&rm.id);
            }
            return DrawOutcome::Updated { trace_points: None };
        }
        if spec.nums.len() == 4 {
            let rect = if let Some(sm) = shot_mapping {
                map_rect(
                    sm,
                    spec.nums[0] as f64,
                    spec.nums[1] as f64,
                    spec.nums[2] as f64,
                    spec.nums[3] as f64,
                )
            } else {
                Rect::new(
                    spec.nums[0] as f64,
                    spec.nums[1] as f64,
                    spec.nums[2] as f64,
                    spec.nums[3] as f64,
                )
            };
            for rm in self.board.erase_touching(rect) {
                self.bound.remove(&rm.id);
            }
            return DrawOutcome::Updated { trace_points: None };
        }
        self.clear();
        DrawOutcome::Updated { trace_points: None }
    }

    pub fn clear(&mut self) -> Option<DrawEvent> {
        if self.board.items.is_empty() {
            return None;
        }
        let ids: Vec<String> = self.board.items.iter().map(|i| i.id.clone()).collect();
        self.board.clear();
        self.bound.clear();
        Some(DrawEvent {
            kind: DrawEventKind::Cleared,
            ids: Some(ids),
            by: Some(DrawEventBy::User),
        })
    }

    pub fn dismiss(&mut self, id: &str) -> Option<DrawEvent> {
        let rm = self.board.dismiss_id(id)?;
        self.bound.remove(id);
        Some(DrawEvent {
            kind: DrawEventKind::Dismissed,
            ids: Some(vec![rm.id]),
            by: Some(DrawEventBy::User),
        })
    }

    /// 10 Hz element/rect following (`§6.8`): returns `draw.event {kind: moved}` when
    /// any bound element shifted by at least 2 px.
    pub fn poll_following<F>(&mut self, now_s: f64, mut locate_rect: F) -> Vec<DrawEvent>
    where
        F: FnMut(&BoundTarget) -> Option<Rect>,
    {
        if now_s - self.last_element_poll_s < 0.10 {
            return Vec::new();
        }
        self.last_element_poll_s = now_s;
        self.board.expire(now_s);
        let live_ids: std::collections::HashSet<&str> =
            self.board.items.iter().map(|i| i.id.as_str()).collect();
        self.bound.retain(|id, _| live_ids.contains(id.as_str()));

        let mut moved_ids = Vec::new();
        for (id, tgt) in &mut self.bound {
            if let Some(new_r) = locate_rect(tgt) {
                let dx = new_r.x - tgt.last_rect.x;
                let dy = new_r.y - tgt.last_rect.y;
                if dx.abs() >= 2.0 || dy.abs() >= 2.0 {
                    if let Some(item) = self.board.items.iter_mut().find(|i| i.id == *id) {
                        shift_placement(&mut item.place, dx, dy);
                    }
                    tgt.last_rect = new_r;
                    moved_ids.push(id.clone());
                }
            }
        }
        if moved_ids.is_empty() {
            Vec::new()
        } else {
            vec![DrawEvent {
                kind: DrawEventKind::Moved,
                ids: Some(moved_ids),
                by: None,
            }]
        }
    }
}

fn map_rect(sm: ShotMapping, x: f64, y: f64, w: f64, h: f64) -> Rect {
    let p = sm.to_global(x, y);
    let (dw, dh) = sm.scale_delta(w, h);
    Rect::new(p.x, p.y, dw.max(1.0), dh.max(1.0))
}

fn shift_placement(p: &mut DrawPlacement, dx: f64, dy: f64) {
    p.rect = p.rect.offset_by(dx, dy);
    p.anchor = Point::new(p.anchor.x + dx, p.anchor.y + dy);
    for pt in &mut p.points {
        pt.x += dx;
        pt.y += dy;
    }
}

fn is_secure_element(e: &AxElement) -> bool {
    e.role.eq_ignore_ascii_case("secure-field")
        || e.role.eq_ignore_ascii_case("password")
        || e.title
            .as_deref()
            .is_some_and(|t| t.eq_ignore_ascii_case("password"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draw_controller_enforces_pause_secure_field_limits_and_element_move() {
        let mut dc = DrawController::new();
        dc.drawing_on = false;
        assert!(matches!(
            dc.handle_command("c1", "box 10 20 100 50", None, None, 0.0, None),
            DrawOutcome::Rejected(msg) if msg.contains("draw_paused")
        ));

        dc.drawing_on = true;
        let pwd = AxElement {
            role: "secure-field".into(),
            x: 10,
            y: 20,
            w: 100,
            h: 30,
            ..Default::default()
        };
        assert!(matches!(
            dc.handle_command("c2", "box #1", None, Some(&pwd), 0.0, None),
            DrawOutcome::Rejected(msg) if msg.contains("draw_secure_field")
        ));

        let btn = AxElement {
            role: "button".into(),
            title: Some("Search".into()),
            x: 200,
            y: 300,
            w: 80,
            h: 28,
            ..Default::default()
        };
        let out = dc.handle_command("c3", "box #1 @btn keep", None, Some(&btn), 1.0, None);
        assert!(matches!(out, DrawOutcome::Updated { .. }));
        assert_eq!(dc.board.items.len(), 1);

        let evs = dc.poll_following(1.2, |_| Some(Rect::new(250.0, 340.0, 80.0, 28.0)));
        assert_eq!(evs.len(), 1);
        assert_eq!(evs[0].kind, DrawEventKind::Moved);
        assert!((dc.board.items[0].place.rect.x - 246.0).abs() < 1e-6);

        let cleared = dc.clear().unwrap();
        assert_eq!(cleared.kind, DrawEventKind::Cleared);
        assert_eq!(cleared.by, Some(DrawEventBy::User));
    }
}
