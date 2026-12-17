//! Freefall design tokens (`Theme.swift` port) and `tokens.css` generator.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: f32,
}

impl Rgba {
    pub const fn hex(rgb: u32) -> Self {
        Self::hexa(rgb, 1.0)
    }

    pub const fn hexa(rgb: u32, a: f32) -> Self {
        Self {
            r: ((rgb >> 16) & 0xFF) as u8,
            g: ((rgb >> 8) & 0xFF) as u8,
            b: (rgb & 0xFF) as u8,
            a,
        }
    }

    pub fn to_css(self) -> String {
        if (self.a - 1.0).abs() < 1e-4 {
            format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
        } else {
            format!("rgba({}, {}, {}, {:.2})", self.r, self.g, self.b, self.a)
        }
    }

    pub fn to_f32_rgba(self) -> [f32; 4] {
        [
            self.r as f32 / 255.0,
            self.g as f32 / 255.0,
            self.b as f32 / 255.0,
            self.a,
        ]
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DynamicColor {
    pub light: Rgba,
    pub dark: Rgba,
}

impl DynamicColor {
    pub const fn new(light: u32, dark: u32) -> Self {
        Self {
            light: Rgba::hex(light),
            dark: Rgba::hex(dark),
        }
    }

    pub const fn with_alpha(light: u32, la: f32, dark: u32, da: f32) -> Self {
        Self {
            light: Rgba::hexa(light, la),
            dark: Rgba::hexa(dark, da),
        }
    }

    pub const fn for_scheme(self, dark: bool) -> Rgba {
        if dark { self.dark } else { self.light }
    }
}

pub mod palette {
    use super::{DynamicColor, Rgba};

    pub const CANOPY: DynamicColor = DynamicColor::new(0xFF6233, 0xFF7246);
    pub const CANOPY_HI: DynamicColor = DynamicColor::new(0xFF8F61, 0xFF9C73);
    pub const CANOPY_DEEP: DynamicColor = DynamicColor::new(0xE34A1C, 0xF0582B);
    pub const CANOPY_SOFT: DynamicColor = DynamicColor::with_alpha(0xFF6233, 0.12, 0xFF7246, 0.16);
    pub const SKY: DynamicColor = DynamicColor::new(0x5E9BFF, 0x7EAFFF);
    pub const HOLD: DynamicColor = DynamicColor::new(0xF2A600, 0xFFBB2E);
    pub const HOLD_DEEP: DynamicColor = DynamicColor::new(0xD48A00, 0xE8A010);
    pub const CUTAWAY: DynamicColor = DynamicColor::new(0xE3365A, 0xFF5577);
    pub const LANDED: DynamicColor = DynamicColor::new(0x1FA971, 0x38C98B);
    pub const INK: DynamicColor = DynamicColor::new(0x15171C, 0xF3F4F7);
    pub const INK2: DynamicColor = DynamicColor::new(0x5A606C, 0xA4A9B5);
    pub const INK3: DynamicColor = DynamicColor::new(0x8C919C, 0x6D7380);
    pub const HAIRLINE: DynamicColor = DynamicColor::with_alpha(0x15171C, 0.10, 0xFFFFFF, 0.09);
    pub const HAIRLINE_STRONG: DynamicColor = DynamicColor::with_alpha(0x15171C, 0.16, 0xFFFFFF, 0.16);
    pub const SURFACE: DynamicColor = DynamicColor::new(0xFFFFFF, 0x1D1F26);
    pub const SURFACE_SUNKEN: DynamicColor = DynamicColor::new(0xF2F3F5, 0x15171C);
    pub const MATERIAL_TINT: DynamicColor = DynamicColor::with_alpha(0xFFFFFF, 0.72, 0x1E2028, 0.78);
    pub const STRATOS: Rgba = Rgba::hex(0x0E1222);

    pub const ALTITUDE: [Rgba; 4] = [
        Rgba::hex(0x8DB3EC),
        Rgba::hex(0xC9D3EA),
        Rgba::hex(0xF6C9A8),
        Rgba::hex(0xF4A27C),
    ];
}

pub mod radius {
    pub const BUBBLE: f32 = 14.0;
    pub const POPOVER: f32 = 14.0;
    pub const WINDOW: f32 = 12.0;
    pub const CARD: f32 = 10.0;
    pub const FIELD: f32 = 8.0;
    pub const BUTTON: f32 = 7.0;
    pub const SEGMENT: f32 = 7.0;
    pub const KEYCAP: f32 = 8.0;
}

pub mod space {
    pub const S4: f32 = 4.0;
    pub const S6: f32 = 6.0;
    pub const S8: f32 = 8.0;
    pub const S12: f32 = 12.0;
    pub const S16: f32 = 16.0;
    pub const S20: f32 = 20.0;
    pub const S24: f32 = 24.0;
    pub const S32: f32 = 32.0;
    pub const POPOVER_PADDING: f32 = 14.0;
}

pub mod motion {
    #[derive(Debug, Clone, Copy, PartialEq)]
    pub struct Spring {
        pub response: f64,
        pub damping_fraction: f64,
    }

    pub const SNAPPY: Spring = Spring {
        response: 0.28,
        damping_fraction: 0.82,
    };
    pub const BUDDY: Spring = Spring {
        response: 0.42,
        damping_fraction: 0.72,
    };
    pub const SOFT: Spring = Spring {
        response: 0.55,
        damping_fraction: 0.90,
    };
    pub const POP: Spring = Spring {
        response: 0.32,
        damping_fraction: 0.60,
    };

    pub const DURATION_MICRO: f64 = 0.12;
    pub const DURATION_FAST: f64 = 0.18;
    pub const DURATION_BASE: f64 = 0.24;
    pub const DURATION_SLOW: f64 = 0.40;
}

pub mod buddy {
    use super::{Deserialize, Serialize};

    pub const SIZE: f64 = 28.0;
    pub const TIP_X: f64 = 3.0;
    pub const TIP_Y: f64 = 3.0;
    pub const TIP_TO_CENTER_W: f64 = 13.0;
    pub const TIP_TO_CENTER_H: f64 = 13.0;
    pub const REST_OFFSET_W: f64 = 24.0;
    pub const REST_OFFSET_H: f64 = 20.0;
    pub const BREATH_PERIOD: f64 = 3.6;
    pub const TRAIL_SAMPLES: usize = 12;
    pub const TRAIL_STEP: f64 = 0.022;
    pub const MAX_TILT: f64 = 40.0;
    pub const PILL_GAP: f64 = 22.0;

    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
    #[serde(rename_all = "lowercase")]
    pub enum Speed {
        Slow,
        #[default]
        Normal,
        Fast,
    }

    impl Speed {
        pub const fn factor(self) -> f64 {
            match self {
                Speed::Slow => 0.65,
                Speed::Normal => 1.0,
                Speed::Fast => 1.6,
            }
        }
    }

    pub fn flight_duration(distance: f64, speed: Speed) -> f64 {
        (distance / 900.0).clamp(0.55, 1.2) / speed.factor()
    }

    pub fn arc_lift(distance: f64) -> f64 {
        (distance * 0.22).min(110.0)
    }
}

/// Generate `tokens.css` directly from the Rust palette/radii/space/motion constants.
pub fn tokens_css() -> String {
    let vars = |dark: bool| -> String {
        use palette::*;
        [
            ("canopy", CANOPY.for_scheme(dark).to_css()),
            ("canopy-hi", CANOPY_HI.for_scheme(dark).to_css()),
            ("canopy-deep", CANOPY_DEEP.for_scheme(dark).to_css()),
            ("canopy-soft", CANOPY_SOFT.for_scheme(dark).to_css()),
            ("sky", SKY.for_scheme(dark).to_css()),
            ("hold", HOLD.for_scheme(dark).to_css()),
            ("hold-deep", HOLD_DEEP.for_scheme(dark).to_css()),
            ("cutaway", CUTAWAY.for_scheme(dark).to_css()),
            ("landed", LANDED.for_scheme(dark).to_css()),
            ("ink", INK.for_scheme(dark).to_css()),
            ("ink-2", INK2.for_scheme(dark).to_css()),
            ("ink-3", INK3.for_scheme(dark).to_css()),
            ("hairline", HAIRLINE.for_scheme(dark).to_css()),
            ("hairline-strong", HAIRLINE_STRONG.for_scheme(dark).to_css()),
            ("surface", SURFACE.for_scheme(dark).to_css()),
            ("surface-sunken", SURFACE_SUNKEN.for_scheme(dark).to_css()),
            ("material-tint", MATERIAL_TINT.for_scheme(dark).to_css()),
            ("stratos", STRATOS.to_css()),
        ]
        .into_iter()
        .map(|(k, v)| format!("  --ff-{k}: {v};"))
        .collect::<Vec<_>>()
        .join("\n")
    };

    format!(
        "/* Generated from freefall-ui-core::theme — do not edit by hand. */\n\
         :root {{\n\
         {light}\n\
           --ff-radius-bubble: {rb}px;\n\
           --ff-radius-popover: {rp}px;\n\
           --ff-radius-window: {rw}px;\n\
           --ff-radius-card: {rc}px;\n\
           --ff-radius-field: {rf}px;\n\
           --ff-radius-button: {rbtn}px;\n\
           --ff-radius-segment: {rseg}px;\n\
           --ff-radius-keycap: {rk}px;\n\
           --ff-space-4: {s4}px;\n\
           --ff-space-6: {s6}px;\n\
           --ff-space-8: {s8}px;\n\
           --ff-space-12: {s12}px;\n\
           --ff-space-16: {s16}px;\n\
           --ff-space-20: {s20}px;\n\
           --ff-space-24: {s24}px;\n\
           --ff-space-32: {s32}px;\n\
           --ff-space-popover: {sp}px;\n\
           --ff-dur-micro: {dm}s;\n\
           --ff-dur-fast: {df}s;\n\
           --ff-dur-base: {db}s;\n\
           --ff-dur-slow: {ds}s;\n\
           --ff-font-sans: \"Segoe UI Variable\", \"Segoe UI\", system-ui, sans-serif;\n\
           --ff-font-mono: \"Cascadia Mono\", Consolas, monospace;\n\
         }}\n\n\
         @media (prefers-color-scheme: dark) {{\n\
           :root {{\n\
         {dark}\n\
           }}\n\
         }}\n\n\
         @media (prefers-reduced-motion: reduce) {{\n\
           :root {{\n\
             --ff-dur-micro: 0s;\n\
             --ff-dur-fast: 0s;\n\
             --ff-dur-base: 0s;\n\
             --ff-dur-slow: 0s;\n\
           }}\n\
         }}\n\n\
         @media (forced-colors: active) {{\n\
           :root {{\n\
             --ff-surface: Canvas;\n\
             --ff-surface-sunken: Canvas;\n\
             --ff-ink: CanvasText;\n\
             --ff-ink-2: CanvasText;\n\
             --ff-ink-3: GrayText;\n\
             --ff-hairline: CanvasText;\n\
             --ff-hairline-strong: Highlight;\n\
             --ff-canopy: Highlight;\n\
           }}\n\
         }}\n",
        light = vars(false),
        dark = vars(true),
        rb = radius::BUBBLE,
        rp = radius::POPOVER,
        rw = radius::WINDOW,
        rc = radius::CARD,
        rf = radius::FIELD,
        rbtn = radius::BUTTON,
        rseg = radius::SEGMENT,
        rk = radius::KEYCAP,
        s4 = space::S4,
        s6 = space::S6,
        s8 = space::S8,
        s12 = space::S12,
        s16 = space::S16,
        s20 = space::S20,
        s24 = space::S24,
        s32 = space::S32,
        sp = space::POPOVER_PADDING,
        dm = motion::DURATION_MICRO,
        df = motion::DURATION_FAST,
        db = motion::DURATION_BASE,
        ds = motion::DURATION_SLOW,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_and_css_generation_match_verified_tokens() {
        let css = tokens_css();
        assert!(css.contains("--ff-canopy: #FF6233;"));
        assert!(css.contains("--ff-canopy: #FF7246;"));
        assert!(css.contains("--ff-surface: #FFFFFF;"));
        assert!(css.contains("--ff-surface: #1D1F26;"));
        assert!(css.contains("--ff-hairline: rgba(21, 23, 28, 0.10);"));
        assert!(css.contains("--ff-hairline: rgba(255, 255, 255, 0.09);"));
        assert!(css.contains("--ff-radius-popover: 14px;"));
        assert!(css.contains("prefers-reduced-motion: reduce"));
        assert!(css.contains("forced-colors: active"));
    }

    #[test]
    fn buddy_durations_and_lifts_match_spec() {
        assert!((buddy::arc_lift(800.0) - 110.0).abs() < 1e-9);
        assert!((buddy::arc_lift(200.0) - 44.0).abs() < 1e-9);
        assert!((buddy::flight_duration(800.0, buddy::Speed::Normal) - 800.0 / 900.0).abs() < 1e-9);
        assert!((buddy::flight_duration(10.0, buddy::Speed::Normal) - 0.55).abs() < 1e-9);
        assert!((buddy::flight_duration(5000.0, buddy::Speed::Fast) - 1.2 / 1.6).abs() < 1e-9);
    }
}
