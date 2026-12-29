//! Synchronize actual HWND geometry; external movement invalidates creation-time screen hit rectangles.
use super::*;

impl Cascade {
    pub(super) fn page_size(
        &self,
        path: &[usize],
        work: RECT,
    ) -> Result<(super::super::layout::Layout, usize, SIZE)> {
        let gallery = path.len() == 1 && self.galleries.contains_key(&path[0]);
        let height = (work.bottom - work.top).max(1);
        let mut layout = super::super::layout::Layout {
            separators: 0,
            columns: if gallery { 3 } else { 1 },
            row: (if gallery {
                self.row * 80 / 28
            } else {
                self.row
            })
            .clamp(1, height),
        };
        let available = (height / layout.row) as usize;
        let limit = if gallery {
            5
        } else if self.tray_mode {
            64
        } else {
            20
        };
        let items = self.items(path);
        let count = items.len();
        let mut rows = count
            .div_ceil(layout.columns)
            .clamp(1, available.min(limit));
        if !gallery && count <= limit {
            for (index, item) in items.iter().enumerate() {
                if item.separator {
                    layout.separators |= 1u64 << index;
                }
            }
            if layout.height(count) <= height {
                rows = count.max(1);
            } else {
                layout.separators = 0;
            }
        }
        let desired = if gallery {
            self.gallery_width
        } else if self.slim {
            Panel::preferred_slim_width(self.owner, &self.rows(path, 0, count, None))?
        } else {
            Panel::preferred_width(self.owner, &self.rows(path, 0, count, None))?.max(self.width)
        };
        let scroll = if !gallery && rows < count {
            (layout.row / 3).clamp(6, 24)
        } else {
            0
        };
        Ok((
            layout,
            rows * layout.columns,
            SIZE {
                cx: (desired + scroll).min(work.right - work.left),
                cy: layout.height(rows),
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
