//! A transient editor with no document image, history export or persistence.
use super::*;
use crate::{
    desktop::{
        annotations::{self, magnifier::Pass, Preview},
        effect_cache::Cache,
    },
    editor::{Editor, Tool},
    viewport::{Point, Viewport},
};
use toolbar::Action;

pub(super) const SHAPES: usize = 48;
pub(super) const POINTS: usize = 256;
#[derive(Default)]
pub(super) struct Ink {
    pub(super) editor: Editor,
    pub(super) action: Action,
    cache: Cache,
}
impl Ink {
    pub(super) fn select(&mut self, a: Action) {
        self.editor.cancel();
        if a == Action::Clear {
            self.editor = Editor::default();
            self.cache = Cache::default();
        } else {
            self.action = a;
        }
    }
    pub(super) fn input(&mut self, msg: u32, p: Point) -> Result<bool> {
        let tool = match self.action {
            Action::Pen => Tool::Paintbrush,
            Action::Arrow => Tool::Arrow,
            Action::Rect => Tool::Rectangle,
            Action::Spot => Tool::SpotEllipse,
            _ => return Ok(false),
        };
        let edit = |err| Error::new(E_FAIL, format!("whiteboard editor: {err:?}"));
        if msg == WM_LBUTTONDOWN {
            self.editor.cancel();
            if self.editor.elements().len() >= SHAPES {
                // Keep existing work; E clears the finite sheet.
                return Ok(false);
            }
            return self.editor.begin(tool, p).map_err(edit);
        }
        let Some(draft) = self.editor.draft() else {
            return Ok(false);
        };
        let changed = if tool == Tool::Paintbrush && draft.points.len() >= POINTS {
            false
        } else {
            self.editor.extend(p).map_err(edit)?
        };
        if msg == WM_LBUTTONUP {
            self.editor.commit();
            return Ok(true);
        }
        Ok(changed)
    }
    pub(super) unsafe fn draw(
        &mut self,
        t: &ID2D1RenderTarget,
        brush: &ID2D1SolidColorBrush,
    ) -> Result<()> {
        annotations::draw_layers(
            t,
            brush,
            &self.editor,
            Viewport {
                origin: Point::default(),
                scale: 1.,
            },
            Preview {
                draft: true,
                ..Default::default()
            },
            &mut self.cache,
            Pass::Plain,
        )
    }
}

impl Board {
    pub(super) unsafe fn select(&self, h: HWND, a: Action) -> Result<()> {
        if a == Action::Exit {
            self.end(h);
            return Ok(());
        }
        self.ink.borrow_mut().select(a);
        if let Some(region) = &self.region {
            region.invalidate_edit();
        }
        self.trail.borrow_mut().lift();
        if a == Action::Clear {
            self.trail.borrow_mut().clear();
        }
        self.refresh(h)
    }
    pub(super) unsafe fn refresh(&self, h: HWND) -> Result<()> {
        // Coalesce pointer-driven preview changes; static vectors do not animate.
        self.idle_until.set(None);
        self.arm(h, 16)
    }
    pub(super) unsafe fn pointer(
        &self,
        h: HWND,
        msg: u32,
        wp: WPARAM,
        lp: LPARAM,
        now: u64,
    ) -> Result<()> {
        let (x, y) = (lp.0 as i16, (lp.0 >> 16) as i16);
        let (w, height) = (
            self.bounds.right - self.bounds.left,
            self.bounds.bottom - self.bounds.top,
        );
        let action = toolbar::Bar::hit(w, height, x, y);
        if self
            .region
            .as_ref()
            .is_some_and(|r| r.pointer(self, msg, wp, x, y))
        {
            return self.refresh(h);
        }
        if msg == WM_LBUTTONDOWN {
            if let Some(a) = action {
                return self.select(h, a);
            }
        }
        if x < 0
            || y < 0
            || i32::from(x) >= w
            || i32::from(y) >= height
            || action.is_some()
            || (msg == WM_MOUSEMOVE && wp.0 & 1 == 0)
        {
            self.trail.borrow_mut().lift();
            if self.ink.borrow_mut().editor.cancel() {
                self.refresh(h)?;
            }
            return Ok(());
        }
        if self.ink.borrow().action == Action::Laser {
            let mut t = self.trail.borrow_mut();
            match msg {
                WM_LBUTTONDOWN => t.begin(x, y, now),
                WM_MOUSEMOVE => t.motion(x, y, now),
                _ => t.lift(),
            }
            if msg != WM_LBUTTONUP && t.points().next().is_some() {
                self.refresh(h)?;
            }
        } else if self.ink.borrow_mut().input(
            msg,
            Point {
                x: x.into(),
                y: y.into(),
            },
        )? {
            if let Some(region) = &self.region {
                region.invalidate_edit();
            }
            self.refresh(h)?;
        }
        Ok(())
    }
}
