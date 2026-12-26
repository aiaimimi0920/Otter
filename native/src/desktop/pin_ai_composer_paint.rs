//! Direct2D + ClearType offscreen painter and dark owner-drawn menus (`+` and `预设流程`)
//! for the top-level solid `#181e29` AI dialog composer capsule.
use super::super::{
    layout::{compute_composer_layout, preset_label, ComposerHit},
    ComposerRoute, BORDER_FOCUS,
};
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
    UI::{
        Controls::{DRAWITEMSTRUCT, ODS_SELECTED},
        HiDpi::GetDpiForWindow,
        Input::KeyboardAndMouse::SetFocus,
        WindowsAndMessaging::*,
    },
};

pub(super) struct MenuItemSpec {
    pub id: usize,
    pub label: String,
    pub checked: bool,
}

thread_local! {
    static ACTIVE_MENU_ITEMS: std::cell::RefCell<Vec<MenuItemSpec>> = const { std::cell::RefCell::new(Vec::new()) };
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
    FillRect(mem, &rc, route.bg_brush);

    let _ = with_d2d(|rt| {
        if rt.BindDC(mem, &rc).is_ok() {
            rt.BeginDraw();
            if let Ok(brush) = rt.CreateSolidColorBrush(&d2d_color(BORDER_FOCUS, 1.0), None) {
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
                    brush.SetColor(&d2d_color(if chip_hot { 0x242114 } else { 0x111722 }, 1.0));
                    rt.FillRoundedRectangle(&rr, &brush);
                    brush.SetColor(&d2d_color(if chip_hot { 0xffd438 } else { 0x2c3a4f }, 1.0));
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
                    0x2b374a
                } else if flow_active {
                    0x1f2a18
                } else {
                    0x222b3a
                };
                brush.SetColor(&d2d_color(flow_bg, 1.0));
                rt.FillRoundedRectangle(&flow_rr, &brush);
                brush.SetColor(&d2d_color(
                    if flow_active { 0x7ea320 } else { 0x334257 },
                    1.0,
                ));
                rt.DrawRoundedRectangle(&flow_rr, &brush, 1.0 * s, None);

                if let Some((pill, _, _)) = lay.stepper_box {
                    let st_rr = D2D1_ROUNDED_RECT {
                        rect: d2d_rc(pill),
                        radiusX: 12.0 * s,
                        radiusY: 12.0 * s,
                    };
                    brush.SetColor(&d2d_color(0x141b26, 1.0));
                    rt.FillRoundedRectangle(&st_rr, &brush);
                    brush.SetColor(&d2d_color(0x334257, 1.0));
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
        draw_txt(mem, uid, uid_box, 0xffd438, DT_LEFT);
        let _ = SelectObject(mem, font.into());
        let lbl_box = RECT {
            left: (uid_box.right + dip_px(2, dpi)).min(c.insert.right),
            top: c.insert.top,
            right: c.insert.right,
            bottom: c.insert.bottom,
        };
        draw_txt(mem, label, lbl_box, 0x9fb1c7, DT_LEFT | DT_END_ELLIPSIS);
        let rm_hot = hover == Some(ComposerHit::ChipRemove(c.index));
        draw_txt(
            mem,
            "×",
            c.remove,
            if rm_hot { 0xffffff } else { 0x6f7e91 },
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
            0xe9ff8a
        } else {
            0xdce6f4
        },
        DT_CENTER | DT_END_ELLIPSIS,
    );

    if let (Some((pill, minus, plus)), PresetFlow::SplitLayers { count }) =
        (lay.stepper_box, preset)
    {
        let m_fg = if hover == Some(ComposerHit::LayerMinus) {
            0xffffff
        } else {
            0x9fb1c7
        };
        let p_fg = if hover == Some(ComposerHit::LayerPlus) {
            0xffffff
        } else {
            0x9fb1c7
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
        draw_txt(mem, &cnt_txt, mid, 0xe9ff8a, DT_CENTER);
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
            0x9fb1c7,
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
    brush.SetColor(&d2d_color(if hot { 0x2d394d } else { 0x222b3a }, 1.0));
    rt.FillEllipse(&el, brush);
    brush.SetColor(&d2d_color(0x334257, 1.0));
    rt.DrawEllipse(&el, brush, 1.0 * s, None);
    brush.SetColor(&d2d_color(0xdce6f4, 1.0));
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
        0x252e3d
    } else if hot {
        0xffffff
    } else {
        0xe5edf8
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
    brush.SetColor(&d2d_color(if has_text { 0x0b1017 } else { 0x637286 }, 1.0));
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

pub(super) unsafe fn show_dark_menu(
    hwnd: HWND,
    route: &ComposerRoute,
    anchor: RECT,
    items: Vec<MenuItemSpec>,
) -> Option<usize> {
    let Ok(menu) = CreatePopupMenu() else {
        return None;
    };
    let bg_brush = CreateSolidBrush(gdi_rgb(0x111722));
    let info = MENUINFO {
        cbSize: size_of::<MENUINFO>() as u32,
        fMask: MIM_BACKGROUND | MIM_APPLYTOSUBMENUS,
        hbrBack: bg_brush,
        ..Default::default()
    };
    let _ = SetMenuInfo(menu, &info);
    ACTIVE_MENU_ITEMS.with(|slot| *slot.borrow_mut() = items);
    ACTIVE_MENU_ITEMS.with(|slot| {
        for (idx, item) in slot.borrow().iter().enumerate() {
            let _ = AppendMenuW(
                menu,
                MF_OWNERDRAW,
                item.id,
                windows::core::PCWSTR(idx as *const u16),
            );
        }
    });
    let mut pt = POINT {
        x: anchor.left,
        y: anchor.bottom + 4,
    };
    let _ = ClientToScreen(hwnd, &mut pt);
    route.in_menu.set(true);
    let chosen = TrackPopupMenuEx(
        menu,
        (TPM_RETURNCMD | TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RIGHTBUTTON).0,
        pt.x,
        pt.y,
        hwnd,
        None,
    );
    route.in_menu.set(false);
    let _ = DestroyMenu(menu);
    let _ = DeleteObject(bg_brush.into());
    ACTIVE_MENU_ITEMS.with(|slot| slot.borrow_mut().clear());
    let edit = route.edit.get();
    if !edit.is_invalid() && IsWindowVisible(hwnd).as_bool() {
        let _ = SetFocus(Some(edit));
    }
    (chosen.0 != 0).then_some(chosen.0 as usize)
}

pub(super) unsafe fn draw_menu_item(hwnd: HWND, route: &ComposerRoute, dis: &DRAWITEMSTRUCT) {
    let idx = dis.itemData;
    let selected = (dis.itemState.0 & ODS_SELECTED.0) != 0;
    let bg = CreateSolidBrush(gdi_rgb(if selected { 0x1e2838 } else { 0x111722 }));
    FillRect(dis.hDC, &dis.rcItem, bg);
    let _ = DeleteObject(bg.into());
    ACTIVE_MENU_ITEMS.with(|slot| {
        if let Some(item) = slot.borrow().get(idx) {
            SetBkMode(dis.hDC, TRANSPARENT);
            let old_f = SelectObject(dis.hDC, route.font.get().into());
            let dpi = GetDpiForWindow(hwnd).max(96);
            let mut rc = dis.rcItem;
            rc.left += dip_px(10, dpi);
            rc.right -= dip_px(8, dpi);
            let fg = if item.checked { 0xd9ff38 } else { 0xdce6f4 };
            let text = if item.checked {
                format!("✓ {}", item.label)
            } else {
                item.label.clone()
            };
            draw_txt(dis.hDC, &text, rc, fg, DT_LEFT | DT_END_ELLIPSIS);
            let _ = SelectObject(dis.hDC, old_f);
        }
    });
}
