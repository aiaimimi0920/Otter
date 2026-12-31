//! One input-transparent popup per picker. Sampling uses physical coordinates and a bounded patch.
use super::{capture_pixel, image::Image, Window};
use crate::win_prelude::foundation::*;
use crate::win_prelude::windowsandmessaging::*;
use crate::{capture_loupe_layout::Bounds, color_format::Format};
use std::{
    cell::{Cell, OnceCell},
    rc::Rc,
    sync::Arc,
};
use windows::core::{w, Error, Result};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, DrawTextW, EndPaint, FillRect, FrameRect, GetStockObject, InvalidateRect,
    SelectObject, SetBkMode, SetDCBrushColor, SetTextColor, DC_BRUSH, DT_CENTER, DT_NOPREFIX,
    DT_SINGLELINE, DT_VCENTER, HBRUSH, HDC, PAINTSTRUCT, TRANSPARENT,
};
#[cfg(test)]
use windows::Win32::Graphics::Gdi::{GdiFlush, GetPixel};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
#[path = "capture_loupe_paint.rs"]
mod paint;
#[path = "capture_loupe_sampler.rs"]
mod sampler;
#[path = "capture_loupe_wcag_paint.rs"]
mod wcag_paint;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_MENU, VK_SHIFT};
pub(super) const UPDATE: u32 = WM_APP + 0x663;
pub(super) type Grid = [Option<[u8; 3]>; 225];
pub(super) struct Hud {
    owner: HWND,
    window_created: Cell<bool>,
    sampler: OnceCell<Option<sampler::Sampler>>,
    samples: Arc<sampler::Shared>,
    picture: Rc<paint::Picture>,
    displays: Vec<Bounds>,
    hidden: Cell<bool>,
    queued: Cell<bool>,
    lock_serial: Cell<u64>,
}
impl Hud {
    pub(super) unsafe fn new(owner: HWND) -> Result<Self> {
        let displays = super::capture_monitors::snapshot()?;
        let samples = sampler::Shared::new();
        let picture = Rc::new(paint::Picture::new(samples.clone()));
        // Defer popup HWND + synchronous DWM WDA_EXCLUDEFROMCAPTURE setup until the
        // user actually unhides the loupe (Z / W), keeping default overlay show free
        // of an unused compositor round-trip while still protecting before first show.
        Ok(Self {
            owner,
            window_created: Cell::new(false),
            sampler: OnceCell::new(),
            samples,
            picture,
            displays,
            hidden: Cell::new(true),
            queued: Cell::new(false),
            lock_serial: Cell::new(0),
        })
    }
    pub(super) unsafe fn ensure_window(&self) -> Result<HWND> {
        let existing = self.picture.window.get();
        if !existing.is_invalid() {
            return Ok(existing);
        }
        if self.window_created.get() || !IsWindow(Some(self.owner)).as_bool() {
            return Err(Error::new(E_ABORT, "Picker HUD owner closed"));
        }
        let window = Window(CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT,
            w!("STATIC"),
            w!(""),
            WS_POPUP | WS_DISABLED,
            0,
            0,
            1,
            1,
            Some(self.owner),
            None,
            None,
            None,
        )?);
        SetPropW(window.0, w!("NonRudeHWND"), Some(HANDLE(1usize as *mut _)))?;
        SetWindowDisplayAffinity(window.0, WDA_EXCLUDEFROMCAPTURE)?;
        let mut affinity = 0;
        if GetWindowDisplayAffinity(window.0, &mut affinity).is_err()
            || affinity != WDA_EXCLUDEFROMCAPTURE.0
        {
            return Err(Error::new(E_FAIL, "Picker HUD exclusion was not applied"));
        }
        SetLayeredWindowAttributes(window.0, COLORREF(0), 255, LWA_ALPHA)?;
        paint::attach(window.0, self.picture.clone())?;
        let hwnd = window.0;
        self.picture.window.set(hwnd);
        self.window_created.set(true);
        // WM_NCDESTROY clears the shared identity even if Windows destroys an
        // owned popup first. No later drop may destroy a recycled HWND.
        std::mem::forget(window);
        Ok(hwnd)
    }
    pub(super) fn hwnd(&self) -> HWND {
        self.picture.window.get()
    }
    #[cfg(test)]
    pub(super) fn is_hidden(&self) -> bool {
        self.hidden.get()
    }
    pub(super) unsafe fn hide(&self) {
        self.picture.placement.set(None);
        self.picture.pending.set(None);
        let hwnd = self.hwnd();
        if !hwnd.is_invalid() {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
    }
    pub(super) fn show(&self) {
        self.hidden.set(false);
    }
    pub(super) unsafe fn toggle(&self) {
        self.hidden.set(!self.hidden.get());
        if self.hidden.get() {
            self.hide();
        }
    }
    pub(super) fn use_boolean_tab(&self) {
        self.picture.boolean_tab.set(true);
    }

    pub(super) fn format(&self) -> Format {
        self.picture.format.get()
    }
    pub(super) fn cycle(&self) {
        self.picture.format.set(self.format().next());
        let hwnd = self.hwnd();
        if !hwnd.is_invalid() {
            unsafe {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
        }
    }
    pub(super) unsafe fn schedule(&self, owner: HWND) {
        if !self.hidden.get()
            && !self.queued.replace(true)
            && PostMessageW(Some(owner), UPDATE, WPARAM(0), LPARAM(0)).is_err()
        {
            self.queued.set(false);
        }
    }
    fn monitor(&self, x: i32, y: i32) -> Option<Bounds> {
        self.displays
            .iter()
            .copied()
            .find(|[l, t, r, b]| x >= *l && x < *r && y >= *t && y < *b)
    }
    pub(super) fn valid(&self, p: POINT) -> bool {
        self.monitor(p.x, p.y).is_some()
    }
    pub(super) fn displays(&self) -> &[Bounds] {
        &self.displays
    }
    // Outer None declines the command; inner None means single-color copy.
    pub(super) unsafe fn copy_key(&self, lp: LPARAM) -> Option<Option<[u8; 3]>> {
        self.copy_mode(
            lp.0 & (1 << 30) == 0 && plain_modifiers(),
            GetKeyState(VK_SHIFT.0 as i32) < 0,
        )
    }

    fn copy_mode(&self, admitted: bool, shift: bool) -> Option<Option<[u8; 3]>> {
        if !admitted || (shift && self.picture.pending.get().is_some()) {
            return None;
        }
        Some(if shift { self.picture.base.get() } else { None })
    }
    pub(super) unsafe fn copy_frozen(
        &self,
        hwnd: HWND,
        image: &Image,
        origin: POINT,
        lp: LPARAM,
    ) -> Option<Result<()>> {
        let base = self.copy_key(lp)?;
        let mut screen = POINT::default();
        GetCursorPos(&mut screen).ok()?;
        if !self.valid(screen) {
            return None;
        }
        let point = POINT {
            x: screen.x.checked_sub(origin.x)?,
            y: screen.y.checked_sub(origin.y)?,
        };
        let rgb = capture_pixel::valid_rgb(image, point)?;
        Some(copy_sample(hwnd, rgb, self.format(), base))
    }
    pub(super) unsafe fn key(
        &self,
        wp: WPARAM,
        lp: LPARAM,
        selection: Option<Bounds>,
        frozen: Option<(&Image, POINT)>,
    ) -> bool {
        if !matches!(wp.0, 0x5a | 0x09 | 0x57) || !plain_modifiers() {
            return false;
        }
        if lp.0 & (1 << 30) != 0 {
            return true;
        }
        let lock = match wp.0 {
            0x5a => {
                self.toggle();
                None
            }
            0x09 => {
                self.cycle();
                None
            }
            _ => self.wcag_key(GetKeyState(VK_SHIFT.0 as i32) < 0),
        };
        let mut p = POINT::default();
        if GetCursorPos(&mut p).is_ok() {
            if let Err(e) = self.refresh_at(p, selection, frozen, lock) {
                self.hidden.set(true);
                self.hide();
                eprintln!("native-picker-hud: {e}");
            }
        } else if lock.is_some() {
            self.picture.pending.set(None);
        }
        true
    }
    fn wcag_key(&self, replace: bool) -> Option<u64> {
        self.show();
        if !replace && (self.picture.base.get().is_some() || self.picture.pending.get().is_some()) {
            self.picture.pending.set(None);
            self.picture.base.set(None);
            return None;
        }
        let id = self.lock_serial.get().wrapping_add(1);
        self.lock_serial.set(id);
        self.picture.pending.set(Some(id));
        Some(id)
    }
    pub(super) unsafe fn refresh(
        &self,
        pointer: POINT,
        selection: Option<Bounds>,
        frozen: Option<(&Image, POINT)>,
    ) -> Result<()> {
        self.refresh_at(pointer, selection, frozen, None)
    }
    unsafe fn refresh_at(
        &self,
        pointer: POINT,
        selection: Option<Bounds>,
        frozen: Option<(&Image, POINT)>,
        lock: Option<u64>,
    ) -> Result<()> {
        self.queued.set(false);
        if self.hidden.get() {
            return Ok(());
        }
        let Some(monitor) = self.monitor(pointer.x, pointer.y) else {
            self.hide();
            return Ok(());
        };
        let start = POINT {
            x: pointer.x.saturating_sub(7),
            y: pointer.y.saturating_sub(7),
        };
        let hwnd = self.ensure_window()?;
        self.picture
            .placement
            .set(Some((monitor, pointer, selection)));
        if let Some((image, origin)) = frozen {
            let grid = std::array::from_fn(|i| {
                let x = start.x.saturating_add((i % 15) as i32);
                let y = start.y.saturating_add((i / 15) as i32);
                self.monitor(x, y)?;
                capture_pixel::valid_rgb(
                    image,
                    POINT {
                        x: x.checked_sub(origin.x)?,
                        y: y.checked_sub(origin.y)?,
                    },
                )
            });
            self.picture.grid.set(grid);
            if let Some(id) = lock {
                self.picture.finish_lock(id, grid[112]);
            }
            let _ = InvalidateRect(Some(hwnd), None, false);
        } else {
            let worker = self.sampler.get_or_init(|| {
                sampler::Sampler::start(hwnd, self.displays.clone(), self.samples.clone())
            });
            if !worker
                .as_ref()
                .is_some_and(|sampler| sampler.request(start, lock))
            {
                if let Some(id) = lock {
                    self.picture.finish_lock(id, None);
                }
            }
            self.picture.receive(hwnd);
        }
        self.picture.reposition(hwnd)
    }
}
unsafe fn plain_modifiers() -> bool {
    GetKeyState(VK_CONTROL.0 as i32) >= 0 && GetKeyState(VK_MENU.0 as i32) >= 0
}
pub(super) unsafe fn copy_sample(
    hwnd: HWND,
    rgb: [u8; 3],
    format: Format,
    base: Option<[u8; 3]>,
) -> Result<()> {
    if let Some(base) = base {
        let report = crate::wcag_contrast::WcagAudit::evaluate(base, rgb).format_report(format);
        super::clipboard::copy_text_checked(hwnd, &report, || true)
    } else {
        super::clipboard::copy_color(hwnd, rgb, format)
    }
}
impl Drop for Hud {
    fn drop(&mut self) {
        // Stop and join the background sampler before destroying the popup HWND.
        let _ = self.sampler.take();
        let hwnd = self.hwnd();
        if !hwnd.is_invalid() {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
        }
    }
}
// The two selectors share all HUD handling; only their commit semantics differ.
#[derive(Default)]
pub(super) struct Selector(OnceCell<Hud>);
impl Selector {
    pub(super) unsafe fn install(&self, hwnd: HWND) -> Result<()> {
        self.0
            .set(Hud::new(hwnd)?)
            .map_err(|_| Error::new(E_UNEXPECTED, "Duplicate picker HUD"))
    }
    pub(super) fn get(&self) -> Option<&Hud> {
        self.0.get()
    }
    pub(super) unsafe fn prime(&self, hwnd: HWND, pointer: &Cell<Option<POINT>>, origin: POINT) {
        let mut p = POINT::default();
        if GetCursorPos(&mut p).is_ok() {
            pointer.set(Some(POINT {
                x: p.x.saturating_sub(origin.x),
                y: p.y.saturating_sub(origin.y),
            }));
            self.schedule(hwnd);
        }
    }
    pub(super) unsafe fn schedule(&self, hwnd: HWND) {
        if let Some(h) = self.get() {
            h.schedule(hwnd)
        }
    }
    pub(super) unsafe fn dispatch(
        &self,
        _hwnd: HWND,
        msg: u32,
        wp: WPARAM,
        lp: LPARAM,
        point: Option<POINT>,
        selection: Option<RECT>,
        origin: POINT,
        image: Option<&Image>,
    ) -> bool {
        let Some(h) = self.get() else { return false };
        let rect = selection.map(|r| {
            [
                r.left.saturating_add(origin.x),
                r.top.saturating_add(origin.y),
                r.right.saturating_add(origin.x),
                r.bottom.saturating_add(origin.y),
            ]
        });
        match msg {
            WM_KEYDOWN => h.key(wp, lp, rect, image.map(|i| (i, origin))),
            UPDATE => {
                if let Some(p) = point {
                    if let Err(e) = h.refresh(
                        POINT {
                            x: p.x.saturating_add(origin.x),
                            y: p.y.saturating_add(origin.y),
                        },
                        rect,
                        image.map(|i| (i, origin)),
                    ) {
                        h.hidden.set(true);
                        h.hide();
                        eprintln!("native-picker-hud: {e}");
                    }
                } else {
                    h.queued.set(false);
                }
                true
            }
            _ => false,
        }
    }
}
#[cfg(test)]
#[test]
fn loupe_defaults_to_hidden_until_toggled() {
    unsafe {
        let owner = Window(
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("STATIC"),
                w!("loupe host"),
                WS_POPUP,
                0,
                0,
                8,
                8,
                None,
                None,
                None,
                None,
            )
            .unwrap(),
        );
        let hud = Hud::new(owner.0).unwrap();
        assert!(hud.hidden.get());
        assert!(hud.hwnd().is_invalid());
        hud.toggle();
        assert!(!hud.hidden.get());
        let hwnd = hud.ensure_window().unwrap();
        assert!(!IsWindowVisible(hwnd).as_bool());
        let mut affinity = 0;
        GetWindowDisplayAffinity(hwnd, &mut affinity).unwrap();
        assert_eq!(affinity, WDA_EXCLUDEFROMCAPTURE.0);
        hud.toggle();
        assert!(hud.hidden.get());
        assert!(!IsWindowVisible(hwnd).as_bool());
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "capture_loupe_wcag_tests.rs"]
mod tests;
