//! A single dialog owns a frozen thumbnail, one optional selection backdrop
//! and the disposable drag projection. No cache survives a document change.
use super::*;
use crate::software_dib::Bitmap;
use guides::{Stroke, View};
use windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U;

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
#[path = "pin_layer_panel_preview_tests.rs"]
mod tests;

struct Base {
    bitmap: Bitmap,
    accent: u32,
    drawn: usize,
}

#[derive(Default)]
pub(super) struct Cache {
    base: Option<Base>,
    selection: Stroke,
    drag: Stroke,
}

impl Cache {
    pub(super) fn invalidate_base(&mut self) {
        self.base = None;
    }

    pub(super) fn reset_path(&mut self) {
        self.drag.reset();
    }

    unsafe fn cached(
        &mut self,
        dialog: &Dialog,
        dc: HDC,
        rect: RECT,
        clip: RECT,
        accent: u32,
    ) -> Option<()> {
        let selection = dialog.panel.selection.as_ref();
        let size = D2D_SIZE_U {
            width: (rect.right - rect.left) as u32,
            height: (rect.bottom - rect.top) as u32,
        };
        if self
            .base
            .as_ref()
            .is_some_and(|b| b.bitmap.size != size || b.accent != accent)
        {
            self.invalidate_base();
        }
        let local = RECT {
            right: size.width as i32,
            bottom: size.height as i32,
            ..Default::default()
        };
        if self.base.is_none() {
            // Avoid a DIB for ordinary idle previews and short drags. This is
            // an optional, pixel-budgeted acceleration capped at 8 MiB.
            if !matches!(selection, Some(Selection::Paint(_) | Selection::Lasso(_)))
                && !matches!(&dialog.drag, Some(Drag::Canvas(path)) if path.len() >= 32)
            {
                return None;
            }
            if u64::from(size.width) * u64::from(size.height) > 2_097_152 {
                return None;
            }
            let bitmap = Bitmap::new(size).ok()?;
            if !dialog.preview.draw(bitmap.dc(), local) {
                return None;
            }
            self.base = Some(Base {
                bitmap,
                accent,
                drawn: 0,
            });
        }
        let base = self.base.as_mut()?;
        // The entire fitted image lives at DIB origin, independent of letterboxing.
        // A mask append keeps all earlier strokes immutable; replacement and
        // CLEAR explicitly retire this bitmap before the next owner draw.
        base.drawn = self.selection.selection(
            base.bitmap.dc(),
            View::new(dialog.stack.size, local),
            selection,
            accent,
            base.drawn,
        )?;
        BitBlt(
            dc,
            clip.left,
            clip.top,
            clip.right - clip.left,
            clip.bottom - clip.top,
            Some(base.bitmap.dc()),
            clip.left - rect.left,
            clip.top - rect.top,
            SRCCOPY,
        )
        .ok()
    }

    unsafe fn paint(
        &mut self,
        dialog: &Dialog,
        dc: HDC,
        rect: RECT,
        clip: RECT,
        accent: u32,
        reuse: bool,
    ) {
        let saved = SaveDC(dc);
        if saved == 0 {
            dialog.preview.draw(dc, rect);
            return;
        }
        if IntersectClipRect(dc, clip.left, clip.top, clip.right, clip.bottom) != RGN_ERROR {
            SetBkMode(dc, TRANSPARENT);
            let view = View::new(dialog.stack.size, rect);
            if !reuse || self.cached(dialog, dc, rect, clip, accent).is_none() {
                // Never retain an incomplete backdrop after allocation, GDI
                // drawing or publication failed. Replay the original geometry.
                self.invalidate_base();
                dialog.preview.draw(dc, rect);
                self.selection
                    .selection(dc, view, dialog.panel.selection.as_ref(), accent, 0);
            }
            self.drag.drag(dc, view, dialog, accent);
        }
        let _ = RestoreDC(dc, saved);
    }
}

fn intersection(a: RECT, b: RECT) -> Option<RECT> {
    let rect = RECT {
        left: a.left.max(b.left),
        top: a.top.max(b.top),
        right: a.right.min(b.right),
        bottom: a.bottom.min(b.bottom),
    };
    (rect.left < rect.right && rect.top < rect.bottom).then_some(rect)
}

impl Dialog<'_> {
    pub(super) unsafe fn draw_preview(&self, item: &DRAWITEMSTRUCT) {
        // paint_batch may substitute an unclipped memory DC. Carry the real
        // invalid area into the offscreen pass, but always fit to the full item.
        let mut clip = RECT::default();
        if GetClipBox(item.hDC, &mut clip) == RGN_ERROR {
            clip = item.rcItem;
        }
        let Some(damage) = intersection(clip, item.rcItem) else {
            return;
        };
        let _ = neuro_mini_ui::paint_batch::control(item.hDC, damage, |dc| {
            let c = crate::desktop::strip_theme::current().colors();
            modal_shell::aa::fill(dc, damage, c.low);
            let rect = paint::fit(self.stack.size, item.rcItem);
            if let Some(clip) = intersection(damage, rect) {
                let accent = c.accent;
                if let Ok(mut cache) = self.ink.try_borrow_mut() {
                    cache.paint(self, dc, rect, clip, accent, true);
                } else {
                    Cache::default().paint(self, dc, rect, clip, accent, false);
                }
            }
            Ok(())
        });
    }
}
