//! Export modal buttons share the same buffered Neuro presentation as the Art picker.
use super::*;
pub(in crate::desktop) unsafe fn draw(item: &DRAWITEMSTRUCT, active: bool) {
    if let Err(e) = neuro_mini_ui::paint_batch::control(item.hDC, item.rcItem, |dc| {
        button_face(dc, item, active);
        Ok(())
    }) {
        eprintln!("native-dialog-button: {e}");
        button_face(item.hDC, item, active);
    }
}
unsafe fn button_face(dc: HDC, item: &DRAWITEMSTRUCT, active: bool) {
    let rc = item.rcItem;
    let p = skin::palette(item.hwndItem);
    // prepare_button owns hover enter/leave; sample its scoped HWND state,
    // not the global cursor while replaying a draw or WM_PRINTCLIENT.
    let hot = item.itemState.0 & ODS_HOTLIGHT.0 != 0
        || !GetPropW(item.hwndItem, windows::core::w!("NeuroMini.Button.Hover")).is_invalid();
    let disabled = item.itemState.0 & ODS_DISABLED.0 != 0;
    let focus = item.itemState.0 & ODS_FOCUS.0 != 0;
    SetDCBrushColor(
        dc,
        color(if hot || item.itemState.0 & ODS_SELECTED.0 != 0 {
            p.text
        } else {
            p.control
        }),
    );
    FillRect(dc, &rc, HBRUSH(GetStockObject(DC_BRUSH).0));
    let ink = color(if disabled {
        p.muted
    } else if hot || item.itemState.0 & ODS_SELECTED.0 != 0 {
        p.control
    } else if active || focus {
        p.signal
    } else {
        p.text
    });
    let _ = SetTextColor(dc, ink);
    let _ = SetBkMode(dc, TRANSPARENT);
    if focus || active {
        SetDCBrushColor(dc, color(p.signal));
        FrameRect(dc, &rc, HBRUSH(GetStockObject(DC_BRUSH).0));
    }
    let font_msg = SendMessageW(item.hwndItem, WM_GETFONT, None, None);
    let font = if font_msg.0 != 0 {
        HGDIOBJ(font_msg.0 as *mut _)
    } else {
        GetStockObject(DEFAULT_GUI_FONT)
    };
    let old_font = SelectObject(dc, font);
    let mut text = [0u16; 128];
    let len = GetWindowTextW(item.hwndItem, &mut text) as usize;
    let mut bounds = rc;
    DrawTextW(
        dc,
        &mut text[..len],
        &mut bounds,
        DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
    );
    let _ = SelectObject(dc, old_font);
}
