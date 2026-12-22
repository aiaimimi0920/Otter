//! Non-activating `38 DIP` dark-obsidian floating capsule for Tutorial Capture (`Otter.Native.SopCaptureHud`).
//! Uses `WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_LAYERED`, `WDA_EXCLUDEFROMCAPTURE`,
//! `MA_NOACTIVATE`, 100% pure Direct2D `16x16` vector icons + monospace `N / 64` + amber shield flash.
use super::sop_capture_icons::{draw_icon, draw_shield, HudButton};
use otter_core::{
    sop_document::MAX_SOP_STEPS,
    wave3_prefs::{StepCaptureScope, StepCropMode},
};
use std::{cell::RefCell, time::Instant};
use windows::{
    core::{w, Result, HSTRING},
    Win32::{
        Foundation::*,
        Graphics::{
            Direct2D::{Common::*, *},
            DirectWrite::*,
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            Gdi::*,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{HiDpi::GetDpiForSystem, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
};

pub(super) const CLASS_NAME: windows::core::PCWSTR = w!("Otter.Native.SopCaptureHud");
pub(super) const HEIGHT_DIP: i32 = 38;
pub(super) const WIDTH_DIP: i32 = 312;
const BTN_SIZE: f32 = 28.0;
const GRIP_W: f32 = 16.0;
const READOUT_W: f32 = 76.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum HudAction {
    ToggleScope,
    ToggleCrop,
    TogglePause,
    ManualSnap,
    Finish,
    Cancel,
}

pub(super) struct HudSnapshot {
    pub step_count: usize,
    pub scope: StepCaptureScope,
    pub crop_mode: StepCropMode,
    pub paused: bool,
    pub shield_until: Option<Instant>,
    pub hover: Option<HudButton>,
}

impl Default for HudSnapshot {
    fn default() -> Self {
        Self {
            step_count: 0,
            scope: StepCaptureScope::Window,
            crop_mode: StepCropMode::Focus,
            paused: false,
            shield_until: None,
            hover: None,
        }
    }
}

pub(super) struct HudWindow {
    pub(super) hwnd: HWND,
    pub(super) state: HudSnapshot,
}

thread_local! {
    static CLASS_REGISTERED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static PENDING_ACTION: RefCell<Option<HudAction>> = const { RefCell::new(None) };
    static LIVE_STATE: RefCell<HudSnapshot> = RefCell::new(HudSnapshot::default());
    static DRAG_OFFSET: RefCell<Option<POINT>> = const { RefCell::new(None) };
}

fn color_hex(hex: u32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((hex >> 16) & 0xFF) as f32 / 255.0,
        g: ((hex >> 8) & 0xFF) as f32 / 255.0,
        b: (hex & 0xFF) as f32 / 255.0,
        a,
    }
}

fn btn_rect(index: usize) -> D2D_RECT_F {
    let x = GRIP_W + READOUT_W + 10.0 + index as f32 * (BTN_SIZE + 4.0);
    D2D_RECT_F {
        left: x,
        top: 5.0,
        right: x + BTN_SIZE,
        bottom: 5.0 + BTN_SIZE,
    }
}

fn hit_button(x_dip: f32, y_dip: f32) -> Option<HudButton> {
    for (i, btn) in HudButton::ALL.into_iter().enumerate() {
        let r = btn_rect(i);
        if x_dip >= r.left && x_dip <= r.right && y_dip >= r.top && y_dip <= r.bottom {
            return Some(btn);
        }
    }
    None
}

pub(super) unsafe fn create_hud(
    scope: StepCaptureScope,
    crop_mode: StepCropMode,
) -> Result<HudWindow> {
    let instance = HINSTANCE(GetModuleHandleW(None)?.0);
    if !CLASS_REGISTERED.with(|c| c.get()) {
        let atom = RegisterClassW(&WNDCLASSW {
            hInstance: instance,
            lpszClassName: CLASS_NAME,
            lpfnWndProc: Some(wnd_proc),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        });
        if atom != 0 || GetLastError() == ERROR_CLASS_ALREADY_EXISTS {
            CLASS_REGISTERED.with(|c| c.set(true));
        }
    }
    let dpi = GetDpiForSystem().clamp(96, 384);
    let w_px = (WIDTH_DIP * dpi as i32) / 96;
    let h_px = (HEIGHT_DIP * dpi as i32) / 96;
    let screen_w = GetSystemMetrics(SM_CXSCREEN).max(w_px);
    let screen_h = GetSystemMetrics(SM_CYSCREEN).max(h_px);
    let x = (screen_w - w_px) / 2;
    let y = screen_h - h_px - (64 * dpi as i32) / 96;

    let hwnd = CreateWindowExW(
        WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_LAYERED,
        CLASS_NAME,
        w!(""),
        WS_POPUP,
        x,
        y,
        w_px,
        h_px,
        None,
        None,
        Some(instance),
        None,
    )?;
    if let Err(error) = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) {
        let _ = DestroyWindow(hwnd);
        return Err(error);
    }
    let initial = HudSnapshot {
        scope,
        crop_mode,
        ..Default::default()
    };
    LIVE_STATE.with(|s| {
        let mut g = s.borrow_mut();
        g.step_count = initial.step_count;
        g.scope = initial.scope;
        g.crop_mode = initial.crop_mode;
        g.paused = false;
        g.shield_until = None;
        g.hover = None;
    });
    PENDING_ACTION.with(|a| *a.borrow_mut() = None);
    let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    paint_layered(hwnd, dpi);
    Ok(HudWindow {
        hwnd,
        state: initial,
    })
}

pub(super) fn take_action() -> Option<HudAction> {
    PENDING_ACTION.with(|a| a.borrow_mut().take())
}

pub(super) unsafe fn sync_hud(hud: &mut HudWindow) {
    LIVE_STATE.with(|s| {
        let mut g = s.borrow_mut();
        g.step_count = hud.state.step_count;
        g.scope = hud.state.scope;
        g.crop_mode = hud.state.crop_mode;
        g.paused = hud.state.paused;
        g.shield_until = hud.state.shield_until;
    });
    if !hud.hwnd.is_invalid() && IsWindow(Some(hud.hwnd)).as_bool() {
        let dpi = GetDpiForSystem().clamp(96, 384);
        paint_layered(hud.hwnd, dpi);
    }
}

pub(super) fn destroy_hud(hud: &mut HudWindow) {
    if !hud.hwnd.is_invalid() {
        unsafe {
            if IsWindow(Some(hud.hwnd)).as_bool() {
                let _ = DestroyWindow(hud.hwnd);
            }
        }
        hud.hwnd = HWND::default();
    }
}

unsafe fn paint_layered(hwnd: HWND, dpi: u32) {
    let w_px = (WIDTH_DIP * dpi as i32) / 96;
    let h_px = (HEIGHT_DIP * dpi as i32) / 96;
    if w_px <= 0 || h_px <= 0 {
        return;
    }
    let screen = GetDC(None);
    let mem = CreateCompatibleDC(Some(screen));
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w_px,
            biHeight: -h_px,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
    let Ok(bitmap) = CreateDIBSection(Some(mem), &info, DIB_RGB_COLORS, &mut bits, None, 0) else {
        let _ = DeleteDC(mem);
        let _ = ReleaseDC(None, screen);
        return;
    };
    let old = SelectObject(mem, bitmap.into());
    if let Ok(factory) = D2D1CreateFactory::<ID2D1Factory>(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)
    {
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: dpi as f32,
            dpiY: dpi as f32,
            ..Default::default()
        };
        if let Ok(rt) = factory.CreateDCRenderTarget(&props) {
            let bind = RECT {
                left: 0,
                top: 0,
                right: w_px,
                bottom: h_px,
            };
            if rt.BindDC(mem, &bind).is_ok() {
                let target: ID2D1RenderTarget = windows::core::Interface::cast(&rt).unwrap();
                target.BeginDraw();
                target.Clear(Some(&D2D1_COLOR_F::default()));
                if let Ok(brush) = target.CreateSolidColorBrush(&color_hex(0x090C11, 0.96), None) {
                    let pill = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: 0.75,
                            top: 0.75,
                            right: WIDTH_DIP as f32 - 0.75,
                            bottom: HEIGHT_DIP as f32 - 0.75,
                        },
                        radiusX: 12.0,
                        radiusY: 12.0,
                    };
                    target.FillRoundedRectangle(&pill, &brush);
                    let shield_active = LIVE_STATE
                        .with(|s| s.borrow().shield_until.is_some_and(|t| Instant::now() < t));
                    brush.SetColor(&color_hex(
                        if shield_active { 0xF59E0B } else { 0x24282E },
                        1.0,
                    ));
                    target.DrawRoundedRectangle(&pill, &brush, 1.0, None);

                    // Drag grip dots.
                    brush.SetColor(&color_hex(0x6B7280, 0.9));
                    for row in 0..3 {
                        for col in 0..2 {
                            target.FillEllipse(
                                &D2D1_ELLIPSE {
                                    point: D2D_POINT_2F {
                                        x: 8.0 + col as f32 * 4.0,
                                        y: 13.0 + row as f32 * 5.0,
                                    },
                                    radiusX: 1.0,
                                    radiusY: 1.0,
                                },
                                &brush,
                            );
                        }
                    }

                    // Snapshot fields for drawing.
                    let (count, is_window, is_focus, paused, hover) = LIVE_STATE.with(|s| {
                        let g = s.borrow();
                        (
                            g.step_count,
                            g.scope == StepCaptureScope::Window,
                            g.crop_mode == StepCropMode::Focus,
                            g.paused,
                            g.hover,
                        )
                    });
                    if shield_active {
                        draw_shield(&target, &brush, 28.0, 19.0, color_hex(0xF59E0B, 1.0));
                    } else {
                        brush.SetColor(&color_hex(if paused { 0xF59E0B } else { 0xD9FF38 }, 1.0));
                        target.FillEllipse(
                            &D2D1_ELLIPSE {
                                point: D2D_POINT_2F { x: 27.0, y: 19.0 },
                                radiusX: 3.5,
                                radiusY: 3.5,
                            },
                            &brush,
                        );
                    }
                    if let Ok(dw) =
                        DWriteCreateFactory::<IDWriteFactory>(DWRITE_FACTORY_TYPE_SHARED)
                    {
                        if let Ok(fmt) = dw.CreateTextFormat(
                            w!("Cascadia Mono"),
                            None,
                            DWRITE_FONT_WEIGHT_SEMI_BOLD,
                            DWRITE_FONT_STYLE_NORMAL,
                            DWRITE_FONT_STRETCH_NORMAL,
                            12.0,
                            w!("en-US"),
                        ) {
                            let label = format!("{count:02} / {MAX_SOP_STEPS}");
                            let wide = HSTRING::from(label);
                            brush.SetColor(&color_hex(0xF7F8EF, 1.0));
                            let rc = D2D_RECT_F {
                                left: 37.0,
                                top: 10.0,
                                right: GRIP_W + READOUT_W + 6.0,
                                bottom: 28.0,
                            };
                            target.DrawText(
                                &wide,
                                &fmt,
                                &rc,
                                &brush,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }
                    }

                    for (i, btn) in HudButton::ALL.into_iter().enumerate() {
                        let r = btn_rect(i);
                        let is_hover = hover == Some(btn);
                        if btn == HudButton::Finish {
                            brush.SetColor(&color_hex(0xD9FF38, if is_hover { 1.0 } else { 0.88 }));
                            target.FillRoundedRectangle(
                                &D2D1_ROUNDED_RECT {
                                    rect: r,
                                    radiusX: 7.0,
                                    radiusY: 7.0,
                                },
                                &brush,
                            );
                        } else if is_hover {
                            brush.SetColor(&color_hex(0x1E2530, 1.0));
                            target.FillRoundedRectangle(
                                &D2D1_ROUNDED_RECT {
                                    rect: r,
                                    radiusX: 7.0,
                                    radiusY: 7.0,
                                },
                                &brush,
                            );
                        }
                        let icon_color = if btn == HudButton::Finish {
                            color_hex(0x090C11, 1.0)
                        } else if is_hover {
                            color_hex(0xF7F8EF, 1.0)
                        } else {
                            color_hex(0xC5CBD3, 1.0)
                        };
                        draw_icon(
                            &target,
                            &brush,
                            btn,
                            (r.left + r.right) * 0.5,
                            (r.top + r.bottom) * 0.5,
                            icon_color,
                            is_window,
                            is_focus,
                            paused,
                        );
                    }
                }
                let _ = target.EndDraw(None, None);
            }
        }
    }
    let mut win_rect = RECT::default();
    let _ = GetWindowRect(hwnd, &mut win_rect);
    let dst = POINT {
        x: win_rect.left,
        y: win_rect.top,
    };
    let size = SIZE { cx: w_px, cy: h_px };
    let src = POINT::default();
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        SourceConstantAlpha: 255,
        AlphaFormat: AC_SRC_ALPHA as u8,
        ..Default::default()
    };
    let _ = UpdateLayeredWindow(
        hwnd,
        Some(screen),
        Some(&dst),
        Some(&size),
        Some(mem),
        Some(&src),
        COLORREF(0),
        Some(&blend),
        ULW_ALPHA,
    );
    SelectObject(mem, old);
    let _ = DeleteObject(bitmap.into());
    let _ = DeleteDC(mem);
    let _ = ReleaseDC(None, screen);
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_MOUSEMOVE => {
            let dpi = GetDpiForSystem().clamp(96, 384) as f32;
            let x = (lp.0 as i16 as f32) * 96.0 / dpi;
            let y = ((lp.0 >> 16) as i16 as f32) * 96.0 / dpi;
            if let Some(offset) = DRAG_OFFSET.with(|d| *d.borrow()) {
                let mut cur = POINT::default();
                if GetCursorPos(&mut cur).is_ok() {
                    let _ = SetWindowPos(
                        hwnd,
                        None,
                        cur.x - offset.x,
                        cur.y - offset.y,
                        0,
                        0,
                        SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
                return LRESULT(0);
            }
            let hover = hit_button(x, y);
            let changed = LIVE_STATE.with(|s| {
                let mut g = s.borrow_mut();
                if g.hover != hover {
                    g.hover = hover;
                    true
                } else {
                    false
                }
            });
            if changed {
                paint_layered(hwnd, dpi as u32);
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let dpi = GetDpiForSystem().clamp(96, 384) as f32;
            let x = (lp.0 as i16 as f32) * 96.0 / dpi;
            let y = ((lp.0 >> 16) as i16 as f32) * 96.0 / dpi;
            if let Some(btn) = hit_button(x, y) {
                let action = match btn {
                    HudButton::Scope => HudAction::ToggleScope,
                    HudButton::CropMode => HudAction::ToggleCrop,
                    HudButton::Pause => HudAction::TogglePause,
                    HudButton::Snap => HudAction::ManualSnap,
                    HudButton::Finish => HudAction::Finish,
                    HudButton::Cancel => HudAction::Cancel,
                };
                PENDING_ACTION.with(|a| *a.borrow_mut() = Some(action));
                let _ = PostMessageW(None, WM_NULL, WPARAM(0), LPARAM(0));
            } else {
                let mut cur = POINT::default();
                let mut wr = RECT::default();
                if GetCursorPos(&mut cur).is_ok() && GetWindowRect(hwnd, &mut wr).is_ok() {
                    DRAG_OFFSET.with(|d| {
                        *d.borrow_mut() = Some(POINT {
                            x: cur.x - wr.left,
                            y: cur.y - wr.top,
                        })
                    });
                    SetCapture(hwnd);
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP | WM_CAPTURECHANGED => {
            if DRAG_OFFSET.with(|d| d.borrow_mut().take()).is_some() && GetCapture() == hwnd {
                let _ = ReleaseCapture();
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}
