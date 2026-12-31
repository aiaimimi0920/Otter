//! Annotation-specific captionless input layer, attached to pin coordinates above DComp/layered images; not a standalone dialog.
use super::*;
use windows::Win32::UI::Controls::{
    EM_GETIMESTATUS, EM_SETIMESTATUS, EM_SETLIMITTEXT, EM_SETRECT, EM_SETSEL,
};
const MARKER: PCWSTR = w!("Otter.Annotation.Inline.Owner");
pub(super) const EPOCH: PCWSTR = w!("Otter.Annotation.Inline.Epoch");
pub(super) struct Window {
    hwnd: HWND,
    edit: HWND,
    marker: Box<u8>,
    keycap: Option<desktop::Window>,
    pub(super) font: std::cell::Cell<HFONT>,
    epoch: usize,
    pub(super) backing: std::cell::RefCell<Option<desktop::Window>>,
    pub(super) keyed: std::cell::Cell<bool>,
    inset: Option<i32>,
    pub(super) radius_px: std::cell::Cell<i32>,
    view: Option<Rc<boxed::View>>,
}
pub(super) unsafe fn make_font(
    font: &crate::text_annotation::TextFont,
    scale: f32,
    keyed: bool,
) -> Result<HFONT> {
    let h = CreateFontW(
        -(font.font_size() * scale).round().clamp(1.0, 2048.0) as i32,
        0,
        0,
        0,
        if font.bold() {
            FW_BOLD.0 as i32
        } else {
            FW_MEDIUM.0 as i32
        },
        0,
        0,
        0,
        DEFAULT_CHARSET,
        OUT_DEFAULT_PRECIS,
        CLIP_DEFAULT_PRECIS,
        if keyed {
            NONANTIALIASED_QUALITY
        } else {
            CLEARTYPE_QUALITY
        },
        DEFAULT_PITCH.0 as u32,
        &HSTRING::from(font.family()),
    );
    if h.is_invalid() {
        Err(Error::from_win32())
    } else {
        Ok(h)
    }
}
impl Window {
    pub(super) unsafe fn new(
        owner: HWND,
        initial: &str,
        font: &crate::text_annotation::TextFont,
        style: crate::stroke_style::StrokeStyle,
        scale: f32,
        geometry: Option<crate::text_annotation::TextBox>,
    ) -> Result<Self> {
        let limit = crate::text_annotation::MAX_TEXT_UNITS;
        if initial.contains('\0') || initial.encode_utf16().count() > limit {
            return Err(Error::new(
                E_INVALIDARG,
                "Text cannot be represented by EDIT; original retained",
            ));
        }
        let class = w!("Otter.Native.Annotation.Inline");
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(1);
        let epoch = NEXT
            .fetch_update(
                std::sync::atomic::Ordering::Relaxed,
                std::sync::atomic::Ordering::Relaxed,
                |value| value.checked_add(1),
            )
            .map_err(|_| Error::new(E_FAIL, "Inline text epoch exhausted"))?;
        if RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(messages::popup),
            lpszClassName: class,
            hCursor: LoadCursorW(None, IDC_IBEAM)?,
            ..Default::default()
        }) == 0
            && GetLastError() != ERROR_CLASS_ALREADY_EXISTS
        {
            return Err(Error::from_win32());
        }
        let paint = paint::Style::new(style);
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW
                | if paint.keyed() {
                    WS_EX_LAYERED
                } else {
                    WINDOW_EX_STYLE(0)
                },
            class,
            &windows::core::HSTRING::from(crate::ui_text::text("action-inline-text")),
            WS_POPUP | WS_CLIPCHILDREN,
            0,
            0,
            1,
            1,
            Some(owner),
            None,
            None,
            None,
        )?;
        let mut ui = Self {
            hwnd,
            edit: HWND::default(),
            marker: Box::new(0),
            keycap: None,
            font: std::cell::Cell::new(HFONT::default()),
            epoch,
            backing: std::cell::RefCell::new(None),
            keyed: std::cell::Cell::new(paint.keyed()),
            view: None,
            inset: geometry.map(|b| (b.padding() * scale).round() as i32),
            radius_px: std::cell::Cell::new(if geometry.is_some() && paint.has_fill() {
                (style.corner_radius() * scale).round() as i32
            } else {
                0
            }),
        };
        if let Err(error) = SetPropW(
            hwnd,
            MARKER,
            Some(HANDLE((&*ui.marker as *const u8).cast_mut().cast())),
        ) {
            let _ = DestroyWindow(hwnd);
            return Err(error);
        }
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, owner.0 as isize);
        SetPropW(hwnd, EPOCH, Some(HANDLE(epoch as *mut _)))?;
        // Inherit actual-host screenshot protection read-only; on failure hide the attached layer that might expose input.
        let mut affinity = 0;
        GetWindowDisplayAffinity(owner, &mut affinity)?;
        SetWindowDisplayAffinity(hwnd, WINDOW_DISPLAY_AFFINITY(affinity))?;
        paint.install(hwnd)?;
        // This cue is not part of the editable image; failure must never block typing.
        ui.keycap = keycap::create(hwnd)
            .inspect_err(|e| eprintln!("native-inline-keycap: {e}"))
            .ok();
        let backing = paint.backing(class, owner)?;
        if let Some(b) = &backing {
            SetWindowDisplayAffinity(b.0, WINDOW_DISPLAY_AFFINITY(affinity))?;
        }
        *ui.backing.borrow_mut() = backing;
        ui.edit = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("EDIT"),
            w!(""),
            WS_CHILD
                | WS_TABSTOP
                | if geometry.is_some() {
                    WS_CLIPCHILDREN
                } else {
                    WINDOW_STYLE(0)
                }
                | WINDOW_STYLE(
                    (ES_MULTILINE
                        | ES_AUTOVSCROLL
                        | ES_WANTRETURN
                        | if geometry.is_none() {
                            ES_AUTOHSCROLL
                        } else {
                            0
                        }) as u32,
                ),
            1,
            1,
            1,
            1,
            Some(hwnd),
            None,
            None,
            None,
        )?;
        let hfont = make_font(font, scale, ui.keyed.get())?;
        ui.font.set(hfont);
        SendMessageW(ui.edit, WM_SETFONT, Some(WPARAM(hfont.0 as usize)), None);
        // EDIT stores CRLF pairs; the model counts one unit for a normalized newline.
        SendMessageW(
            ui.edit,
            EM_SETLIMITTEXT,
            Some(WPARAM(if geometry.is_some() { limit * 2 } else { limit })),
            None,
        );
        let status = SendMessageW(
            ui.edit,
            EM_GETIMESTATUS,
            Some(WPARAM(EMSIS_COMPOSITIONSTRING as usize)),
            None,
        );
        SendMessageW(
            ui.edit,
            EM_SETIMESTATUS,
            Some(WPARAM(EMSIS_COMPOSITIONSTRING as usize)),
            Some(LPARAM(status.0 | EIMES_COMPLETECOMPSTRKILLFOCUS as isize)),
        );
        let initial = if geometry.is_some() {
            initial
                .replace("\r\n", "\n")
                .replace('\r', "\n")
                .replace('\n', "\r\n")
        } else {
            initial.into()
        };
        SetWindowTextW(ui.edit, &HSTRING::from(initial))?;
        messages::install(ui.edit)?;
        if let Some(b) = geometry {
            ui.view = Some(boxed::View::install(
                ui.edit,
                scale,
                b.padding(),
                ui.keyed.get(),
            )?);
        }
        Ok(ui)
    }
    pub(super) fn popup_hwnd(&self) -> HWND {
        self.hwnd
    }
    pub(super) fn edit_hwnd(&self) -> HWND {
        self.edit
    }
    pub(super) fn boxed_view(&self) -> Option<&Rc<boxed::View>> {
        self.view.as_ref()
    }
    pub(super) unsafe fn measure(
        &self,
        text: &TextAnnotation,
        crlf: Vec<(u32, u32)>,
    ) -> Result<Point> {
        match &self.view {
            Some(view) => view.update(text, crlf),
            None => desktop::annotation_text::measure(text),
        }
    }
    pub(super) fn clear_layout(&self) {
        if let Some(view) = &self.view {
            view.clear();
        }
    }
    #[cfg(test)]
    pub(super) fn hwnd(&self) -> HWND {
        self.hwnd
    }
    pub(super) fn matches(&self, epoch: WPARAM, sender: LPARAM) -> bool {
        epoch.0 == self.epoch && sender.0 == self.hwnd.0 as isize
    }
    pub(super) unsafe fn alive(&self) -> bool {
        GetPropW(self.hwnd, MARKER).0 == (&*self.marker as *const u8).cast_mut().cast()
    }
    pub(super) unsafe fn contains(&self, hwnd: HWND) -> bool {
        self.alive() && (hwnd == self.hwnd || hwnd == self.edit)
    }
    pub(super) unsafe fn forward_click(&self, owner: HWND, message: &MSG) -> bool {
        if message.hwnd != owner
            || !matches!(
                message.message,
                WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_RBUTTONDOWN | WM_MBUTTONDOWN
            )
        {
            return false;
        }
        let Some(point) = self.keyed_edit_point(message.pt) else {
            return false;
        };
        // Color-keyed pixels hit the owned document beneath the EDIT. Route only
        // that document's click, never a click targeting another window.
        let _ = SetFocus(Some(self.edit));
        SendMessageW(
            self.edit,
            message.message,
            Some(message.wParam),
            Some(LPARAM(
                (u32::from(point.x as u16) | (u32::from(point.y as u16) << 16)) as isize,
            )),
        );
        true
    }
    pub(super) unsafe fn keyed_edit_point(&self, mut point: POINT) -> Option<POINT> {
        let mut rect = RECT::default();
        (self.keyed.get()
            && self.alive()
            && ScreenToClient(self.edit, &mut point).as_bool()
            && GetClientRect(self.edit, &mut rect).is_ok()
            && PtInRect(&rect, point).as_bool())
        .then_some(point)
    }
    pub(super) unsafe fn place(&self, origin: POINT, size: Point) -> Result<()> {
        if !self.alive() {
            return Err(Error::new(E_HANDLE, "Inline text window retired"));
        }
        // A fixed-width draft wraps at the exact document width. Grow its
        // decoration outwards instead of borrowing pixels from the EDIT.
        let extra = i32::from(self.keyed.get() && self.inset.is_some() && size.x >= 4.);
        let origin = POINT {
            x: origin.x.saturating_sub(extra),
            y: origin.y.saturating_sub(extra),
        };
        let outer = Point {
            x: size.x + (extra * 2) as f32,
            y: size.y + (extra * 2) as f32,
        };
        SetWindowPos(
            self.hwnd,
            None,
            origin.x,
            origin.y,
            outer.x as i32,
            outer.y as i32,
            SWP_NOACTIVATE | SWP_NOZORDER,
        )?;
        let backing_hwnd = self.backing.borrow().as_ref().map(|b| b.0);
        if let Some(b_hwnd) = backing_hwnd {
            SetWindowPos(
                b_hwnd,
                Some(self.hwnd),
                origin.x,
                origin.y,
                outer.x as i32,
                outer.y as i32,
                SWP_NOACTIVATE,
            )?;
        }
        let radius = self.radius_px.get();
        if radius > 0 {
            let (w, h) = (outer.x as i32, outer.y as i32);
            paint::rounded(self.hwnd, w, h, radius)?;
            if let Some(b_hwnd) = backing_hwnd {
                paint::rounded(b_hwnd, w, h, radius)?;
            }
        } else {
            let _ = SetWindowRgn(self.hwnd, None, true);
        }
        let edge = if self.keyed.get() && outer.x >= 6. {
            2
        } else {
            1
        };
        SetWindowPos(
            self.edit,
            None,
            edge,
            edge,
            outer.x as i32 - 2 * edge,
            outer.y as i32 - 2 * edge,
            SWP_NOACTIVATE | SWP_NOZORDER,
        )?;
        let mut rect = if let Some(inset) = self.inset {
            RECT {
                left: inset,
                top: inset,
                right: (size.x as i32 - 2 - inset).max(inset + 1),
                bottom: (size.y as i32 - 2 - inset).max(inset + 1),
            }
        } else {
            RECT {
                left: 3,
                top: 3,
                right: size.x as i32 - 5,
                bottom: size.y as i32 - 5,
            }
        };
        // Preserve the free EDIT caret origin when the chrome grows a second pixel.
        let _ = OffsetRect(&mut rect, 1 + extra - edge, 1 + extra - edge);
        SendMessageW(
            self.edit,
            EM_SETRECT,
            None,
            Some(LPARAM((&rect as *const RECT) as isize)),
        );
        if let Some(view) = &self.view {
            view.place(outer.x as i32 - 2 * edge, outer.y as i32 - 2 * edge)?;
        }
        self.place_keycap();
        Ok(())
    }
    unsafe fn place_keycap(&self) {
        if let Some(cap) = &self.keycap {
            if let Err(e) = keycap::place(self.hwnd, cap.0) {
                let _ = ShowWindow(cap.0, SW_HIDE);
                eprintln!("native-inline-keycap-place: {e}");
            }
        }
    }
    pub(super) unsafe fn show(&self) -> Result<()> {
        let backing_hwnd = self.backing.borrow().as_ref().map(|b| b.0);
        if let Some(b_hwnd) = backing_hwnd {
            let _ = ShowWindow(b_hwnd, SW_SHOWNOACTIVATE);
        }
        let _ = ShowWindow(self.edit, SW_SHOWNOACTIVATE);
        let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
        self.place_keycap();
        RedrawWindow(
            Some(self.hwnd),
            None,
            None,
            RDW_INVALIDATE | RDW_ALLCHILDREN | RDW_UPDATENOW,
        )
        .ok()?;
        let _ = SetFocus(Some(self.edit));
        if GetFocus() != self.edit {
            return Err(Error::new(E_FAIL, "Inline text focus not acquired"));
        }
        // New text starts empty; re-editing places the caret at the end instead of selecting all old content and replacing it with the first character.
        SendMessageW(
            self.edit,
            EM_SETSEL,
            Some(WPARAM(usize::MAX)),
            Some(LPARAM(-1)),
        );
        Ok(())
    }
    pub(super) unsafe fn hide(&self) {
        if self.alive() {
            if let Some(cap) = &self.keycap {
                let _ = ShowWindow(cap.0, SW_HIDE);
            }
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
        let backing_hwnd = self.backing.borrow().as_ref().map(|b| b.0);
        if let Some(b_hwnd) = backing_hwnd {
            let _ = ShowWindow(b_hwnd, SW_HIDE);
        }
    }
    pub(super) unsafe fn text(&self) -> Result<String> {
        self.draft(false).map(|(value, _)| value)
    }
    pub(super) unsafe fn draft(&self, map_offsets: bool) -> Result<(String, Vec<(u32, u32)>)> {
        if !self.alive() {
            return Err(Error::new(E_HANDLE, "Inline text window retired"));
        }
        let len = GetWindowTextLengthW(self.edit);
        let limit = crate::text_annotation::MAX_TEXT_UNITS;
        if len < 0
            || len as usize
                > if self.inset.is_some() {
                    2 * limit
                } else {
                    limit
                }
        {
            return Err(Error::new(E_INVALIDARG, "Inline text exceeds unit limit"));
        }
        let mut buffer = vec![0_u16; len as usize + 1];
        if GetWindowTextW(self.edit, &mut buffer) != len {
            return Err(Error::new(E_FAIL, "Inline text changed during read"));
        }
        buffer.truncate(len as usize);
        let mut crlf = Vec::new();
        if self.inset.is_some() {
            let (mut read, mut write) = (0, 0);
            while read < buffer.len() {
                let mut unit = buffer[read];
                if unit == 13 {
                    unit = 10;
                    if buffer.get(read + 1) == Some(&10) {
                        if map_offsets {
                            crlf.push((write as u32, read as u32));
                        }
                        read += 1;
                    }
                }
                buffer[write] = unit;
                write += 1;
                read += 1;
            }
            buffer.truncate(write);
        }
        if buffer.len() > limit {
            return Err(Error::new(E_INVALIDARG, "Inline text exceeds unit limit"));
        }
        String::from_utf16(&buffer)
            .map(|s| (s, crlf))
            .map_err(|_| Error::new(E_INVALIDARG, "Invalid inline UTF-16"))
    }
}
impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            if self.alive() {
                self.keycap.take();
                let _ = RemovePropW(self.hwnd, MARKER);
                let _ = DestroyWindow(self.hwnd);
            }
            let hfont = self.font.get();
            if !hfont.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(hfont.0));
            }
        }
    }
}
