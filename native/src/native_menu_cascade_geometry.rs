//! Synchronize actual HWND geometry; external movement invalidates creation-time screen hit rectangles.
use super::*;

impl Cascade {
    pub(super) fn page_size(
        &self,
        path: &[usize],
        work: RECT,
    ) -> Result<(super::super::layout::Layout, usize, SIZE)> {
        let gallery = path.len() == 1 && self.galleries.contains_key(&path[0]);
        let items = self.items(path);
        let count = items.len();
        let page = super::super::layout::page(
            self.row,
            work.bottom - work.top,
            gallery,
            self.tray_mode,
            items.iter().map(|item| item.separator),
        );
        let desired = if gallery {
            self.gallery_width
        } else if self.slim {
            Panel::preferred_slim_width(self.owner, &self.rows(path, 0, count, None))?
        } else {
            Panel::preferred_width(self.owner, &self.rows(path, 0, count, None))?.max(self.width)
        };
        Ok((
            page.layout,
            page.visible,
            SIZE {
                cx: (desired + page.scroll_width).min(work.right - work.left),
                cy: page.height,
            },
        ))
    }

    pub(super) fn sync_geometry(&mut self) -> Result<()> {
        let mut moved = false;
        let mut preview_anchor_moved = false;
        let anchor = self.preview.as_ref().map(|view| view.level);
        for (level, page) in self.pages.iter_mut().enumerate() {
            if !page.panel.alive() {
                self.cancel();
                return Ok(());
            }
            let mut bounds = RECT::default();
            if let Err(error) = unsafe { GetWindowRect(page.panel.handle()?, &mut bounds) } {
                self.cancel();
                return Err(error);
            }
            if bounds == page.bounds {
                continue;
            }
            // Current layout owns fixed fonts/row heights; external resizing cannot stand in for completed DPI reflow.
            if bounds.right - bounds.left != page.bounds.right - page.bounds.left
                || bounds.bottom - bounds.top != page.bounds.bottom - page.bounds.top
            {
                self.cancel();
                return Ok(());
            }
            page.bounds = bounds;
            moved = true;
            preview_anchor_moved |= anchor == Some(level);
        }
        if self.preview.as_ref().is_some_and(|view| {
            let mut bounds = RECT::default();
            preview_anchor_moved
                || view.level >= self.pages.len()
                || view.panel.handle().map_or(true, |hwnd| unsafe {
                    GetWindowRect(hwnd, &mut bounds).is_err() || bounds != view.bounds
                })
        }) {
            // After external movement/destruction/anchor changes, old preview rectangles must not keep swallowing clicks/wheels.
            self.preview = None;
            moved = true;
        }
        if moved {
            self.pending_surrogate = None;
            for page in &mut self.pages {
                // Clicks/scrollbar drags begun in old coordinates cannot execute across relocation.
                page.pressed = None;
                page.delete_pressed = None;
                page.drag = None;
                page.panel.discard_pointer_events();
            }
        }
        Ok(())
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
#[path = "native_menu_cascade_geometry_tests.rs"]
mod tests;
