//! A modeless HWND holds one Rc until NCDESTROY; callbacks retain no RefCell borrow across UI reentrancy.
use super::*;
use crate::win_prelude::gdi::*;
use windows::Win32::UI::Controls::DRAWITEMSTRUCT;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, IsWindowEnabled};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "projection_share_window_tests.rs"]
mod tests;
const USER: i32 = (2 * std::mem::size_of::<isize>()) as i32;
pub(super) unsafe fn create(model: &Rc<Model>) -> Result<()> {
    let template = layout::template();
    let hwnd = CreateDialogIndirectParamW(
        None,
        template.as_ptr().cast(),
        Some(model.owner),
        Some(procedure),
        LPARAM(Rc::as_ptr(model) as isize),
    )?;
    let mut affinity = 0;
    if GetWindowDisplayAffinity(model.owner, &mut affinity).is_ok() {
        let _ = SetWindowDisplayAffinity(hwnd, WINDOW_DISPLAY_AFFINITY(affinity));
    }
    place(model);
    let _ = ShowWindow(hwnd, SW_SHOW);
    Ok(())
}
pub(super) unsafe fn enable(hwnd: HWND, id: i32, enabled: bool) {
    if let Ok(control) = GetDlgItem(Some(hwnd), id) {
        if IsWindowEnabled(control).as_bool() != enabled {
            let _ = EnableWindow(control, enabled);
        }
    }
}
pub(super) unsafe fn place(m: &Model) {
    let Some(hwnd) = m.hwnd.get() else {
        return;
    };
    let mut rect = RECT::default();
    if GetWindowRect(m.owner, &mut rect).is_err() {
        return;
    }
    let dpi = GetDpiForWindow(m.owner).max(96);
    let mut monitor = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if !GetMonitorInfoW(
        MonitorFromWindow(m.owner, MONITOR_DEFAULTTONEAREST),
        &mut monitor,
    )
    .as_bool()
    {
        return;
    }
    let work = monitor.rcWork;
    let width = (layout::width(m) * dpi as i32 / 96).min(work.right - work.left);
    let height = (layout::height(m) * dpi as i32 / 96).min(work.bottom - work.top);
    let x = (rect.left + (rect.right - rect.left - width) / 2).clamp(work.left, work.right - width);
    let y =
        (rect.top + (rect.bottom - rect.top - height) / 2).clamp(work.top, work.bottom - height);
    let mut old = RECT::default();
    let positioned = GetWindowRect(hwnd, &mut old).is_ok();
    let (x, y) = if positioned && m.moved.get() {
        (
            old.left.clamp(work.left, work.right - width),
            old.top.clamp(work.top, work.bottom - height),
        )
    } else {
        (x, y)
    };
    if positioned
        && old
            == (RECT {
                left: x,
                top: y,
                right: x + width,
                bottom: y + height,
            })
    {
        return;
    }
    let _ = SetWindowPos(
        hwnd,
        None,
        x,
        y,
        width,
        height,
        SWP_NOZORDER | SWP_NOACTIVATE,
    );
    layout::arrange(hwnd, m, dpi);
}
pub(super) unsafe fn output(hwnd: HWND, m: &Model, visible: bool) {
    if !visible
        && m.code.borrow().is_none()
        && m.account_envelope.borrow().is_none()
        && m.link.borrow().is_empty()
    {
        return; // Do not repeatedly invalidate empty output, or idle WM_PAINT will perpetuate the message loop.
    }
    if !visible {
        m.code.borrow_mut().take();
        m.account_envelope.borrow_mut().take();
        m.envelope.borrow_mut().take();
        m.link.borrow_mut().clear();
    }
    if !m.receive {
        let text = m.link.borrow().clone();
        input(hwnd, if visible { &text } else { "" });
    }
    enable(hwnd, 1, visible);
    place(m);
    layout::arrange(hwnd, m, GetDpiForWindow(hwnd));
    let _ = InvalidateRect(Some(hwnd), None, true);
}
pub(super) unsafe fn input(hwnd: HWND, value: &str) {
    let mut buffer = vec![0u16; MAX_TEXT + 1];
    let length = GetDlgItemTextW(hwnd, 101, &mut buffer) as usize;
    if buffer[..length].iter().copied().ne(value.encode_utf16()) {
        let _ = SetDlgItemTextW(hwnd, 101, &HSTRING::from(value));
    }
}
pub(super) unsafe fn label(m: &Model, id: i32, key: &'static str) {
    match id {
        1 => m.primary_label.set(key),
        108 => m.action_label.set(key),
        _ => unreachable!("only dynamic share buttons have cached labels"),
    }
    let Some(hwnd) = m.hwnd.get() else {
        return;
    };
    let value = crate::ui_text::text_for(m.language.get(), key);
    let mut old = [0u16; 64];
    let length = GetDlgItemTextW(hwnd, id, &mut old) as usize;
    if old[..length].iter().copied().ne(value.encode_utf16()) {
        let _ = SetDlgItemTextW(hwnd, id, &HSTRING::from(value));
    }
}
pub(super) unsafe fn refresh_language(
    m: &Model,
    language: crate::ui_text::DisplayLanguage,
) -> Result<()> {
    if m.language.get() == language {
        return Ok(());
    }
    let Some(hwnd) = m.hwnd.get() else {
        return Ok(());
    };
    SetWindowTextW(
        hwnd,
        &HSTRING::from(crate::ui_text::text_for(language, "share-title")),
    )?;
    // Only presentation changes: retain input, decoding, generated QR data, and pending requests.
    for (id, key) in layout::FIXED_LABELS
        .into_iter()
        .chain([(1, m.primary_label.get()), (108, m.action_label.get())])
    {
        SetDlgItemTextW(
            hwnd,
            id,
            &HSTRING::from(crate::ui_text::text_for(language, key)),
        )?;
    }
    m.language.set(language);
    Ok(())
}
unsafe fn copy(m: &Model) -> Result<()> {
    let value = m.link.borrow().clone();
    let hwnd = m
        .hwnd
        .get()
        .ok_or_else(|| Error::new(E_ABORT, "Share closed"))?;
    if value.is_empty() || !m.output_current() {
        return Err(Error::new(E_ABORT, "Invitation unavailable"));
    }
    crate::desktop::clipboard::copy_text_checked(hwnd, &value, || {
        m.output_current() && m.hwnd.get() == Some(hwnd)
    })?;
    label(m, 1, "share-copied");
    if let Ok(edit) = GetDlgItem(Some(hwnd), 101) {
        SendMessageW(edit, 0x00b1, Some(WPARAM(0)), Some(LPARAM(-1)));
    }
    Ok(())
}
unsafe extern "system" fn edit_proc(
    hwnd: HWND,
    message: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    data: usize,
) -> LRESULT {
    // Default EDIT handling can also reenter the parent and trigger destruction; retain the model for the entire callback.
    let ptr = data as *const Model;
    Rc::increment_strong_count(ptr);
    let m = Rc::from_raw(ptr);
    if message == WM_COPY && !m.receive && !m.output_current() {
        return LRESULT(0);
    }
    let result = DefSubclassProc(hwnd, message, wp, lp);
    if message == WM_NCDESTROY {
        let _ = RemoveWindowSubclass(hwnd, Some(edit_proc), id);
    }
    result
}
// The unoccupied title span starts after the two scope tabs and ends before ×.
fn title_hit(p: POINT, width: i32, dpi: u32) -> bool {
    let px = |n: i32| (n * dpi.max(96) as i32 + 48) / 96;
    (0..px(32)).contains(&p.y) && (px(156)..width - px(34)).contains(&p.x)
}
unsafe extern "system" fn procedure(hwnd: HWND, message: u32, wp: WPARAM, lp: LPARAM) -> isize {
    if message == WM_INITDIALOG {
        let ptr = lp.0 as *const Model;
        Rc::increment_strong_count(ptr);
        SetWindowLongPtrW(hwnd, WINDOW_LONG_PTR_INDEX(USER), lp.0);
        let m = &*ptr;
        m.hwnd.set(Some(hwnd));
        let _ = crate::desktop::modal_shell::install_live(
            hwnd,
            &[101],
            &[],
            &[1, 2, 103, 104, 105, 108, 109, 110],
        );
        let _ = crate::desktop::modal_shell::segments::register(hwnd, &[&[104, 105], &[109, 110]]);
        if let Ok(edit) = GetDlgItem(Some(hwnd), 101) {
            SendMessageW(edit, 0x00c5, Some(WPARAM(MAX_TEXT)), Some(LPARAM(0)));
            SendMessageW(
                edit,
                0x00cf,
                Some(WPARAM(usize::from(!m.receive))),
                Some(LPARAM(0)),
            );
            let _ = SetWindowSubclass(edit, Some(edit_proc), 1, ptr as usize);
        }
        label(m, 1, m.primary_label.get());
        enable(hwnd, 1, false);
        layout::arrange(hwnd, m, GetDpiForWindow(hwnd));
        return 1;
    }
    let ptr = GetWindowLongPtrW(hwnd, WINDOW_LONG_PTR_INDEX(USER)) as *const Model;
    if ptr.is_null() {
        return 0;
    }
    // File selection, clipboard operations, and synchronous HWND messages can all destroy the current window.
    Rc::increment_strong_count(ptr);
    let retained = Rc::from_raw(ptr);
    let m = &*retained;
    match message {
        WM_NCHITTEST => {
            let mut point = POINT {
                x: lp.0 as i16 as i32,
                y: (lp.0 >> 16) as i16 as i32,
            };
            let mut bounds = RECT::default();
            if ScreenToClient(hwnd, &mut point).as_bool()
                && GetClientRect(hwnd, &mut bounds).is_ok()
                && title_hit(point, bounds.right, GetDpiForWindow(hwnd))
            {
                SetWindowLongPtrW(hwnd, WINDOW_LONG_PTR_INDEX(0), HTCAPTION as isize);
                return 1;
            }
            0
        }
        WM_EXITSIZEMOVE => {
            m.moved.set(true);
            0
        }
        WM_CLOSE => {
            m.create_pending.set(false);
            m.cancel_decode();
            m.cancel.store(true, Ordering::Release);
            let _ = DestroyWindow(hwnd);
            1
        }
        WM_NCDESTROY => {
            m.create_pending.set(false);
            m.cancel_decode();
            m.cancel.store(true, Ordering::Release);
            m.hwnd.set(None);
            SetWindowLongPtrW(hwnd, WINDOW_LONG_PTR_INDEX(USER), 0);
            drop(Rc::from_raw(ptr));
            0
        }
        WM_COMMAND => {
            let id = wp.0 & 0xffff;
            let notification = (wp.0 >> 16) as u32;
            let result = match id {
                108 if !m.receive || m.public.get() => {
                    m.create_pending.set(false);
                    if m.public.get() {
                        m.stop_account()
                    } else {
                        m.stop_lan()
                    }
                }
                109 | 110 => m.switch_scope(id == 110),
                2 => {
                    let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                    Ok(())
                }
                1 if m.receive => m.submit(),
                1 => copy(m),
                101 if notification == EN_CHANGE
                    && m.receive
                    && !m.qr.get()
                    && !m.account_import.get() =>
                {
                    let mut buffer = vec![0u16; MAX_TEXT + 1];
                    let count = GetDlgItemTextW(hwnd, 101, &mut buffer) as usize;
                    m.parsed(&String::from_utf16_lossy(&buffer[..count]));
                    Ok(())
                }
                104 | 105 => {
                    m.switch_tab(id == 104);
                    Ok(())
                }
                103 if m.receive && !m.account_import.get() => choose(&retained),
                _ => Ok(()),
            };
            if let Err(error) = result {
                m.set_status(&error.to_string());
            }
            1
        }
        WM_ERASEBKGND if wp.0 != 0 => {
            use crate::desktop::modal_shell::{self, aa, px};
            let dc = HDC(wp.0 as _);
            modal_shell::paint_surface(hwnd, dc, &[], None);
            let c = crate::desktop::strip_theme::current().colors();
            if !m.receive && !m.qr.get() {
                let mut bounds = RECT::default();
                if GetClientRect(hwnd, &mut bounds).is_ok() {
                    aa::rounded(
                        dc,
                        RECT {
                            left: px(hwnd, 8),
                            top: px(hwnd, 66),
                            right: bounds.right - px(hwnd, 8),
                            bottom: px(hwnd, 136),
                        },
                        0,
                        c.panel,
                        c.line,
                    );
                }
            }
            1
        }
        WM_DRAWITEM => {
            draw(m, &*(lp.0 as *const DRAWITEMSTRUCT));
            1
        }
        WM_CTLCOLORSTATIC if !m.receive && !m.qr.get() && GetDlgCtrlID(HWND(lp.0 as _)) == 102 => {
            // The sender status is drawn inside the link card, not on the dialog floor.
            let dc = HDC(wp.0 as _);
            let c = crate::desktop::strip_theme::current().colors();
            let panel = crate::desktop::modal_shell::bgr(c.panel);
            let _ = SetTextColor(dc, crate::desktop::modal_shell::bgr(c.text));
            let _ = SetBkColor(dc, panel);
            SetDCBrushColor(dc, panel);
            GetStockObject(DC_BRUSH).0 as isize
        }
        _ => crate::desktop::modal_shell::handle_chrome(hwnd, message, wp, lp, &[], None)
            .unwrap_or(0),
    }
}
unsafe fn choose(m: &Rc<Model>) -> Result<()> {
    use windows::Win32::UI::Controls::Dialogs::*;
    let _guard = crate::desktop::file_dialog::Guard::begin(&m.file_dialog_active)
        .ok_or_else(|| Error::new(E_ABORT, "File dialog already active"))?;
    let view = m
        .view
        .upgrade()
        .ok_or_else(|| Error::new(E_ABORT, "Share closed"))?;
    if view.borrow().share_decode.is_some() {
        return Err(Error::new(
            E_ABORT,
            crate::ui_text::text("share-decoder-busy"),
        ));
    }
    let epoch = m.input_epoch.get();
    let hwnd = m
        .hwnd
        .get()
        .ok_or_else(|| Error::new(E_ABORT, "Share closed"))?;
    let mut path = [0u16; 32768];
    let filter: Vec<u16> = format!("{}\0*.png\0\0", crate::ui_text::text("file-filter-png"))
        .encode_utf16()
        .collect();
    let mut options = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: hwnd,
        lpstrFile: windows::core::PWSTR(path.as_mut_ptr()),
        nMaxFile: path.len() as u32,
        lpstrFilter: windows::core::PCWSTR(filter.as_ptr()),
        Flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR | OFN_EXPLORER,
        ..Default::default()
    };
    if !GetOpenFileNameW(&mut options).as_bool() {
        return if CommDlgExtendedError() == COMMON_DLG_ERRORS(0) {
            Ok(())
        } else {
            Err(Error::new(E_FAIL, "PNG file dialog failed"))
        };
    }
    if m.cancel.load(Ordering::Acquire)
        || m.hwnd.get() != Some(hwnd)
        || !m.qr.get()
        || m.input_epoch.get() != epoch
        || view.borrow().origin.as_deref() != Some(&m.origin)
    {
        return Ok(());
    }
    let len = path.iter().position(|c| *c == 0).unwrap_or(path.len());
    let path = std::path::PathBuf::from(String::from_utf16_lossy(&path[..len]));
    if view.borrow().share_decode.is_some() {
        return Err(Error::new(
            E_ABORT,
            crate::ui_text::text("share-decoder-busy"),
        ));
    }
    m.cancel_decode();
    m.account_envelope.borrow_mut().take();
    m.envelope.borrow_mut().take();
    enable(hwnd, 1, false);
    view.borrow_mut().share_decode = Some(qr::Decode::start(path, m)?);
    m.set_status(crate::ui_text::text("share-recognizing"));
    Ok(())
}
unsafe fn draw(m: &Model, item: &DRAWITEMSTRUCT) {
    let dc = item.hDC;
    let rect = item.rcItem;
    if item.CtlID == 106 {
        let white = HBRUSH(GetStockObject(WHITE_BRUSH).0);
        let black = HBRUSH(GetStockObject(BLACK_BRUSH).0);
        FillRect(dc, &rect, white);
        if let Some(code) = m.code.borrow().as_ref() {
            let cell = ((rect.right - rect.left).min(rect.bottom - rect.top)
                / (code.size as i32 + 8))
                .max(1);
            let side = cell * code.size as i32;
            let left = (rect.left + rect.right - side) / 2;
            let top = (rect.top + rect.bottom - side) / 2;
            for (i, color) in code.colors.iter().enumerate() {
                if *color == qrcode::Color::Dark {
                    let x = left + (i % code.size) as i32 * cell;
                    let y = top + (i / code.size) as i32 * cell;
                    FillRect(
                        dc,
                        &RECT {
                            left: x,
                            top: y,
                            right: x + cell,
                            bottom: y + cell,
                        },
                        black,
                    );
                }
            }
        }
        return;
    }
    if item.CtlID == 2 {
        crate::desktop::modal_shell::controls::draw_close(item);
        return;
    }
    use crate::desktop::modal_shell::{self, controls::Style};
    let style = match item.CtlID {
        1 => Style::Primary,
        104 => Style::Segment { active: m.qr.get() },
        105 => Style::Segment {
            active: !m.qr.get(),
        },
        109 => Style::Segment {
            active: !m.public.get(),
        },
        110 => Style::Segment {
            active: m.public.get(),
        },
        108 if !m.receive => Style::Danger,
        _ => Style::Ghost,
    };
    modal_shell::controls::draw(item, style, modal_shell::bg_modal());
}
