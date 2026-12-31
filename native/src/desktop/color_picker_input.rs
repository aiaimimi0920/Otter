//! Topmost-aware popup window lifecycle, WndProc dispatch, and modal tracking loop.
use super::{
    controls::{self, child, palette},
    layout::{self, dip, inside, Layout},
    paint,
    value::{CodeMode, Hsva},
    Data, Options,
};
use crate::win_prelude::foundation::*;
use crate::win_prelude::gdi::*;
use crate::win_prelude::windowsandmessaging::*;
use neuro_mini_ui::{ColorAction, ColorResult, Rgba};
use std::cell::{Cell, RefCell};
use windows::core::{w, Error, Result, HSTRING};
use windows::Win32::Foundation::E_BOUNDS;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, WM_MOUSELEAVE};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging as wm;

const TIMER_ID: usize = 0x4f54_4350;

struct Popup {
    hwnd: HWND,
    data: Box<Data>,
}

impl Drop for Popup {
    fn drop(&mut self) {
        unsafe {
            if self.alive() {
                SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
                let _ = DestroyWindow(self.hwnd);
            }
        }
    }
}

impl Popup {
    unsafe fn alive(&self) -> bool {
        GetWindowLongPtrW(self.hwnd, GWLP_USERDATA) == &*self.data as *const Data as isize
    }
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Data;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wp, lp);
    }
    let d = &*ptr;
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_SETTINGCHANGE | WM_THEMECHANGED if d.theme().is_some() => {
            let _ = RedrawWindow(Some(hwnd), None, None, RDW_INVALIDATE | RDW_ALLCHILDREN);
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        #[cfg(test)]
        WM_PRINTCLIENT if wp.0 != 0 => {
            if let Err(e) = paint::shell(d, HDC(wp.0 as _)) {
                *d.error.borrow_mut() = Some(e);
                d.closed.set(true);
            }
            LRESULT(0)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut ps);
            if let Err(e) = paint::shell(d, dc) {
                *d.error.borrow_mut() = Some(e);
                d.closed.set(true);
            }
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_DRAWITEM if lp.0 != 0 => {
            if let Err(e) = paint::control(d, &*(lp.0 as *const DRAWITEMSTRUCT)) {
                *d.error.borrow_mut() = Some(e);
                d.closed.set(true);
            }
            LRESULT(1)
        }
        WM_CTLCOLOREDIT => {
            let dc = HDC(wp.0 as *mut _);
            let chrome = d.chrome();
            let bg = paint::color_ref(chrome.control);
            SetTextColor(dc, paint::color_ref(chrome.text));
            SetBkColor(dc, bg);
            SetDCBrushColor(dc, bg);
            LRESULT(GetStockObject(DC_BRUSH).0 as isize)
        }
        WM_COMMAND => {
            let (id, ev) = ((wp.0 & 0xffff) as i32, (wp.0 >> 16) as u16);
            if matches!(
                id,
                controls::ID_HEX
                    | controls::ID_R
                    | controls::ID_G
                    | controls::ID_B
                    | controls::ID_PERCENT
            ) {
                if matches!(ev as u32, EN_SETFOCUS | EN_KILLFOCUS) {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
                controls::on_edit_change(hwnd, d, id, ev);
            } else if ev == BN_CLICKED as u16 {
                match id {
                    controls::ID_CANCEL => d.closed.set(true),
                    controls::ID_APPLY => {
                        d.action
                            .set(ColorAction::Apply(d.value.get().rgba(d.layout.allow_alpha)));
                        d.closed.set(true);
                    }
                    controls::ID_PICK if d.layout.screen_pick => {
                        d.action.set(ColorAction::ScreenPick);
                        d.closed.set(true);
                    }
                    controls::ID_MODE => {
                        d.mode.set(d.mode.get().toggle());
                        controls::sync_inputs(hwnd, d);
                    }
                    controls::ID_PREVIEW => {
                        let text = d.value.get().hex6().to_lowercase();
                        let _ =
                            crate::desktop::clipboard::copy_full_text_checked(hwnd, &text, || {
                                IsWindow(Some(hwnd)).as_bool()
                            });
                    }
                    _ => {}
                }
            }
            LRESULT(0)
        }
        WM_CONTEXTMENU if HWND(wp.0 as *mut _) == child(hwnd, controls::ID_PREVIEW) => {
            let (r, g, b) = d.value.get().rgb();
            let text = format!("rgb({r}, {g}, {b})");
            let _ = crate::desktop::clipboard::copy_full_text_checked(hwnd, &text, || {
                IsWindow(Some(hwnd)).as_bool()
            });
            LRESULT(0)
        }
        WM_MOUSEMOVE if d.drag.get().is_some() => {
            let p = POINT {
                x: dip(lp.0 as i16 as i32, d.layout.dpi),
                y: dip((lp.0 >> 16) as i16 as i32, d.layout.dpi),
            };
            controls::sample_drag(hwnd, d, p);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            d.drag.set(None);
            if GetCapture() == hwnd {
                let _ = ReleaseCapture();
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            palette::hover(hwnd, d, None);
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            d.drag.set(None);
            LRESULT(0)
        }
        WM_CLOSE | WM_CANCELMODE => {
            d.closed.set(true);
            LRESULT(0)
        }
        WM_NCDESTROY => {
            d.drag.set(None);
            d.closed.set(true);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

unsafe fn in_family(owner: HWND, popup: HWND, fg: HWND) -> bool {
    !fg.is_invalid()
        && (fg == popup
            || IsChild(popup, fg).as_bool()
            || GetAncestor(owner, GA_ROOTOWNER) == GetAncestor(fg, GA_ROOTOWNER))
}

pub(super) unsafe fn track(
    owner: HWND,
    anchor: RECT,
    options: Options,
    draft_form: Option<neuro_mini_ui::form::Form>,
) -> Result<ColorResult> {
    if options.palette.len() > 4096 {
        return Err(Error::new(E_BOUNDS, "Color palette exceeds 4096 entries"));
    }
    if !GetCapture().is_invalid() {
        let _ = ReleaseCapture();
    }
    let dpi = if owner.is_invalid() {
        96
    } else {
        GetDpiForWindow(owner).max(96)
    };
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if !GetMonitorInfoW(MonitorFromRect(&anchor, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool() {
        return Err(Error::from_win32());
    }
    let lay = Layout::anchored(
        anchor,
        mi.rcWork,
        dpi,
        options.allow_alpha,
        options.screen_pick,
    );
    track_at(owner, lay, options, draft_form)
}

unsafe fn picker_data(
    owner: HWND,
    lay: Layout,
    options: Options,
    draft_form: Option<neuro_mini_ui::form::Form>,
) -> Result<Box<Data>> {
    let dpi = lay.dpi;
    let renderer = paint::Renderer::new()?;
    let font = controls::make_font(dpi, 12)?;
    let small_font = match controls::make_font(dpi, 10) {
        Ok(f) => f,
        Err(e) => {
            let _ = DeleteObject(HGDIOBJ(font.0));
            return Err(e);
        }
    };
    let initial = if options.allow_alpha {
        options.initial
    } else {
        Rgba::rgb(options.initial.r, options.initial.g, options.initial.b)
    };
    Ok(Box::new(Data {
        modal_owner: owner,
        draft_form,
        initial,
        value: Cell::new(Hsva::from_rgba(initial)),
        mode: Cell::new(CodeMode::Hex),
        palette: RefCell::new(options.palette),
        removed: RefCell::new(Vec::new()),
        selected: Cell::new(None),
        hot_swatch: Cell::new(None),
        hot_remove: Cell::new(false),
        scroll: Cell::new(0),
        drag: Cell::new(None),
        updating: Cell::new(false),
        closed: Cell::new(false),
        action: Cell::new(ColorAction::Cancel),
        error: RefCell::new(None),
        layout: lay,
        renderer,
        font,
        small_font,
    }))
}

unsafe fn track_at(
    owner: HWND,
    lay: Layout,
    options: Options,
    draft_form: Option<neuro_mini_ui::form::Form>,
) -> Result<ColorResult> {
    let data = picker_data(owner, lay, options, draft_form)?;
    let inst = HINSTANCE(GetModuleHandleW(None)?.0);
    let class = w!("Otter.Native.ModernColorPicker");
    if RegisterClassW(&WNDCLASSW {
        hInstance: inst,
        lpszClassName: class,
        lpfnWndProc: Some(wnd_proc),
        hCursor: LoadCursorW(None, IDC_ARROW)?,
        ..Default::default()
    }) == 0
        && GetLastError() != ERROR_CLASS_ALREADY_EXISTS
    {
        return Err(Error::from_win32());
    }
    let topmost = !owner.is_invalid() && layout::chain_topmost(owner);
    let ex_style = WS_EX_TOOLWINDOW
        | if topmost {
            WS_EX_TOPMOST
        } else {
            WINDOW_EX_STYLE(0)
        };
    let hwnd = CreateWindowExW(
        ex_style,
        class,
        &HSTRING::from(crate::ui_text::text("color-picker-title")),
        WS_POPUP | WS_CLIPCHILDREN,
        lay.screen.left,
        lay.screen.top,
        lay.screen.right - lay.screen.left,
        lay.screen.bottom - lay.screen.top,
        (!owner.is_invalid()).then_some(owner),
        None,
        Some(inst),
        None,
    )?;
    let popup = Popup { hwnd, data };
    SetWindowLongPtrW(hwnd, GWLP_USERDATA, &*popup.data as *const Data as isize);
    let affinity = layout::chain_affinity(owner);
    if affinity != 0 {
        let _ = SetWindowDisplayAffinity(hwnd, WINDOW_DISPLAY_AFFINITY(affinity));
    }
    let frame = paint::frame::install(hwnd, &popup.data, affinity)?;
    controls::create_controls(hwnd, &popup.data)?;

    let prev_focus = GetFocus();
    let mut owner_rect = RECT::default();
    let check_owner_rect = !owner.is_invalid() && GetWindowRect(owner, &mut owner_rect).is_ok();

    let result = (|| -> Result<ColorResult> {
        let _ = ShowWindow(popup.hwnd, SW_SHOWNORMAL);
        SetWindowPos(
            popup.hwnd,
            Some(if topmost { HWND_TOPMOST } else { HWND_TOP }),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        )?;
        let _ = ShowWindow(frame, SW_SHOWNOACTIVATE);
        let _ = SetFocus(Some(child(popup.hwnd, controls::ID_HEX)));
        #[cfg(test)]
        if let Some(observe) = super::ON_OPEN.take() {
            observe(popup.hwnd);
        }
        if SetTimer(Some(popup.hwnd), TIMER_ID, 50, None) == 0 {
            return Err(Error::from_win32());
        }
        pump_loop(&popup, owner, check_owner_rect, owner_rect)?;
        if let Some(err) = popup.data.error.borrow_mut().take() {
            return Err(err);
        }
        Ok(ColorResult {
            action: popup.data.action.get(),
            palette: popup.data.palette.borrow().clone(),
            removed: popup.data.removed.borrow().clone(),
        })
    })();

    if popup.alive() {
        let _ = KillTimer(Some(popup.hwnd), TIMER_ID);
        if GetCapture() == popup.hwnd {
            let _ = ReleaseCapture();
        }
    }
    drop(popup);
    if !owner.is_invalid()
        && IsWindow(Some(prev_focus)).as_bool()
        && GetAncestor(owner, GA_ROOTOWNER) == GetAncestor(GetForegroundWindow(), GA_ROOTOWNER)
    {
        let _ = SetFocus(Some(prev_focus));
    }
    result
}

unsafe fn pump_loop(
    popup: &Popup,
    owner: HWND,
    check_owner_rect: bool,
    owner_rect: RECT,
) -> Result<()> {
    let lay = popup.data.layout;
    while popup.alive() && !popup.data.closed.get() {
        if !owner.is_invalid() {
            let mut cur_rect = RECT::default();
            if !in_family(owner, popup.hwnd, GetForegroundWindow())
                || !IsWindowVisible(owner).as_bool()
                || (check_owner_rect
                    && (GetWindowRect(owner, &mut cur_rect).is_err() || cur_rect != owner_rect))
            {
                break;
            }
        }
        let mut m = MSG::default();
        let st = GetMessageW(&mut m, None, 0, 0).0;
        if st == -1 {
            return Err(Error::from_win32());
        }
        if st == 0 {
            PostQuitMessage(m.wParam.0 as i32);
            break;
        }
        if !popup.alive() {
            break;
        }
        let ours = m.hwnd == popup.hwnd || IsChild(popup.hwnd, m.hwnd).as_bool();
        match m.message {
            WM_KEYDOWN if m.wParam.0 == VK_ESCAPE.0 as usize => break,
            WM_KEYDOWN
                if ours
                    && m.hwnd == child(popup.hwnd, controls::ID_PALETTE)
                    && palette::key(popup.hwnd, &popup.data, VIRTUAL_KEY(m.wParam.0 as u16)) =>
            {
                continue
            }
            WM_KEYDOWN if ours && m.wParam.0 == VK_RETURN.0 as usize => {
                let f = GetFocus();
                let special = [
                    controls::ID_CANCEL,
                    controls::ID_MODE,
                    controls::ID_PICK,
                    controls::ID_PREVIEW,
                ]
                .into_iter()
                .any(|id| f == child(popup.hwnd, id));
                if special {
                    SendMessageW(f, BM_CLICK, None, None);
                } else {
                    popup.data.action.set(ColorAction::Apply(
                        popup.data.value.get().rgba(popup.data.layout.allow_alpha),
                    ));
                    popup.data.closed.set(true);
                }
                continue;
            }
            WM_MOUSEMOVE if ours => {
                let mut pt = POINT {
                    x: m.lParam.0 as i16 as i32,
                    y: (m.lParam.0 >> 16) as i16 as i32,
                };
                if ClientToScreen(m.hwnd, &mut pt).as_bool() {
                    palette::hover(popup.hwnd, &popup.data, Some(pt));
                }
            }
            // prepare_button registers TrackMouseEvent on the child, not the host.
            WM_MOUSELEAVE if ours && m.hwnd == child(popup.hwnd, controls::ID_PALETTE) => {
                palette::hover(popup.hwnd, &popup.data, None);
            }
            WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_NCLBUTTONDOWN
            | WM_NCRBUTTONDOWN
                if !ours =>
            {
                break;
            }
            wm::WM_LBUTTONDOWN | wm::WM_RBUTTONDOWN if ours => {
                let mut pt = POINT {
                    x: m.lParam.0 as i16 as i32,
                    y: (m.lParam.0 >> 16) as i16 as i32,
                };
                if ClientToScreen(m.hwnd, &mut pt).as_bool() {
                    let mut cl = pt;
                    if ScreenToClient(popup.hwnd, &mut cl).as_bool() {
                        let p = POINT {
                            x: dip(cl.x, lay.dpi),
                            y: dip(cl.y, lay.dpi),
                        };
                        if inside(lay.palette_area(), p) {
                            palette::click(popup.hwnd, &popup.data, p, m.message == WM_RBUTTONDOWN);
                            continue;
                        }
                        if m.message == WM_LBUTTONDOWN {
                            if let Some(kind) = lay.drag_at(p) {
                                let _ = SetFocus(Some(popup.hwnd));
                                popup.data.drag.set(Some(kind));
                                SetCapture(popup.hwnd);
                                controls::sample_drag(popup.hwnd, &popup.data, p);
                                continue;
                            }
                        }
                    }
                }
            }
            WM_MOUSEWHEEL if ours => {
                let delta = (m.wParam.0 >> 16) as i16 as i32;
                let max_s = Layout::max_scroll(popup.data.palette.borrow().len());
                popup
                    .data
                    .scroll
                    .set((popup.data.scroll.get() - delta * 25 / 120).clamp(0, max_s));
                palette::hover(popup.hwnd, &popup.data, Some(m.pt));
                let _ = InvalidateRect(Some(child(popup.hwnd, controls::ID_PALETTE)), None, false);
                continue;
            }
            WM_CANCELMODE | WM_SYSKEYDOWN => break,
            _ => {}
        }
        if !IsDialogMessageW(popup.hwnd, &m).as_bool() {
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
    Ok(())
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-surface")))]
#[path = "color_picker_tests.rs"]
mod tests;
