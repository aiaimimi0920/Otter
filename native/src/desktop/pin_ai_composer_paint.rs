//! AI composer chrome and compact neuro-mini menus.
use super::super::{
    layout::{compute_composer_layout, ComposerHit, ComposerLayout},
    ComposerRoute,
};
use crate::desktop::chrome_skin as skin;
use crate::{
    ai_flow_contract::PresetFlow,
    desktop::{
        button_visual_scheme::d2d_color,
        pin_ai_spatial::{
            panel_paint::{chrome, icons},
            target::dip_px,
        },
        pin_layer_tree_paint::gdi_rgb,
    },
    ui_text,
};
use neuro_mini_ui::theme::Face;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
#[path = "pin_ai_composer_pixels_tests.rs"]
mod tests;
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Gdi::{
    BeginPaint, ClientToScreen, DrawTextW, EndPaint, SelectObject, SetTextColor, DRAW_TEXT_FORMAT,
    DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, HDC, PAINTSTRUCT,
};
#[cfg(test)]
use windows::Win32::Graphics::Gdi::{GdiFlush, GetPixel};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::WindowsAndMessaging::{
    GetClientRect, GetForegroundWindow, IsChild, IsWindowVisible,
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

unsafe fn paint_tools(
    rt: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    lay: &ComposerLayout,
    preset: PresetFlow,
    hover: Option<ComposerHit>,
    pressed: Option<ComposerHit>,
    has_text: bool,
    s: f32,
) {
    use icons::Glyph;
    let flow = preset != PresetFlow::None;
    for (part, rect, glyph, face) in [
        (
            ComposerHit::PlusMenu,
            lay.plus_btn,
            Glyph::Plus,
            Face::Segment { selected: false },
        ),
        (
            ComposerHit::FlowMenu,
            lay.flow_btn,
            Glyph::Preset,
            Face::Segment { selected: flow },
        ),
        (
            ComposerHit::Submit,
            lay.submit_btn,
            Glyph::Send,
            Face::Primary,
        ),
    ] {
        let ink = chrome::button(
            rt,
            brush,
            rect,
            face,
            part.enabled(preset, has_text),
            hover == Some(part),
            pressed == Some(part),
        );
        icons::draw(rt, brush, glyph, rect, ink, s);
    }
    if let Some((pill, _, _)) = lay.stepper_box {
        let rr = D2D1_ROUNDED_RECT {
            rect: d2d_rc(pill),
            radiusX: 6.0 * s,
            radiusY: 6.0 * s,
        };
        brush.SetColor(&d2d_color(skin::field(), 1.0));
        rt.FillRoundedRectangle(&rr, brush);
        brush.SetColor(&d2d_color(skin::edge(), 1.0));
        rt.DrawRoundedRectangle(&rr, brush, s, None);
    }
}

pub(super) unsafe fn paint_composer(hwnd: HWND, route: &ComposerRoute) {
    let mut ps = PAINTSTRUCT::default();
    let hdc = BeginPaint(hwnd, &mut ps);
    let mut rc = RECT::default();
    let _ = GetClientRect(hwnd, &mut rc);
    let dpi = GetDpiForWindow(hwnd).max(96);
    let s = dpi as f32 / 96.0;
    let preset = route.preset.get();
    let refs = route.ref_labels.borrow();
    let lay = compute_composer_layout(&refs, preset, dpi);
    let hover = route.hover.get();
    let hint = route.mask_hint.get();
    let painted = chrome::frame(
        hdc,
        rc,
        dpi,
        |rt, brush| {
            for c in &lay.chips {
                let hot = route.hover_chip.get() == Some(c.index);
                let rr = D2D1_ROUNDED_RECT {
                    rect: d2d_rc(c.chip),
                    radiusX: 4.0 * s,
                    radiusY: 4.0 * s,
                };
                brush.SetColor(&d2d_color(if hot { skin::hot() } else { skin::low() }, 1.0));
                rt.FillRoundedRectangle(&rr, brush);
                brush.SetColor(&d2d_color(
                    if hot { skin::accent() } else { skin::edge() },
                    1.0,
                ));
                rt.DrawRoundedRectangle(&rr, brush, s, None);
            }
            paint_tools(
                rt,
                brush,
                &lay,
                preset,
                hover,
                route.pressed.get(),
                route.has_text.get(),
                s,
            );
        },
        |mem| {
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

            if let (Some((pill, minus, plus)), PresetFlow::SplitLayers { count }) =
                (lay.stepper_box, preset)
            {
                let m_fg = if count <= 2 {
                    skin::disabled()
                } else if hover == Some(ComposerHit::LayerMinus) {
                    skin::text()
                } else {
                    skin::muted()
                };
                let p_fg = if count >= 6 {
                    skin::disabled()
                } else if hover == Some(ComposerHit::LayerPlus) {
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
        },
    );
    route.mask_hint_drawn.set(painted.is_ok() && hint);
    let _ = EndPaint(hwnd, &ps);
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
