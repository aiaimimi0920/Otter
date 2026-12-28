//! Parameter colors and shared form painting; do not change control ownership or actions.
use super::*;
#[path = "parameter_panel_options_paint.rs"]
pub(super) mod options;
// GDI uses COLORREF (BGR); Graphite and the thumbnail renderer expose RGB and
// COLORREF respectively. Keep the conversion here, never in the source pixels.
#[derive(Clone, Copy)]
pub(in crate::desktop) struct Paint {
    pub panel: u32,
    pub control: u32,
    pub text: u32,
    pub muted: u32,
    pub accent: u32,
    pub edit_focus: u32,
    pub edit_ink: u32,
    pub empty: u32,
    pub selected: u32,
    pub selection_text: u32,
    pub selection_muted: u32,
    pub disabled_selection: u32,
}
const LEGACY: Paint = Paint {
    panel: 0x18120e,
    control: 0x201711,
    text: 0xeff8f7,
    muted: 0x9f9a92,
    accent: 0x38ffd9,
    edit_focus: 0xf1f5f3,
    edit_ink: 0x2b2520,
    empty: 0x110c09,
    selected: 0xf1f5f3,
    selection_text: 0x2b2520,
    selection_muted: 0x726b65,
    disabled_selection: 0xf1f5f3,
};
pub(in crate::desktop) fn panel() -> Paint {
    {
        let c = desktop::strip_theme::current().colors();
        let bgr = |rgb: u32| rgb.swap_bytes() >> 8;
        Paint {
            panel: bgr(c.panel),
            control: bgr(c.control),
            text: bgr(c.text),
            muted: bgr(c.disabled),
            accent: bgr(c.accent),
            edit_focus: bgr(c.hot),
            edit_ink: bgr(c.text),
            empty: bgr(c.empty),
            selected: bgr(c.switch_on),
            selection_text: bgr(c.thumb_on),
            selection_muted: bgr(c.disabled),
            disabled_selection: bgr(c.hot),
        }
    }
}

// Art picker and long-capture windows still use the original unthemed entry points.
pub(in crate::desktop) unsafe fn fill(dc: HDC, rect: &RECT, color: u32) {
    SetDCBrushColor(dc, COLORREF(color));
    FillRect(dc, rect, HBRUSH(GetStockObject(DC_BRUSH).0));
}
pub(in crate::desktop) unsafe fn colors(msg: u32, wp: WPARAM, lp: LPARAM, error: bool) -> LRESULT {
    control_colors(msg, wp, lp, error, LEGACY)
}
pub(super) unsafe fn control_colors(
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    error: bool,
    paint: Paint,
) -> LRESULT {
    let dc = HDC(wp.0 as *mut _);
    let focus = msg == WM_CTLCOLOREDIT && GetFocus().0 as isize == lp.0;
    let background = if focus {
        paint.edit_focus
    } else if msg == WM_CTLCOLORSTATIC {
        paint.panel
    } else {
        paint.control
    };
    SetTextColor(
        dc,
        COLORREF(if error {
            0x5e3ff4
        } else if focus {
            paint.edit_ink
        } else {
            paint.text
        }),
    );
    SetBkColor(dc, COLORREF(background));
    SetDCBrushColor(dc, COLORREF(background));
    LRESULT(GetStockObject(DC_BRUSH).0 as isize)
}
pub(in crate::desktop) unsafe fn form(hwnd: HWND) -> Result<neuro_mini_ui::form::Form> {
    use neuro_mini_ui::{form::Form, theme::Density};
    // One reusable painter per UI thread. Release the cache borrow before painting.
    thread_local! { static FORM: RefCell<Option<Form>> = const { RefCell::new(None) }; }
    let dpi = GetDpiForWindow(hwnd).max(96);
    let theme = desktop::strip_theme::current();
    let cached = FORM.with_borrow(Clone::clone);
    if let Some(form) = cached {
        form.set_dpi(dpi)?;
        form.set_theme(theme);
        Ok(form)
    } else {
        let form = Form::new(theme, Density::Compact, dpi)?;
        FORM.set(Some(form.clone()));
        Ok(form)
    }
}

pub(super) unsafe fn draw_button(_ui: &Ui, item: &DRAWITEMSTRUCT) {
    match graphite_button(_ui, item) {
        Ok(()) => return,
        Err(error) => eprintln!("native-parameter-form: {error}"),
    }
    button(item);
}
unsafe fn graphite_button(ui: &Ui, item: &DRAWITEMSTRUCT) -> Result<()> {
    use neuro_mini_ui::{
        form::{Button, ButtonState},
        theme::Interaction,
    };
    let hwnd = item.hwndItem;
    // Use the snapshot behind the existing notification, not the displayed label or a new toggle state.
    let (kind, checked, skip) = {
        let bindings = ui.bindings.borrow();
        let binding = bindings.iter().find(|b| b.hwnd == hwnd);
        match binding.map(|b| &b.kind) {
            Some(controls::Kind::Run(_)) => (Button::Primary, false, 0),
            Some(controls::Kind::Setting(..)) => {
                let value = ui
                    .captions
                    .borrow()
                    .iter()
                    .find(|(h, _)| *h == hwnd)
                    .and_then(|(_, caption)| caption.checked);
                match value {
                    Some(v) => (Button::Switch, v, 2),
                    None => (Button::Secondary, false, 0),
                }
            }
            Some(controls::Kind::Choice(snapshot, i))
                if binding.is_some_and(|b| {
                    b.key.ends_with(":boolean")
                        || ui.inline
                            && b.key.ends_with(":value")
                            && matches!(snapshot.choices[*i].action, Action::Set(_))
                }) =>
            {
                (
                    Button::Switch,
                    snapshot.choices[*i].checked,
                    usize::from(ui.inline),
                )
            }
            _ => (Button::Secondary, false, 0),
        }
    };
    let mut text = [0u16; 260];
    let len = GetWindowTextW(hwnd, &mut text) as usize;
    let flags = item.itemState.0;
    let interaction = if flags & ODS_DISABLED.0 != 0 || !IsWindowEnabled(hwnd).as_bool() {
        Interaction::Disabled
    } else if flags & ODS_SELECTED.0 != 0 {
        Interaction::Pressed
    } else if flags & ODS_HOTLIGHT.0 != 0 {
        Interaction::Hover
    } else {
        Interaction::Idle
    };
    let state = ButtonState {
        kind,
        checked,
        interaction,
        focus: flags & ODS_FOCUS.0 != 0 && flags & ODS_NOFOCUSRECT.0 == 0,
    };
    form(hwnd)?.paint_button(item.hDC, item.rcItem, state, &mut text[skip.min(len)..len])
}

pub(in crate::desktop) unsafe fn button(item: &DRAWITEMSTRUCT) {
    let result = neuro_mini_ui::paint_batch::control(item.hDC, item.rcItem, |out| {
        let mut buffered = *item;
        buffered.hDC = out;
        button_frame(&buffered);
        Ok(())
    });
    if let Err(error) = result {
        eprintln!("native-parameter-button: {error}");
    }
}
unsafe fn button_frame(item: &DRAWITEMSTRUCT) {
    let disabled = item.itemState.0 & ODS_DISABLED.0 != 0;
    let font = SendMessageW(item.hwndItem, WM_GETFONT, None, None);
    let old = SelectObject(item.hDC, HGDIOBJ(font.0 as *mut _));
    fill(
        item.hDC,
        &item.rcItem,
        if item.itemState.0 & ODS_SELECTED.0 != 0 {
            0x2c2218
        } else {
            LEGACY.control
        },
    );
    SetTextColor(
        item.hDC,
        COLORREF(if disabled { LEGACY.muted } else { LEGACY.text }),
    );
    SetBkMode(item.hDC, TRANSPARENT);
    let mut text = [0u16; 260];
    let count = GetWindowTextW(item.hwndItem, &mut text) as usize;
    let mut rect = item.rcItem;
    rect.left += 6;
    rect.right -= 6;
    DrawTextW(
        item.hDC,
        &mut text[..count],
        &mut rect,
        DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
    );
    if item.itemState.0 & ODS_FOCUS.0 != 0 {
        SetDCBrushColor(item.hDC, COLORREF(LEGACY.accent));
        FrameRect(item.hDC, &item.rcItem, HBRUSH(GetStockObject(DC_BRUSH).0));
    }
    SelectObject(item.hDC, old);
}
