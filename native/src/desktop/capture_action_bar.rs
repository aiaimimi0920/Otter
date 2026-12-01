//! Docked selector actions share paint/hit rectangles and do not create
//! focus-stealing child windows. Session preference belongs to the UI thread.
use super::*;
thread_local! { static DOCK: Cell<bool> = const {Cell::new(false)}; }
pub(in crate::desktop) fn docked() -> bool {
    DOCK.get()
}
pub(in crate::desktop) fn toggle_dock() {
    DOCK.set(!DOCK.get());
}
const ACTIONS: [(Option<Intent>, &str); 5] = [
    (Some(Intent::CopyOnly), "capture-action-copy"),
    (Some(Intent::Pin), "capture-action-pin"),
    (Some(Intent::PinAndEdit), "capture-action-edit"),
    (Some(Intent::ExportDialog), "capture-action-save"),
    (None, "capture-action-cancel"),
];
fn rectangles(area: RECT, selection: RECT, dpi: u32) -> [RECT; 5] {
    let scale = |v: i32| (v * dpi.clamp(96, 768) as i32 + 48) / 96;
    let width = scale(64).min((area.right - area.left) / 5).max(1);
    let height = scale(26).min(area.bottom - area.top).max(1);
    let left = selection
        .left
        .clamp(area.left, (area.right - 5 * width).max(area.left));
    let top = if selection.bottom + height + 4 <= area.bottom {
        selection.bottom + 4
    } else {
        (selection.top - height - 4).max(area.top)
    };
    std::array::from_fn(|i| RECT {
        left: left + i as i32 * width,
        right: left + (i as i32 + 1) * width,
        top,
        bottom: top + height,
    })
}
unsafe fn layout(hwnd: HWND, state: &Selection) -> Option<[RECT; 5]> {
    if !state.dock || !state.adjusting.get() {
        return None;
    }
    let mut client = RECT::default();
    GetClientRect(hwnd, &mut client).ok()?;
    Some(rectangles(
        client,
        state.model.get().rect?,
        windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd),
    ))
}
pub(super) unsafe fn click(hwnd: HWND, state: &Selection, p: POINT) -> bool {
    let Some(items) = layout(hwnd, state) else {
        return false;
    };
    let Some(i) = items
        .iter()
        .position(|r| p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom)
    else {
        return false;
    };
    if let Some(intent) = ACTIONS[i].0 {
        state.intent.set(intent);
        state.accepted.set(true);
    }
    state.done.set(true);
    true
}
pub(super) unsafe fn draw(hwnd: HWND, state: &Selection, dc: HDC) -> Result<()> {
    if let Some(items) = layout(hwnd, state) {
        for (mut rect, (_, key)) in items.into_iter().zip(ACTIONS) {
            SetDCBrushColor(dc, COLORREF(0x31251f));
            FillRect(dc, &rect, HBRUSH(GetStockObject(DC_BRUSH).0));
            SetBkMode(dc, TRANSPARENT);
            SetTextColor(dc, COLORREF(0xffffff));
            let mut text: Vec<u16> = crate::ui_text::text(key).encode_utf16().collect();
            DrawTextW(
                dc,
                &mut text,
                &mut rect,
                DT_SINGLELINE | DT_VCENTER | DT_CENTER | DT_NOPREFIX,
            );
        }
    } else if let Some(r) = state.preview() {
        // Remain within the selector's ordinary dirty decoration bounds.
        let mut rect = RECT {
            left: r.left,
            top: r.top,
            right: r.left + 320,
            bottom: r.top + 22,
        };
        let mut text: Vec<u16> = crate::ui_text::text(if state.dock {
            "capture-adjust-hint"
        } else {
            "capture-release-hint"
        })
        .encode_utf16()
        .collect();
        SetBkMode(dc, OPAQUE);
        SetBkColor(dc, COLORREF(0x211b16));
        SetTextColor(dc, COLORREF(0xffffff));
        DrawTextW(dc, &mut text, &mut rect, DT_SINGLELINE | DT_NOPREFIX);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn release_message_routes_ctrl_and_ctrl_shift_without_touching_clipboard() {
        let area = RECT {
            left: -100,
            top: 0,
            right: 100,
            bottom: 150,
        };
        for (flags, intent) in [
            (0, Intent::Pin),
            (8, Intent::CopyOnly),
            (12, Intent::ExportDialog),
        ] {
            let (rect, actual) = select_intent(area, vec![], None, false, false, |hwnd| unsafe {
                SendMessageW(hwnd, WM_LBUTTONDOWN, None, Some(LPARAM(10 | 10 << 16)));
                SendMessageW(
                    hwnd,
                    WM_LBUTTONUP,
                    Some(WPARAM(flags)),
                    Some(LPARAM(40 | 30 << 16)),
                );
            })
            .unwrap()
            .unwrap();
            assert_eq!(actual, intent);
            assert_eq!(rect.left, -90);
            assert_eq!(rect.bottom, if flags == 12 { 40 } else { 30 });
        }
    }
    #[test]
    fn docked_release_waits_for_a_named_action_before_submitting() {
        let screen = RECT {
            left: -300,
            top: 0,
            right: 0,
            bottom: 180,
        };
        for (i, (expected, _)) in ACTIONS.into_iter().enumerate() {
            let selected = select_intent(screen, vec![], None, false, true, |hwnd| unsafe {
                let send = |message, x: isize, y: isize| {
                    SendMessageW(hwnd, message, None, Some(LPARAM(x | y << 16)))
                };
                send(WM_LBUTTONDOWN, 30, 30);
                send(WM_LBUTTONUP, 150, 90);
                let s = &*(GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Selection);
                assert!(s.adjusting.get() && !s.done.get());
                let b = layout(hwnd, s).unwrap()[i];
                send(
                    WM_LBUTTONDOWN,
                    ((b.left + b.right) / 2) as isize,
                    ((b.top + b.bottom) / 2) as isize,
                );
                assert!(s.done.get());
            })
            .unwrap();
            assert_eq!(selected.map(|(_, intent)| intent), expected);
        }
    }
}
