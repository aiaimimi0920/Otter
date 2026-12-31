//! Owned, nonactivating palette popup. The owner is looked up only for a synchronous message.
use super::{input, session};
use crate::desktop::{buffered_paint, modal_shell, pin_palette_dock_paint, strip_theme, State};
use crate::win_prelude::windowsandmessaging::*;
use otter_core::{capture_loupe_layout::scale, pin_palette_layout::place_dock};
use std::{cell::Cell, rc::Rc};
use windows::core::{w, Error, Result};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, DeleteObject, EndPaint, GetMonitorInfoW, InvalidateRect,
    MonitorFromWindow, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, FF_SWISS, HFONT,
    HGDIOBJ, MONITORINFO, MONITOR_DEFAULTTONEAREST, OUT_DEFAULT_PRECIS, PAINTSTRUCT,
    VARIABLE_PITCH,
};
#[cfg(test)]
use windows::Win32::Graphics::Gdi::{GdiFlush, GetPixel, GetUpdateRect, UpdateWindow};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};

const ID: usize = 0x2d60;
pub(super) struct Window {
    pub hwnd: Cell<HWND>,
    placed: Cell<Option<([i32; 4], u32)>>,
    font_dpi: Cell<u32>,
    ui_font: Cell<HFONT>,
    mono_font: Cell<HFONT>,
}

unsafe fn make_dock_font(dpi: u32, dip: i32, weight: i32, face: windows::core::PCWSTR) -> HFONT {
    CreateFontW(
        -scale(dip, dpi).max(8),
        0,
        0,
        0,
        weight,
        0,
        0,
        0,
        DEFAULT_CHARSET,
        OUT_DEFAULT_PRECIS,
        CLIP_DEFAULT_PRECIS,
        CLEARTYPE_QUALITY,
        (VARIABLE_PITCH.0 | FF_SWISS.0) as u32,
        face,
    )
}

impl Window {
    pub(super) unsafe fn new(owner: HWND) -> Result<Rc<Self>> {
        let hwnd = crate::desktop::Window(CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            w!("STATIC"),
            w!(""),
            WS_POPUP | WS_CLIPSIBLINGS,
            0,
            0,
            1,
            1,
            Some(owner),
            None,
            None,
            None,
        )?);
        let mut affinity = 0;
        GetWindowDisplayAffinity(owner, &mut affinity)?;
        SetWindowDisplayAffinity(hwnd.0, WINDOW_DISPLAY_AFFINITY(affinity))?;
        strip_theme::modeless::attach(hwnd.0)?;
        modal_shell::apply_dark_frame(hwnd.0);
        let window = Rc::new(Self {
            hwnd: Cell::new(HWND::default()),
            placed: Cell::default(),
            font_dpi: Cell::new(0),
            ui_font: Cell::default(),
            mono_font: Cell::default(),
        });
        let pointer = Rc::into_raw(window.clone());
        if !SetWindowSubclass(hwnd.0, Some(procedure), ID, pointer as usize).as_bool() {
            drop(Rc::from_raw(pointer));
            return Err(Error::from_win32());
        }
        window.hwnd.set(hwnd.0);
        std::mem::forget(hwnd);
        Ok(window)
    }

    unsafe fn fonts(&self, dpi: u32) -> (HFONT, HFONT) {
        let dpi = dpi.max(96);
        if self.font_dpi.get() != dpi {
            self.clear_fonts();
            self.font_dpi.set(dpi);
        }
        if self.ui_font.get().is_invalid() {
            self.ui_font
                .set(make_dock_font(dpi, 11, 500, w!("Microsoft YaHei UI")));
        }
        if self.mono_font.get().is_invalid() {
            self.mono_font
                .set(make_dock_font(dpi, 11, 600, w!("Consolas")));
        }
        (self.ui_font.get(), self.mono_font.get())
    }

    unsafe fn clear_fonts(&self) {
        self.font_dpi.set(0);
        for slot in [&self.ui_font, &self.mono_font] {
            let hf = slot.replace(HFONT::default());
            if !hf.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(hf.0));
            }
        }
    }

    pub(super) unsafe fn destroy(&self) {
        let hwnd = self.hwnd.get();
        if !hwnd.is_invalid() {
            let _ = DestroyWindow(hwnd);
        }
        self.clear_fonts();
    }

    pub(super) unsafe fn invalidate(&self) {
        let _ = InvalidateRect(Some(self.hwnd.get()), None, false);
    }

    pub(super) unsafe fn follow(&self, owner: HWND, count: usize) -> Result<bool> {
        let mut bounds = RECT::default();
        GetWindowRect(owner, &mut bounds)?;
        let mut monitor = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        GetMonitorInfoW(
            MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST),
            &mut monitor,
        )
        .ok()?;
        let rect = |r: RECT| [r.left, r.top, r.right, r.bottom];
        let dpi = GetDpiForWindow(owner);
        let position @ [l, t, r, b] = place_dock(rect(bounds), rect(monitor.rcWork), dpi, count);
        let hwnd = self.hwnd.get();
        if self.placed.get() == Some((position, dpi)) && IsWindowVisible(hwnd).as_bool() {
            return Ok(false);
        }
        SetWindowPos(
            hwnd,
            None,
            l,
            t,
            r - l,
            b - t,
            SWP_NOACTIVATE | SWP_NOZORDER | SWP_SHOWWINDOW,
        )?;
        self.placed.set(Some((position, dpi)));
        self.invalidate();
        Ok(true)
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            self.clear_fonts();
        }
    }
}

unsafe extern "system" fn procedure(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    data: usize,
) -> LRESULT {
    if msg == WM_NCDESTROY {
        let _ = RemoveWindowSubclass(hwnd, Some(procedure), ID);
        let win = Rc::from_raw(data as *const Window);
        win.hwnd.set(HWND::default());
        win.clear_fonts();
        return DefSubclassProc(hwnd, msg, wp, lp);
    }
    if msg == WM_MOUSEACTIVATE {
        return LRESULT(MA_NOACTIVATE as isize);
    }
    if msg == WM_NCHITTEST {
        // A STATIC without SS_NOTIFY otherwise passes real mouse input through.
        return LRESULT(HTCLIENT as isize);
    }
    if msg == WM_ERASEBKGND {
        return LRESULT(1);
    }
    let Ok(owner) = GetWindow(hwnd, GW_OWNER) else {
        return DefSubclassProc(hwnd, msg, wp, lp);
    };
    let state = GetWindowLongPtrW(owner, GWLP_USERDATA) as *const State;
    let Some(state) = state.as_ref().filter(|s| s.lifetime.owns(owner)) else {
        return DefSubclassProc(hwnd, msg, wp, lp);
    };
    let Some(entry) = session(state).filter(|e| e.popup.hwnd.get() == hwnd) else {
        return DefSubclassProc(hwnd, msg, wp, lp);
    };
    if msg == WM_PAINT {
        if !entry.evidence.current(state) {
            super::close(owner, state);
            return LRESULT(0);
        }
        let mut ps = PAINTSTRUCT::default();
        let dc = BeginPaint(hwnd, &mut ps);
        let ready = entry.ready.borrow().clone();
        if let Some(ready) = ready {
            let mut client = RECT::default();
            if !dc.is_invalid() && GetClientRect(hwnd, &mut client).is_ok() {
                let dpi = GetDpiForWindow(owner);
                let fonts = entry.popup.fonts(dpi);
                let paint = |dc| {
                    pin_palette_dock_paint::paint(
                        dc,
                        client,
                        dpi,
                        fonts,
                        &ready.palette,
                        entry.format.get(),
                        entry.base.get(),
                        entry.hovered_hit.get(),
                    )
                };
                if let Ok(Some(frame)) = buffered_paint::Frame::begin(dc, &client) {
                    paint(frame.dc);
                    let _ = frame.commit();
                } else {
                    paint(dc);
                }
            }
        }
        let _ = EndPaint(hwnd, &ps);
        return LRESULT(0);
    }
    if input::pointer(owner, state, &entry, msg, lp) {
        return LRESULT(0);
    }
    DefSubclassProc(hwnd, msg, wp, lp)
}

#[cfg(test)]
#[test]
fn pin_palette_theme_repaints_in_place_preserving_swatch_pixels_and_pending_press() {
    use crate::desktop::{
        document_window::DocumentWindow, modal_bitmap_fixture, workspace_window_fixture, Apartment,
    };
    use neuro_mini_ui::theme::{Graphite, Preference};
    use otter_core::pin_palette_layout::{Dock, Hit};
    use windows::Win32::{
        Graphics::Direct2D::Common::D2D_SIZE_U,
        UI::Input::KeyboardAndMouse::{GetCapture, GetFocus},
    };

    workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _language = modal_bitmap_fixture::access_language();
        let _com = Apartment::new().unwrap();
        let _session = buffered_paint::Session::new().unwrap();
        let image = crate::image_decode::Image {
            width: 96,
            height: 64,
            pixels: [
                [0x30, 0x20, 0x10, 255].repeat(96 * 48),
                [0x44, 0xa5, 0xf9, 255].repeat(96 * 16),
            ]
            .concat()
            .into(),
        };
        let doc = DocumentWindow::create(
            workspace_window_fixture::register(),
            State::new(Some(image), true).unwrap(),
            false,
        )
        .unwrap();
        let owner = doc.window.0;
        let _ = ShowWindow(owner, SW_SHOWNOACTIVATE);
        let input = || (GetForegroundWindow(), GetFocus(), GetCapture());
        let before = input();
        super::toggle(owner, &doc.state).unwrap();
        let hwnd = super::wait_for_popup(owner, &doc.state);
        let entry = session(&doc.state).unwrap();
        let ready = entry.ready.borrow().clone().unwrap();
        assert_eq!(ready.palette.swatches.len(), 2);
        let dpi = GetDpiForWindow(owner);
        let mut area = RECT::default();
        GetClientRect(hwnd, &mut area).unwrap();
        let size = D2D_SIZE_U {
            width: area.right as u32,
            height: area.bottom as u32,
        };
        let layout = Dock::new(area.right, dpi, 2);
        let [l, t, r, b] = layout.colors[1];
        let xy = LPARAM(((((t + b) / 2) << 16) | ((l + r) / 2)) as isize);
        SendMessageW(hwnd, WM_RBUTTONDOWN, None, Some(xy));
        for (mode, theme, suffix) in [
            (Preference::Light, Graphite::Light, "light"),
            (Preference::Dark, Graphite::Dark, "dark"),
        ] {
            let _ = UpdateWindow(hwnd);
            assert!(!GetUpdateRect(hwnd, None, false).as_bool());
            strip_theme::publish(mode);
            assert!(
                GetUpdateRect(hwnd, None, false).as_bool(),
                "{suffix} invalidation"
            );
            let _ = UpdateWindow(hwnd);
            assert_eq!(entry.popup.hwnd.get(), hwnd);
            assert_eq!(modal_shell::theme(hwnd), Some(theme));
            assert_eq!(entry.pressed.get(), Some((1, Hit::Color(1))));
            assert_eq!(entry.base.get(), Some(0));
            assert_eq!(input(), before);
            // Reuse the actual HWND's buffered-paint inputs without sampling the screen.
            let dib = crate::software_dib::Bitmap::new(size).unwrap();
            pin_palette_dock_paint::paint(
                dib.dc(),
                area,
                dpi,
                entry.popup.fonts(dpi),
                &ready.palette,
                entry.format.get(),
                entry.base.get(),
                entry.hovered_hit.get(),
            );
            GdiFlush().ok().unwrap();
            let pixel = |x, y| GetPixel(dib.dc(), x, y).0.swap_bytes() >> 8;
            let c = theme.colors();
            assert_eq!(pixel(2, 2), c.background, "{suffix} shell");
            assert_eq!(pixel(layout.colors[0][0], t + 4), c.accent, "{suffix} base");
            assert_eq!(pixel(l, t + 4), c.edge, "{suffix} unselected");
            assert_eq!(pixel(l + 2, b - 2), c.panel, "{suffix} label");
            let [left, top, right, bottom] = layout.spectrum;
            assert_eq!(
                pixel(left + 2, (top + bottom) / 2),
                0x102030,
                "{suffix} spectrum"
            );
            assert_eq!(
                pixel(right - 3, (top + bottom) / 2),
                0xf9a544,
                "{suffix} spectrum"
            );
            assert_eq!(pixel((l + r) / 2, t + 2), 0xf9a544, "{suffix} swatch");
            strip_theme::samples::save_pixels(
                &format!("pin-palette-dock-{suffix}"),
                size,
                &dib.pixels(),
            );
        }
        SendMessageW(hwnd, WM_RBUTTONUP, None, Some(xy));
        assert_eq!(entry.base.get(), Some(1));
        super::close(owner, &doc.state);
        assert!(!strip_theme::modeless::tracks(hwnd));
        assert!(!IsWindow(Some(hwnd)).as_bool());
    });
}

#[cfg(test)]
#[test]
fn pin_palette_font_cache_retries_only_the_missing_font() {
    unsafe {
        let window = Window {
            hwnd: Cell::default(),
            placed: Cell::default(),
            font_dpi: Cell::new(96),
            ui_font: Cell::new(make_dock_font(96, 11, 500, w!("Microsoft YaHei UI"))),
            mono_font: Cell::default(),
        };
        let ui = window.ui_font.get();
        assert!(!ui.is_invalid());
        let (kept, mono) = window.fonts(96);
        assert_eq!(kept, ui);
        assert!(!mono.is_invalid());
        assert_eq!(window.fonts(96), (ui, mono));
    }
}

#[cfg(test)]
#[test]
fn pin_palette_owned_popup_follows_without_activation_and_is_destroyed_with_owner() {
    unsafe {
        let owner = crate::desktop::Window(
            CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                w!("STATIC"),
                w!(""),
                WS_POPUP,
                80,
                80,
                96,
                96,
                None,
                None,
                None,
                None,
            )
            .unwrap(),
        );
        let popup = Window::new(owner.0).unwrap();
        assert_eq!(GetWindow(popup.hwnd.get(), GW_OWNER).unwrap(), owner.0);
        assert_eq!(
            SendMessageW(popup.hwnd.get(), WM_NCHITTEST, None, None).0,
            HTCLIENT as isize
        );
        assert_eq!(
            SendMessageW(popup.hwnd.get(), WM_MOUSEACTIVATE, None, None).0,
            MA_NOACTIVATE as isize
        );
        let affinity = |hwnd| {
            let mut value = 0;
            GetWindowDisplayAffinity(hwnd, &mut value).unwrap();
            value
        };
        assert_eq!(affinity(owner.0), affinity(popup.hwnd.get()));
        popup.follow(owner.0, 3).unwrap();
        let a = popup.placed.get().unwrap().0;
        SetWindowPos(
            owner.0,
            None,
            220,
            200,
            120,
            130,
            SWP_NOZORDER | SWP_NOACTIVATE,
        )
        .unwrap();
        popup.follow(owner.0, 3).unwrap();
        let b = popup.placed.get().unwrap().0;
        assert_ne!(a, b);
        assert_ne!(GetForegroundWindow(), popup.hwnd.get());
        drop(owner);
        assert!(popup.hwnd.get().is_invalid());
    }
}
