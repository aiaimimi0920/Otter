//! A thumbnail is context, never consent. Forced review advances only after
//! the protected viewer painted a whole 1:1 tile and the user confirmed it.
use super::*;
use std::cell::Cell;
#[path = "pin_ai_review_surface.rs"]
mod surface;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-loom")))]
#[path = "pin_ai_review_tests.rs"]
mod tests;

const PREVIOUS: u16 = 170;
const COUNT: u16 = 171;

#[derive(Default)]
pub(super) struct Consent(Cell<usize>);

impl Consent {
    pub(super) fn reset(&self) {
        self.0.set(0);
    }

    pub(super) fn complete(&self, private: bool, count: usize) -> bool {
        !private || (count > 0 && self.0.get() == count)
    }

    pub(super) fn check(
        &self,
        private: bool,
        index: usize,
        inspect: impl FnOnce() -> Result<bool>,
    ) -> Result<bool> {
        if !private {
            return Ok(true);
        }
        if self.0.get() != index || !inspect()? {
            return Ok(false);
        }
        self.0.set(index + 1);
        Ok(true)
    }

    pub(super) fn declined(&self, index: usize) {
        self.0.set(self.0.get().min(index));
    }
}

struct Pages {
    extent: [u32; 2],
    columns: u32,
    total: u32,
    index: u32,
    drawn: Cell<bool>,
}

impl Pages {
    fn new(source: &Image, [w, h]: [u32; 2]) -> Result<Self> {
        if w == 0 || h == 0 || source.width == 0 || source.height == 0 {
            return Err(E_INVALIDARG.into());
        }
        let columns = source.width.div_ceil(w);
        Ok(Self {
            extent: [w, h],
            columns,
            total: columns * source.height.div_ceil(h),
            index: 0,
            drawn: Cell::new(false),
        })
    }

    fn origin(&self) -> [u32; 2] {
        [
            self.index % self.columns * self.extent[0],
            self.index / self.columns * self.extent[1],
        ]
    }

    fn last(&self) -> bool {
        self.index + 1 == self.total
    }

    fn step(&mut self, forward: bool) -> bool {
        if forward {
            if !self.drawn.get() || self.last() {
                return false;
            }
            self.index += 1;
        } else if self.index > 0 {
            self.index -= 1;
        } else {
            return false;
        }
        self.drawn.set(false);
        true
    }

    fn approved(&self) -> bool {
        self.last() && self.drawn.get()
    }
}

struct Viewer<'a> {
    source: &'a Image,
    label: &'a str,
    current: &'a dyn Fn() -> bool,
    approved: &'a mut bool,
    pages: Option<Pages>,
    tile: Option<Image>,
    unlocked: bool,
    failed: Cell<bool>,
}

fn controls() -> [ui::Item; 2] {
    [
        ui::Item::button(PREVIOUS, [10, 211, 72, 18], tr("pin-ai-actual-prev")),
        ui::Item::label(COUNT, [87, 214, 150, 13], ""),
    ]
}

pub(super) unsafe fn inspect(
    owner: HWND,
    source: &Image,
    label: &str,
    current: &dyn Fn() -> bool,
) -> Result<bool> {
    let mut approved = false;
    ui::show(
        owner,
        Viewer {
            source,
            label,
            current,
            approved: &mut approved,
            pages: None,
            tile: None,
            unlocked: false,
            failed: Cell::new(false),
        },
        tr("pin-ai-actual-title"),
        tr("pin-ai-actual-next"),
        &controls(),
    )?;
    Ok(approved && current())
}

impl Viewer<'_> {
    unsafe fn valid(&self, hwnd: HWND) -> bool {
        !self.failed.get() && overlay::protected(hwnd) && (self.current)()
    }

    unsafe fn refresh(&mut self, hwnd: HWND) -> Result<()> {
        self.unlocked = false;
        ui::enable(hwnd, ui::ACCEPT, false);
        let pages = self.pages.as_ref().ok_or_else(|| Error::from(E_FAIL))?;
        self.tile.take();
        self.tile = Some(surface::tile(self.source, pages)?);
        ui::enable(hwnd, PREVIOUS, pages.index > 0);
        ui::value(
            hwnd,
            ui::ACCEPT,
            tr(if pages.last() {
                "pin-ai-actual-done"
            } else {
                "pin-ai-actual-next"
            }),
        );
        let [x, y] = pages.origin();
        ui::value(
            hwnd,
            COUNT,
            &format!("{} / {}   ·   ({x}, {y})", pages.index + 1, pages.total),
        );
        ui::value(
            hwnd,
            ui::STATUS,
            &message("pin-ai-actual-info", &[("image", self.label.into())]),
        );
        ui::redraw(hwnd);
        Ok(())
    }
}

impl ui::Panel for Viewer<'_> {
    unsafe fn init(&mut self, hwnd: HWND) {
        if self.valid(hwnd) {
            self.pages = surface::layout(hwnd, self.source)
                .and_then(|extent| Pages::new(self.source, extent))
                .ok();
            if self.refresh(hwnd).is_ok() {
                return;
            }
        }
        let _ = EndDialog(hwnd, -1);
    }

    unsafe fn tick(&mut self, hwnd: HWND) {
        if !self.valid(hwnd) {
            let _ = EndDialog(hwnd, -1);
        } else if !self.unlocked {
            if self.pages.as_ref().is_some_and(|p| p.drawn.get()) {
                self.unlocked = true;
                ui::enable(hwnd, ui::ACCEPT, true);
            } else {
                // A partially clipped initial paint is not evidence that the
                // user saw the whole tile. Request a full redraw after expose.
                ui::redraw(hwnd);
            }
        }
    }

    unsafe fn draw(&self, item: &DRAWITEMSTRUCT) {
        let (Some(pages), Some(tile)) = (&self.pages, &self.tile) else {
            return;
        };
        if !self.valid(GetAncestor(item.hwndItem, GA_ROOT)) {
            self.failed.set(true);
            return;
        }
        match surface::draw(item, tile) {
            Ok(true) => pages.drawn.set(true),
            Ok(false) => {}
            Err(_) => self.failed.set(true),
        }
    }

    unsafe fn command(&mut self, hwnd: HWND, id: u16, code: u16) {
        if code != 0 || !matches!(id, ui::ACCEPT | PREVIOUS) || !self.valid(hwnd) {
            return;
        }
        let Some(pages) = self.pages.as_mut() else {
            return;
        };
        let forward = id == ui::ACCEPT;
        if forward && !self.unlocked {
            return;
        }
        if forward && pages.approved() {
            if EndDialog(hwnd, IDCANCEL.0 as isize).is_ok() {
                *self.approved = true;
            }
        } else if pages.step(forward) && self.refresh(hwnd).is_err() {
            let _ = EndDialog(hwnd, -1);
        }
    }
}
