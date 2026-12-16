//! The Drop's quadratic Bezier flight (`Flight.swift` port).
//! Global coordinates are physical pixels with Y down.

use serde::{Deserialize, Serialize};

use crate::theme::buddy::{self, Speed};

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

impl Point {
    pub const ZERO: Self = Self { x: 0.0, y: 0.0 };
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrailSample {
    pub point: Point,
    pub diameter: f64,
    pub opacity: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FlightPose {
    pub point: Point,
    pub tilt_deg: f64,
    pub scale: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Flight {
    pub start: Point,
    pub control: Point,
    pub end: Point,
    pub duration: f64,
    pub start_time: f64,
}

impl Flight {
    pub fn plan(s: Point, t: Point, time: f64, speed: Speed) -> Self {
        let dx = t.x - s.x;
        let dy = t.y - s.y;
        let d = dx.hypot(dy).max(0.001);
        let mid = Point::new((s.x + t.x) / 2.0, (s.y + t.y) / 2.0);
        // Pick the unit normal pointing up the screen (negative Y).
        let mut nx = -dy / d;
        let mut ny = dx / d;
        if ny > 0.0 || (ny == 0.0 && nx > 0.0) {
            nx = -nx;
            ny = -ny;
        }
        let lift = buddy::arc_lift(d);
        let control = Point::new(mid.x + nx * lift, mid.y + ny * lift);
        Flight {
            start: s,
            control,
            end: t,
            duration: buddy::flight_duration(d, speed),
            start_time: time,
        }
    }

    pub fn ease_in_out_cubic(u: f64) -> f64 {
        if u < 0.5 {
            4.0 * u * u * u
        } else {
            1.0 - (-2.0 * u + 2.0).powi(3) / 2.0
        }
    }

    pub fn progress(&self, time: f64) -> f64 {
        ((time - self.start_time) / self.duration).clamp(0.0, 1.0)
    }

    pub fn finished(&self, time: f64) -> bool {
        time >= self.start_time + self.duration
    }

    pub fn point(&self, e: f64) -> Point {
        let a = (1.0 - e) * (1.0 - e);
        let b = 2.0 * (1.0 - e) * e;
        let c = e * e;
        Point::new(
            a * self.start.x + b * self.control.x + c * self.end.x,
            a * self.start.y + b * self.control.y + c * self.end.y,
        )
    }

    pub fn tangent(&self, e: f64) -> Point {
        Point::new(
            2.0 * (1.0 - e) * (self.control.x - self.start.x) + 2.0 * e * (self.end.x - self.control.x),
            2.0 * (1.0 - e) * (self.control.y - self.start.y) + 2.0 * e * (self.end.y - self.control.y),
        )
    }

    pub fn pose(&self, time: f64) -> FlightPose {
        let u = self.progress(time);
        let e = Self::ease_in_out_cubic(u);
        let tan = self.tangent(e);
        // Rotate toward travel; the Drop's tip points up-left (-135 deg) at rest.
        let mut angle = tan.y.atan2(tan.x) * 180.0 / std::f64::consts::PI + 135.0;
        while angle > 180.0 {
            angle -= 360.0;
        }
        while angle < -180.0 {
            angle += 360.0;
        }
        let w = (std::f64::consts::PI * u).sin();
        let tilt_deg = (angle * w).clamp(-buddy::MAX_TILT, buddy::MAX_TILT);
        FlightPose {
            point: self.point(e),
            tilt_deg,
            scale: 1.0 + 0.12 * w,
        }
    }

    pub fn trail(&self, time: f64) -> Vec<TrailSample> {
        if self.finished(time) {
            return Vec::new();
        }
        let mut out = Vec::new();
        let n = buddy::TRAIL_SAMPLES;
        for i in 1..=n {
            let t = time - (i as f64) * buddy::TRAIL_STEP;
            if t <= self.start_time {
                break;
            }
            let k = (i - 1) as f64 / (n - 1) as f64;
            out.push(TrailSample {
                point: self.point(Self::ease_in_out_cubic(self.progress(t))),
                diameter: 7.0 - 6.0 * k,
                opacity: 0.45 * (1.0 - k),
            });
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_section_7_4_test_vector() {
        let s = Point::new(100.0, 500.0);
        let t = Point::new(900.0, 500.0);
        let f = Flight::plan(s, t, 10.0, Speed::Normal);
        assert!((f.control.x - 500.0).abs() < 1e-6);
        assert!((f.control.y - 390.0).abs() < 1e-6);
        assert!((f.duration - 800.0 / 900.0).abs() < 1e-6);

        let mid = f.pose(10.0 + f.duration * 0.5);
        assert!((mid.point.x - 500.0).abs() < 1e-6);
        assert!((mid.point.y - 445.0).abs() < 1e-6);
        assert!((mid.tilt_deg - 40.0).abs() < 1e-6);
        assert!((mid.scale - 1.12).abs() < 1e-6);

        let start = f.pose(10.0);
        assert_eq!(start.point, s);
        assert!(start.tilt_deg.abs() < 1e-9);
        assert!((start.scale - 1.0).abs() < 1e-9);

        let end = f.pose(10.0 + f.duration);
        assert_eq!(end.point, t);
        assert!(end.tilt_deg.abs() < 1e-6);
        assert!((end.scale - 1.0).abs() < 1e-6);

        let trail = f.trail(10.0 + f.duration * 0.5);
        assert!(!trail.is_empty());
        assert!(trail.len() <= buddy::TRAIL_SAMPLES);
        assert!((trail[0].diameter - 7.0).abs() < 1e-9);
        assert!((trail[0].opacity - 0.45).abs() < 1e-9);
        assert!(f.trail(10.0 + f.duration).is_empty());
    }
}
