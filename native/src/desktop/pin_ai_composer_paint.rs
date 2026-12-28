//! AI composer chrome and compact neuro-mini menus.
use super::super::{
    layout::{compute_composer_layout, preset_label, ComposerHit},
    ComposerRoute,
};
use crate::desktop::chrome_skin as skin;
use crate::{
    ai_flow_contract::PresetFlow,
    desktop::{
        button_visual_scheme::d2d_color,
        pin_ai_spatial::target::dip_px,
        pin_layer_tree_paint::{gdi_rgb, with_d2d},
    },
    ui_text,
};
use windows::Win32::{
    Foundation::*,
    Graphics::{Direct2D::Common::*, Direct2D::*, Gdi::*},
    UI::{HiDpi::GetDpiForWindow, Input::KeyboardAndMouse::SetFocus, WindowsAndMessaging::*},
};

pub(super) struct MenuItemSpec {
    pub id: usize,
    pub label: String,
    pub checked: bool,
}

fn d2d_rc(r: RECT) -> D2D_RECT_F {
    D2D_RECT_F {
        left: r.left as f32,
        top: r.top as f32,
        right: r.right as f32,
        bottom: r.bottom as f32,
    }
}

pub(super) unsafe fn draw_txt(
    hdc: HDC,
    text: &str,
    mut rc: RECT,
    color: u32,
    flags: DRAW_TEXT_FORMAT,
) {
    SetTextColor(hdc, gdi_rgb(color));
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    let _ = DrawTextW(
        hdc,
        &mut wide,
        &mut rc,
        flags | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
}

pub(super) unsafe fn paint_composer(hwnd: HWND, route: &ComposerRoute) {
    let mut ps = PAINTSTRUCT::default();
    let hdc = BeginPaint(hwnd, &mut ps);
    let mut rc = RECT::default();
    let _ = GetClientRect(hwnd, &mut rc);
    let w = (rc.right - rc.left).max(1);
    let h = (rc.bottom - rc.top).max(1);
    let dpi = GetDpiForWindow(hwnd).max(96);
    let s = dpi as f32 / 96.0;

    let preset = route.preset.get();
    let refs = route.ref_labels.borrow().clone();
    let lay = compute_composer_layout(&refs, preset, dpi);
    let hover = route.hover.get();
    let hover_chip = route.hover_chip.get();
    let has_text = route.has_text.get();

    let mem = CreateCompatibleDC(Some(hdc));
    let bmp = CreateCompatibleBitmap(hdc, w, h);
    let old = SelectObject(mem, bmp.into());
    SetDCBrushColor(mem, gdi_rgb(skin::panel()));
    FillRect(mem, &rc, HBRUSH(GetStockObject(DC_BRUSH).0));

    let _ = with_d2d(|rt| {
        if rt.BindDC(mem, &rc).is_ok() {
            rt.BeginDraw();
            if let Ok(brush) = rt.CreateSolidColorBrush(&d2d_color(skin::accent(), 1.0), None) {
                let rad = 13.0 * s;
                rt.DrawRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: 1.0,
                            top: 1.0,
                            right: w as f32 - 1.0,
                            bottom: h as f32 - 1.0,
                        },
                        radiusX: rad,
                        radiusY: rad,
                    },
                    &brush,
                    1.5 * s,
                    None,
                );

                for c in &lay.chips {
                    let chip_hot = hover_chip == Some(c.index);
                    let rr = D2D1_ROUNDED_RECT {
                        rect: d2d_rc(c.chip),
                        radiusX: 4.0 * s,
                        radiusY: 4.0 * s,
                    };
                    brush.SetColor(&d2d_color(
                        if chip_hot { skin::hot() } else { skin::low() },
                        1.0,
                    ));
                    rt.FillRoundedRectangle(&rr, &brush);
                    brush.SetColor(&d2d_color(
                        if chip_hot {
                            skin::accent()
                        } else {
                            skin::edge()
                        },
                        1.0,
                    ));
                    rt.DrawRoundedRectangle(&rr, &brush, 1.1 * s, None);
                }

                paint_plus_circle(
                    rt,
                    &brush,
                    lay.plus_btn,
                    hover == Some(ComposerHit::PlusMenu),
                    s,
                );

                let flow_hot = hover == Some(ComposerHit::FlowMenu);
                let flow_active = preset != PresetFlow::None;
                let flow_rr = D2D1_ROUNDED_RECT {
                    rect: d2d_rc(lay.flow_btn),
                    radiusX: 12.0 * s,
                    radiusY: 12.0 * s,
                };
                let flow_bg = if flow_hot {
                    skin::hot()
                } else if flow_active {
                    skin::down()
                } else {
                    skin::control()
                };
                brush.SetColor(&d2d_color(flow_bg, 1.0));
                rt.FillRoundedRectangle(&flow_rr, &brush);
                brush.SetColor(&d2d_color(
                    if flow_active {
                        skin::accent()
                    } else {
                        skin::edge()
                    },
                    1.0,
                ));
                rt.DrawRoundedRectangle(&flow_rr, &brush, 1.0 * s, None);

                if let Some((pill, _, _)) = lay.stepper_box {
                    let st_rr = D2D1_ROUNDED_RECT {
                        rect: d2d_rc(pill),
                        radiusX: 12.0 * s,
                        radiusY: 12.0 * s,
                    };
                    brush.SetColor(&d2d_color(skin::field(), 1.0));
                    rt.FillRoundedRectangle(&st_rr, &brush);
                    brush.SetColor(&d2d_color(skin::edge(), 1.0));
                    rt.DrawRoundedRectangle(&st_rr, &brush, 1.0 * s, None);
                }

                paint_submit_circle(
                    rt,
                    &brush,
                    lay.submit_btn,
                    has_text,
                    hover == Some(ComposerHit::Submit),
                    s,
                );
            }
            let _ = rt.EndDraw(None, None);
        }
    });

    SetBkMode(mem, TRANSPARENT);
    let font = route.font.get();
    let mono = route.mono_font.get();
    let old_font = SelectObject(mem, font.into());

    for (c, (uid, label)) in lay.chips.iter().zip(refs.iter()) {
        let mut uid_rc = c.insert;
        uid_rc.left += dip_px(5, dpi);
        let uid_w = dip_px(40, dpi);
        let uid_box = RECT {
            left: uid_rc.left,
            top: uid_rc.top,
            right: (uid_rc.left + uid_w).min(uid_rc.right),
            bottom: uid_rc.bottom,
        };
        let _ = SelectObject(mem, mono.into());
        draw_txt(mem, uid, uid_box, skin::accent(), DT_LEFT);
        let _ = SelectObject(mem, font.into());
        let lbl_box = RECT {
            left: (uid_box.right + dip_px(2, dpi)).min(c.insert.right),
            top: c.insert.top,
            right: c.insert.right,
            bottom: c.insert.bottom,
        };
        draw_txt(
            mem,
            label,
            lbl_box,
            skin::muted(),
            DT_LEFT | DT_END_ELLIPSIS,
        );
        let rm_hot = hover == Some(ComposerHit::ChipRemove(c.index));
        draw_txt(
            mem,
            "×",
            c.remove,
            if rm_hot { skin::text() } else { skin::dim() },
            DT_CENTER,
        );
    }

    let mut fb = lay.flow_btn;
    fb.left += dip_px(7, dpi);
    fb.right -= dip_px(6, dpi);
    let flow_txt = format!("◈ {} ▾", preset_label(preset));
    draw_txt(
        mem,
        &flow_txt,
        fb,
        if preset != PresetFlow::None {
            skin::accent()
        } else {
            skin::text()
        },
        DT_CENTER | DT_END_ELLIPSIS,
    );

    if let (Some((pill, minus, plus)), PresetFlow::SplitLayers { count }) =
        (lay.stepper_box, preset)
    {
        let m_fg = if hover == Some(ComposerHit::LayerMinus) {
            skin::text()
        } else {
            skin::muted()
        };
        let p_fg = if hover == Some(ComposerHit::LayerPlus) {
            skin::text()
        } else {
            skin::muted()
        };
        draw_txt(mem, "−", minus, m_fg, DT_CENTER);
        draw_txt(mem, "+", plus, p_fg, DT_CENTER);
        let mid = RECT {
            left: minus.right,
            top: pill.top,
            right: plus.left,
            bottom: pill.bottom,
        };
        let cnt_txt = ui_text::format1("pin-ai-layer-count", "count", u64::from(count));
        draw_txt(mem, &cnt_txt, mid, skin::accent(), DT_CENTER);
    }
    let hint = route.mask_hint.get();
    if hint {
        let rc = RECT {
            left: lay
                .stepper_box
                .map_or(lay.flow_btn.right, |(pill, _, _)| pill.right)
                + dip_px(2, dpi),
            right: lay.submit_btn.left - dip_px(2, dpi),
            ..lay.submit_btn
        };
        draw_txt(
            mem,
            ui_text::text("pin-ai-mask-send"),
            rc,
            skin::muted(),
            DT_CENTER,
        );
    }
    let _ = SelectObject(mem, old_font);
    let painted = BitBlt(hdc, 0, 0, w, h, Some(mem), 0, 0, SRCCOPY).is_ok();
    route.mask_hint_drawn.set(painted && hint);
    let _ = SelectObject(mem, old);
    let _ = DeleteObject(bmp.into());
    let _ = DeleteDC(mem);
    let _ = EndPaint(hwnd, &ps);
}

unsafe fn paint_plus_circle(
    rt: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    rc: RECT,
    hot: bool,
    s: f32,
) {
    let cx = (rc.left + rc.right) as f32 * 0.5;
    let cy = (rc.top + rc.bottom) as f32 * 0.5;
    let cr = (rc.right - rc.left) as f32 * 0.5;
    let el = D2D1_ELLIPSE {
        point: D2D_POINT_2F { x: cx, y: cy },
        radiusX: cr,
        radiusY: cr,
    };
    brush.SetColor(&d2d_color(
        if hot { skin::hot() } else { skin::control() },
        1.0,
    ));
    rt.FillEllipse(&el, brush);
    brush.SetColor(&d2d_color(skin::edge(), 1.0));
    rt.DrawEllipse(&el, brush, 1.0 * s, None);
    brush.SetColor(&d2d_color(skin::text(), 1.0));
    let arm = 4.2 * s;
    rt.DrawLine(
        D2D_POINT_2F { x: cx - arm, y: cy },
        D2D_POINT_2F { x: cx + arm, y: cy },
        brush,
        1.6 * s,
        None,
    );
    rt.DrawLine(
        D2D_POINT_2F { x: cx, y: cy - arm },
        D2D_POINT_2F { x: cx, y: cy + arm },
        brush,
        1.6 * s,
        None,
    );
}

unsafe fn paint_submit_circle(
    rt: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    rc: RECT,
    has_text: bool,
    hot: bool,
    s: f32,
) {
    let cx = (rc.left + rc.right) as f32 * 0.5;
    let cy = (rc.top + rc.bottom) as f32 * 0.5;
    let cr = (rc.right - rc.left) as f32 * 0.5;
    let bg = if !has_text {
        skin::control()
    } else if hot {
        skin::accent()
    } else {
        skin::switch_on()
    };
    brush.SetColor(&d2d_color(bg, 1.0));
    rt.FillEllipse(
        &D2D1_ELLIPSE {
            point: D2D_POINT_2F { x: cx, y: cy },
            radiusX: cr,
            radiusY: cr,
        },
        brush,
    );
    brush.SetColor(&d2d_color(
        if has_text {
            skin::thumb_on()
        } else {
            skin::disabled()
        },
        1.0,
    ));
    let aw = 4.5 * s;
    rt.DrawLine(
        D2D_POINT_2F { x: cx - aw, y: cy },
        D2D_POINT_2F { x: cx + aw, y: cy },
        brush,
        1.8 * s,
        None,
    );
    rt.DrawLine(
        D2D_POINT_2F {
            x: cx + 0.6 * s,
            y: cy - 3.5 * s,
        },
        D2D_POINT_2F { x: cx + aw, y: cy },
        brush,
        1.8 * s,
        None,
    );
    rt.DrawLine(
        D2D_POINT_2F {
            x: cx + 0.6 * s,
            y: cy + 3.5 * s,
        },
        D2D_POINT_2F { x: cx + aw, y: cy },
        brush,
        1.8 * s,
        None,
    );
}

pub(super) unsafe fn show_menu(
    hwnd: HWND,
    route: &ComposerRoute,
    anchor: RECT,
    items: Vec<MenuItemSpec>,
) -> Option<usize> {
    use super::super::{
        ACT_PICK_FILE, ACT_PICK_LAYER, ACT_PICK_PIN, ACT_PRESET_EXTRACT, ACT_PRESET_FILL,
        ACT_PRESET_MASK, ACT_PRESET_NONE, ACT_PRESET_SPLIT,
    };
    let mut top = POINT {
        x: anchor.left,
        y: anchor.top,
    };
    let mut bottom = POINT {
        x: anchor.right,
        y: anchor.bottom,
    };
    if !ClientToScreen(hwnd, &mut top).as_bool() || !ClientToScreen(hwnd, &mut bottom).as_bool() {
        return None;
    }
    let anchor = RECT {
        left: top.x,
        top: top.y,
        right: bottom.x,
        bottom: bottom.y,
    };
    let entries = items
        .into_iter()
        .map(|item| {
            let path = match item.id {
                ACT_PICK_PIN => "M8 3H16L15 10L19 14H5L9 10ZM12 14V21",
                ACT_PICK_LAYER => "M3 8L12 3L21 8L12 13ZM3 12L12 17L21 12M3 16L12 21L21 16",
                ACT_PICK_FILE => "M3 4H21V20H3ZM3 17L9 11L13 15L16 12L21 17M15 8H17",
                ACT_PRESET_NONE => "M5 5H19V19H5ZM5 19L19 5",
                ACT_PRESET_SPLIT => "M3 4H10V20H3ZM14 4H21V20H14Z",
                ACT_PRESET_FILL => "M4 12L13 3L21 11L12 20ZM6 14H18M6 4L12 10",
                ACT_PRESET_EXTRACT => "M3 9V3H9M15 3H21V9M21 15V21H15M9 21H3V15M8 8H16V16H8Z",
                ACT_PRESET_MASK => "M4 20L5 15L16 4L20 8L9 19ZM13 7L17 11M14 20H21",
                _ => return None,
            };
            Some(neuro_mini_ui::MenuItem {
                id: u16::try_from(item.id).ok()?,
                label: item.label,
                shortcut: String::new(),
                icon: neuro_mini_ui::Icon::stroke(path),
                selected: item.checked,
                enabled: true,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    route.in_menu.set(true);
    let result = crate::desktop::strip_theme::track_menu(hwnd, anchor, entries, false);
    route.in_menu.set(false);
    // Never reactivate a retired editor or take focus back after an application switch.
    let edit = route.edit.get();
    if route.hwnd.get() == hwnd
        && IsWindowVisible(hwnd).as_bool()
        && GetForegroundWindow() == hwnd
        && !edit.is_invalid()
        && IsChild(hwnd, edit).as_bool()
    {
        let _ = SetFocus(Some(edit));
    }
    match result {
        Ok(id) if route.hwnd.get() == hwnd => id.map(usize::from),
        Ok(_) => None,
        Err(err) => {
            eprintln!("composer-menu: {err}");
            None
        }
    }
}
