//! Direct2D 1.1 + DirectWrite renderer for the Freefall companion overlay & Draw layer.
//! Target DPI is locked to 96.0 so all coordinates use physical pixels (`px = dip * dpi / 96.0`).

use std::f32::consts::PI;
use std::path::Path;

use freefall_ui_core::buddy::{BuddyModel, BuddyState};
use freefall_ui_core::draw::{
    DrawBoard, DrawShape, arrow_control, draw_color_rgba, head_angle, head_corners, smooth_segments,
};
use freefall_ui_core::flight::Point;
use freefall_ui_core::theme::{DynamicColor, Rgba, palette};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D_SIZE_F, D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_BEZIER_SEGMENT, D2D1_COLOR_F,
    D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED, D2D1_FIGURE_END_OPEN,
    D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_LARGE, D2D1_ARC_SIZE_SMALL, D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
    D2D1_BITMAP_OPTIONS_CPU_READ, D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1,
    D2D1_BUFFER_PRECISION_8BPC_UNORM, D2D1_CAP_STYLE_ROUND, D2D1_COLOR_INTERPOLATION_MODE_STRAIGHT,
    D2D1_COLOR_SPACE_SRGB, D2D1_DASH_STYLE_CUSTOM, D2D1_DASH_STYLE_SOLID, D2D1_DEVICE_CONTEXT_OPTIONS_NONE,
    D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_MAP_OPTIONS_READ, D2D1_QUADRATIC_BEZIER_SEGMENT, D2D1_ROUNDED_RECT,
    D2D1_STROKE_STYLE_PROPERTIES1, D2D1_STROKE_TRANSFORM_TYPE_NORMAL, D2D1_SWEEP_DIRECTION_CLOCKWISE,
    D2D1CreateFactory, ID2D1Device, ID2D1DeviceContext, ID2D1Factory1, ID2D1SolidColorBrush, ID2D1StrokeStyle,
};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_10_0, D3D_FEATURE_LEVEL_11_0,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_BOLD,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_MEASURING_MODE_NATURAL,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Dxgi::{IDXGIDevice, IDXGISurface};
use windows::core::{Interface, PCWSTR, w};
use windows_numerics::{Matrix3x2, Vector2};

use super::hit::{MonitorRect, PillLayout, RectF, layout_for_monitor};

pub struct D2dRenderer {
    pub d3d_device: ID3D11Device,
    pub dxgi_device: IDXGIDevice,
    pub d2d_factory: ID2D1Factory1,
    pub d2d_device: ID2D1Device,
    pub dc: ID2D1DeviceContext,
    pub dwrite: IDWriteFactory,
    fmt_label: IDWriteTextFormat,
    fmt_bubble: IDWriteTextFormat,
    fmt_mono_bold: IDWriteTextFormat,
    fmt_glyph: IDWriteTextFormat,
    stroke_round: ID2D1StrokeStyle,
    stroke_dashed: ID2D1StrokeStyle,
}

impl D2dRenderer {
    pub fn new() -> Result<Self, String> {
        let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT;
        let levels = [D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_0];
        let mut d3d_device = None;
        let hr = unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                flags,
                Some(&levels),
                D3D11_SDK_VERSION,
                Some(&mut d3d_device),
                None,
                None,
            )
        };
        if hr.is_err() {
            unsafe {
                D3D11CreateDevice(
                    None,
                    D3D_DRIVER_TYPE_WARP,
                    HMODULE::default(),
                    flags,
                    Some(&levels),
                    D3D11_SDK_VERSION,
                    Some(&mut d3d_device),
                    None,
                    None,
                )
            }
            .map_err(|e| format!("D3D11CreateDevice WARP: {e}"))?;
        }
        let d3d_device = d3d_device.ok_or_else(|| "missing ID3D11Device".to_string())?;
        let dxgi_device: IDXGIDevice = d3d_device.cast().map_err(|e| format!("IDXGIDevice cast: {e}"))?;

        let d2d_factory: ID2D1Factory1 = unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None) }
            .map_err(|e| format!("D2D1CreateFactory: {e}"))?;
        let d2d_device = unsafe { d2d_factory.CreateDevice(&dxgi_device) }
            .map_err(|e| format!("D2D1Factory1::CreateDevice: {e}"))?;
        let dc = unsafe { d2d_device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE) }
            .map_err(|e| format!("CreateDeviceContext: {e}"))?;
        unsafe { dc.SetDpi(96.0, 96.0) };

        let dwrite: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED) }
            .map_err(|e| format!("DWriteCreateFactory: {e}"))?;

        let fmt_label = create_text_format(
            &dwrite,
            w!("Segoe UI"),
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            12.0,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        )?;
        let fmt_bubble = create_text_format(
            &dwrite,
            w!("Segoe UI"),
            DWRITE_FONT_WEIGHT_NORMAL,
            13.0,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        )?;
        let fmt_mono_bold = create_text_format(
            &dwrite,
            w!("Cascadia Mono"),
            DWRITE_FONT_WEIGHT_BOLD,
            11.0,
            DWRITE_TEXT_ALIGNMENT_CENTER,
        )?;
        let fmt_glyph = create_text_format(
            &dwrite,
            w!("Segoe UI"),
            DWRITE_FONT_WEIGHT_BOLD,
            10.5,
            DWRITE_TEXT_ALIGNMENT_CENTER,
        )?;

        let round_props = D2D1_STROKE_STYLE_PROPERTIES1 {
            startCap: D2D1_CAP_STYLE_ROUND,
            endCap: D2D1_CAP_STYLE_ROUND,
            dashCap: D2D1_CAP_STYLE_ROUND,
            dashStyle: D2D1_DASH_STYLE_SOLID,
            transformType: D2D1_STROKE_TRANSFORM_TYPE_NORMAL,
            ..Default::default()
        };
        let stroke_round = unsafe { d2d_factory.CreateStrokeStyle(&round_props, None) }
            .map_err(|e| format!("CreateStrokeStyle round: {e}"))?;

        let dash_props = D2D1_STROKE_STYLE_PROPERTIES1 {
            startCap: D2D1_CAP_STYLE_ROUND,
            endCap: D2D1_CAP_STYLE_ROUND,
            dashCap: D2D1_CAP_STYLE_ROUND,
            dashStyle: D2D1_DASH_STYLE_CUSTOM,
            transformType: D2D1_STROKE_TRANSFORM_TYPE_NORMAL,
            ..Default::default()
        };
        let stroke_dashed = unsafe { d2d_factory.CreateStrokeStyle(&dash_props, Some(&[6.0, 4.0])) }
            .map_err(|e| format!("CreateStrokeStyle dashed: {e}"))?;

        Ok(Self {
            d3d_device,
            dxgi_device,
            d2d_factory,
            d2d_device,
            dc,
            dwrite,
            fmt_label,
            fmt_bubble,
            fmt_mono_bold,
            fmt_glyph,
            stroke_round: stroke_round.into(),
            stroke_dashed: stroke_dashed.into(),
        })
    }

    pub fn bind_dxgi_surface(&self, surface: &IDXGISurface) -> Result<(), String> {
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
            ..Default::default()
        };
        let bitmap = unsafe { self.dc.CreateBitmapFromDxgiSurface(surface, Some(&props)) }
            .map_err(|e| format!("CreateBitmapFromDxgiSurface: {e}"))?;
        unsafe { self.dc.SetTarget(&bitmap) };
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render_monitor(
        &self,
        model: &BuddyModel,
        draw_board: Option<&DrawBoard>,
        monitor: MonitorRect,
        drawing_hits_global: &[RectF],
        dark_mode: bool,
        reduce_motion: bool,
        high_contrast: bool,
    ) -> Result<(), String> {
        let layout = layout_for_monitor(model, monitor, drawing_hits_global);
        let s = monitor.scale();
        let time = model.pose.time_s;

        unsafe {
            self.dc.BeginDraw();
            self.dc.SetTransform(&Matrix3x2::identity());
            self.dc.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));
        }

        self.draw_legacy_inks(model, monitor, s, time, dark_mode);
        if let Some(board) = draw_board {
            self.draw_board_items(board, monitor, s, time, high_contrast, reduce_motion);
        }

        if !reduce_motion {
            let canopy = dyn_color(palette::CANOPY, dark_mode, 1.0);
            for d in &model.pose.trail {
                let lp = monitor.to_local(d.point.x, d.point.y);
                let mut c = canopy;
                c.a = d.opacity as f32;
                if let Ok(b) = self.brush(c) {
                    let r = (d.diameter as f32 * s) * 0.5;
                    unsafe {
                        self.dc.FillEllipse(
                            &D2D1_ELLIPSE {
                                point: Vector2 { X: lp.x, Y: lp.y },
                                radiusX: r,
                                radiusY: r,
                            },
                            &b,
                        );
                    }
                }
            }
        }

        if let Some((rip_pt, rip_t)) = model.ripple {
            let k = ((time - rip_t) / 0.6).max(0.0) as f32;
            let op = (0.7 * (1.0 - k)).max(0.0);
            if op > 0.01 {
                let lp = monitor.to_local(rip_pt.x, rip_pt.y);
                let rad = 13.0 * s * (0.4 + 1.2 * k);
                let c = dyn_color(palette::CANOPY, dark_mode, op);
                if let Ok(b) = self.brush(c) {
                    unsafe {
                        self.dc.DrawEllipse(
                            &D2D1_ELLIPSE {
                                point: Vector2 { X: lp.x, Y: lp.y },
                                radiusX: rad,
                                radiusY: rad,
                            },
                            &b,
                            2.0 * s,
                            None,
                        );
                    }
                }
            }
        }

        if layout.buddy_on_screen {
            self.draw_buddy(model, layout.buddy_box, s, dark_mode, reduce_motion, high_contrast);
            if let Some(bubble) = &layout.bubble {
                self.draw_bubble(bubble, s, dark_mode, high_contrast);
            }
            match &layout.pill {
                PillLayout::Confirm {
                    rect,
                    cancel_rect,
                    now_rect,
                    summary,
                    remaining_s,
                    total_s,
                    hovering,
                } => {
                    self.draw_confirm_pill(
                        *rect,
                        *cancel_rect,
                        *now_rect,
                        summary,
                        *remaining_s,
                        *total_s,
                        *hovering,
                        s,
                        dark_mode,
                        high_contrast,
                    );
                }
                PillLayout::Label {
                    rect,
                    stop_rect,
                    state,
                    text,
                } => {
                    self.draw_label_pill(*rect, *stop_rect, *state, text, time, s, dark_mode, high_contrast);
                }
                PillLayout::None => {}
            }
        }

        unsafe {
            self.dc.SetTransform(&Matrix3x2::identity());
            self.dc.EndDraw(None, None)
        }
        .map_err(|e| format!("D2D EndDraw: {e}"))?;
        Ok(())
    }

    fn brush(&self, c: D2D1_COLOR_F) -> Result<ID2D1SolidColorBrush, ()> {
        unsafe { self.dc.CreateSolidColorBrush(&c, None) }.map_err(|_| ())
    }

    fn draw_legacy_inks(&self, model: &BuddyModel, monitor: MonitorRect, s: f32, time_s: f64, dark_mode: bool) {
        for ink in &model.ink {
            let op = ink.opacity(time_s) as f32;
            if op <= 0.01 {
                continue;
            }
            let c = dyn_color(palette::CANOPY, dark_mode, op);
            let rx = (ink.rect.x - monitor.x as f64) as f32;
            let ry = (ink.rect.y - monitor.y as f64) as f32;
            let rw = ink.rect.w as f32;
            let rh = ink.rect.h as f32;
            match ink.shape.as_str() {
                "circle" => {
                    if let Ok(b) = self.brush(c) {
                        unsafe {
                            self.dc.DrawEllipse(
                                &D2D1_ELLIPSE {
                                    point: Vector2 {
                                        X: rx + rw * 0.5,
                                        Y: ry + rh * 0.5,
                                    },
                                    radiusX: rw * 0.5,
                                    radiusY: rh * 0.5,
                                },
                                &b,
                                3.0 * s,
                                None,
                            );
                        }
                    }
                }
                "highlight" => {
                    let rr = D2D1_ROUNDED_RECT {
                        rect: d2d_rect(rx - 3.0 * s, ry - 3.0 * s, rw + 6.0 * s, rh + 6.0 * s),
                        radiusX: 6.0 * s,
                        radiusY: 6.0 * s,
                    };
                    let mut fill_c = c;
                    fill_c.a = op * 0.14;
                    if let Ok(fb) = self.brush(fill_c) {
                        unsafe { self.dc.FillRoundedRectangle(&rr, &fb) };
                    }
                    if let Ok(sb) = self.brush(c) {
                        unsafe { self.dc.DrawRoundedRectangle(&rr, &sb, 2.5 * s, None) };
                    }
                }
                "arrow" => {
                    if let Some(end) = ink.end {
                        let ex = (end.x - monitor.x as f64) as f32;
                        let ey = (end.y - monitor.y as f64) as f32;
                        self.draw_arrow_segment(rx, ry, ex, ey, c, 3.0 * s, s, false);
                    }
                }
                _ => {
                    let rr = D2D1_ROUNDED_RECT {
                        rect: d2d_rect(rx, ry, rw, rh),
                        radiusX: 6.0 * s,
                        radiusY: 6.0 * s,
                    };
                    if let Ok(b) = self.brush(c) {
                        unsafe {
                            self.dc
                                .DrawRoundedRectangle(&rr, &b, 2.0 * s, Some(&self.stroke_dashed))
                        };
                    }
                }
            }
        }
    }

    fn draw_board_items(
        &self,
        board: &DrawBoard,
        monitor: MonitorRect,
        s: f32,
        time_s: f64,
        high_contrast: bool,
        reduce_motion: bool,
    ) {
        let ox = monitor.x as f64;
        let oy = monitor.y as f64;
        for item in &board.items {
            if item.gone(time_s) {
                continue;
            }
            let op = item.opacity(time_s) as f32;
            if op <= 0.01 {
                continue;
            }
            let color = if let Some((r, g, b, a)) = draw_color_rgba(item.spec.color.as_deref()) {
                D2D1_COLOR_F {
                    r: r as f32,
                    g: g as f32,
                    b: b as f32,
                    a: (a as f32) * op,
                }
            } else {
                dyn_color(palette::CANOPY, false, op)
            };
            let w = item.spec.width.unwrap_or(3) as f32 * s;
            let rect = item.place.rect;
            let x = (rect.x - ox) as f32;
            let y = (rect.y - oy) as f32;
            let rw = rect.width as f32;
            let rh = rect.height as f32;

            match item.spec.shape {
                DrawShape::Box | DrawShape::Highlight => {
                    let rr = D2D1_ROUNDED_RECT {
                        rect: d2d_rect(x, y, rw, rh),
                        radiusX: 6.0 * s,
                        radiusY: 6.0 * s,
                    };
                    if item.spec.shape == DrawShape::Highlight {
                        let mut fc = color;
                        fc.a *= 0.16;
                        if let Ok(fb) = self.brush(fc) {
                            unsafe { self.dc.FillRoundedRectangle(&rr, &fb) };
                        }
                    }
                    if let Ok(sb) = self.brush(color) {
                        unsafe { self.dc.DrawRoundedRectangle(&rr, &sb, w.max(1.5 * s), None) };
                    }
                }
                DrawShape::Circle | DrawShape::Ellipse => {
                    let el = D2D1_ELLIPSE {
                        point: Vector2 {
                            X: x + rw * 0.5,
                            Y: y + rh * 0.5,
                        },
                        radiusX: rw * 0.5,
                        radiusY: rh * 0.5,
                    };
                    if let Ok(sb) = self.brush(color) {
                        unsafe { self.dc.DrawEllipse(&el, &sb, w.max(1.5 * s), None) };
                    }
                }
                DrawShape::Line => {
                    if item.place.points.len() >= 2 {
                        let a = item.place.points[0];
                        let b = item.place.points[1];
                        if let Ok(sb) = self.brush(color) {
                            unsafe {
                                self.dc.DrawLine(
                                    Vector2 {
                                        X: (a.x - ox) as f32,
                                        Y: (a.y - oy) as f32,
                                    },
                                    Vector2 {
                                        X: (b.x - ox) as f32,
                                        Y: (b.y - oy) as f32,
                                    },
                                    &sb,
                                    w,
                                    Some(&self.stroke_round),
                                );
                            }
                        }
                    }
                }
                DrawShape::Arrow => {
                    if item.place.points.len() >= 2 {
                        let a = item.place.points[0];
                        let b = item.place.points[1];
                        self.draw_arrow_segment(
                            (a.x - ox) as f32,
                            (a.y - oy) as f32,
                            (b.x - ox) as f32,
                            (b.y - oy) as f32,
                            color,
                            w,
                            s,
                            !item.spec.straight,
                        );
                    }
                }
                DrawShape::Stroke | DrawShape::Pen | DrawShape::Marker => {
                    let vis = item.progress(time_s, reduce_motion);
                    let pts = &item.place.points;
                    let count = ((pts.len() as f64) * vis).ceil() as usize;
                    let slice: Vec<_> = pts
                        .iter()
                        .take(count.max(2).min(pts.len()))
                        .map(|p| Point::new(p.x - ox, p.y - oy))
                        .collect();
                    let segs = smooth_segments(&slice);
                    if !segs.is_empty()
                        && let Ok(path) = unsafe { self.d2d_factory.CreatePathGeometry() }
                        && let Ok(sink) = unsafe { path.Open() }
                    {
                        unsafe {
                            sink.BeginFigure(
                                Vector2 {
                                    X: slice[0].x as f32,
                                    Y: slice[0].y as f32,
                                },
                                D2D1_FIGURE_BEGIN_HOLLOW,
                            );
                            for seg in &segs {
                                sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                                    point1: Vector2 {
                                        X: seg.c1.x as f32,
                                        Y: seg.c1.y as f32,
                                    },
                                    point2: Vector2 {
                                        X: seg.c2.x as f32,
                                        Y: seg.c2.y as f32,
                                    },
                                    point3: Vector2 {
                                        X: seg.end.x as f32,
                                        Y: seg.end.y as f32,
                                    },
                                });
                            }
                            sink.EndFigure(D2D1_FIGURE_END_OPEN);
                            let _ = sink.Close();
                        }
                        let mut stroke_c = color;
                        if item.spec.shape == DrawShape::Marker {
                            stroke_c.a *= 0.45;
                        }
                        if let Ok(sb) = self.brush(stroke_c) {
                            unsafe { self.dc.DrawGeometry(&path, &sb, w, Some(&self.stroke_round)) };
                        }
                    }
                }
                DrawShape::Step => {
                    let cx = x + rw * 0.5;
                    let cy = y + rh * 0.5;
                    let rad = 12.0 * s;
                    if let Ok(fb) = self.brush(color) {
                        unsafe {
                            self.dc.FillEllipse(
                                &D2D1_ELLIPSE {
                                    point: Vector2 { X: cx, Y: cy },
                                    radiusX: rad,
                                    radiusY: rad,
                                },
                                &fb,
                            );
                        }
                    }
                    if let Ok(wb) = self.brush(D2D1_COLOR_F {
                        r: 1.0,
                        g: 1.0,
                        b: 1.0,
                        a: op,
                    }) {
                        let k = item.spec.step.unwrap_or(1);
                        self.draw_text(
                            &k.to_string(),
                            &self.fmt_mono_bold,
                            RectF::new(cx - rad, cy - rad, rad * 2.0, rad * 2.0),
                            &wb,
                            s,
                        );
                    }
                }
                DrawShape::Label | DrawShape::Text | DrawShape::Card => {
                    let text = item.spec.text.as_deref().unwrap_or("");
                    let box_r = RectF::new(x, y, rw.max(96.0 * s), rh.max(28.0 * s));
                    let rr = D2D1_ROUNDED_RECT {
                        rect: d2d_rect(box_r.x, box_r.y, box_r.w, box_r.h),
                        radiusX: 8.0 * s,
                        radiusY: 8.0 * s,
                    };
                    let bg = D2D1_COLOR_F {
                        r: 0.11,
                        g: 0.12,
                        b: 0.15,
                        a: if high_contrast { op } else { op * 0.92 },
                    };
                    if let Ok(fb) = self.brush(bg) {
                        unsafe { self.dc.FillRoundedRectangle(&rr, &fb) };
                    }
                    if let Ok(sb) = self.brush(color) {
                        unsafe { self.dc.DrawRoundedRectangle(&rr, &sb, 1.5 * s, None) };
                    }
                    if let Ok(tb) = self.brush(D2D1_COLOR_F {
                        r: 1.0,
                        g: 1.0,
                        b: 1.0,
                        a: op,
                    }) {
                        self.draw_text(text, &self.fmt_label, box_r.inset(8.0 * s, 4.0 * s), &tb, s);
                    }
                }
                DrawShape::Answer => {
                    let text = item.spec.text.as_deref().unwrap_or("");
                    let box_r = RectF::new(x, y, rw.max(280.0 * s), rh.max(120.0 * s));
                    let rr = D2D1_ROUNDED_RECT {
                        rect: d2d_rect(box_r.x, box_r.y, box_r.w, box_r.h),
                        radiusX: 12.0 * s,
                        radiusY: 12.0 * s,
                    };
                    if let Ok(fb) = self.brush(D2D1_COLOR_F {
                        r: 1.0,
                        g: 1.0,
                        b: 1.0,
                        a: op * 0.96,
                    }) {
                        unsafe { self.dc.FillRoundedRectangle(&rr, &fb) };
                    }
                    if let Ok(sb) = self.brush(rgba_to_d2d(palette::INK.light, op * 0.20)) {
                        unsafe { self.dc.DrawRoundedRectangle(&rr, &sb, 1.0 * s, None) };
                    }
                    if let Ok(tb) = self.brush(rgba_to_d2d(palette::INK.light, op)) {
                        self.draw_text(text, &self.fmt_bubble, box_r.inset(14.0 * s, 12.0 * s), &tb, s);
                    }
                }
                DrawShape::Erase => {}
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_arrow_segment(
        &self,
        ax: f32,
        ay: f32,
        bx: f32,
        by: f32,
        color: D2D1_COLOR_F,
        stroke_w: f32,
        s: f32,
        curved: bool,
    ) {
        let a_pt = Point::new(ax as f64, ay as f64);
        let b_pt = Point::new(bx as f64, by as f64);
        let ctrl = arrow_control(a_pt, b_pt, !curved);
        let ang = head_angle(a_pt, b_pt, ctrl);
        let head = 13.0 * s;
        let tip = Point::new(bx as f64, by as f64);
        let (left, right) = head_corners(tip, ang, head as f64);
        let shaft_end = Vector2 {
            X: bx - (ang.cos() as f32) * head * 0.55,
            Y: by - (ang.sin() as f32) * head * 0.55,
        };
        if let Ok(sb) = self.brush(color) {
            if let Some(c_pt) = ctrl {
                if let Ok(path) = unsafe { self.d2d_factory.CreatePathGeometry() }
                    && let Ok(sink) = unsafe { path.Open() }
                {
                    unsafe {
                        sink.BeginFigure(Vector2 { X: ax, Y: ay }, D2D1_FIGURE_BEGIN_HOLLOW);
                        sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT {
                            point1: Vector2 {
                                X: c_pt.x as f32,
                                Y: c_pt.y as f32,
                            },
                            point2: shaft_end,
                        });
                        sink.EndFigure(D2D1_FIGURE_END_OPEN);
                        let _ = sink.Close();
                        self.dc.DrawGeometry(&path, &sb, stroke_w, Some(&self.stroke_round));
                    }
                }
            } else {
                unsafe {
                    self.dc.DrawLine(
                        Vector2 { X: ax, Y: ay },
                        shaft_end,
                        &sb,
                        stroke_w,
                        Some(&self.stroke_round),
                    );
                }
            }
            if let Ok(head_path) = unsafe { self.d2d_factory.CreatePathGeometry() }
                && let Ok(sink) = unsafe { head_path.Open() }
            {
                unsafe {
                    sink.BeginFigure(Vector2 { X: bx, Y: by }, D2D1_FIGURE_BEGIN_FILLED);
                    sink.AddLine(Vector2 {
                        X: left.x as f32,
                        Y: left.y as f32,
                    });
                    sink.AddLine(Vector2 {
                        X: right.x as f32,
                        Y: right.y as f32,
                    });
                    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                    let _ = sink.Close();
                    self.dc.FillGeometry(&head_path, &sb, None);
                }
            }
        }
    }

    fn draw_buddy(
        &self,
        model: &BuddyModel,
        box_r: RectF,
        s: f32,
        dark_mode: bool,
        reduce_motion: bool,
        high_contrast: bool,
    ) {
        let state = model.state;
        let pose = &model.pose;
        let cx = box_r.x + (16.0 / 28.0) * box_r.w;
        let cy = box_r.y + (16.0 / 28.0) * box_r.h;
        let total_scale = (pose.scale as f32) * (1.0 + if reduce_motion { 0.0 } else { 0.035 * pose.breath as f32 });
        let tilt = if reduce_motion { 0.0 } else { pose.tilt_deg as f32 };

        let xform = rotation_around(tilt, cx, cy) * scale_around(total_scale, total_scale, cx, cy);
        unsafe { self.dc.SetTransform(&xform) };

        if state == BuddyState::Listening {
            let lv = model.mic_level as f32;
            let ring_r = 11.0 * s;
            let r1 = ring_r * if reduce_motion { 1.3 } else { 1.0 + lv * 0.9 };
            let op1 = if reduce_motion { 0.2 + lv * 0.5 } else { 0.55 };
            if let Ok(b) = self.brush(dyn_color(palette::CANOPY, dark_mode, op1)) {
                unsafe {
                    self.dc.DrawEllipse(
                        &D2D1_ELLIPSE {
                            point: Vector2 { X: cx, Y: cy },
                            radiusX: r1,
                            radiusY: r1,
                        },
                        &b,
                        1.6 * s,
                        None,
                    );
                }
            }
            if !reduce_motion {
                let r2 = ring_r * (1.3 + lv * 1.3);
                if let Ok(b2) = self.brush(dyn_color(palette::CANOPY, dark_mode, 0.22)) {
                    unsafe {
                        self.dc.DrawEllipse(
                            &D2D1_ELLIPSE {
                                point: Vector2 { X: cx, Y: cy },
                                radiusX: r2,
                                radiusY: r2,
                            },
                            &b2,
                            1.2 * s,
                            None,
                        );
                    }
                }
            }
        }

        if let Some(burst_s) = model.burst_start_s {
            let b = (pose.time_s - burst_s) as f32;
            if (0.0..0.6).contains(&b) {
                let r = 11.0 * s * (0.6 + 1.6 * (b / 0.6));
                let op = 0.5 * (1.0 - b / 0.6);
                if let Ok(br) = self.brush(dyn_color(palette::LANDED, dark_mode, op)) {
                    unsafe {
                        self.dc.DrawEllipse(
                            &D2D1_ELLIPSE {
                                point: Vector2 { X: cx, Y: cy },
                                radiusX: r,
                                radiusY: r,
                            },
                            &br,
                            2.0 * s,
                            None,
                        );
                    }
                }
            }
        }

        if model.robot_mode {
            self.draw_robot_companion(cx, cy, box_r, s, state, &xform, reduce_motion, high_contrast);
            unsafe { self.dc.SetTransform(&Matrix3x2::identity()) };
            return;
        }

        if let Ok(drop_geo) = self.drop_geometry(box_r) {
            let glow_c = match state {
                BuddyState::Waiting | BuddyState::Paused => dyn_color(palette::HOLD, dark_mode, 0.28),
                BuddyState::Error => dyn_color(palette::CUTAWAY, dark_mode, 0.26),
                BuddyState::Working => dyn_color(palette::CANOPY, dark_mode, 0.34),
                _ => dyn_color(palette::CANOPY, dark_mode, 0.24),
            };
            if let Ok(gb) = self.brush(glow_c) {
                unsafe {
                    self.dc.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: Vector2 { X: cx, Y: cy + 3.0 * s },
                            radiusX: 11.5 * s,
                            radiusY: 11.5 * s,
                        },
                        &gb,
                    );
                }
            }

            let (c0, c1) = match state {
                BuddyState::Waiting | BuddyState::Paused => (
                    dyn_color(palette::HOLD, dark_mode, 1.0),
                    dyn_color(palette::HOLD_DEEP, dark_mode, 1.0),
                ),
                BuddyState::Error => (
                    dyn_color(palette::CUTAWAY, dark_mode, 1.0),
                    rgba_to_d2d(Rgba::hex(0xB91C45), 1.0),
                ),
                _ => (
                    dyn_color(palette::CANOPY_HI, dark_mode, 1.0),
                    dyn_color(palette::CANOPY_DEEP, dark_mode, 1.0),
                ),
            };
            if let Ok(grad) = self.linear_gradient(
                Vector2 { X: box_r.x, Y: box_r.y },
                Vector2 {
                    X: box_r.x + box_r.w,
                    Y: box_r.y + box_r.h,
                },
                c0,
                c1,
            ) {
                unsafe { self.dc.FillGeometry(&drop_geo, &grad, None) };
            } else if let Ok(sb) = self.brush(c1) {
                unsafe { self.dc.FillGeometry(&drop_geo, &sb, None) };
            }

            if let Ok(wb) = self.brush(D2D1_COLOR_F {
                r: 1.0,
                g: 1.0,
                b: 1.0,
                a: 0.35,
            }) {
                let hx = box_r.x + (12.5 / 28.0) * box_r.w;
                let hy = box_r.y + (12.5 / 28.0) * box_r.h;
                let spec_xf = rotation_around(-45.0, hx, hy) * xform;
                unsafe {
                    self.dc.SetTransform(&spec_xf);
                    self.dc.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: Vector2 { X: hx, Y: hy },
                            radiusX: 4.5 * s,
                            radiusY: 3.0 * s,
                        },
                        &wb,
                    );
                    self.dc.SetTransform(&xform);
                }
            }

            if state == BuddyState::Thinking && !reduce_motion {
                let phase = ((pose.time_s % 1.1) / 1.1) as f32;
                let band_x = box_r.x + (-10.0 + 48.0 * phase) * s;
                if let Ok(sh) = self.brush(dyn_color(palette::SKY, dark_mode, 0.45)) {
                    unsafe {
                        self.dc.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: d2d_rect(band_x, box_r.y + 4.0 * s, 6.0 * s, box_r.h - 8.0 * s),
                                radiusX: 3.0 * s,
                                radiusY: 3.0 * s,
                            },
                            &sh,
                        );
                    }
                }
            }

            if high_contrast && let Ok(ib) = self.brush(dyn_color(palette::INK, dark_mode, 0.60)) {
                unsafe { self.dc.DrawGeometry(&drop_geo, &ib, 2.6 * s, None) };
            }
            if let Ok(wb) = self.brush(D2D1_COLOR_F {
                r: 1.0,
                g: 1.0,
                b: 1.0,
                a: 0.95,
            }) {
                unsafe { self.dc.DrawGeometry(&drop_geo, &wb, 1.6 * s, None) };
            }
        }

        if let Ok(wb) = self.brush(D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: 1.0,
        }) {
            match state {
                BuddyState::Paused | BuddyState::Waiting => {
                    let bw = 2.2 * s;
                    let bh = 7.0 * s;
                    let gap = 2.2 * s;
                    let left_r = D2D1_ROUNDED_RECT {
                        rect: d2d_rect(cx - bw - gap * 0.5, cy - bh * 0.5, bw, bh),
                        radiusX: 0.8 * s,
                        radiusY: 0.8 * s,
                    };
                    let right_r = D2D1_ROUNDED_RECT {
                        rect: d2d_rect(cx + gap * 0.5, cy - bh * 0.5, bw, bh),
                        radiusX: 0.8 * s,
                        radiusY: 0.8 * s,
                    };
                    unsafe {
                        self.dc.FillRoundedRectangle(&left_r, &wb);
                        self.dc.FillRoundedRectangle(&right_r, &wb);
                    }
                }
                BuddyState::Error => {
                    self.draw_text(
                        "!",
                        &self.fmt_glyph,
                        RectF::new(cx - 6.0 * s, cy - 7.0 * s, 12.0 * s, 14.0 * s),
                        &wb,
                        s,
                    );
                }
                BuddyState::Done => unsafe {
                    self.dc.DrawLine(
                        Vector2 {
                            X: cx - 3.8 * s,
                            Y: cy + 0.3 * s,
                        },
                        Vector2 {
                            X: cx - 1.0 * s,
                            Y: cy + 3.0 * s,
                        },
                        &wb,
                        1.8 * s,
                        Some(&self.stroke_round),
                    );
                    self.dc.DrawLine(
                        Vector2 {
                            X: cx - 1.0 * s,
                            Y: cy + 3.0 * s,
                        },
                        Vector2 {
                            X: cx + 4.0 * s,
                            Y: cy - 2.8 * s,
                        },
                        &wb,
                        1.8 * s,
                        Some(&self.stroke_round),
                    );
                },
                _ => {}
            }
        }

        unsafe { self.dc.SetTransform(&Matrix3x2::identity()) };
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_robot_companion(
        &self,
        cx: f32,
        cy: f32,
        box_r: RectF,
        s: f32,
        state: BuddyState,
        xform: &Matrix3x2,
        _reduce_motion: bool,
        high_contrast: bool,
    ) {
        let _ = box_r;
        // 1. Thin tilted orbital ring (emerald #00E676 -> orange #FF6500)
        let ring_xf = rotation_around(-22.0, cx, cy) * *xform;
        let ring_c0 = rgba_to_d2d(Rgba::hex(0x00E676), 0.92);
        let ring_c1 = rgba_to_d2d(Rgba::hex(0xFF6500), 0.92);
        unsafe { self.dc.SetTransform(&ring_xf) };
        if let Ok(ring_grad) = self.linear_gradient(
            Vector2 {
                X: cx - 15.0 * s,
                Y: cy + 7.0 * s,
            },
            Vector2 {
                X: cx + 15.0 * s,
                Y: cy - 7.0 * s,
            },
            ring_c0,
            ring_c1,
        ) {
            unsafe {
                self.dc.DrawEllipse(
                    &D2D1_ELLIPSE {
                        point: Vector2 { X: cx, Y: cy + 1.0 * s },
                        radiusX: 15.5 * s,
                        radiusY: 6.4 * s,
                    },
                    &ring_grad,
                    1.8 * s,
                    None,
                );
            }
        }
        unsafe { self.dc.SetTransform(xform) };

        // 2. Small golden 4-point star (#FFD600) top-right
        let sx = cx + 11.8 * s;
        let sy = cy - 9.8 * s;
        let sr = 2.8 * s;
        if let Ok(star_geo) = unsafe { self.d2d_factory.CreatePathGeometry() }
            && let Ok(sink) = unsafe { star_geo.Open() }
            && let Ok(star_b) = self.brush(rgba_to_d2d(Rgba::hex(0xFFD600), 1.0))
        {
            let ir = sr * 0.30;
            unsafe {
                sink.BeginFigure(Vector2 { X: sx, Y: sy - sr }, D2D1_FIGURE_BEGIN_FILLED);
                sink.AddLine(Vector2 { X: sx + ir, Y: sy - ir });
                sink.AddLine(Vector2 { X: sx + sr, Y: sy });
                sink.AddLine(Vector2 { X: sx + ir, Y: sy + ir });
                sink.AddLine(Vector2 { X: sx, Y: sy + sr });
                sink.AddLine(Vector2 { X: sx - ir, Y: sy + ir });
                sink.AddLine(Vector2 { X: sx - sr, Y: sy });
                sink.AddLine(Vector2 { X: sx - ir, Y: sy - ir });
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                let _ = sink.Close();
                self.dc.FillGeometry(&star_geo, &star_b, None);
            }
        }

        // 3. Rounded white chassis body (#F4F6FA) + subtle dark outline
        let body_rr = D2D1_ROUNDED_RECT {
            rect: d2d_rect(cx - 10.5 * s, cy - 8.5 * s, 21.0 * s, 17.5 * s),
            radiusX: 7.5 * s,
            radiusY: 7.5 * s,
        };
        if let Ok(chassis_b) = self.brush(rgba_to_d2d(Rgba::hex(0xF4F6FA), 1.0)) {
            unsafe { self.dc.FillRoundedRectangle(&body_rr, &chassis_b) };
        }
        if let Ok(outline_b) = self.brush(rgba_to_d2d(
            Rgba::hex(0x0E1222),
            if high_contrast { 0.95 } else { 0.28 },
        )) {
            unsafe {
                self.dc
                    .DrawRoundedRectangle(&body_rr, &outline_b, (if high_contrast { 2.0 } else { 1.1 }) * s, None);
            }
        }

        // 4. Black glass face visor (#08090B)
        let visor_rr = D2D1_ROUNDED_RECT {
            rect: d2d_rect(cx - 8.0 * s, cy - 5.2 * s, 16.0 * s, 10.4 * s),
            radiusX: 4.8 * s,
            radiusY: 4.8 * s,
        };
        if let Ok(visor_b) = self.brush(rgba_to_d2d(Rgba::hex(0x08090B), 1.0)) {
            unsafe { self.dc.FillRoundedRectangle(&visor_rr, &visor_b) };
        }

        // 5. State-expressive LED eyes
        let eye_col = match state {
            BuddyState::Waiting | BuddyState::Paused => rgba_to_d2d(Rgba::hex(0xFFD600), 1.0),
            BuddyState::Error => rgba_to_d2d(Rgba::hex(0xFF1744), 1.0),
            BuddyState::Working | BuddyState::Thinking => rgba_to_d2d(Rgba::hex(0x00E676), 1.0),
            BuddyState::Listening => rgba_to_d2d(Rgba::hex(0x00E676), 1.0),
            BuddyState::Done => rgba_to_d2d(Rgba::hex(0x00E676), 1.0),
            BuddyState::Idle => rgba_to_d2d(Rgba::hex(0x00E676), 0.95),
        };
        if let Ok(eye_b) = self.brush(eye_col) {
            match state {
                BuddyState::Paused | BuddyState::Waiting => {
                    let b1 = D2D1_ROUNDED_RECT {
                        rect: d2d_rect(cx - 3.6 * s, cy - 2.6 * s, 2.0 * s, 5.2 * s),
                        radiusX: 0.8 * s,
                        radiusY: 0.8 * s,
                    };
                    let b2 = D2D1_ROUNDED_RECT {
                        rect: d2d_rect(cx + 1.6 * s, cy - 2.6 * s, 2.0 * s, 5.2 * s),
                        radiusX: 0.8 * s,
                        radiusY: 0.8 * s,
                    };
                    unsafe {
                        self.dc.FillRoundedRectangle(&b1, &eye_b);
                        self.dc.FillRoundedRectangle(&b2, &eye_b);
                    }
                }
                BuddyState::Error => {
                    self.draw_text(
                        "!",
                        &self.fmt_glyph,
                        RectF::new(cx - 5.0 * s, cy - 5.8 * s, 10.0 * s, 11.6 * s),
                        &eye_b,
                        s,
                    );
                }
                _ => {
                    let eh = if state == BuddyState::Listening {
                        2.5 * s
                    } else {
                        2.1 * s
                    };
                    unsafe {
                        self.dc.FillEllipse(
                            &D2D1_ELLIPSE {
                                point: Vector2 { X: cx - 3.2 * s, Y: cy },
                                radiusX: 1.6 * s,
                                radiusY: eh,
                            },
                            &eye_b,
                        );
                        self.dc.FillEllipse(
                            &D2D1_ELLIPSE {
                                point: Vector2 { X: cx + 3.2 * s, Y: cy },
                                radiusX: 1.6 * s,
                                radiusY: eh,
                            },
                            &eye_b,
                        );
                    }
                }
            }
        }
    }

    fn drop_geometry(&self, box_r: RectF) -> Result<windows::Win32::Graphics::Direct2D::ID2D1PathGeometry, ()> {
        let k = box_r.w / 28.0;
        let pt = |x: f32, y: f32| Vector2 {
            X: box_r.x + x * k,
            Y: box_r.y + y * k,
        };
        let path = unsafe { self.d2d_factory.CreatePathGeometry() }.map_err(|_| ())?;
        let sink = unsafe { path.Open() }.map_err(|_| ())?;
        unsafe {
            sink.BeginFigure(pt(3.0, 3.0), D2D1_FIGURE_BEGIN_FILLED);
            sink.AddLine(pt(18.43, 7.34));
            sink.AddArc(&D2D1_ARC_SEGMENT {
                point: pt(7.34, 18.43),
                size: D2D_SIZE_F {
                    width: 9.0 * k,
                    height: 9.0 * k,
                },
                rotationAngle: 0.0,
                sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                arcSize: D2D1_ARC_SIZE_LARGE,
            });
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            sink.Close().map_err(|_| ())?;
        }
        Ok(path.into())
    }

    fn linear_gradient(
        &self,
        start: Vector2,
        end: Vector2,
        c0: D2D1_COLOR_F,
        c1: D2D1_COLOR_F,
    ) -> Result<windows::Win32::Graphics::Direct2D::ID2D1LinearGradientBrush, ()> {
        let stops = [
            D2D1_GRADIENT_STOP {
                position: 0.0,
                color: c0,
            },
            D2D1_GRADIENT_STOP {
                position: 1.0,
                color: c1,
            },
        ];
        let coll = unsafe {
            self.dc.CreateGradientStopCollection(
                &stops,
                D2D1_COLOR_SPACE_SRGB,
                D2D1_COLOR_SPACE_SRGB,
                D2D1_BUFFER_PRECISION_8BPC_UNORM,
                D2D1_EXTEND_MODE_CLAMP,
                D2D1_COLOR_INTERPOLATION_MODE_STRAIGHT,
            )
        }
        .map_err(|_| ())?;
        let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
            startPoint: start,
            endPoint: end,
        };
        unsafe { self.dc.CreateLinearGradientBrush(&props, None, &coll) }.map_err(|_| ())
    }

    fn draw_bubble(&self, bubble: &super::hit::BubbleLayout, s: f32, dark_mode: bool, high_contrast: bool) {
        let op = bubble.opacity;
        let bg = surface_color(dark_mode, high_contrast, op);
        let stroke = hairline_color(dark_mode, high_contrast, op);
        let text_c = if bubble.is_transcript {
            dyn_color(palette::INK2, dark_mode, op)
        } else {
            dyn_color(palette::INK, dark_mode, op)
        };
        let rr = D2D1_ROUNDED_RECT {
            rect: d2d_rect(bubble.rect.x, bubble.rect.y, bubble.rect.w, bubble.rect.h),
            radiusX: 14.0 * s,
            radiusY: 14.0 * s,
        };
        if let Ok(fb) = self.brush(bg) {
            unsafe { self.dc.FillRoundedRectangle(&rr, &fb) };
        }
        if let Ok(sb) = self.brush(stroke) {
            unsafe { self.dc.DrawRoundedRectangle(&rr, &sb, 1.0 * s, None) };
        }
        if let Ok(tb) = self.brush(text_c) {
            self.draw_text(
                &bubble.shown_text,
                &self.fmt_bubble,
                bubble.rect.inset(12.0 * s, 9.0 * s),
                &tb,
                s,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_label_pill(
        &self,
        rect: RectF,
        stop_rect: RectF,
        state: BuddyState,
        text: &str,
        time_s: f64,
        s: f32,
        dark_mode: bool,
        high_contrast: bool,
    ) {
        let rr = D2D1_ROUNDED_RECT {
            rect: d2d_rect(rect.x, rect.y, rect.w, rect.h),
            radiusX: rect.h * 0.5,
            radiusY: rect.h * 0.5,
        };
        if let Ok(fb) = self.brush(surface_color(dark_mode, high_contrast, 0.94)) {
            unsafe { self.dc.FillRoundedRectangle(&rr, &fb) };
        }
        if let Ok(sb) = self.brush(hairline_color(dark_mode, high_contrast, 1.0)) {
            unsafe { self.dc.DrawRoundedRectangle(&rr, &sb, 1.0 * s, None) };
        }

        let dot_op = if state == BuddyState::Listening {
            (0.55 + 0.45 * (2.0 * PI as f64 * time_s / 1.2).cos()) as f32
        } else {
            1.0
        };
        let dot_dyn = match state {
            BuddyState::Thinking => palette::SKY,
            BuddyState::Waiting | BuddyState::Paused => palette::HOLD,
            BuddyState::Error => palette::CUTAWAY,
            BuddyState::Done => palette::LANDED,
            _ => palette::CANOPY,
        };
        if let Ok(db) = self.brush(dyn_color(dot_dyn, dark_mode, dot_op)) {
            unsafe {
                self.dc.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: Vector2 {
                            X: rect.x + 12.0 * s,
                            Y: rect.y + rect.h * 0.5,
                        },
                        radiusX: 3.0 * s,
                        radiusY: 3.0 * s,
                    },
                    &db,
                );
            }
        }

        if let Ok(tb) = self.brush(dyn_color(palette::INK, dark_mode, 1.0)) {
            let label_rect = RectF::new(
                rect.x + 20.0 * s,
                rect.y,
                (stop_rect.x - rect.x - 24.0 * s).max(16.0 * s),
                rect.h,
            );
            self.draw_text(text, &self.fmt_label, label_rect, &tb, s);
        }

        let stop_bg = dyn_color(palette::INK, dark_mode, 0.10);
        if let Ok(sb) = self.brush(stop_bg) {
            unsafe {
                self.dc.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: Vector2 {
                            X: stop_rect.x + stop_rect.w * 0.5,
                            Y: stop_rect.y + stop_rect.h * 0.5,
                        },
                        radiusX: stop_rect.w * 0.5,
                        radiusY: stop_rect.h * 0.5,
                    },
                    &sb,
                );
            }
        }
        if let Ok(ib) = self.brush(dyn_color(palette::INK, dark_mode, 1.0)) {
            let sq = 7.0 * s;
            let cx = stop_rect.x + stop_rect.w * 0.5;
            let cy = stop_rect.y + stop_rect.h * 0.5;
            unsafe {
                self.dc.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: d2d_rect(cx - sq * 0.5, cy - sq * 0.5, sq, sq),
                        radiusX: 1.5 * s,
                        radiusY: 1.5 * s,
                    },
                    &ib,
                );
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_confirm_pill(
        &self,
        rect: RectF,
        cancel_rect: RectF,
        now_rect: RectF,
        summary: &str,
        remaining_s: f64,
        total_s: f64,
        hovering: bool,
        s: f32,
        dark_mode: bool,
        high_contrast: bool,
    ) {
        let rr = D2D1_ROUNDED_RECT {
            rect: d2d_rect(rect.x, rect.y, rect.w, rect.h),
            radiusX: rect.h * 0.5,
            radiusY: rect.h * 0.5,
        };
        if let Ok(fb) = self.brush(surface_color(dark_mode, high_contrast, 0.96)) {
            unsafe { self.dc.FillRoundedRectangle(&rr, &fb) };
        }
        if let Ok(sb) = self.brush(hairline_color(dark_mode, high_contrast, 1.0)) {
            unsafe { self.dc.DrawRoundedRectangle(&rr, &sb, 1.0 * s, None) };
        }

        let ring_cx = rect.x + 17.0 * s;
        let ring_cy = rect.y + rect.h * 0.5;
        let ring_r = 10.5 * s;
        let track_c = dyn_color(palette::HOLD, dark_mode, if hovering { 0.30 } else { 0.18 });
        if let Ok(tb) = self.brush(track_c) {
            unsafe {
                self.dc.DrawEllipse(
                    &D2D1_ELLIPSE {
                        point: Vector2 { X: ring_cx, Y: ring_cy },
                        radiusX: ring_r,
                        radiusY: ring_r,
                    },
                    &tb,
                    2.2 * s,
                    None,
                );
            }
        }

        let frac = if total_s > 0.0 {
            (remaining_s / total_s).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };
        if frac > 0.01
            && let Ok(hb) = self.brush(dyn_color(palette::HOLD, dark_mode, 1.0))
        {
            if frac >= 0.995 {
                unsafe {
                    self.dc.DrawEllipse(
                        &D2D1_ELLIPSE {
                            point: Vector2 { X: ring_cx, Y: ring_cy },
                            radiusX: ring_r,
                            radiusY: ring_r,
                        },
                        &hb,
                        2.2 * s,
                        None,
                    );
                }
            } else if let Ok(path) = unsafe { self.d2d_factory.CreatePathGeometry() }
                && let Ok(sink) = unsafe { path.Open() }
            {
                let start_ang = -PI * 0.5;
                let end_ang = start_ang + 2.0 * PI * frac;
                let p0 = Vector2 {
                    X: ring_cx + ring_r * start_ang.cos(),
                    Y: ring_cy + ring_r * start_ang.sin(),
                };
                let p1 = Vector2 {
                    X: ring_cx + ring_r * end_ang.cos(),
                    Y: ring_cy + ring_r * end_ang.sin(),
                };
                unsafe {
                    sink.BeginFigure(p0, D2D1_FIGURE_BEGIN_HOLLOW);
                    sink.AddArc(&D2D1_ARC_SEGMENT {
                        point: p1,
                        size: D2D_SIZE_F {
                            width: ring_r,
                            height: ring_r,
                        },
                        rotationAngle: 0.0,
                        sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                        arcSize: if frac > 0.5 {
                            D2D1_ARC_SIZE_LARGE
                        } else {
                            D2D1_ARC_SIZE_SMALL
                        },
                    });
                    sink.EndFigure(D2D1_FIGURE_END_OPEN);
                    let _ = sink.Close();
                    self.dc.DrawGeometry(&path, &hb, 2.2 * s, Some(&self.stroke_round));
                }
            }
        }

        let secs = remaining_s.ceil().max(0.0) as i32;
        if let Ok(ib) = self.brush(dyn_color(palette::INK, dark_mode, 1.0)) {
            self.draw_text(
                &secs.to_string(),
                &self.fmt_mono_bold,
                RectF::new(ring_cx - ring_r, ring_cy - ring_r, ring_r * 2.0, ring_r * 2.0),
                &ib,
                s,
            );
            let msg = format!("{summary}  in {secs} s");
            let msg_rect = RectF::new(
                rect.x + 34.0 * s,
                rect.y,
                (cancel_rect.x - rect.x - 42.0 * s).max(40.0 * s),
                rect.h,
            );
            self.draw_text(&msg, &self.fmt_label, msg_rect, &ib, s);
        }

        let c_rr = D2D1_ROUNDED_RECT {
            rect: d2d_rect(cancel_rect.x, cancel_rect.y, cancel_rect.w, cancel_rect.h),
            radiusX: cancel_rect.h * 0.5,
            radiusY: cancel_rect.h * 0.5,
        };
        if let Ok(cb) = self.brush(dyn_color(palette::INK, dark_mode, 0.08)) {
            unsafe { self.dc.FillRoundedRectangle(&c_rr, &cb) };
        }
        if let Ok(ib) = self.brush(dyn_color(palette::INK, dark_mode, 1.0))
            && let Ok(f) = create_text_format(
                &self.dwrite,
                w!("Segoe UI"),
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                12.0,
                DWRITE_TEXT_ALIGNMENT_CENTER,
            )
        {
            self.draw_text("Cancel", &f, cancel_rect, &ib, s);
        }

        if let Ok(nb) = self.brush(dyn_color(palette::CANOPY, dark_mode, 1.0))
            && let Ok(f) = create_text_format(
                &self.dwrite,
                w!("Segoe UI"),
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                12.0,
                DWRITE_TEXT_ALIGNMENT_CENTER,
            )
        {
            self.draw_text("Now", &f, now_rect, &nb, s);
        }
    }

    fn draw_text(&self, text: &str, fmt: &IDWriteTextFormat, rect: RectF, brush: &ID2D1SolidColorBrush, s: f32) {
        let wide: Vec<u16> = text.encode_utf16().collect();
        let unscaled = d2d_rect(rect.x / s, rect.y / s, rect.w / s, rect.h / s);
        let xf = Matrix3x2 {
            M11: s,
            M12: 0.0,
            M21: 0.0,
            M22: s,
            M31: 0.0,
            M32: 0.0,
        };
        unsafe {
            let mut prev = Matrix3x2::identity();
            self.dc.GetTransform(&mut prev);
            let combined = xf * prev;
            self.dc.SetTransform(&combined);
            self.dc.DrawText(
                &wide,
                fmt,
                &unscaled,
                brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
            self.dc.SetTransform(&prev);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render_to_png(
        &self,
        model: &BuddyModel,
        draw_board: Option<&DrawBoard>,
        monitor: MonitorRect,
        dark_mode: bool,
        reduce_motion: bool,
        high_contrast: bool,
        out_path: &Path,
    ) -> Result<(), String> {
        let w = monitor.width.max(1) as u32;
        let h = monitor.height.max(1) as u32;
        let gpu_props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
            ..Default::default()
        };
        let target = unsafe {
            self.dc
                .CreateBitmap(D2D_SIZE_U { width: w, height: h }, None, 0, &gpu_props)
        }
        .map_err(|e| format!("CreateBitmap target: {e}"))?;

        let cpu_props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            bitmapOptions: D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
            ..Default::default()
        };
        let staging = unsafe {
            self.dc
                .CreateBitmap(D2D_SIZE_U { width: w, height: h }, None, 0, &cpu_props)
        }
        .map_err(|e| format!("CreateBitmap staging: {e}"))?;

        unsafe { self.dc.SetTarget(&target) };
        self.render_monitor(model, draw_board, monitor, &[], dark_mode, reduce_motion, high_contrast)?;
        unsafe {
            staging
                .CopyFromBitmap(None, &target, None)
                .map_err(|e| format!("CopyFromBitmap: {e}"))?;
        }
        let mapped = unsafe { staging.Map(D2D1_MAP_OPTIONS_READ) }.map_err(|e| format!("staging Map: {e}"))?;

        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for row in 0..h {
            let row_ptr = unsafe { mapped.bits.add((row * mapped.pitch) as usize) };
            let slice = unsafe { std::slice::from_raw_parts(row_ptr, (w * 4) as usize) };
            for px in slice.chunks_exact(4) {
                let (b, g, r, a) = (px[0], px[1], px[2], px[3]);
                if a == 0 || a == 255 {
                    rgba.extend_from_slice(&[r, g, b, a]);
                } else {
                    let ua = a as u16;
                    rgba.push(((r as u16 * 255) / ua).min(255) as u8);
                    rgba.push(((g as u16 * 255) / ua).min(255) as u8);
                    rgba.push(((b as u16 * 255) / ua).min(255) as u8);
                    rgba.push(a);
                }
            }
        }
        unsafe {
            let _ = staging.Unmap();
            self.dc.SetTarget(None);
        }

        write_rgba_png(out_path, w, h, &rgba)
    }
}

fn create_text_format(
    dwrite: &IDWriteFactory,
    family: PCWSTR,
    weight: windows::Win32::Graphics::DirectWrite::DWRITE_FONT_WEIGHT,
    size: f32,
    align: windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT,
) -> Result<IDWriteTextFormat, String> {
    let fmt = unsafe {
        dwrite.CreateTextFormat(
            family,
            None,
            weight,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            w!("en-US"),
        )
    }
    .map_err(|e| format!("CreateTextFormat: {e}"))?;
    unsafe {
        let _ = fmt.SetTextAlignment(align);
        let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
    }
    Ok(fmt)
}

fn d2d_rect(x: f32, y: f32, w: f32, h: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    }
}

fn rotation_around(deg: f32, cx: f32, cy: f32) -> Matrix3x2 {
    let rad = deg * PI / 180.0;
    let c = rad.cos();
    let s = rad.sin();
    Matrix3x2 {
        M11: c,
        M12: s,
        M21: -s,
        M22: c,
        M31: cx - cx * c + cy * s,
        M32: cy - cx * s - cy * c,
    }
}

fn scale_around(sx: f32, sy: f32, cx: f32, cy: f32) -> Matrix3x2 {
    Matrix3x2 {
        M11: sx,
        M12: 0.0,
        M21: 0.0,
        M22: sy,
        M31: cx - cx * sx,
        M32: cy - cy * sy,
    }
}

fn dyn_color(dc: DynamicColor, dark: bool, alpha_mult: f32) -> D2D1_COLOR_F {
    rgba_to_d2d(dc.for_scheme(dark), alpha_mult)
}

fn rgba_to_d2d(c: Rgba, alpha_mult: f32) -> D2D1_COLOR_F {
    let [r, g, b, a] = c.to_f32_rgba();
    D2D1_COLOR_F {
        r,
        g,
        b,
        a: (a * alpha_mult).clamp(0.0, 1.0),
    }
}

fn surface_color(dark: bool, high_contrast: bool, alpha: f32) -> D2D1_COLOR_F {
    if high_contrast {
        dyn_color(palette::SURFACE, dark, alpha)
    } else {
        dyn_color(palette::SURFACE, dark, 0.88 * alpha)
    }
}

fn hairline_color(dark: bool, high_contrast: bool, alpha: f32) -> D2D1_COLOR_F {
    if high_contrast {
        dyn_color(palette::INK, dark, 0.35 * alpha)
    } else {
        dyn_color(palette::HAIRLINE_STRONG, dark, alpha)
    }
}

fn write_rgba_png(path: &Path, width: u32, height: u32, rgba: &[u8]) -> Result<(), String> {
    if rgba.len() != (width * height * 4) as usize {
        return Err("PNG buffer size mismatch".into());
    }
    let mut raw = Vec::with_capacity((width * 4 + 1) as usize * height as usize);
    let stride = (width * 4) as usize;
    for y in 0..height as usize {
        raw.push(0);
        raw.extend_from_slice(&rgba[y * stride..(y + 1) * stride]);
    }
    let zlib = zlib_stored(&raw);
    let mut out = Vec::with_capacity(zlib.len() + 64);
    out.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&width.to_be_bytes());
    ihdr[4..8].copy_from_slice(&height.to_be_bytes());
    ihdr[8] = 8;
    ihdr[9] = 6;
    push_chunk(&mut out, b"IHDR", &ihdr);
    push_chunk(&mut out, b"IDAT", &zlib);
    push_chunk(&mut out, b"IEND", &[]);
    std::fs::write(path, out).map_err(|e| format!("write png {}: {e}", path.display()))
}

fn zlib_stored(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 64);
    out.extend_from_slice(&[0x78, 0x01]);
    let mut pos = 0usize;
    while pos < data.len() || (data.is_empty() && pos == 0) {
        let end = (pos + 65535).min(data.len());
        let final_blk = if end == data.len() { 1u8 } else { 0u8 };
        let chunk = &data[pos..end];
        let len = chunk.len() as u16;
        out.push(final_blk);
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&(!len).to_le_bytes());
        out.extend_from_slice(chunk);
        pos = end;
        if data.is_empty() {
            break;
        }
    }
    let adler = adler32(data);
    out.extend_from_slice(&adler.to_be_bytes());
    out
}

fn push_chunk(out: &mut Vec<u8>, tag: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(tag);
    out.extend_from_slice(data);
    let mut crc_in = Vec::with_capacity(4 + data.len());
    crc_in.extend_from_slice(tag);
    crc_in.extend_from_slice(data);
    out.extend_from_slice(&crc32(&crc_in).to_be_bytes());
}

fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        c ^= b as u32;
        for _ in 0..8 {
            let mask = (c & 1).wrapping_neg();
            c = (c >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !c
}

fn adler32(data: &[u8]) -> u32 {
    let (mut s1, mut s2) = (1u32, 0u32);
    for &b in data {
        s1 = (s1 + b as u32) % 65521;
        s2 = (s2 + s1) % 65521;
    }
    (s2 << 16) | s1
}
