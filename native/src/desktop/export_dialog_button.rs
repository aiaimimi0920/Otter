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
    let disabled = item.itemState.0 & ODS_DISABLED.0 != 0;
    // prepare_button owns hover enter/leave; sample its scoped HWND state,
    // not the global cursor while replaying a draw or WM_PRINTCLIENT.
    let hot = !disabled
        && (item.itemState.0 & ODS_HOTLIGHT.0 != 0
            || !GetPropW(item.hwndItem, windows::core::w!("NeuroMini.Button.Hover")).is_invalid());
    let pressed = !disabled && item.itemState.0 & ODS_SELECTED.0 != 0;
    let focus = item.itemState.0 & ODS_FOCUS.0 != 0;
    SetDCBrushColor(dc, color(if hot || pressed { p.text } else { p.control }));
    FillRect(dc, &rc, HBRUSH(GetStockObject(DC_BRUSH).0));
    let ink = color(if disabled {
        p.muted
    } else if hot || pressed {
        p.control
    } else if active || focus {
        p.signal
    } else {
        p.text
    });
    let _ = SetTextColor(dc, ink);
    let _ = SetBkMode(dc, TRANSPARENT);
    if !disabled && (focus || active) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use windows::core::w;

    fn bgr(rgb: u32) -> [u8; 3] {
        [rgb as u8, (rgb >> 8) as u8, (rgb >> 16) as u8]
    }

    #[test]
    fn disabled_hot_active_button_keeps_muted_face_without_inversion_or_signal_frame() {
        crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
            let owner = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("STATIC"),
                w!(""),
                WS_POPUP,
                0,
                0,
                32,
                32,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            let button = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("BUTTON"),
                w!(""),
                WS_CHILD,
                0,
                0,
                24,
                24,
                Some(owner),
                None,
                None,
                None,
            )
            .unwrap();
            let dc = CreateCompatibleDC(None);
            let mut bits = std::ptr::null_mut();
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: 24,
                    biHeight: -24,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let dib =
                CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0).unwrap();
            let old = SelectObject(dc, HGDIOBJ(dib.0));
            let slice = std::slice::from_raw_parts(bits.cast::<u8>(), 24 * 24 * 4);
            let px = |x: usize, y: usize| -> [u8; 3] {
                let i = (y * 24 + x) * 4;
                [slice[i], slice[i + 1], slice[i + 2]]
            };
            let mut item = DRAWITEMSTRUCT {
                CtlType: ODT_BUTTON,
                hwndItem: button,
                hDC: dc,
                rcItem: RECT {
                    left: 0,
                    top: 0,
                    right: 24,
                    bottom: 24,
                },
                ..Default::default()
            };
            for light in [false, true] {
                if light {
                    SetPropW(owner, super::LIGHT, Some(HANDLE(1usize as *mut _))).unwrap();
                } else {
                    let _ = RemovePropW(owner, super::LIGHT);
                }
                let p = skin::palette(button);
                item.itemState = ODS_FLAGS(ODS_DISABLED.0 | ODS_HOTLIGHT.0);
                draw(&item, true);
                assert_eq!(px(0, 0), bgr(p.control), "disabled border (light={light})");
                assert_eq!(px(2, 2), bgr(p.control), "disabled fill (light={light})");

                item.itemState = ODS_FLAGS(0);
                draw(&item, true);
                assert_eq!(px(0, 0), bgr(p.signal), "active border (light={light})");
                assert_eq!(px(2, 2), bgr(p.control), "active fill (light={light})");

                item.itemState = ODS_HOTLIGHT;
                draw(&item, false);
                assert_eq!(px(2, 2), bgr(p.text), "enabled hot fill (light={light})");
            }
            let _ = RemovePropW(owner, super::LIGHT);
            let _ = SelectObject(dc, old);
            let _ = DeleteObject(HGDIOBJ(dib.0));
            let _ = DeleteDC(dc);
            let _ = DestroyWindow(owner);
        });
    }
}
