//! Per-monitor layered, click-through DirectComposition overlay windows (§6.7).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

use freefall_ui_core::buddy::{BuddyModel, BuddyOutput};
use freefall_ui_core::draw::DrawBoard;
use freefall_ui_core::flight::Point;
use windows::Win32::Foundation::{COLORREF, HANDLE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_PRESENT, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT,
    DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIFactory2,
    IDXGISurface, IDXGISwapChain1, IDXGISwapChain2,
};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO,
};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::WaitForSingleObject;
use windows::Win32::UI::Accessibility::{
    HCF_HIGHCONTRASTON, HIGHCONTRASTW, HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{
    CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, EVENT_SYSTEM_FOREGROUND, GWL_EXSTYLE, GetCursorPos, GetWindowLongW,
    HWND_TOPMOST, LWA_ALPHA, MF_STRING, MSG, PM_REMOVE, PeekMessageW, RegisterClassW,
    SPI_GETCLIENTAREAANIMATION, SPI_GETHIGHCONTRAST, SW_SHOWNA, SWP_FRAMECHANGED,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetLayeredWindowAttributes, SetWindowDisplayAffinity,
    SetWindowLongW, SetWindowPos, ShowWindow, SystemParametersInfoW, TPM_RETURNCMD,
    TrackPopupMenu, TranslateMessage, WDA_EXCLUDEFROMCAPTURE, WDA_NONE, WM_DISPLAYCHANGE,
    WM_DPICHANGED, WM_LBUTTONDOWN, WM_RBUTTONUP, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{Interface, w};

use super::hit::{HoverTracker, IdlePacer, MonitorRect, PillLayout, RectF, layout_for_monitor};
use super::render::D2dRenderer;
use super::{OverlayCommand, OverlayEvent};

static FOREGROUND_CHANGED: AtomicBool = AtomicBool::new(false);
static REBUILD_MONITORS: AtomicBool = AtomicBool::new(false);
static CLASS_REGISTERED: AtomicBool = AtomicBool::new(false);

const MENU_ERASE_ONE: usize = 5101;
const MENU_ERASE_ALL: usize = 5102;

struct MonitorSurface {
    monitor: MonitorRect,
    hwnd: HWND,
    swap_chain: IDXGISwapChain1,
    latency_waitable: HANDLE,
    _dcomp_target: IDCompositionTarget,
    _dcomp_visual: IDCompositionVisual,
    interactive: bool,
}

impl Drop for MonitorSurface {
    fn drop(&mut self) {
        unsafe {
            if !self.latency_waitable.is_invalid() {
                let _ = windows::Win32::Foundation::CloseHandle(self.latency_waitable);
            }
            if !self.hwnd.0.is_null() {
                let _ = DestroyWindow(self.hwnd);
            }
        }
    }
}

pub fn run_overlay_thread(rx: Receiver<OverlayCommand>, evt_tx: Sender<OverlayEvent>) {
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let start = Instant::now();

    let Ok(renderer) = D2dRenderer::new() else {
        let _ = evt_tx.send(OverlayEvent::Error(
            "Direct2D overlay initialization failed".into(),
        ));
        unsafe { CoUninitialize() };
        return;
    };

    let dcomp: IDCompositionDevice =
        match unsafe { DCompositionCreateDevice(&renderer.dxgi_device) } {
            Ok(d) => d,
            Err(e) => {
                let _ = evt_tx.send(OverlayEvent::Error(format!(
                    "DirectCompositionCreateDevice: {e}"
                )));
                unsafe { CoUninitialize() };
                return;
            }
        };

    let dxgi_adapter = match unsafe { renderer.dxgi_device.GetAdapter() } {
        Ok(a) => a,
        Err(e) => {
            let _ = evt_tx.send(OverlayEvent::Error(format!("GetAdapter: {e}")));
            unsafe { CoUninitialize() };
            return;
        }
    };
    let dxgi_factory: IDXGIFactory2 = match unsafe { dxgi_adapter.GetParent() } {
        Ok(f) => f,
        Err(e) => {
            let _ = evt_tx.send(OverlayEvent::Error(format!("GetParent DXGIFactory2: {e}")));
            unsafe { CoUninitialize() };
            return;
        }
    };

    register_overlay_class();

    let hook = unsafe {
        SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            None,
            Some(foreground_winevent_proc),
            0,
            0,
            0,
        )
    };

    let mut visible_to_model = false;
    let mut surfaces = rebuild_monitors(&renderer, &dcomp, &dxgi_factory, visible_to_model);

    let mut model = BuddyModel::default();
    let mut draw_board = DrawBoard::default();
    let mut hover = HoverTracker::default();
    let mut pacer = IdlePacer::default();
    let mut last_topmost_reassert = Instant::now();
    let mut last_present = Instant::now();

    'outer: loop {
        let now_s = start.elapsed().as_secs_f64();
        let mut dirty = false;

        while let Ok(cmd) = rx.try_recv() {
            dirty = true;
            match cmd {
                OverlayCommand::Shutdown => break 'outer,
                OverlayCommand::SetState { state, detail } => {
                    for out in model.set_state(state, detail, now_s) {
                        forward_buddy_output(&evt_tx, out);
                    }
                }
                OverlayCommand::SetMicLevel(lv) => model.set_mic_level(lv),
                OverlayCommand::SetVisible(v) => model.visible = v,
                OverlayCommand::SetFollowCursor(f) => model.follow_pointer = f,
                OverlayCommand::SetSpeed(sp) => model.speed = sp,
                OverlayCommand::SetVisibleToModel(v) => {
                    if visible_to_model != v {
                        visible_to_model = v;
                        for surf in &surfaces {
                            unsafe {
                                let _ = SetWindowDisplayAffinity(
                                    surf.hwnd,
                                    if v { WDA_NONE } else { WDA_EXCLUDEFROMCAPTURE },
                                );
                            }
                        }
                    }
                }
                OverlayCommand::FlyTo { target, speed } => {
                    model.speed = speed;
                    model.reduce_motion = system_reduce_motion();
                    model.fly(target, now_s, false);
                }
                OverlayCommand::RippleAt(pt) => {
                    model.ripple = Some((pt, now_s));
                }
                OverlayCommand::Say {
                    text,
                    is_transcript,
                } => {
                    if is_transcript {
                        model.transcript(&text, now_s);
                    } else {
                        model.say(&text, now_s);
                    }
                }
                OverlayCommand::ClearBubble => model.bubble = None,
                OverlayCommand::AskConfirm {
                    id,
                    summary,
                    total_s,
                } => {
                    for out in model.request_confirm(&id, &summary, total_s, now_s) {
                        forward_buddy_output(&evt_tx, out);
                    }
                }
                OverlayCommand::ResolveConfirm => {
                    model.confirm = None;
                }
                OverlayCommand::UpdateDrawBoard(board) => {
                    draw_board = board;
                }
            }
        }

        if REBUILD_MONITORS.swap(false, Ordering::SeqCst) {
            surfaces = rebuild_monitors(&renderer, &dcomp, &dxgi_factory, visible_to_model);
            hover = HoverTracker::default();
            dirty = true;
        }

        if FOREGROUND_CHANGED.swap(false, Ordering::SeqCst)
            || (model.confirm.is_some()
                && last_present.duration_since(last_topmost_reassert) >= Duration::from_secs(1))
        {
            last_topmost_reassert = Instant::now();
            for surf in &surfaces {
                unsafe {
                    let _ = SetWindowPos(
                        surf.hwnd,
                        Some(HWND_TOPMOST),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                    );
                }
            }
        }

        let mut pt = POINT::default();
        let _ = unsafe { GetCursorPos(&mut pt) };
        let pointer = Point::new(pt.x as f64, pt.y as f64);
        let reduce_motion = system_reduce_motion();
        let high_contrast = system_high_contrast();
        let dark_mode = !crate::tray::system_uses_light_theme();
        model.reduce_motion = reduce_motion;

        for out in model.advance(pointer, now_s) {
            forward_buddy_output(&evt_tx, out);
        }

        let mut drawing_hits: Vec<RectF> = Vec::new();
        for item in &draw_board.items {
            if !item.gone(now_s) {
                let bb = item.place.rect;
                drawing_hits.push(RectF::new(
                    bb.x as f32,
                    bb.y as f32,
                    bb.width as f32,
                    bb.height as f32,
                ));
            }
        }
        let mut all_interactive_global = Vec::new();
        let mut confirm_hovered = false;
        for surf in &surfaces {
            let lay = layout_for_monitor(&model, surf.monitor, &drawing_hits);
            if let PillLayout::Confirm { rect, .. } = &lay.pill {
                let gx = rect.x + surf.monitor.x as f32;
                let gy = rect.y + surf.monitor.y as f32;
                if RectF::new(gx, gy, rect.w, rect.h).contains(pointer.x as f32, pointer.y as f32) {
                    confirm_hovered = true;
                }
            }
            all_interactive_global.extend(lay.interactive_global);
        }
        model.hover_confirm(confirm_hovered, now_s);

        if let Some(interactive) = hover.update(pointer, &all_interactive_global) {
            for surf in &mut surfaces {
                if surf.interactive != interactive {
                    set_window_click_through(surf.hwnd, !interactive);
                    surf.interactive = interactive;
                }
            }
        }

        let mut msg = MSG::default();
        unsafe {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_LBUTTONDOWN {
                    let mut click_pt = POINT::default();
                    let _ = GetCursorPos(&mut click_pt);
                    handle_left_click(
                        click_pt,
                        &surfaces,
                        &mut model,
                        &draw_board,
                        &drawing_hits,
                        now_s,
                        &evt_tx,
                    );
                    dirty = true;
                } else if msg.message == WM_RBUTTONUP {
                    let mut click_pt = POINT::default();
                    let _ = GetCursorPos(&mut click_pt);
                    handle_right_click(msg.hwnd, click_pt, &draw_board, now_s, &evt_tx);
                } else {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        }

        let mut rendered_any = false;
        for surf in &surfaces {
            if let Ok(back) = unsafe { surf.swap_chain.GetBuffer::<IDXGISurface>(0) }
                && renderer.bind_dxgi_surface(&back).is_ok()
            {
                let _ = renderer.render_monitor(
                    &model,
                    Some(&draw_board),
                    surf.monitor,
                    &drawing_hits,
                    dark_mode,
                    reduce_motion,
                    high_contrast,
                );
                let _ = unsafe { surf.swap_chain.Present(1, DXGI_PRESENT(0)) };
                rendered_any = true;
            }
        }
        if rendered_any {
            let _ = unsafe { dcomp.Commit() };
            last_present = Instant::now();
        }

        let has_drawings = draw_board.items.iter().any(|i| !i.gone(now_s));
        let interval = pacer.next_interval_ms(&model, has_drawings, pointer, dirty);
        if interval >= 200 {
            std::thread::sleep(Duration::from_millis(interval as u64));
        } else if let Some(first) = surfaces.first() {
            if !first.latency_waitable.is_invalid() {
                unsafe { WaitForSingleObject(first.latency_waitable, 16) };
            } else {
                std::thread::sleep(Duration::from_millis(16));
            }
        } else {
            std::thread::sleep(Duration::from_millis(16));
        }
    }

    if !hook.0.is_null() {
        let _ = unsafe { UnhookWinEvent(hook) };
    }
    drop(surfaces);
    unsafe { CoUninitialize() };
}

fn forward_buddy_output(evt_tx: &Sender<OverlayEvent>, out: BuddyOutput) {
    if let BuddyOutput::ConfirmResolved { id, approved } = out {
        let _ = evt_tx.send(OverlayEvent::ConfirmReply { id, approved });
    }
}

fn handle_left_click(
    pt: POINT,
    surfaces: &[MonitorSurface],
    model: &mut BuddyModel,
    draw_board: &DrawBoard,
    drawing_hits: &[RectF],
    now_s: f64,
    evt_tx: &Sender<OverlayEvent>,
) {
    let gx = pt.x as f32;
    let gy = pt.y as f32;
    for surf in surfaces {
        let lay = layout_for_monitor(model, surf.monitor, drawing_hits);
        let lx = gx - surf.monitor.x as f32;
        let ly = gy - surf.monitor.y as f32;
        match &lay.pill {
            PillLayout::Confirm {
                cancel_rect,
                now_rect,
                ..
            } => {
                if now_rect.contains(lx, ly) {
                    for out in model.answer_confirm(true, now_s) {
                        forward_buddy_output(evt_tx, out);
                    }
                    return;
                }
                if cancel_rect.contains(lx, ly) {
                    for out in model.answer_confirm(false, now_s) {
                        forward_buddy_output(evt_tx, out);
                    }
                    return;
                }
            }
            PillLayout::Label { stop_rect, .. } => {
                if stop_rect.inset(-3.0, -3.0).contains(lx, ly) {
                    let _ = evt_tx.send(OverlayEvent::Stop);
                    return;
                }
            }
            PillLayout::None => {}
        }
    }
    for item in draw_board.items.iter().rev() {
        if !item.gone(now_s) {
            let bb = item.place.rect;
            if RectF::new(bb.x as f32, bb.y as f32, bb.width as f32, bb.height as f32)
                .contains(gx, gy)
            {
                let _ = evt_tx.send(OverlayEvent::DismissDrawing(item.id.clone()));
                return;
            }
        }
    }
}

fn handle_right_click(
    hwnd: HWND,
    pt: POINT,
    draw_board: &DrawBoard,
    now_s: f64,
    evt_tx: &Sender<OverlayEvent>,
) {
    let gx = pt.x as f32;
    let gy = pt.y as f32;
    let hit = draw_board.items.iter().rev().find(|item| {
        !item.gone(now_s) && {
            let bb = item.place.rect;
            RectF::new(bb.x as f32, bb.y as f32, bb.width as f32, bb.height as f32).contains(gx, gy)
        }
    });
    let Some(item) = hit else {
        return;
    };
    unsafe {
        let Ok(menu) = CreatePopupMenu() else {
            return;
        };
        let l1: Vec<u16> = "Erase this\0".encode_utf16().collect();
        let l2: Vec<u16> = "Erase all in this window\0".encode_utf16().collect();
        let _ = windows::Win32::UI::WindowsAndMessaging::AppendMenuW(
            menu,
            MF_STRING,
            MENU_ERASE_ONE,
            windows::core::PCWSTR(l1.as_ptr()),
        );
        let _ = windows::Win32::UI::WindowsAndMessaging::AppendMenuW(
            menu,
            MF_STRING,
            MENU_ERASE_ALL,
            windows::core::PCWSTR(l2.as_ptr()),
        );
        let cmd = TrackPopupMenu(menu, TPM_RETURNCMD, pt.x, pt.y, None, hwnd, None).0 as usize;
        let _ = DestroyMenu(menu);
        if cmd == MENU_ERASE_ONE {
            let _ = evt_tx.send(OverlayEvent::DismissDrawing(item.id.clone()));
        } else if cmd == MENU_ERASE_ALL {
            let _ = evt_tx.send(OverlayEvent::ClearDrawings);
        }
    }
}

fn set_window_click_through(hwnd: HWND, click_through: bool) {
    unsafe {
        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        let new_ex = if click_through {
            ex | WS_EX_TRANSPARENT.0
        } else {
            ex & !WS_EX_TRANSPARENT.0
        };
        if new_ex != ex {
            SetWindowLongW(hwnd, GWL_EXSTYLE, new_ex as i32);
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }
    }
}

fn register_overlay_class() {
    if CLASS_REGISTERED.swap(true, Ordering::SeqCst) {
        return;
    }
    unsafe {
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let wc = WNDCLASSW {
            lpfnWndProc: Some(overlay_wnd_proc),
            hInstance: hinst.into(),
            lpszClassName: w!("OrbitOverlayMonitor"),
            ..Default::default()
        };
        RegisterClassW(&wc);
    }
}

fn rebuild_monitors(
    renderer: &D2dRenderer,
    dcomp: &IDCompositionDevice,
    dxgi_factory: &IDXGIFactory2,
    visible_to_model: bool,
) -> Vec<MonitorSurface> {
    let monitors = enumerate_monitors();
    let mut out = Vec::with_capacity(monitors.len());
    for mon in monitors {
        if let Ok(surf) =
            create_monitor_surface(mon, renderer, dcomp, dxgi_factory, visible_to_model)
        {
            out.push(surf);
        }
    }
    let _ = unsafe { dcomp.Commit() };
    out
}

fn create_monitor_surface(
    monitor: MonitorRect,
    renderer: &D2dRenderer,
    dcomp: &IDCompositionDevice,
    dxgi_factory: &IDXGIFactory2,
    visible_to_model: bool,
) -> Result<MonitorSurface, String> {
    let hinst = unsafe { GetModuleHandleW(None) }.unwrap_or_default();
    let ex = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
    let hwnd = unsafe {
        CreateWindowExW(
            ex,
            w!("OrbitOverlayMonitor"),
            w!("Orbit Overlay"),
            WS_POPUP,
            monitor.x,
            monitor.y,
            monitor.width.max(1),
            monitor.height.max(1),
            None,
            None,
            Some(hinst.into()),
            None,
        )
    }
    .map_err(|e| format!("CreateWindowExW overlay: {e}"))?;

    unsafe {
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA);
        let _ = SetWindowDisplayAffinity(
            hwnd,
            if visible_to_model {
                WDA_NONE
            } else {
                WDA_EXCLUDEFROMCAPTURE
            },
        );
        let _ = ShowWindow(hwnd, SW_SHOWNA);
    }

    let desc = DXGI_SWAP_CHAIN_DESC1 {
        Width: monitor.width.max(1) as u32,
        Height: monitor.height.max(1) as u32,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        Stereo: false.into(),
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
        BufferCount: 2,
        Scaling: windows::Win32::Graphics::Dxgi::DXGI_SCALING_STRETCH,
        SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
        AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
        Flags: DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT.0 as u32,
    };

    let swap_chain = unsafe {
        dxgi_factory.CreateSwapChainForComposition(&renderer.d3d_device, &desc, None)
    }
    .map_err(|e| format!("CreateSwapChainForComposition: {e}"))?;

    let latency_waitable = if let Ok(sc2) = swap_chain.cast::<IDXGISwapChain2>() {
        unsafe {
            let _ = sc2.SetMaximumFrameLatency(1);
            sc2.GetFrameLatencyWaitableObject()
        }
    } else {
        HANDLE::default()
    };

    let dcomp_target = unsafe { dcomp.CreateTargetForHwnd(hwnd, true) }
        .map_err(|e| format!("CreateTargetForHwnd: {e}"))?;
    let dcomp_visual =
        unsafe { dcomp.CreateVisual() }.map_err(|e| format!("CreateVisual: {e}"))?;
    unsafe {
        dcomp_visual
            .SetContent(&swap_chain)
            .map_err(|e| format!("SetContent: {e}"))?;
        dcomp_target
            .SetRoot(&dcomp_visual)
            .map_err(|e| format!("SetRoot: {e}"))?;
    }

    Ok(MonitorSurface {
        monitor,
        hwnd,
        swap_chain,
        latency_waitable,
        _dcomp_target: dcomp_target,
        _dcomp_visual: dcomp_visual,
        interactive: false,
    })
}

pub fn enumerate_monitors() -> Vec<MonitorRect> {
    let mut list: Vec<MonitorRect> = Vec::new();
    let ptr = &mut list as *mut Vec<MonitorRect>;
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(monitor_enum_cb), LPARAM(ptr as isize));
    }
    list
}

unsafe extern "system" fn monitor_enum_cb(
    hmon: HMONITOR,
    _hdc: HDC,
    _rc: *mut RECT,
    lparam: LPARAM,
) -> windows::core::BOOL {
    let list = unsafe { &mut *(lparam.0 as *mut Vec<MonitorRect>) };
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if unsafe { GetMonitorInfoW(hmon, &mut mi) }.as_bool() {
        let mut dx = 96u32;
        let mut dy = 96u32;
        let _ = unsafe { GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) };
        let rc = mi.rcMonitor;
        list.push(MonitorRect {
            id: (list.len() + 1) as u32,
            x: rc.left,
            y: rc.top,
            width: rc.right - rc.left,
            height: rc.bottom - rc.top,
            dpi: dx.max(72) as f32,
        });
    }
    true.into()
}

pub fn system_reduce_motion() -> bool {
    let mut anim = 1i32;
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some(&mut anim as *mut i32 as *mut _),
            windows::Win32::UI::WindowsAndMessaging::SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    ok.is_ok() && anim == 0
}

pub fn system_high_contrast() -> bool {
    let mut hc = HIGHCONTRASTW {
        cbSize: std::mem::size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            hc.cbSize,
            Some(&mut hc as *mut HIGHCONTRASTW as *mut _),
            windows::Win32::UI::WindowsAndMessaging::SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    ok.is_ok() && hc.dwFlags.contains(HCF_HIGHCONTRASTON)
}

unsafe extern "system" fn foreground_winevent_proc(
    _hook: HWINEVENTHOOK,
    _event: u32,
    _hwnd: HWND,
    _id_object: i32,
    _id_child: i32,
    _id_event_thread: u32,
    _dwms_event_time: u32,
) {
    FOREGROUND_CHANGED.store(true, Ordering::Relaxed);
}

unsafe extern "system" fn overlay_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_DISPLAYCHANGE | WM_DPICHANGED => {
            REBUILD_MONITORS.store(true, Ordering::Relaxed);
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}
