//! Cheap change detection for screen frames (`FrameGate.swift` port).
//! Dense 256 x 160 luma sample grid on BGRA pixels; threshold 6.

#[derive(Debug, Clone)]
pub struct FrameGate {
    pub threshold: i32,
    pub heartbeat_s: f64,
    last: Option<Vec<u8>>,
}

impl Default for FrameGate {
    fn default() -> Self {
        Self::new(6)
    }
}

impl FrameGate {
    pub const COLS: usize = 256;
    pub const ROWS: usize = 160;
    pub const SAMPLES: usize = Self::COLS * Self::ROWS;

    pub fn new(threshold: i32) -> Self {
        Self {
            threshold,
            heartbeat_s: 1.0,
            last: None,
        }
    }

    pub fn reset(&mut self) {
        self.last = None;
    }

    /// Sample a 256 x 160 luma grid from 32-bit BGRA pixels.
    pub fn grid(bytes: &[u8], width: u32, height: u32, bytes_per_row: usize) -> Vec<u8> {
        let w = width as usize;
        let h = height as usize;
        let mut out = vec![0u8; Self::SAMPLES];
        if w == 0 || h == 0 || bytes_per_row < w * 4 || bytes.len() < bytes_per_row * (h - 1) + w * 4 {
            return out;
        }
        let mut xs = [0usize; Self::COLS];
        for (c, slot) in xs.iter_mut().enumerate() {
            *slot = ((c * w + w / 2) / Self::COLS).min(w - 1) * 4;
        }
        for r in 0..Self::ROWS {
            let y = ((r * h + h / 2) / Self::ROWS).min(h - 1);
            let row = &bytes[y * bytes_per_row..y * bytes_per_row + w * 4];
            let dst_row = &mut out[r * Self::COLS..(r + 1) * Self::COLS];
            for (c, &o) in xs.iter().enumerate() {
                let b = row[o] as u32;
                let g = row[o + 1] as u32;
                let red = row[o + 2] as u32;
                dst_row[c] = ((b * 29 + g * 150 + red * 77) >> 8) as u8;
            }
        }
        out
    }

    /// Feed a grid; returns `None` when unchanged, else `[x, y, w, h]` in frame pixels.
    pub fn feed(&mut self, grid: Vec<u8>, width: u32, height: u32) -> Option<[i64; 4]> {
        let Some(prev) = &self.last else {
            self.last = Some(grid);
            return Some([0, 0, width as i64, height as i64]);
        };
        if prev.len() != grid.len() || grid.len() != Self::SAMPLES {
            self.last = Some(grid);
            return Some([0, 0, width as i64, height as i64]);
        }
        let mut min_c = usize::MAX;
        let mut min_r = usize::MAX;
        let mut max_c = 0usize;
        let mut max_r = 0usize;
        let mut any = false;
        for (i, (&cur, &old)) in grid.iter().zip(prev.iter()).enumerate() {
            if (cur as i32 - old as i32).abs() > self.threshold {
                let r = i / Self::COLS;
                let c = i % Self::COLS;
                min_c = min_c.min(c);
                max_c = max_c.max(c);
                min_r = min_r.min(r);
                max_r = max_r.max(r);
                any = true;
            }
        }
        if !any {
            return None;
        }
        // Replace baseline only when a change is reported so small updates accumulate.
        self.last = Some(grid);
        let cw = width as f64 / Self::COLS as f64;
        let rh = height as f64 / Self::ROWS as f64;
        let x = (min_c as f64 * cw) as i64;
        let y = (min_r as f64 * rh) as i64;
        let x2 = ((max_c + 1) as f64 * cw) as i64;
        let y2 = ((max_r + 1) as f64 * rh) as i64;
        Some([x, y, x2 - x, y2 - y])
    }

    /// Decide whether to emit a frame now: either changed or heartbeat elapsed.
    pub fn gate_frame(
        &mut self,
        bgra: &[u8],
        width: u32,
        height: u32,
        bytes_per_row: usize,
        now_s: f64,
        last_sent_s: Option<f64>,
    ) -> Option<Vec<i64>> {
        let grid = Self::grid(bgra, width, height, bytes_per_row);
        if let Some(rect) = self.feed(grid, width, height) {
            return Some(rect.to_vec());
        }
        let due = match last_sent_s {
            None => true,
            Some(t) => now_s - t >= self.heartbeat_s,
        };
        if due { Some(Vec::new()) } else { None }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_and_luma_match_spec_formula() {
        // 1280 x 800 frame: col c samples x = (c*1280 + 640)/256 = 5*c + 2.
        let w = 1280u32;
        let h = 800u32;
        let stride = (w as usize) * 4;
        let mut buf = vec![0u8; stride * h as usize];
        // Set pixel at (2, 2) -> col 0, row 0 (since (0*800+400)/160 = 2).
        let idx = (2 * stride) + (2 * 4);
        buf[idx] = 255; // B
        buf[idx + 1] = 255; // G
        buf[idx + 2] = 255; // R
        buf[idx + 3] = 255;
        let g = FrameGate::grid(&buf, w, h, stride);
        assert_eq!(g[0], 255); // (29*255 + 150*255 + 77*255) >> 8 == 255
        assert_eq!(g[1], 0);
    }

    #[test]
    fn small_drift_accumulates_until_threshold_crossed() {
        let mut gate = FrameGate::default();
        let w = 256u32;
        let h = 160u32;
        let base = vec![100u8; FrameGate::SAMPLES];
        assert_eq!(gate.feed(base.clone(), w, h), Some([0, 0, 256, 160]));

        // Change by 4 (<= 6): ignored, baseline NOT updated.
        let mut drift1 = base.clone();
        drift1[10 * 256 + 20] = 104;
        assert_eq!(gate.feed(drift1, w, h), None);

        // Change by 4 more from drift1 (= 8 from baseline): reported!
        let mut drift2 = base;
        drift2[10 * 256 + 20] = 108;
        assert_eq!(gate.feed(drift2, w, h), Some([20, 10, 1, 1]));
    }

    #[test]
    fn heartbeat_emits_empty_changed_rect_when_due() {
        let mut gate = FrameGate::default();
        let buf = vec![0u8; 256 * 160 * 4];
        let r0 = gate.gate_frame(&buf, 256, 160, 256 * 4, 0.0, None);
        assert_eq!(r0, Some(vec![0, 0, 256, 160]));
        assert_eq!(gate.gate_frame(&buf, 256, 160, 256 * 4, 0.5, Some(0.0)), None);
        assert_eq!(gate.gate_frame(&buf, 256, 160, 256 * 4, 1.0, Some(0.0)), Some(vec![]));
    }
}
