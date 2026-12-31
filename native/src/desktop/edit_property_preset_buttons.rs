//! Mini-ui owns button layout, focus and the active SVG ring. A native accent
//! adds exact profile RGB without leaking dynamically allocated `'static` SVGs.
use super::{index, FIRST, MENU, OVERWRITE};
use crate::stroke_style::{Color, DashPattern};
use neuro_mini_ui::Icon;
use otter_core::tool_style_presets::{StylePresetSlot, SLOT_COUNT};
use std::cell::Cell;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    FillRect, GetStockObject, InvalidateRect, SetDCBrushColor, DC_BRUSH, HBRUSH,
};
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, ODS_DISABLED};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, IsWindowEnabled, VK_SHIFT};
use windows::Win32::UI::Shell::{
    DefSubclassProc, GetWindowSubclass, RemoveWindowSubclass, SetWindowSubclass,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetDlgCtrlID, GetDlgItem, GetParent, SendMessageW, BN_CLICKED, WM_COMMAND,
    WM_CONTEXTMENU, WM_DRAWITEM, WM_NCDESTROY,
};

const BUTTON: usize = 0x4F54_5001;
const DRAW: usize = 0x4F54_5002;

#[derive(Clone, Copy, PartialEq)]
pub(in crate::desktop::edit_properties) struct Preview {
    color: Color,
    width: u8,
    dash: DashPattern,
}
impl From<StylePresetSlot> for Preview {
    fn from(value: StylePresetSlot) -> Self {
        let (color, width, dash) = match value {
            StylePresetSlot::Geometry(s) => (s.paint.color, s.width, s.dash),
            StylePresetSlot::CalloutSerial(s) => {
                (s.leader_color, s.serial_radius / 7., DashPattern::Solid)
            }
            StylePresetSlot::Text(s) => (
                s.paint.color,
                if s.bold { 4. } else { 2. },
                DashPattern::Solid,
            ),
            StylePresetSlot::Redact(s) => (s.solid_color, s.width / 10., DashPattern::Solid),
        };
        Self {
            color,
            width: width.round().clamp(1., 5.) as u8,
            dash,
        }
    }
}
impl Preview {
    pub(super) fn icon(self) -> Icon {
        Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><ellipse cx="12" cy="12" rx="10" ry="10"/></svg>"#,
        )
    }
}

pub(super) unsafe fn slot_focused(panel: HWND, hwnd: HWND, focus: HWND) -> bool {
    if focus != hwnd || focus.is_invalid() {
        return false;
    }
    if focus == panel || neuro_mini_ui::property_window(panel) == Some(focus) {
        return true;
    }
    let mut name = [0; 16];
    GetClassNameW(focus, &mut name) == 6
        && String::from_utf16_lossy(&name[..6]).eq_ignore_ascii_case("button")
        && (GetParent(focus).ok() == Some(panel) || neuro_mini_ui::property_contains(panel, focus))
}

struct Button {
    panel: HWND,
    preview: Cell<Preview>,
}
pub(super) unsafe fn slot_id(panel: HWND, child: HWND) -> Option<u16> {
    let mut ptr = 0;
    if !GetWindowSubclass(child, Some(button), BUTTON, Some(&mut ptr)).as_bool()
        || (*(ptr as *const Button)).panel != panel
    {
        return None;
    }
    let raw = GetDlgCtrlID(child) as u16;
    let id = raw / 4;
    (raw % 4 == 0 && index(id).is_some()).then_some(id)
}
unsafe fn route(panel: HWND, child: HWND, action: isize) {
    if let Some(owner) = neuro_mini_ui::owner(panel) {
        SendMessageW(
            owner,
            super::super::super::tool_panel::EXECUTE,
            Some(WPARAM(child.0 as usize)),
            Some(LPARAM(action)),
        );
    }
}
pub(super) unsafe fn sync(panel: HWND, previews: [Preview; SLOT_COUNT]) {
    let Some(root) = neuro_mini_ui::property_window(panel) else {
        return;
    };
    for (i, preview) in previews.into_iter().enumerate() {
        let Ok(hwnd) = GetDlgItem(Some(root), i32::from(FIRST + i as u16) * 4) else {
            continue;
        };
        let mut existing = 0;
        if GetWindowSubclass(hwnd, Some(button), BUTTON, Some(&mut existing)).as_bool() {
            let button = &*(existing as *const Button);
            if button.preview.replace(preview) != preview {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            continue;
        }
        let Ok(parent) = GetParent(hwnd) else {
            continue;
        };
        if !SetWindowSubclass(parent, Some(paint), DRAW, 0).as_bool() {
            continue;
        }
        let state = Box::into_raw(Box::new(Button {
            panel,
            preview: Cell::new(preview),
        }));
        if !SetWindowSubclass(hwnd, Some(button), BUTTON, state as usize).as_bool() {
            drop(Box::from_raw(state));
        }
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}
unsafe extern "system" fn button(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    data: usize,
) -> LRESULT {
    if msg == WM_NCDESTROY {
        let _ = RemoveWindowSubclass(hwnd, Some(button), BUTTON);
        drop(Box::from_raw(data as *mut Button));
    } else if msg == WM_CONTEXTMENU && IsWindowEnabled(hwnd).as_bool() {
        route((*(data as *const Button)).panel, hwnd, MENU);
        return LRESULT(0);
    }
    DefSubclassProc(hwnd, msg, wp, lp)
}
unsafe extern "system" fn paint(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    if msg == WM_NCDESTROY {
        let _ = RemoveWindowSubclass(hwnd, Some(paint), DRAW);
    }
    // Mini-ui posts normal clicks. Capture Shift before the modifier can change.
    if msg == WM_COMMAND && wp.0 >> 16 == BN_CLICKED as usize && GetKeyState(VK_SHIFT.0 as i32) < 0
    {
        let child = HWND(lp.0 as _);
        let mut ptr = 0;
        if GetWindowSubclass(child, Some(button), BUTTON, Some(&mut ptr)).as_bool() {
            route((*(ptr as *const Button)).panel, child, OVERWRITE);
            return LRESULT(0);
        }
    }
    let result = DefSubclassProc(hwnd, msg, wp, lp);
    if msg == WM_DRAWITEM {
        if let Some(draw) = (lp.0 as *const DRAWITEMSTRUCT).as_ref() {
            let mut ptr = 0;
            if draw.itemState.0 & ODS_DISABLED.0 == 0
                && GetWindowSubclass(draw.hwndItem, Some(button), BUTTON, Some(&mut ptr)).as_bool()
            {
                accent(draw, (*(ptr as *const Button)).preview.get());
            }
        }
    }
    result
}

unsafe fn accent(draw: &DRAWITEMSTRUCT, preview: Preview) {
    let Color(r, g, b) = preview.color;
    let brush = HBRUSH(GetStockObject(DC_BRUSH).0);
    if brush.is_invalid() {
        return;
    }
    SetDCBrushColor(
        draw.hDC,
        COLORREF(u32::from(r) | u32::from(g) << 8 | u32::from(b) << 16),
    );
    let rect = draw.rcItem;
    let x = (rect.left + rect.right) / 2;
    let y = (rect.top + rect.bottom) / 2;
    let unit = ((rect.bottom - rect.top) as f32 / 28.).clamp(0.5, 8.);
    let scale = |n: i32| (n as f32 * unit).round() as i32;
    let half = scale(i32::from(preview.width)).max(1);
    let spans: &[(i32, i32)] = match preview.dash {
        DashPattern::Solid => &[(-5, 5)],
        DashPattern::Dash => &[(-5, -1), (1, 5)],
        DashPattern::DashDot => &[(-5, 0), (2, 4)],
    };
    for &(a, b) in spans {
        FillRect(
            draw.hDC,
            &RECT {
                left: x + scale(a),
                top: y - half / 2,
                right: x + scale(b),
                bottom: y - half / 2 + half,
            },
            brush,
        );
    }
}
