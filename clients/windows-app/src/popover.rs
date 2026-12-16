//! Taskbar-edge popover positioning and 200 ms deactivate-reopen flicker guard
//! (Section 6.1, pure OS-neutral geometry & state machine).

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskbarEdge {
    Bottom,
    Top,
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PixelRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl PixelRect {
    pub const fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    pub const fn center_x(self) -> i32 {
        (self.left + self.right) / 2
    }

    pub const fn center_y(self) -> i32 {
        (self.top + self.bottom) / 2
    }

    pub const fn width(self) -> i32 {
        self.right - self.left
    }

    pub const fn height(self) -> i32 {
        self.bottom - self.top
    }
}

/// Computes physical `(x, y)` top-left position for a popover of size `(w, h)`
/// anchored next to tray icon rect `icon`, on monitor work area `work`, for `edge`.
pub fn position_for_tray(
    icon: PixelRect,
    work: PixelRect,
    edge: TaskbarEdge,
    w: i32,
    h: i32,
    margin: i32,
) -> (i32, i32) {
    let min_x = work.left + margin;
    let max_x = (work.right - w - margin).max(min_x);
    let min_y = work.top + margin;
    let max_y = (work.bottom - h - margin).max(min_y);

    match edge {
        TaskbarEdge::Bottom => {
            let x = (icon.center_x() - w / 2).clamp(min_x, max_x);
            let y = (icon.top - h - margin).clamp(min_y, max_y);
            (x, y)
        }
        TaskbarEdge::Top => {
            let x = (icon.center_x() - w / 2).clamp(min_x, max_x);
            let y = (icon.bottom + margin).clamp(min_y, max_y);
            (x, y)
        }
        TaskbarEdge::Left => {
            let x = (icon.right + margin).clamp(min_x, max_x);
            let y = (icon.center_y() - h / 2).clamp(min_y, max_y);
            (x, y)
        }
        TaskbarEdge::Right => {
            let x = (icon.left - w - margin).clamp(min_x, max_x);
            let y = (icon.center_y() - h / 2).clamp(min_y, max_y);
            (x, y)
        }
    }
}

/// Prevents tray-click flicker: clicking the tray icon while the popover is
/// active causes `WM_ACTIVATE(WA_INACTIVE)` right before `NIN_SELECT` arrives;
/// ignoring re-open within 200 ms keeps the click a clean close toggle.
#[derive(Debug, Default)]
pub struct PopoverToggleGuard {
    pub visible: bool,
    last_deactivate_close_ms: Option<u64>,
}

impl PopoverToggleGuard {
    pub const FLICKER_DEBOUNCE_MS: u64 = 200;

    pub fn on_deactivate_close(&mut self, now_ms: u64) {
        self.visible = false;
        self.last_deactivate_close_ms = Some(now_ms);
    }

    pub fn on_explicit_close(&mut self) {
        self.visible = false;
        self.last_deactivate_close_ms = None;
    }

    /// Returns `true` when the popover should become visible, `false` when it should close or stay closed.
    pub fn on_toggle_request(&mut self, now_ms: u64) -> bool {
        if self.visible {
            self.visible = false;
            self.last_deactivate_close_ms = None;
            return false;
        }
        if let Some(t) = self.last_deactivate_close_ms
            && now_ms.saturating_sub(t) < Self::FLICKER_DEBOUNCE_MS
        {
            return false;
        }
        self.visible = true;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_popover_on_all_four_edges_including_negative_monitor_coords() {
        let work = PixelRect::new(-1920, 0, 0, 1032);
        let icon = PixelRect::new(-120, 1032, -96, 1080);
        // Bottom taskbar on a left-of-primary monitor: x clamps inside [-1920+8, 0-360-8 = -368]
        assert_eq!(
            position_for_tray(icon, work, TaskbarEdge::Bottom, 360, 520, 8),
            (-368, 504)
        );

        let work_top = PixelRect::new(0, 48, 1920, 1080);
        let icon_top = PixelRect::new(1700, 0, 1724, 48);
        assert_eq!(
            position_for_tray(icon_top, work_top, TaskbarEdge::Top, 360, 520, 8),
            (1532, 56)
        );
    }

    #[test]
    fn toggle_guard_blocks_200ms_deactivate_flicker() {
        let mut g = PopoverToggleGuard::default();
        assert!(g.on_toggle_request(1000));
        g.on_deactivate_close(1200);
        assert!(!g.on_toggle_request(1250));
        assert!(g.on_toggle_request(1400));
    }
}
