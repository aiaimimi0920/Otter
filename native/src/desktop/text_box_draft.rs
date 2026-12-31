//! The EDIT owns the text store, IME and undo. Only boxed annotations cover
//! its GDI client with a DirectWrite view; both HWNDs share one session owner.
use super::*;
use std::cell::{Cell, RefCell};
use windows::Win32::UI::Controls::{EM_GETSEL, EM_REPLACESEL, EM_SETSEL, EM_UNDO};
use windows::Win32::UI::Shell::{
    DefSubclassProc, GetWindowSubclass, RemoveWindowSubclass, SetWindowSubclass,
};
#[path = "text_box_draft_paint.rs"]
mod draw;
#[path = "text_box_draft_input.rs"]
mod input;

const ID: usize = 0x4f544257;
pub(super) struct Model {
    layout: crate::surface_text::Layout,
    preview: Option<Preview>,
    // Only original CRLF pairs add one native selection offset. Lone LF/CR
    // and soft wraps never insert extra units into the native text store.
    lf: Vec<(u32, u32)>,
}
type Layout = crate::surface_text::Layout;
type Preview = desktop::translation_layer_paint::raster::Preview;
type Reflow = dyn Fn(
    HWND,
    Option<(&Layout, &[(u32, u32)])>,
    bool,
) -> Result<Option<(Layout, Vec<(u32, u32)>, Option<Preview>)>>;

/// A fixed source block may be clipped by the pin but must never scroll or
/// reposition its glyphs as the caret moves. Other boxed editors still scroll.
pub(in crate::desktop) struct Fixed {
    pub scale: [f32; 2],
    pub origin: [f32; 2],
    pub ink: COLORREF,
    pub paper: COLORREF,
    pub reflow: Box<Reflow>,
}

impl Model {
    fn native(&self, p: u32) -> u32 {
        p + self.lf.partition_point(|&(model, _)| model < p) as u32
    }
    fn model(&self, p: u32) -> u32 {
        p.saturating_sub(self.lf.partition_point(|&(_, cr)| cr < p) as u32)
            .min(self.layout.text_len())
    }
}
pub(in crate::desktop) struct View {
    edit: HWND,
    cover: HWND,
    factory: windows::Win32::Graphics::Direct2D::ID2D1Factory,
    scale: f32,
    pad: f32,
    keyed: Cell<bool>,
    fixed: Option<Fixed>,
    frame: RefCell<Option<Rc<Model>>>,
    anchor: Cell<u32>,
    active: Cell<u32>,
    drag: Cell<bool>,
    preferred: Cell<Option<[f32; 2]>>,
    offset: Cell<[f32; 2]>,
    positioning: Cell<bool>,
    composing: Cell<bool>,
}
impl View {
    /// The hidden EDIT uses a different font. Hit the actual laid out UTF-16
    /// clusters after the popup has its final client origin and DPI.
    pub(in crate::desktop) unsafe fn place_caret(&self, mut pt: POINT) -> Result<()> {
        if !self.owns(self.edit) {
            return Ok(());
        }
        windows::Win32::Graphics::Gdi::ScreenToClient(self.edit, &mut pt).ok()?;
        let m = self
            .frame
            .borrow()
            .clone()
            .ok_or_else(|| windows::core::Error::from(E_FAIL))?;
        let [ox, oy] = self.origin();
        let [sx, sy] = self.scales();
        let hit = m
            .layout
            .hit_text([pt.x as f32 / sx - ox, pt.y as f32 / sy - oy])?;
        self.preferred.set(None);
        self.select(&m, hit.position, hit.position);
        if self.owns(self.edit) {
            input::caret(self);
        }
        Ok(())
    }
    pub(super) unsafe fn install(
        edit: HWND,
        scale: f32,
        pad: f32,
        keyed: bool,
    ) -> Result<Rc<Self>> {
        Self::create(edit, scale, pad, keyed, None)
    }

    pub(in crate::desktop) unsafe fn install_fixed(edit: HWND, fixed: Fixed) -> Result<Rc<Self>> {
        let view = Self::create(edit, 1., 0., false, Some(fixed))?;
        view.sync_fixed(false)?;
        let mut rc = RECT::default();
        GetClientRect(GetParent(edit)?, &mut rc)?;
        view.place(rc.right, rc.bottom)?;
        Ok(view)
    }

    unsafe fn create(
        edit: HWND,
        scale: f32,
        pad: f32,
        keyed: bool,
        fixed: Option<Fixed>,
    ) -> Result<Rc<Self>> {
        use windows::Win32::Graphics::Direct2D::*;
        let factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        let cover = CreateWindowExW(
            WS_EX_NOACTIVATE,
            w!("STATIC"),
            w!(""),
            WS_CHILD | WS_VISIBLE,
            0,
            0,
            1,
            1,
            Some(edit),
            None,
            None,
            None,
        )?;
        let view = Rc::new(Self {
            edit,
            cover,
            factory,
            scale,
            pad,
            keyed: Cell::new(keyed),
            fixed,
            frame: Default::default(),
            anchor: Cell::new(0),
            active: Cell::new(0),
            drag: Cell::new(false),
            preferred: Cell::new(None),
            offset: Cell::new([0.; 2]),
            positioning: Cell::new(false),
            composing: Cell::new(false),
        });
        // Install on the owned cover first: destroying it unwinds a partial install.
        for hwnd in [cover, edit] {
            let raw = Rc::into_raw(view.clone());
            if !SetWindowSubclass(hwnd, Some(route), ID, raw as usize).as_bool() {
                let error = Error::from_win32();
                drop(Rc::from_raw(raw));
                let _ = DestroyWindow(cover);
                return Err(error);
            }
        }
        Ok(view)
    }

    fn scales(&self) -> [f32; 2] {
        self.fixed.as_ref().map_or([self.scale; 2], |f| f.scale)
    }

    fn origin(&self) -> [f32; 2] {
        self.fixed
            .as_ref()
            .map_or_else(|| self.offset.get().map(|n| self.pad - n), |f| f.origin)
    }

    fn sync_fixed(&self, repair_tick: bool) -> Result<bool> {
        let fixed = self.fixed.as_ref().expect("fixed layout");
        let frame = self.frame.borrow().clone();
        if let Some((layout, lf, preview)) = (fixed.reflow)(
            self.edit,
            frame.as_deref().map(|m| (&m.layout, m.lf.as_slice())),
            repair_tick,
        )? {
            let height = preview.as_ref().map(|p| p.size()[1]);
            *self.frame.borrow_mut() = Some(Rc::new(Model {
                layout,
                lf,
                preview,
            }));
            self.preferred.set(None);
            if let Some(height) = height.filter(|&h| {
                frame
                    .as_ref()
                    .and_then(|f| f.preview.as_ref())
                    .is_none_or(|p| p.size()[1] != h)
            }) {
                unsafe { self.clip_popup(height)? };
            }
            return Ok(true);
        }
        Ok(false)
    }

    // The native EDIT already spans all verified paper, and must stay fixed
    // during IME composition. Clip its parent and paint cover to *used* rows
    // so unused vertical space remains clickable on the original pin.
    unsafe fn clip_popup(&self, rows_height: usize) -> Result<()> {
        let popup = GetParent(self.edit)?;
        let mut limit = RECT::default();
        let mut current = RECT::default();
        GetClientRect(self.edit, &mut limit)?;
        GetClientRect(popup, &mut current)?;
        let bottom = ((self.origin()[1] + rows_height as f32) * self.scales()[1]).round() as i32;
        let height = bottom.min(limit.bottom).max(1);
        if current.bottom != height {
            SetWindowPos(
                popup,
                None,
                0,
                0,
                current.right,
                height,
                SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
            )?;
            if self.owns(self.cover) {
                self.place(current.right, height)?;
            }
        }
        Ok(())
    }

    #[cfg(test)]
    pub(in crate::desktop) fn layout_for_test(&self) -> (Layout, [f32; 2]) {
        (
            self.frame.borrow().as_ref().unwrap().layout.clone(),
            self.origin(),
        )
    }
    pub(super) unsafe fn update(
        &self,
        text: &TextAnnotation,
        lf: Vec<(u32, u32)>,
    ) -> Result<Point> {
        // Drop the old visual on a failed reshape rather than publishing stale
        // characters as the current input. The editable text remains intact.
        self.clear();
        let units: Vec<_> = text.content().encode_utf16().collect();
        let probe =
            desktop::annotation_text::layout_units(text, 1., 1_000_000., 1_000_000., &units)?;
        let size = desktop::annotation_text::measured(text, &probe)?;
        let native = if text.align_v() != crate::text_annotation::TextAlignV::Top {
            desktop::annotation_text::layout_units(text, 1., size.x, size.y, &units)?
        } else {
            probe
        };
        let layout = crate::surface_text::Layout::from_annotation(native, units)?;
        *self.frame.borrow_mut() = Some(Rc::new(Model {
            layout,
            lf,
            preview: None,
        }));
        self.preferred.set(None);
        Ok(size)
    }
    pub(super) fn clear(&self) {
        self.frame.borrow_mut().take();
        self.invalidate();
    }
    pub(super) fn set_keyed(&self, keyed: bool) {
        self.keyed.set(keyed);
        self.invalidate();
    }
    pub(super) fn invalidate(&self) {
        unsafe {
            let _ = InvalidateRect(Some(self.cover), None, false);
        }
    }
    unsafe fn owns(&self, hwnd: HWND) -> bool {
        let mut data = 0;
        GetWindowSubclass(hwnd, Some(route), ID, Some(&mut data)).as_bool()
            && data == self as *const _ as usize
    }
    pub(super) unsafe fn place(&self, width: i32, height: i32) -> Result<()> {
        SetWindowPos(
            self.cover,
            Some(HWND_TOP),
            0,
            0,
            width,
            height,
            SWP_NOACTIVATE,
        )?;
        self.invalidate();
        Ok(())
    }
    unsafe fn selected(&self, model: &Model) -> (u32, u32) {
        let (mut a, mut b) = (0u32, 0u32);
        SendMessageW(
            self.edit,
            EM_GETSEL,
            Some(WPARAM(&mut a as *mut _ as usize)),
            Some(LPARAM(&mut b as *mut _ as isize)),
        );
        (model.model(a), model.model(b))
    }
    unsafe fn settle(&self, model: &Model) -> (u32, u32) {
        let (a, b) = self.selected(model);
        let active = self.active.get();
        if (a, b) != (self.anchor.get().min(active), self.anchor.get().max(active)) {
            self.anchor.set(a);
            self.active.set(b);
            self.preferred.set(None);
        }
        (a, b)
    }
    unsafe fn select(&self, m: &Model, anchor: u32, active: u32) {
        self.anchor.set(anchor);
        self.active.set(active);
        SendMessageW(
            self.edit,
            EM_SETSEL,
            Some(WPARAM(m.native(anchor) as usize)),
            Some(LPARAM(m.native(active) as isize)),
        );
        self.invalidate();
    }
}

unsafe extern "system" fn route(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    data: usize,
) -> LRESULT {
    let raw = data as *const View;
    Rc::increment_strong_count(raw);
    let view = Rc::from_raw(raw);
    if msg == WM_NCDESTROY {
        let _ = RemoveWindowSubclass(hwnd, Some(route), ID);
        drop(Rc::from_raw(raw));
        return DefSubclassProc(hwnd, msg, wp, lp);
    }
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if hwnd == view.cover {
            return match msg {
                WM_PAINT | WM_PRINTCLIENT => draw::paint(&view, msg, wp),
                WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
                WM_ERASEBKGND => LRESULT(1),
                _ => DefSubclassProc(hwnd, msg, wp, lp),
            };
        }
        if matches!(msg, WM_IME_STARTCOMPOSITION | WM_IME_ENDCOMPOSITION) {
            view.composing.set(msg == WM_IME_STARTCOMPOSITION);
        }
        if desktop::session_end::blocks_input(msg) {
            return LRESULT(0);
        }
        if let Some(result) = input::before(&view, msg, wp, lp) {
            return result;
        }
        let result = DefSubclassProc(hwnd, msg, wp, lp);
        if view.owns(hwnd) && view.owns(view.cover) {
            let repair_tick =
                msg == WM_TIMER && wp.0 == desktop::translation_layer_paint::raster::repair::TIMER;
            if view.fixed.is_some()
                && (repair_tick
                    || matches!(
                        msg,
                        WM_SETTEXT
                            | WM_CHAR
                            | WM_PASTE
                            | WM_CUT
                            | WM_CLEAR
                            | WM_UNDO
                            | EM_UNDO
                            | EM_REPLACESEL
                            | WM_KEYDOWN
                            | WM_IME_COMPOSITION
                            | WM_IME_ENDCOMPOSITION
                    ))
            {
                match view.sync_fixed(repair_tick) {
                    Ok(false) if repair_tick => (),
                    Err(e) => eprintln!("native-translation-edit-layout: {e}"),
                    _ => view.invalidate(),
                }
            } else if msg == WM_SETTEXT && view.fixed.is_none() {
                // Multiline EDIT omits EN_CHANGE for WM_SETTEXT.
                if let Ok(parent) = GetParent(hwnd) {
                    messages::send(parent, messages::CHANGE, false);
                }
            }
            if matches!(
                msg,
                WM_SETFOCUS
                    | WM_KILLFOCUS
                    | WM_CHAR
                    | WM_PASTE
                    | WM_CUT
                    | WM_CLEAR
                    | WM_UNDO
                    | EM_UNDO
                    | EM_REPLACESEL
                    | WM_SETTEXT
                    | WM_KEYDOWN
                    | EM_SETSEL
                    | WM_IME_STARTCOMPOSITION
                    | WM_IME_COMPOSITION
                    | WM_IME_ENDCOMPOSITION
            ) {
                view.invalidate();
                input::caret(&view);
            }
        }
        result
    }))
    .unwrap_or_else(|_| {
        PostQuitMessage(1);
        LRESULT(0)
    })
}
