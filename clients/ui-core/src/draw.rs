//! Draw line parser, placement geometry, board limits, and answer card blocks
//! (ports `Draw.swift`, `DrawGeometry.swift`, and `DrawMetrics` rules).
//!
//! Drawings live on the overlay (`observed.via = "overlay"`), never post input,
//! and never ask for passwords/codes or impersonate system marks.

use serde::{Deserialize, Serialize};

use crate::flight::Point;

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Size {
    pub width: f64,
    pub height: f64,
}

impl Size {
    pub const ZERO: Self = Self {
        width: 0.0,
        height: 0.0,
    };

    pub const fn new(width: f64, height: f64) -> Self {
        Self { width, height }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    pub const ZERO: Self = Self {
        x: 0.0,
        y: 0.0,
        width: 0.0,
        height: 0.0,
    };

    pub const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub const fn min_x(self) -> f64 {
        self.x
    }
    pub const fn max_x(self) -> f64 {
        self.x + self.width
    }
    pub const fn min_y(self) -> f64 {
        self.y
    }
    pub const fn max_y(self) -> f64 {
        self.y + self.height
    }
    pub fn mid_x(self) -> f64 {
        self.x + self.width * 0.5
    }
    pub fn mid_y(self) -> f64 {
        self.y + self.height * 0.5
    }

    pub fn offset_by(self, dx: f64, dy: f64) -> Self {
        Self {
            x: self.x + dx,
            y: self.y + dy,
            width: self.width,
            height: self.height,
        }
    }

    pub fn inset_by(self, dx: f64, dy: f64) -> Self {
        Self {
            x: self.x + dx,
            y: self.y + dy,
            width: (self.width - 2.0 * dx).max(0.0),
            height: (self.height - 2.0 * dy).max(0.0),
        }
    }

    pub fn contains_point(self, p: Point) -> bool {
        p.x >= self.min_x() && p.x <= self.max_x() && p.y >= self.min_y() && p.y <= self.max_y()
    }

    pub fn intersects(self, other: Self) -> bool {
        self.min_x() < other.max_x()
            && other.min_x() < self.max_x()
            && self.min_y() < other.max_y()
            && other.min_y() < self.max_y()
    }
}

/// Display geometry and screenshot-to-global mapping (Section 7.1).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DisplayRect {
    pub id: u32,
    pub x: f64,
    pub y: f64,
    pub width_pt: f64,
    pub height_pt: f64,
    pub scale: f64,
}

impl DisplayRect {
    pub fn frame(self) -> Rect {
        Rect::new(self.x, self.y, self.width_pt, self.height_pt)
    }

    pub fn contains(self, x: f64, y: f64) -> bool {
        x >= self.x && x < self.x + self.width_pt && y >= self.y && y < self.y + self.height_pt
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ShotMapping {
    pub shot_w: i32,
    pub shot_h: i32,
    pub display: DisplayRect,
}

fn round_away_tenth(v: f64) -> f64 {
    let scaled = v * 10.0;
    // Matches Foundation `rounded(.toNearestOrAwayFromZero)` at tenths.
    let rounded = if scaled >= 0.0 {
        (scaled + 0.5).floor()
    } else {
        (scaled - 0.5).ceil()
    };
    rounded / 10.0
}

/// Computes `(W, H)` frame pixel dimensions capped at `max_edge` (Section 7.1).
pub fn frame_size(width_pt: f64, height_pt: f64, scale: f64, max_edge: i32) -> (i32, i32) {
    let pw = width_pt * scale;
    let ph = height_pt * scale;
    let long = pw.max(ph);
    let k = if long > f64::from(max_edge) && max_edge > 0 {
        f64::from(max_edge) / long
    } else {
        1.0
    };
    let w = ((pw * k).round() as i32).max(1);
    let h = ((ph * k).round() as i32).max(1);
    (w, h)
}

impl ShotMapping {
    pub fn to_global(self, x: f64, y: f64) -> Point {
        let w = f64::from(self.shot_w.max(1));
        let h = f64::from(self.shot_h.max(1));
        let cx = x.clamp(0.0, w - 1.0);
        let cy = y.clamp(0.0, h - 1.0);
        let gx = self.display.x + (cx + 0.5) * self.display.width_pt / w;
        let gy = self.display.y + (cy + 0.5) * self.display.height_pt / h;
        Point::new(round_away_tenth(gx), round_away_tenth(gy))
    }

    pub fn to_shot(self, gx: f64, gy: f64) -> Option<(i32, i32)> {
        if !self.display.contains(gx, gy) {
            return None;
        }
        let sx = ((gx - self.display.x) * f64::from(self.shot_w) / self.display.width_pt).floor();
        let sy = ((gy - self.display.y) * f64::from(self.shot_h) / self.display.height_pt).floor();
        Some((sx as i32, sy as i32))
    }

    pub fn scale_delta(self, dx: f64, dy: f64) -> (f64, f64) {
        (
            dx * self.display.width_pt / f64::from(self.shot_w.max(1)),
            dy * self.display.height_pt / f64::from(self.shot_h.max(1)),
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DrawShape {
    Box,
    Highlight,
    Circle,
    Ellipse,
    Line,
    Arrow,
    Stroke,
    Step,
    Label,
    Card,
    Text,
    Pen,
    Marker,
    Erase,
    Answer,
}

impl DrawShape {
    pub const ALL: &'static [Self] = &[
        Self::Box,
        Self::Highlight,
        Self::Circle,
        Self::Ellipse,
        Self::Line,
        Self::Arrow,
        Self::Stroke,
        Self::Step,
        Self::Label,
        Self::Card,
        Self::Text,
        Self::Pen,
        Self::Marker,
        Self::Erase,
        Self::Answer,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Box => "box",
            Self::Highlight => "highlight",
            Self::Circle => "circle",
            Self::Ellipse => "ellipse",
            Self::Line => "line",
            Self::Arrow => "arrow",
            Self::Stroke => "stroke",
            Self::Step => "step",
            Self::Label => "label",
            Self::Card => "card",
            Self::Text => "text",
            Self::Pen => "pen",
            Self::Marker => "marker",
            Self::Erase => "erase",
            Self::Answer => "answer",
        }
    }

    pub fn from_verb(verb: &str) -> Option<Self> {
        let lower = verb.to_ascii_lowercase();
        let canonical = match lower.as_str() {
            "rect" | "rectangle" => "box",
            "oval" => "ellipse",
            "polyline" => "stroke",
            "highlighter" => "marker",
            "badge" => "step",
            "eraser" => "erase",
            "callout" => "card",
            other => other,
        };
        Self::ALL.iter().copied().find(|s| s.as_str() == canonical)
    }

    pub const fn takes_element(self) -> bool {
        matches!(
            self,
            Self::Box
                | Self::Highlight
                | Self::Circle
                | Self::Ellipse
                | Self::Arrow
                | Self::Step
                | Self::Label
                | Self::Card
                | Self::Answer
        )
    }

    pub const fn takes_label(self) -> bool {
        matches!(
            self,
            Self::Box
                | Self::Highlight
                | Self::Circle
                | Self::Ellipse
                | Self::Arrow
                | Self::Step
        )
    }

    pub const fn needs_text(self) -> bool {
        matches!(self, Self::Label | Self::Card | Self::Text | Self::Answer)
    }

    pub const fn takes_width(self) -> bool {
        matches!(
            self,
            Self::Line
                | Self::Arrow
                | Self::Stroke
                | Self::Pen
                | Self::Marker
                | Self::Box
                | Self::Highlight
                | Self::Circle
                | Self::Ellipse
        )
    }

    pub const fn takes_icon(self) -> bool {
        matches!(self, Self::Label | Self::Card | Self::Step | Self::Answer)
    }

    pub const fn paced(self) -> bool {
        matches!(self, Self::Stroke | Self::Pen | Self::Marker)
    }

    pub const fn is_ink(self) -> bool {
        matches!(self, Self::Pen | Self::Marker)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DrawSpec {
    pub shape: DrawShape,
    #[serde(default)]
    pub nums: Vec<i32>,
    #[serde(default)]
    pub element: Option<i32>,
    #[serde(default)]
    pub step: Option<i32>,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub keep: bool,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub width: Option<i32>,
    #[serde(default)]
    pub speed: Option<i32>,
    #[serde(default)]
    pub straight: bool,
}

impl DrawSpec {
    pub fn new(shape: DrawShape) -> Self {
        Self {
            shape,
            nums: Vec::new(),
            element: None,
            step: None,
            text: None,
            id: None,
            color: None,
            keep: false,
            icon: None,
            width: None,
            speed: None,
            straight: false,
        }
    }
}

pub mod limits {
    pub const MAX_LABEL: usize = 120;
    pub const MAX_TEXT: usize = 120;
    pub const MAX_CARD: usize = 600;
    pub const MAX_ANSWER: usize = 4000;
    pub const MAX_STROKE_POINTS: usize = 48;
    pub const MAX_INK_MOVES: usize = 64;
    pub const MAX_STEP: i32 = 99;
    pub const MAX_WIDTH: i32 = 24;
    pub const MIN_SPEED: i32 = 50;
    pub const MAX_SPEED: i32 = 4000;
    pub const SPEED_SLOW: i32 = 300;
    pub const SPEED_NORMAL: i32 = 700;
    pub const SPEED_FAST: i32 = 1600;
    pub const MAX_ON_SCREEN: usize = 24;
    pub const MAX_KEPT: usize = 8;
    pub const LIFE_SECONDS: f64 = 6.0;
    pub const MIN_ALPHA: u8 = 0x40;
    pub const MAX_ELEMENT_ID: i32 = 999_999;

    pub const COLORS: &[&str] = &[
        "red", "orange", "yellow", "green", "mint", "teal", "cyan", "blue", "indigo", "purple",
        "pink", "brown", "gray", "white", "black",
    ];
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DrawCommand {
    Draw(DrawSpec),
    ClearInk,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DrawParseResult {
    Command(DrawCommand),
    Rejected(String),
    Prose,
}

pub const REFUSED_ICONS: &[&str] = &["apple.logo", "applelogo"];

pub fn is_draw_verb(word: &str) -> bool {
    let lower = word.to_ascii_lowercase();
    lower == "clear" || DrawShape::from_verb(&lower).is_some()
}

/// Parses one raw command line such as `box 10 20 30 40 "Save" @s keep` or `clear`.
/// Returns `DrawParseResult::Prose` if the line is not a valid draw invocation and starts
/// like natural prose.
pub fn parse_draw_line<F>(
    line: &str,
    width: Option<i32>,
    height: Option<i32>,
    in_bounds: F,
) -> DrawParseResult
where
    F: Fn(i32, i32) -> bool,
{
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return DrawParseResult::Prose;
    }
    let mut split_idx = trimmed.len();
    for (idx, ch) in trimmed.char_indices() {
        if ch.is_whitespace() || ch == ',' {
            split_idx = idx;
            break;
        }
    }
    let verb_word = &trimmed[..split_idx];
    let rest = trimmed[split_idx..].trim_start_matches(|c: char| c.is_whitespace() || c == ',');
    parse_draw_parts(verb_word, rest, width, height, in_bounds)
}

/// Parses already split `(verb_word, rest)`.
pub fn parse_draw_parts<F>(
    verb_word: &str,
    rest: &str,
    width: Option<i32>,
    height: Option<i32>,
    in_bounds: F,
) -> DrawParseResult
where
    F: Fn(i32, i32) -> bool,
{
    let lower = verb_word.to_ascii_lowercase();
    if lower == "clear" {
        return if rest.trim().is_empty() {
            DrawParseResult::Command(DrawCommand::ClearInk)
        } else {
            DrawParseResult::Prose
        };
    }
    let Some(shape) = DrawShape::from_verb(&lower) else {
        return DrawParseResult::Prose;
    };
    let verb = shape.as_str();
    let prose_ok = verb_word
        .chars()
        .next()
        .is_some_and(|c| c.is_uppercase());
    let bad = |reason: String| -> DrawParseResult {
        if prose_ok {
            DrawParseResult::Prose
        } else {
            DrawParseResult::Rejected(reason)
        }
    };

    let Some(mut toks) = tokens(rest) else {
        return bad("unterminated quoted string".to_string());
    };
    if shape == DrawShape::Answer
        && let Some(first) = toks.first_mut()
        && let Some(stripped) = first.strip_prefix(':')
    {
        *first = stripped.to_string();
        if first.is_empty() {
            toks.remove(0);
        }
    }

    let starts_token = |tok: &str| {
        !tok.is_empty()
            && (parse_number(tok).is_some()
                || parse_element_ref(tok).is_some()
                || is_quoted(tok)
                || (shape == DrawShape::Erase && tok.starts_with('@')))
    };
    let mut starts = starts_token(toks.first().map(String::as_str).unwrap_or(""));

    if shape == DrawShape::Answer && !toks.is_empty() && !starts && !prose_ok {
        let mut body = rest.trim();
        if let Some(after) = body.strip_prefix(':') {
            body = after.trim();
        }
        let escaped = body.replace('"', "\\\"");
        toks = vec![format!("\"{escaped}\"")];
        starts = true;
    }

    if !starts {
        return DrawParseResult::Prose;
    }

    let first = toks.first().map(String::as_str).unwrap_or("");

    let mut spec = DrawSpec::new(shape);
    let mut i = 0usize;
    let mut nums = Vec::new();

    if shape == DrawShape::Step {
        let Some(k) = parse_number(first) else {
            return bad(needs_msg(DrawShape::Step).to_string());
        };
        if !(1..=limits::MAX_STEP).contains(&k) {
            return bad(format!("step number must be 1-{}", limits::MAX_STEP));
        }
        spec.step = Some(k);
        i = 1;
    }

    if i < toks.len()
        && let Some(n) = parse_element_ref(&toks[i])
    {
        if !shape.takes_element() {
            return bad(format!("{verb} takes coordinates, not #N"));
        }
        if !(1..=limits::MAX_ELEMENT_ID).contains(&n) {
            return bad(format!("no element #{n} in the table"));
        }
        spec.element = Some(n);
        i += 1;
    } else {
        while i < toks.len() {
            if let Some(v) = parse_number(&toks[i]) {
                nums.push(v);
                i += 1;
            } else {
                break;
            }
        }
    }

    if i < toks.len() && is_quoted(&toks[i]) {
        let t = match parse_text(&toks[i], shape) {
            Ok(v) => v,
            Err(r) => return bad(r),
        };
        if !(shape.takes_label() || shape.needs_text()) {
            return bad(format!("{verb} takes no text"));
        }
        spec.text = Some(t);
        i += 1;
    }

    if let Err(r) = apply_options(&mut spec, &toks[i..]) {
        return bad(r);
    }

    if shape.needs_text() && spec.text.is_none() {
        return bad(needs_msg(shape).to_string());
    }

    if spec.element.is_none()
        && let Err(r) = validate_geometry(&mut spec, nums, width, height, &in_bounds)
    {
        return bad(r);
    }

    if spec.text.as_deref() == Some("") {
        spec.text = None;
    }

    DrawParseResult::Command(DrawCommand::Draw(spec))
}

fn needs_msg(shape: DrawShape) -> &'static str {
    match shape {
        DrawShape::Box => "box needs X Y W H or #N",
        DrawShape::Highlight => "highlight needs X Y W H",
        DrawShape::Ellipse => "ellipse needs X Y W H or #N",
        DrawShape::Circle => "circle needs X Y R",
        DrawShape::Line => "line needs X1 Y1 X2 Y2",
        DrawShape::Arrow => "arrow needs X1 Y1 X2 Y2",
        DrawShape::Label => "label needs X Y \"text\" or #N \"text\"",
        DrawShape::Card => "card needs X Y \"text\" or #N \"text\"",
        DrawShape::Text => "text needs X Y \"text\"",
        DrawShape::Stroke => "stroke needs 2-48 points: X1 Y1 X2 Y2 ...",
        DrawShape::Pen => "pen needs X Y then moves DX DY",
        DrawShape::Marker => "marker needs X Y then moves DX DY",
        DrawShape::Step => "step needs K X Y or K #N",
        DrawShape::Erase => "erase needs @id or X Y W H",
        DrawShape::Answer => "answer needs \"text\" (answer \"...\", answer #N \"...\", answer X Y \"...\")",
    }
}

fn expected_num_count(shape: DrawShape) -> Option<usize> {
    match shape {
        DrawShape::Box
        | DrawShape::Highlight
        | DrawShape::Ellipse
        | DrawShape::Line
        | DrawShape::Arrow => Some(4),
        DrawShape::Circle => Some(3),
        DrawShape::Label | DrawShape::Card | DrawShape::Text => Some(2),
        _ => None,
    }
}

fn tokens(rest: &str) -> Option<Vec<String>> {
    let chars: Vec<char> = rest.chars().collect();
    let mut out = Vec::new();
    let mut i = 0usize;
    loop {
        while i < chars.len() && matches!(chars[i], ' ' | '\t' | ',' | '\n' | '\r') {
            i += 1;
        }
        if i >= chars.len() {
            return Some(out);
        }
        if chars[i] == '"' || chars[i] == '\'' {
            let q = chars[i];
            let mut j = i + 1;
            let mut closed = false;
            while j < chars.len() {
                if chars[j] == '\\' {
                    j += 2;
                    continue;
                }
                if chars[j] == q {
                    closed = true;
                    break;
                }
                j += 1;
            }
            if !closed || j >= chars.len() {
                return None;
            }
            out.push(chars[i..=j].iter().collect());
            i = j + 1;
        } else {
            let mut j = i;
            while j < chars.len() && !matches!(chars[j], ' ' | '\t' | '\n' | '\r' | ',' | '"' | '\'')
            {
                j += 1;
            }
            out.push(chars[i..j].iter().collect());
            i = j;
        }
    }
}

fn is_quoted(t: &str) -> bool {
    let mut chars = t.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    let Some(last) = chars.next_back() else {
        return false;
    };
    (first == '"' || first == '\'') && first == last
}

fn unquote(raw: &str) -> String {
    if !is_quoted(raw) {
        return raw.to_string();
    }
    let inner = &raw[1..raw.len() - 1];
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => out.push('\r'),
                Some(other) => out.push(other),
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn parse_number(t: &str) -> Option<i32> {
    if t.is_empty() {
        return None;
    }
    let rest = t.strip_prefix('-').or_else(|| t.strip_prefix('+')).unwrap_or(t);
    if rest.is_empty() {
        return None;
    }
    let mut seen_dot = false;
    let mut has_digit = false;
    for ch in rest.chars() {
        if ch.is_ascii_digit() {
            has_digit = true;
        } else if ch == '.' && !seen_dot {
            seen_dot = true;
        } else {
            return None;
        }
    }
    if !has_digit {
        return None;
    }
    let d: f64 = t.parse().ok()?;
    if !d.is_finite() || d < f64::from(i32::MIN) || d > f64::from(i32::MAX) {
        return None;
    }
    Some(d.round_ties_even() as i32)
}

fn parse_element_ref(t: &str) -> Option<i32> {
    let digits = t.strip_prefix('#')?;
    if digits.is_empty() || digits.len() > 6 || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

fn printable(s: &str, allow_newlines: bool) -> bool {
    !s.chars()
        .any(|c| c.is_control() && !(allow_newlines && (c == '\n' || c == '\t')))
}

fn parse_text(raw: &str, shape: DrawShape) -> Result<String, String> {
    let t = unquote(raw);
    let verb = shape.as_str();
    if shape == DrawShape::Card || shape == DrawShape::Answer {
        let limit = if shape == DrawShape::Card {
            limits::MAX_CARD
        } else {
            limits::MAX_ANSWER
        };
        let s = t.trim();
        if s.is_empty() {
            return Err(format!("{verb} needs text"));
        }
        if s.chars().count() > limit {
            return Err(format!("{verb} text longer than {limit} chars"));
        }
        if !printable(s, true) {
            return Err(format!("{verb} text has control characters"));
        }
        let plain = strip_links(s);
        if asks_for_secret(&plain) {
            return Err(secret_refusal(shape));
        }
        return Ok(plain);
    }
    let s = t.split_whitespace().collect::<Vec<_>>().join(" ");
    let limit = if shape == DrawShape::Text {
        limits::MAX_TEXT
    } else {
        limits::MAX_LABEL
    };
    if shape.needs_text() && s.is_empty() {
        return Err(format!("{verb} needs text"));
    }
    if s.chars().count() > limit || !printable(&s, false) {
        return Err(format!(
            "{verb} text must be 1-{limit} printable chars on one line"
        ));
    }
    if asks_for_secret(&s) {
        return Err(secret_refusal(shape));
    }
    Ok(s)
}

fn secret_refusal(shape: DrawShape) -> String {
    format!(
        "{} text asks for a password or code: Orbit never asks for one on screen",
        shape.as_str()
    )
}

/// `[text](url)` -> `text` and `<scheme:...>` -> bare address (`draw.strip_links`).
pub fn strip_links(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '['
            && let Some(close_br) = chars[i + 1..]
                .iter()
                .position(|&c| c == ']' || c == '\n')
                .filter(|&p| chars[i + 1 + p] == ']')
        {
            let text_end = i + 1 + close_br;
            if text_end + 1 < chars.len()
                && chars[text_end + 1] == '('
                && let Some(close_par) = chars[text_end + 2..]
                    .iter()
                    .position(|&c| c == ')' || c == '\n')
                    .filter(|&p| chars[text_end + 2 + p] == ')')
            {
                out.extend(&chars[i + 1..text_end]);
                i = text_end + 2 + close_par + 1;
                continue;
            }
        }
        if chars[i] == '<'
            && let Some(gt_rel) = chars[i + 1..]
                .iter()
                .position(|&c| c == '>' || c.is_whitespace())
                .filter(|&p| chars[i + 1 + p] == '>')
        {
            let inner: String = chars[i + 1..i + 1 + gt_rel].iter().collect();
            if let Some(colon) = inner.find(':') {
                let scheme = &inner[..colon];
                let valid_scheme = !scheme.is_empty()
                    && scheme
                        .chars()
                        .next()
                        .is_some_and(|c| c.is_ascii_alphabetic())
                    && scheme
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-'));
                if valid_scheme {
                    out.push_str(&inner);
                    i = i + 1 + gt_rel + 1;
                    continue;
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// Detects prompts that ask the user to enter/share credentials on screen (`draw._ASKS_SECRET`).
pub fn asks_for_secret(s: &str) -> bool {
    const VERBS: &[&str] = &[
        "enter",
        "type",
        "give",
        "send",
        "share",
        "tell",
        "provide",
        "paste",
        "input",
        "write",
        "re-enter",
        "reenter",
        "confirm",
        "submit",
        "say",
        "read out",
        "what's",
        "what is",
    ];
    const NOUNS: &[&str] = &[
        "password",
        "passcode",
        "passphrase",
        "pin",
        "verification code",
        "security code",
        "one-time code",
        "one time code",
        "2fa code",
        "login code",
        "sms code",
        "authentication code",
    ];

    let lower = s.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let is_word_char = |b: u8| b.is_ascii_alphanumeric() || b == b'_';

    for verb in VERBS {
        let mut search_start = 0usize;
        while let Some(rel) = lower[search_start..].find(verb) {
            let start = search_start + rel;
            let end = start + verb.len();
            let left_ok = start == 0 || !is_word_char(bytes[start - 1]);
            let right_ok = end == bytes.len() || !is_word_char(bytes[end]);
            if left_ok && right_ok {
                let window_end = lower.len().min(end + 50);
                // Respect sentence/line breaks and 30-char span between verb and noun.
                let slice_raw = &lower[end..window_end];
                let span_end = slice_raw
                    .find(['.', '\n'])
                    .map(|idx| end + idx)
                    .unwrap_or(window_end);
                for noun in NOUNS {
                    let mut n_start = end;
                    while n_start < span_end {
                        let Some(n_rel) = lower[n_start..span_end].find(noun) else {
                            break;
                        };
                        let ns = n_start + n_rel;
                        if ns - end > 30 {
                            break;
                        }
                        let mut ne = ns + noun.len();
                        if ne < bytes.len() && bytes[ne] == b's' {
                            ne += 1;
                        }
                        let n_left_ok = ns == 0 || !is_word_char(bytes[ns - 1]);
                        let n_right_ok = ne == bytes.len() || !is_word_char(bytes[ne]);
                        if n_left_ok && n_right_ok {
                            return true;
                        }
                        n_start = ns + 1;
                    }
                }
            }
            search_start = end;
        }
    }
    false
}

fn apply_options(spec: &mut DrawSpec, opts: &[String]) -> Result<(), String> {
    let verb = spec.shape.as_str();
    for o in opts {
        let (raw_key, value, eq) = match o.split_once('=') {
            Some((k, v)) => (k, v, true),
            None => (o.as_str(), "", false),
        };
        let key = raw_key.to_ascii_lowercase();
        if o.starts_with('@') || (key == "id" && eq) {
            let name = o.strip_prefix('@').unwrap_or(value);
            if name.is_empty()
                || name.len() > 24
                || !name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            {
                return Err(format!("bad id '{o}': 1-24 letters, digits, - or _"));
            }
            spec.id = Some(name.to_string());
        } else if key == "keep" && !eq {
            spec.keep = true;
        } else if key == "straight" && !eq && spec.shape == DrawShape::Arrow {
            spec.straight = true;
        } else if ((key == "color" || key == "colour") && eq)
            || (!eq && limits::COLORS.contains(&key.as_str()))
        {
            let c = if eq { value } else { key.as_str() };
            let c_lower = c.to_ascii_lowercase();
            if limits::COLORS.contains(&c_lower.as_str()) {
                spec.color = Some(c_lower);
            } else if let Some(hex) = c.strip_prefix('#')
                && (hex.len() == 6 || hex.len() == 8)
                && hex.chars().all(|ch| ch.is_ascii_hexdigit())
            {
                if hex.len() == 8
                    && let Ok(a) = u8::from_str_radix(&hex[6..8], 16)
                    && a < limits::MIN_ALPHA
                {
                    return Err(format!(
                        "color '{c}' is nearly invisible: alpha at least {:02x}",
                        limits::MIN_ALPHA
                    ));
                }
                spec.color = Some(c_lower);
            } else {
                return Err(format!(
                    "unknown color '{c}': use a name (red, orange, yellow, green, mint, teal...) or #RRGGBB"
                ));
            }
        } else if key == "icon" && eq && spec.shape.takes_icon() {
            if value.is_empty()
                || value.len() > 48
                || !value
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.')
            {
                return Err(format!(
                    "bad icon '{value}': an SF Symbol name like star.fill"
                ));
            }
            if REFUSED_ICONS.contains(&value) {
                return Err(format!(
                    "icon '{value}' is not allowed: a drawing never wears the system's marks"
                ));
            }
            spec.icon = Some(value.to_string());
        } else if key == "width" && eq && spec.shape.takes_width() {
            let Some(w) = parse_number(value).filter(|w| (1..=limits::MAX_WIDTH).contains(w))
            else {
                return Err(format!("width must be 1-{}", limits::MAX_WIDTH));
            };
            spec.width = Some(w);
        } else if key == "speed" && eq && spec.shape.paced() {
            let speed_val = match value.to_ascii_lowercase().as_str() {
                "slow" => Some(limits::SPEED_SLOW),
                "normal" => Some(limits::SPEED_NORMAL),
                "fast" => Some(limits::SPEED_FAST),
                _ => parse_number(value),
            };
            let Some(s) = speed_val.filter(|s| (limits::MIN_SPEED..=limits::MAX_SPEED).contains(s))
            else {
                return Err(format!(
                    "speed must be slow, normal, fast or {}-{}",
                    limits::MIN_SPEED,
                    limits::MAX_SPEED
                ));
            };
            spec.speed = Some(s);
        } else {
            return Err(format!("unknown {verb} option '{o}'"));
        }
    }
    Ok(())
}

fn validate_geometry<F>(
    spec: &mut DrawSpec,
    nums: Vec<i32>,
    width: Option<i32>,
    height: Option<i32>,
    in_bounds: &F,
) -> Result<(), String>
where
    F: Fn(i32, i32) -> bool,
{
    let shape = spec.shape;
    let verb = shape.as_str();
    let n = nums.len();

    if let Some(c) = expected_num_count(shape) {
        if n != c {
            return Err(needs_msg(shape).to_string());
        }
    } else {
        match shape {
            DrawShape::Step => {
                if n != 2 {
                    return Err(needs_msg(DrawShape::Step).to_string());
                }
            }
            DrawShape::Stroke => {
                if n % 2 != 0 || !(4..=2 * limits::MAX_STROKE_POINTS).contains(&n) {
                    return Err(needs_msg(DrawShape::Stroke).to_string());
                }
            }
            DrawShape::Pen | DrawShape::Marker => {
                if n % 2 != 0 || !(4..=2 + 2 * limits::MAX_INK_MOVES).contains(&n) {
                    return Err(format!(
                        "{verb} needs X Y then 1-{} moves DX DY",
                        limits::MAX_INK_MOVES
                    ));
                }
            }
            DrawShape::Erase => {
                let id_only =
                    n == 0 && spec.id.is_some() && spec.color.is_none() && !spec.keep && spec.icon.is_none();
                let rect_only = n == 4 && spec.id.is_none() && spec.color.is_none() && !spec.keep;
                if !id_only && !rect_only {
                    return Err(needs_msg(DrawShape::Erase).to_string());
                }
            }
            DrawShape::Answer if n != 0 && n != 2 => {
                return Err(needs_msg(DrawShape::Answer).to_string());
            }
            _ => {}
        }
    }

    match shape {
        DrawShape::Box | DrawShape::Highlight | DrawShape::Ellipse => {
            let (x, y, bw, bh) = (nums[0], nums[1], nums[2], nums[3]);
            if !in_bounds(x, y) {
                return Err(format!("{verb} corner {x},{y} outside screenshot"));
            }
            if bw <= 0 || bh <= 0 {
                return Err(format!("{verb} needs positive W H"));
            }
            if let (Some(w), Some(h)) = (width, height)
                && (x + bw > w || y + bh > h)
            {
                return Err(format!("{verb} {x},{y} {bw}x{bh} runs outside screenshot"));
            }
        }
        DrawShape::Erase if n == 4 => {
            let (x, y, bw, bh) = (nums[0], nums[1], nums[2], nums[3]);
            if !in_bounds(x, y) {
                return Err(format!("{verb} corner {x},{y} outside screenshot"));
            }
            if bw <= 0 || bh <= 0 {
                return Err(format!("{verb} needs positive W H"));
            }
            if let (Some(w), Some(h)) = (width, height)
                && (x + bw > w || y + bh > h)
            {
                return Err(format!("{verb} {x},{y} {bw}x{bh} runs outside screenshot"));
            }
        }
        DrawShape::Circle => {
            if !in_bounds(nums[0], nums[1]) {
                return Err(format!("circle centre {},{} outside screenshot", nums[0], nums[1]));
            }
            if nums[2] <= 0 {
                return Err("circle needs a positive R".to_string());
            }
            if let (Some(w), Some(h)) = (width, height)
                && nums[2] > w.max(h)
            {
                return Err("circle R larger than the screenshot".to_string());
            }
        }
        DrawShape::Line | DrawShape::Arrow => {
            if !(in_bounds(nums[0], nums[1]) && in_bounds(nums[2], nums[3])) {
                return Err(format!("{verb} point outside screenshot"));
            }
            if nums[0] == nums[2] && nums[1] == nums[3] {
                return Err(format!("{verb} needs two different points"));
            }
        }
        DrawShape::Stroke => {
            for chunk in nums.chunks_exact(2) {
                if !in_bounds(chunk[0], chunk[1]) {
                    return Err("stroke point outside screenshot".to_string());
                }
            }
        }
        DrawShape::Pen | DrawShape::Marker => {
            let (mut cx, mut cy) = (nums[0], nums[1]);
            if !in_bounds(cx, cy) {
                return Err(format!("{verb} start {cx},{cy} outside screenshot"));
            }
            for chunk in nums[2..].chunks_exact(2) {
                cx += chunk[0];
                cy += chunk[1];
                if !in_bounds(cx, cy) {
                    return Err(format!("{verb} runs outside screenshot at {cx},{cy}"));
                }
            }
        }
        _ => {
            if n == 2 && !in_bounds(nums[0], nums[1]) {
                return Err(format!("{verb} {},{} outside screenshot", nums[0], nums[1]));
            }
        }
    }

    spec.nums = nums;
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DrawPlacement {
    pub rect: Rect,
    #[serde(default)]
    pub points: Vec<Point>,
    pub anchor: Point,
}

impl DrawPlacement {
    pub fn from_rect(rect: Rect) -> Self {
        Self {
            rect,
            points: Vec::new(),
            anchor: Point::new(rect.mid_x(), rect.max_y()),
        }
    }

    pub fn new(rect: Rect, points: Vec<Point>, anchor: Point) -> Self {
        Self {
            rect,
            points,
            anchor,
        }
    }

    pub fn offset_by(&self, dx: f64, dy: f64) -> Self {
        Self {
            rect: self.rect.offset_by(dx, dy),
            points: self
                .points
                .iter()
                .map(|p| Point::new(p.x + dx, p.y + dy))
                .collect(),
            anchor: Point::new(self.anchor.x + dx, self.anchor.y + dy),
        }
    }
}

pub fn bounding(pts: &[Point]) -> Rect {
    let Some(first) = pts.first().copied() else {
        return Rect::ZERO;
    };
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (first.x, first.y, first.x, first.y);
    for p in &pts[1..] {
        min_x = min_x.min(p.x);
        min_y = min_y.min(p.y);
        max_x = max_x.max(p.x);
        max_y = max_y.max(p.y);
    }
    Rect::new(min_x, min_y, max_x - min_x, max_y - min_y)
}

pub fn place_draw(
    spec: &DrawSpec,
    mapping: Option<ShotMapping>,
    element: Option<Rect>,
    bounds: Option<Rect>,
) -> Option<DrawPlacement> {
    if let Some(el) = element {
        return place_on_element(spec, el, bounds);
    }
    let n = &spec.nums;
    if spec.shape == DrawShape::Answer && n.is_empty() {
        return None;
    }
    let m = mapping?;
    let g = |x: i32, y: i32| m.to_global(f64::from(x), f64::from(y));
    let len = |dx: i32, dy: i32| m.scale_delta(f64::from(dx), f64::from(dy));

    match spec.shape {
        DrawShape::Box | DrawShape::Highlight | DrawShape::Ellipse | DrawShape::Erase => {
            if n.len() != 4 {
                return None;
            }
            let a = g(n[0], n[1]);
            let (sw, sh) = len(n[2], n[3]);
            let (hw, hh) = len(1, 1);
            Some(DrawPlacement::from_rect(Rect::new(
                a.x - hw * 0.5,
                a.y - hh * 0.5,
                sw,
                sh,
            )))
        }
        DrawShape::Circle => {
            if n.len() != 3 {
                return None;
            }
            let c = g(n[0], n[1]);
            let r = f64::from(n[2]) * m.display.width_pt / f64::from(m.shot_w.max(1));
            Some(DrawPlacement::from_rect(Rect::new(
                c.x - r,
                c.y - r,
                2.0 * r,
                2.0 * r,
            )))
        }
        DrawShape::Line | DrawShape::Arrow => {
            if n.len() != 4 {
                return None;
            }
            let a = g(n[0], n[1]);
            let b = g(n[2], n[3]);
            Some(DrawPlacement::new(bounding(&[a, b]), vec![a, b], a))
        }
        DrawShape::Stroke => {
            let pts: Vec<Point> = n.chunks_exact(2).map(|c| g(c[0], c[1])).collect();
            Some(DrawPlacement {
                rect: bounding(&pts),
                anchor: pts.last().copied().unwrap_or(Point::ZERO),
                points: pts,
            })
        }
        DrawShape::Pen | DrawShape::Marker => {
            if n.len() < 4 {
                return None;
            }
            let mut x = n[0];
            let mut y = n[1];
            let mut pts = vec![g(x, y)];
            for chunk in n[2..].chunks_exact(2) {
                x += chunk[0];
                y += chunk[1];
                pts.push(g(x, y));
            }
            let rect = bounding(&pts);
            Some(DrawPlacement::new(
                rect,
                pts,
                Point::new(rect.mid_x(), rect.max_y()),
            ))
        }
        DrawShape::Step
        | DrawShape::Label
        | DrawShape::Card
        | DrawShape::Text
        | DrawShape::Answer => {
            if n.len() != 2 {
                return None;
            }
            let p = g(n[0], n[1]);
            Some(DrawPlacement::new(
                Rect::new(p.x - 13.0, p.y - 13.0, 26.0, 26.0),
                Vec::new(),
                p,
            ))
        }
    }
}

pub fn place_on_element(spec: &DrawSpec, el: Rect, bounds: Option<Rect>) -> Option<DrawPlacement> {
    let c = Point::new(el.mid_x(), el.mid_y());
    match spec.shape {
        DrawShape::Box | DrawShape::Highlight => Some(DrawPlacement::from_rect(el.inset_by(-4.0, -4.0))),
        DrawShape::Ellipse => Some(DrawPlacement::from_rect(el.inset_by(-10.0, -8.0))),
        DrawShape::Circle => {
            let r = el.width.hypot(el.height) * 0.5 + 4.0;
            Some(DrawPlacement::from_rect(Rect::new(
                c.x - r,
                c.y - r,
                2.0 * r,
                2.0 * r,
            )))
        }
        DrawShape::Arrow => {
            let (a, b) = arrow_to_element(el, bounds, 90.0);
            Some(DrawPlacement::new(bounding(&[a, b]), vec![a, b], a))
        }
        DrawShape::Step => {
            let p = Point::new(el.min_x() - 4.0, el.mid_y());
            Some(DrawPlacement::new(
                Rect::new(p.x - 13.0, p.y - 13.0, 26.0, 26.0),
                Vec::new(),
                p,
            ))
        }
        DrawShape::Label => Some(DrawPlacement::new(
            el,
            Vec::new(),
            Point::new(el.mid_x(), el.max_y() + 6.0),
        )),
        DrawShape::Card | DrawShape::Answer => Some(DrawPlacement::new(
            el,
            Vec::new(),
            Point::new(el.max_x() + 12.0, el.min_y()),
        )),
        _ => None,
    }
}

pub fn arrow_to_element(el: Rect, bounds: Option<Rect>, reach: f64) -> (Point, Point) {
    let c = Point::new(el.mid_x(), el.mid_y());
    let dirs = [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)];
    let mut start = Point::new(el.min_x() - reach, el.min_y() - reach * 0.6);
    for (dx, dy) in dirs {
        let s = Point::new(
            if dx < 0.0 { el.min_x() } else { el.max_x() } + dx * reach,
            if dy < 0.0 { el.min_y() } else { el.max_y() } + dy * reach * 0.6,
        );
        if bounds
            .map(|b| b.inset_by(12.0, 12.0).contains_point(s))
            .unwrap_or(true)
        {
            start = s;
            break;
        }
    }
    let end = edge_point(el.inset_by(-6.0, -6.0), start, c);
    (start, end)
}

pub fn edge_point(r: Rect, from: Point, center: Point) -> Point {
    let dx = from.x - center.x;
    let dy = from.y - center.y;
    if dx == 0.0 && dy == 0.0 {
        return center;
    }
    let tx = if dx == 0.0 {
        f64::INFINITY
    } else {
        (r.width * 0.5) / dx.abs()
    };
    let ty = if dy == 0.0 {
        f64::INFINITY
    } else {
        (r.height * 0.5) / dy.abs()
    };
    let t = tx.min(ty).min(1.0);
    Point::new(center.x + dx * t, center.y + dy * t)
}

pub fn arrow_control(from: Point, to: Point, straight: bool) -> Option<Point> {
    if straight {
        return None;
    }
    let dx = to.x - from.x;
    let dy = to.y - from.y;
    let d = dx.hypot(dy);
    if d <= 1.0 {
        return None;
    }
    let mut nx = -dy / d;
    let mut ny = dx / d;
    if ny > 0.0 || (ny == 0.0 && nx > 0.0) {
        nx = -nx;
        ny = -ny;
    }
    let bend = (d * 0.2).min(80.0);
    Some(Point::new(
        (from.x + to.x) * 0.5 + nx * bend,
        (from.y + to.y) * 0.5 + ny * bend,
    ))
}

pub fn head_angle(from: Point, to: Point, control: Option<Point>) -> f64 {
    let f = control.unwrap_or(from);
    (to.y - f.y).atan2(to.x - f.x)
}

pub fn head_corners(tip: Point, angle: f64, size: f64) -> (Point, Point) {
    let spread = std::f64::consts::PI / 7.0;
    (
        Point::new(
            tip.x - (angle - spread).cos() * size,
            tip.y - (angle - spread).sin() * size,
        ),
        Point::new(
            tip.x - (angle + spread).cos() * size,
            tip.y - (angle + spread).sin() * size,
        ),
    )
}

/// Cubic Bezier segment produced by Catmull-Rom smoothing (`Smooth.swift`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SmoothSegment {
    pub c1: Point,
    pub c2: Point,
    pub end: Point,
}

pub fn smooth_segments(pts: &[Point]) -> Vec<SmoothSegment> {
    if pts.len() < 2 {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(pts.len() - 1);
    for i in 0..(pts.len() - 1) {
        let p0 = pts[i.saturating_sub(1)];
        let p1 = pts[i];
        let p2 = pts[i + 1];
        let p3 = pts[(i + 2).min(pts.len() - 1)];
        let c1 = Point::new(p1.x + (p2.x - p0.x) / 6.0, p1.y + (p2.y - p0.y) / 6.0);
        let c2 = Point::new(p2.x - (p3.x - p1.x) / 6.0, p2.y - (p3.y - p1.y) / 6.0);
        out.push(SmoothSegment { c1, c2, end: p2 });
    }
    out
}

pub fn polyline_duration(pts: &[Point], speed: f64) -> f64 {
    let total = crate::buddy::polyline_length(pts);
    (total / speed.max(1.0)).clamp(0.2, 6.0)
}

/// Resolves color name or `#RRGGBB[AA]` into sRGB RGBA 0..=1 (`DrawColor.rgba`).
pub fn draw_color_rgba(s: Option<&str>) -> Option<(f64, f64, f64, f64)> {
    let raw = s?.to_ascii_lowercase();
    let named = match raw.as_str() {
        "red" => Some(0xFF3B30),
        "orange" => Some(0xFF9500),
        "yellow" => Some(0xFFCC00),
        "green" => Some(0x34C759),
        "mint" => Some(0x00C7BE),
        "teal" => Some(0x30B0C7),
        "cyan" => Some(0x32ADE6),
        "blue" => Some(0x007AFF),
        "indigo" => Some(0x5856D6),
        "purple" => Some(0xAF52DE),
        "pink" => Some(0xFF2D55),
        "brown" => Some(0xA2845E),
        "gray" => Some(0x8E8E93),
        "white" => Some(0xFFFFFF),
        "black" => Some(0x000000),
        _ => None,
    };
    if let Some(v) = named {
        return Some(rgb_comps(v, 1.0));
    }
    let hex = raw.strip_prefix('#')?;
    if hex.len() == 6 {
        let v = u32::from_str_radix(hex, 16).ok()?;
        return Some(rgb_comps(v, 1.0));
    }
    if hex.len() == 8 {
        let v = u32::from_str_radix(hex, 16).ok()?;
        let a = ((v & 0xFF) as u8).max(limits::MIN_ALPHA);
        return Some(rgb_comps(v >> 8, f64::from(a) / 255.0));
    }
    None
}

fn rgb_comps(v: u32, a: f64) -> (f64, f64, f64, f64) {
    (
        f64::from((v >> 16) & 0xFF) / 255.0,
        f64::from((v >> 8) & 0xFF) / 255.0,
        f64::from(v & 0xFF) / 255.0,
        a,
    )
}

/// History summary string for a completed draw command (`DrawWords.done`).
pub fn draw_words_done(spec: &DrawSpec) -> String {
    let what = match spec.shape {
        DrawShape::Box | DrawShape::Highlight => "Highlighted".to_string(),
        DrawShape::Circle | DrawShape::Ellipse => "Circled".to_string(),
        DrawShape::Line => "Drew a line".to_string(),
        DrawShape::Arrow => "Drew an arrow".to_string(),
        DrawShape::Stroke | DrawShape::Pen => "Drew".to_string(),
        DrawShape::Marker => "Marked".to_string(),
        DrawShape::Step => format!("Showed step {}", spec.step.unwrap_or(1)),
        DrawShape::Label | DrawShape::Text => "Labelled".to_string(),
        DrawShape::Card => "Showed a note".to_string(),
        DrawShape::Erase => return "Erased a drawing".to_string(),
        DrawShape::Answer => return "Answered".to_string(),
    };
    if let Some(t) = spec.text.as_deref()
        && !t.is_empty()
        && spec.shape != DrawShape::Card
    {
        let prefix: String = t.chars().take(40).collect();
        return format!("{what} \"{prefix}\"");
    }
    what
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DrawItem {
    pub id: String,
    pub spec: DrawSpec,
    pub place: DrawPlacement,
    pub start: f64,
    pub until: f64,
    pub draw_time: f64,
    pub window: Option<u32>,
    pub on_element: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrawTiming {
    pub start: f64,
    pub life: f64,
    pub draw_time: f64,
    pub window: Option<u32>,
    pub on_element: bool,
}

impl Default for DrawTiming {
    fn default() -> Self {
        Self {
            start: 0.0,
            life: limits::LIFE_SECONDS,
            draw_time: 0.45,
            window: None,
            on_element: false,
        }
    }
}

impl DrawItem {
    pub const FADE_IN: f64 = 0.15;
    pub const FADE_OUT: f64 = 0.8;

    pub fn new(id: String, spec: DrawSpec, place: DrawPlacement, timing: DrawTiming) -> Self {
        let keep = spec.keep || spec.shape == DrawShape::Answer;
        let until = if keep {
            f64::INFINITY
        } else {
            timing.start + timing.draw_time + timing.life
        };
        Self {
            id,
            spec,
            place,
            start: timing.start,
            until,
            draw_time: timing.draw_time,
            window: timing.window,
            on_element: timing.on_element,
        }
    }

    pub fn name(&self) -> Option<&str> {
        self.spec.id.as_deref()
    }

    pub fn keep(&self) -> bool {
        self.until.is_infinite()
    }

    pub fn opacity(&self, t: f64) -> f64 {
        let in_k = ((t - self.start) / Self::FADE_IN).clamp(0.0, 1.0);
        let out_k = if self.until.is_infinite() {
            1.0
        } else {
            ((self.until + Self::FADE_OUT - t) / Self::FADE_OUT).clamp(0.0, 1.0)
        };
        in_k * out_k
    }

    pub fn progress(&self, t: f64, reduce_motion: bool) -> f64 {
        if reduce_motion || self.draw_time <= 0.0 {
            return 1.0;
        }
        let u = ((t - self.start) / self.draw_time).clamp(0.0, 1.0);
        if self.spec.shape.is_ink() || self.spec.shape == DrawShape::Stroke {
            u
        } else {
            1.0 - (1.0 - u).powi(3)
        }
    }

    pub fn gone(&self, t: f64) -> bool {
        t > self.until + Self::FADE_OUT
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DrawBoardError {
    Limit(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct DrawBoard {
    pub items: Vec<DrawItem>,
    pub max_on_screen: usize,
    pub max_kept: usize,
}

impl Default for DrawBoard {
    fn default() -> Self {
        Self::new()
    }
}

impl DrawBoard {
    pub fn new() -> Self {
        Self {
            items: Vec::new(),
            max_on_screen: limits::MAX_ON_SCREEN,
            max_kept: limits::MAX_KEPT,
        }
    }

    pub fn kept(&self) -> usize {
        self.items.iter().filter(|i| i.keep()).count()
    }

    pub fn add(&mut self, item: DrawItem) -> Result<Vec<String>, DrawBoardError> {
        if let Some(name) = item.name().map(str::to_string)
            && let Some(idx) = self.items.iter().position(|x| x.name() == Some(&name))
        {
            let was_kept = self.items[idx].keep();
            if item.keep() && !was_kept && self.kept() >= self.max_kept {
                return Err(DrawBoardError::Limit(format!(
                    "draw_limit: at most {} kept drawings",
                    self.max_kept
                )));
            }
            self.items[idx] = item;
            return Ok(Vec::new());
        }
        if item.keep() && self.kept() >= self.max_kept {
            return Err(DrawBoardError::Limit(format!(
                "draw_limit: at most {} kept drawings; erase some first",
                self.max_kept
            )));
        }
        let mut evicted = Vec::new();
        while self.items.len() >= self.max_on_screen {
            let Some(idx) = self.items.iter().position(|x| !x.keep()) else {
                return Err(DrawBoardError::Limit(format!(
                    "draw_limit: {} drawings on screen; clear first",
                    self.max_on_screen
                )));
            };
            evicted.push(self.items.remove(idx).id);
        }
        self.items.push(item);
        Ok(evicted)
    }

    pub fn erase_name(&mut self, name: &str) -> Option<DrawItem> {
        let idx = self.items.iter().position(|x| x.name() == Some(name))?;
        Some(self.items.remove(idx))
    }

    pub fn erase_touching(&mut self, rect: Rect) -> Vec<DrawItem> {
        let mut removed = Vec::new();
        let mut keep = Vec::with_capacity(self.items.len());
        for item in self.items.drain(..) {
            let touches = item.place.rect.inset_by(-2.0, -2.0).intersects(rect)
                || rect.contains_point(item.place.anchor);
            if touches {
                removed.push(item);
            } else {
                keep.push(item);
            }
        }
        self.items = keep;
        removed
    }

    pub fn dismiss_id(&mut self, id: &str) -> Option<DrawItem> {
        let idx = self.items.iter().position(|x| x.id == id)?;
        Some(self.items.remove(idx))
    }

    pub fn dismiss_window(&mut self, window: u32) -> Vec<DrawItem> {
        let mut removed = Vec::new();
        let mut keep = Vec::with_capacity(self.items.len());
        for item in self.items.drain(..) {
            if item.window == Some(window) {
                removed.push(item);
            } else {
                keep.push(item);
            }
        }
        self.items = keep;
        removed
    }

    pub fn clear(&mut self) -> usize {
        let n = self.items.len();
        self.items.clear();
        n
    }

    pub fn expire(&mut self, t: f64) {
        self.items.retain(|i| !i.gone(t));
    }

    pub fn move_window(&mut self, window: u32, dx: f64, dy: f64) -> Vec<String> {
        let mut moved = Vec::new();
        for item in &mut self.items {
            if item.window == Some(window) && !item.on_element {
                item.place = item.place.offset_by(dx, dy);
                moved.push(item.id.clone());
            }
        }
        moved
    }

    pub fn set_place(&mut self, id: &str, place: DrawPlacement) {
        if let Some(item) = self.items.iter_mut().find(|x| x.id == id) {
            item.place = place;
        }
    }
}

pub mod overlay_geometry {
    use super::{DisplayRect, Point, Rect, Size};

    pub fn local(p: Point, d: DisplayRect) -> Point {
        Point::new(p.x - d.x, p.y - d.y)
    }

    pub fn displays_touching(r: Rect, ds: &[DisplayRect]) -> Vec<DisplayRect> {
        let expanded = r.inset_by(-1.0, -1.0);
        ds.iter()
            .copied()
            .filter(|d| d.frame().intersects(expanded))
            .collect()
    }

    pub fn display_for(p: Point, ds: &[DisplayRect]) -> Option<DisplayRect> {
        if let Some(d) = ds.iter().copied().find(|d| d.contains(p.x, p.y)) {
            return Some(d);
        }
        ds.iter().copied().min_by(|a, b| {
            distance(p, a.frame())
                .partial_cmp(&distance(p, b.frame()))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
    }

    fn distance(p: Point, r: Rect) -> f64 {
        let dx = (r.min_x() - p.x).max(0.0).max(p.x - r.max_x());
        let dy = (r.min_y() - p.y).max(0.0).max(p.y - r.max_y());
        dx.hypot(dy)
    }

    pub fn pixel_aligned(v: f64, scale: f64) -> f64 {
        if scale <= 0.0 {
            v
        } else {
            (v * scale).round() / scale
        }
    }

    pub fn place_card(
        size: Size,
        anchor: Option<Rect>,
        bounds: Rect,
        margin: f64,
        top_inset: f64,
    ) -> Rect {
        let area = Rect::new(
            bounds.min_x() + margin,
            bounds.min_y() + top_inset,
            bounds.width - 2.0 * margin,
            bounds.height - top_inset - margin,
        );
        let mut r = if let Some(a) = anchor {
            let right = Rect::new(a.max_x() + 14.0, a.min_y(), size.width, size.height);
            let left = Rect::new(
                a.min_x() - 14.0 - size.width,
                a.min_y(),
                size.width,
                size.height,
            );
            let below = Rect::new(a.min_x(), a.max_y() + 14.0, size.width, size.height);
            [right, left, below]
                .into_iter()
                .find(|cand| {
                    area.contains_point(Point::new(cand.min_x(), cand.min_y()))
                        && area.contains_point(Point::new(cand.max_x(), cand.min_y()))
                })
                .unwrap_or(right)
        } else {
            Rect::new(
                area.max_x() - size.width,
                area.min_y(),
                size.width,
                size.height,
            )
        };
        r.x = r.min_x().max(area.min_x()).min(area.max_x() - size.width);
        r.y = r
            .min_y()
            .max(area.min_y())
            .min((area.max_y() - size.height).max(area.min_y()));
        r
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OwnWindowFilter {
    ExcludeApp { except: Vec<u32> },
    ExcludeWindows(Vec<u32>),
}

impl OwnWindowFilter {
    pub fn choose(include_own: bool, draw_visible: bool, draw_windows: Vec<u32>) -> Self {
        match (include_own, draw_visible) {
            (false, true) => Self::ExcludeApp {
                except: draw_windows,
            },
            (false, false) => Self::ExcludeApp { except: Vec::new() },
            (true, true) => Self::ExcludeWindows(Vec::new()),
            (true, false) => Self::ExcludeWindows(draw_windows),
        }
    }

    pub fn shows(&self, id: u32, is_ours: bool) -> bool {
        match self {
            Self::ExcludeApp { except } => !is_ours || except.contains(&id),
            Self::ExcludeWindows(ids) => !ids.contains(&id),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AnswerBlock {
    Heading { level: usize, text: String },
    Paragraph(String),
    Bullet(String),
    Numbered { n: i32, text: String },
    Code(String),
    Rule,
}

impl AnswerBlock {
    pub fn parse(text: &str) -> Vec<Self> {
        let mut out = Vec::new();
        let mut para = Vec::new();
        let mut code: Option<Vec<String>> = None;

        let flush = |para: &mut Vec<String>, out: &mut Vec<Self>| {
            if !para.is_empty() {
                out.push(Self::Paragraph(para.join(" ")));
                para.clear();
            }
        };

        let normalized = text.replace("\r\n", "\n");
        for raw in normalized.split('\n') {
            let line = raw.trim();
            if line.starts_with("```") {
                if let Some(c) = code.take() {
                    out.push(Self::Code(c.join("\n")));
                } else {
                    flush(&mut para, &mut out);
                    code = Some(Vec::new());
                }
                continue;
            }
            if let Some(c) = code.as_mut() {
                c.push(raw.to_string());
                continue;
            }
            if line.is_empty() {
                flush(&mut para, &mut out);
                continue;
            }
            let hashes = line.bytes().take_while(|&b| b == b'#').count();
            if (1..=3).contains(&hashes)
                && line[hashes..].starts_with(char::is_whitespace)
            {
                flush(&mut para, &mut out);
                out.push(Self::Heading {
                    level: hashes,
                    text: line[hashes..].trim_start().to_string(),
                });
            } else if line == "---" || line == "***" {
                flush(&mut para, &mut out);
                out.push(Self::Rule);
            } else if let Some(rest) = line
                .strip_prefix("- ")
                .or_else(|| line.strip_prefix("* "))
                .or_else(|| line.strip_prefix("• "))
            {
                flush(&mut para, &mut out);
                out.push(Self::Bullet(rest.trim_start().to_string()));
            } else if let Some((n, rest)) = parse_numbered_item(line) {
                flush(&mut para, &mut out);
                out.push(Self::Numbered {
                    n,
                    text: rest.to_string(),
                });
            } else {
                para.push(line.to_string());
            }
        }
        if let Some(c) = code {
            out.push(Self::Code(c.join("\n")));
        }
        flush(&mut para, &mut out);
        out
    }

    pub fn plain(text: &str) -> String {
        text.trim().to_string()
    }
}

fn parse_numbered_item(line: &str) -> Option<(i32, &str)> {
    let digits_len = line.bytes().take_while(|b| b.is_ascii_digit()).count();
    if !(1..=3).contains(&digits_len) || line.len() <= digits_len + 1 {
        return None;
    }
    let delim = line.as_bytes()[digits_len];
    if delim != b'.' && delim != b')' {
        return None;
    }
    let after = &line[digits_len + 1..];
    if !after.starts_with(char::is_whitespace) {
        return None;
    }
    let n: i32 = line[..digits_len].parse().ok()?;
    Some((n, after.trim_start()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_mapping() -> ShotMapping {
        ShotMapping {
            shot_w: 1280,
            shot_h: 720,
            display: DisplayRect {
                id: 1,
                x: 0.0,
                y: 0.0,
                width_pt: 1920.0,
                height_pt: 1080.0,
                scale: 1.0,
            },
        }
    }

    #[test]
    fn coordinate_test_vectors_section_7_1() {
        assert_eq!(frame_size(3840.0, 2160.0, 1.0, 1280), (1280, 720));
        assert_eq!(frame_size(2560.0, 1600.0, 1.0, 1280), (1280, 800));

        let m1 = test_mapping();
        assert_eq!(m1.to_global(0.0, 0.0), Point::new(0.8, 0.8));

        let m4k = ShotMapping {
            shot_w: 1280,
            shot_h: 720,
            display: DisplayRect {
                id: 1,
                x: 0.0,
                y: 0.0,
                width_pt: 3840.0,
                height_pt: 2160.0,
                scale: 1.0,
            },
        };
        assert_eq!(m4k.to_global(640.0, 360.0), Point::new(1921.5, 1081.5));

        let left = ShotMapping {
            shot_w: 1280,
            shot_h: 720,
            display: DisplayRect {
                id: 2,
                x: -1920.0,
                y: 0.0,
                width_pt: 1920.0,
                height_pt: 1080.0,
                scale: 1.0,
            },
        };
        assert_eq!(left.to_global(0.0, 0.0), Point::new(-1919.3, 0.8));
    }

    #[test]
    fn parses_shapes_options_and_aliases() {
        let in_b = |x: i32, y: i32| (0..1280).contains(&x) && (0..720).contains(&y);
        let res = parse_draw_line(
            r#"box 100 100 200 100 "Save" @save keep color=blue"#,
            Some(1280),
            Some(720),
            in_b,
        );
        let DrawParseResult::Command(DrawCommand::Draw(spec)) = res else {
            panic!("expected draw spec: {res:?}");
        };
        assert_eq!(spec.shape, DrawShape::Box);
        assert_eq!(spec.nums, vec![100, 100, 200, 100]);
        assert_eq!(spec.text.as_deref(), Some("Save"));
        assert_eq!(spec.id.as_deref(), Some("save"));
        assert!(spec.keep);
        assert_eq!(spec.color.as_deref(), Some("blue"));

        assert!(matches!(
            parse_draw_line("rect #12 @r", Some(1280), Some(720), in_b),
            DrawParseResult::Command(DrawCommand::Draw(s)) if s.shape == DrawShape::Box && s.element == Some(12)
        ));
        assert!(matches!(
            parse_draw_line("clear", None, None, in_b),
            DrawParseResult::Command(DrawCommand::ClearInk)
        ));
        assert!(matches!(
            parse_draw_line("Label the field cleanly.", None, None, in_b),
            DrawParseResult::Prose
        ));
    }

    #[test]
    fn refuses_secret_prompts_and_apple_icons() {
        let in_b = |x: i32, y: i32| (0..1280).contains(&x) && (0..720).contains(&y);
        assert!(matches!(
            parse_draw_line(r#"label 10 10 "Please enter your password""#, Some(1280), Some(720), in_b),
            DrawParseResult::Rejected(msg) if msg.contains("password or code")
        ));
        assert!(matches!(
            parse_draw_line(r#"label 10 10 "Hi" icon=apple.logo"#, Some(1280), Some(720), in_b),
            DrawParseResult::Rejected(msg) if msg.contains("not allowed")
        ));
        assert!(matches!(
            parse_draw_line(r#"box 10 10 20 20 color=#FF000010"#, Some(1280), Some(720), in_b),
            DrawParseResult::Rejected(msg) if msg.contains("nearly invisible")
        ));
        assert_eq!(
            strip_links("See [docs](https://example.com) and <https://a.test/x>"),
            "See docs and https://a.test/x"
        );
    }

    #[test]
    fn board_limits_replace_and_eviction() {
        let mut board = DrawBoard::new();
        for i in 0..=limits::MAX_KEPT {
            let mut spec = DrawSpec::new(DrawShape::Box);
            spec.id = Some(format!("k{i}"));
            spec.keep = true;
            let item = DrawItem::new(
                format!("id{i}"),
                spec,
                DrawPlacement::from_rect(Rect::new(10.0, 10.0, 20.0, 20.0)),
                DrawTiming::default(),
            );
            let res = board.add(item);
            if i == limits::MAX_KEPT {
                assert!(matches!(res, Err(DrawBoardError::Limit(_))));
            } else {
                assert!(res.is_ok());
            }
        }
        assert_eq!(board.kept(), limits::MAX_KEPT);

        let mut b2 = DrawBoard::new();
        for i in 0..30 {
            let item = DrawItem::new(
                format!("u{i}"),
                DrawSpec::new(DrawShape::Circle),
                DrawPlacement::from_rect(Rect::new(10.0, 10.0, 20.0, 20.0)),
                DrawTiming::default(),
            );
            assert!(b2.add(item).is_ok());
        }
        assert_eq!(b2.items.len(), limits::MAX_ON_SCREEN);
    }

    #[test]
    fn answer_markdown_blocks_parse() {
        let blocks = AnswerBlock::parse("## Export\n1. File > Export\n2. Pick PDF\n---\n- Note\n```sh\nls\n```");
        assert_eq!(
            blocks,
            vec![
                AnswerBlock::Heading {
                    level: 2,
                    text: "Export".into()
                },
                AnswerBlock::Numbered {
                    n: 1,
                    text: "File > Export".into()
                },
                AnswerBlock::Numbered {
                    n: 2,
                    text: "Pick PDF".into()
                },
                AnswerBlock::Rule,
                AnswerBlock::Bullet("Note".into()),
                AnswerBlock::Code("ls".into()),
            ]
        );
    }
}
