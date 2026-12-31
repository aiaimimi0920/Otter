//! Each scene owns one text selection; indexes borrow existing layouts, and Presentation replacement revokes selection on scene changes.
use super::*;
use crate::surface_native_measure::TextItem;
use std::ops::Range;
use windows::Win32::Graphics::Direct2D::{Common::*, *};
#[path = "surface_selection_autoscroll.rs"]
mod autoscroll;
#[path = "surface_selection_cross_node.rs"]
mod cross_node;
#[path = "surface_selection_keyboard.rs"]
mod keyboard;
#[path = "surface_selection_ocr.rs"]
mod ocr;
#[path = "surface_selection_ocr_geometry.rs"]
mod ocr_geometry;
#[path = "surface_selection_reveal.rs"]
mod reveal;
#[path = "surface_selection_word.rs"]
mod word;

pub(crate) struct Selection {
    node: String,
    focus_node: String,
    anchor: u32,
    focus: u32,
    dragging: bool,
    vertical_point: Option<[f32; 2]>,
    word: Option<word::WordDrag>,
    ocr: Option<ocr_geometry::Order>,
}
impl Selection {
    fn at(node: &str, position: u32, caret: [f32; 2], ocr: Option<ocr_geometry::Order>) -> Self {
        Self {
            node: node.to_owned(),
            focus_node: node.to_owned(),
            anchor: position,
            focus: position,
            dragging: true,
            vertical_point: Some(caret),
            word: None,
            ocr,
        }
    }
    fn range(&self) -> Range<u32> {
        self.anchor.min(self.focus)..self.anchor.max(self.focus)
    }
}
impl cross_node::ProjectedSelection<'_> {
    pub(crate) fn draw(
        &self,
        item: &TextItem,
        index: usize,
        target: &ID2D1RenderTarget,
        brush: &ID2D1SolidColorBrush,
    ) -> Result<()> {
        let Some(range) = self
            .item_range(index, item)
            .filter(|range| !range.is_empty())
        else {
            return Ok(());
        };
        let rects = if self.ocr.is_some() {
            ocr::rects(item, range)?
        } else {
            item.selection_rects(range)?
        };
        unsafe {
            let previous = brush.GetColor();
            // Derive 42% opacity from the existing focus signal yellow under the frontend selection contract without replacing text color.
            brush.SetColor(&D2D1_COLOR_F {
                r: 217. / 255.,
                g: 1.,
                b: 56. / 255.,
                a: 0.42,
            });
            for rect in rects {
                target.FillRectangle(
                    &D2D_RECT_F {
                        left: rect.left,
                        top: rect.top,
                        right: rect.right,
                        bottom: rect.bottom,
                    },
                    brush,
                );
            }
            brush.SetColor(&previous);
        }
        Ok(())
    }
}
impl Presentation {
    pub(super) fn reconcile_text_selection(&mut self, next: &TextFrame) {
        let Some(selection) = self.selection.as_mut() else {
            return;
        };
        if let Some(order) = &mut selection.ocr {
            if !order.reconcile(&self.text, next) {
                self.selection = None;
            }
            return;
        }
        if selection.cross_node() {
            if !Self::cross_selection_valid(&self.text, selection, next) {
                self.selection = None;
            }
            return;
        }
        let old = self
            .text
            .items()
            .iter()
            .find(|item| item.node_id() == selection.node);
        let new = next
            .items()
            .iter()
            .find(|item| item.node_id() == selection.node && item.selectable());
        if !old
            .zip(new)
            .is_some_and(|(old, new)| old.layout().same_text(new.layout()))
        {
            self.selection = None;
        }
    }
    pub fn begin_text_selection(&mut self, point: [f32; 2]) -> Result<bool> {
        self.begin_text_selection_scoped(point, false)
    }
    /// Whitespace in DOM selectable roots still belongs to that text block; only overlay hosts start selection from the nearest caret.
    pub(crate) fn begin_root_text_selection(
        &mut self,
        point: [f32; 2],
        word: bool,
    ) -> Result<bool> {
        if !self.begin_text_selection_scoped(point, true)? {
            return Ok(false);
        }
        if word {
            self.select_initial_word(point)?;
        }
        Ok(true)
    }
    fn begin_text_selection_scoped(&mut self, point: [f32; 2], root: bool) -> Result<bool> {
        self.selection = None;
        let hit = if root {
            self.hit_test(point)
                .and_then(|id| {
                    self.text
                        .items()
                        .iter()
                        .find(|item| item.node_id() == id && item.selectable())
                })
                .map(|item| {
                    item.selection_position(point)
                        .map(|position| (item.node_id(), position))
                })
                .transpose()?
        } else {
            self.text_selection_hit(point)?
        };
        let Some((id, position)) = hit else {
            return Ok(false);
        };
        let caret = self
            .text
            .items()
            .iter()
            .find(|item| item.node_id() == id)
            .unwrap()
            .selection_caret(point)?;
        self.selection = Some(Selection::at(id, position, caret, None));
        Ok(true)
    }
    pub fn selectable_text_at(&self, point: [f32; 2]) -> Result<bool> {
        Ok(self.text_selection_hit(point)?.is_some())
    }
    fn text_selection_hit(&self, point: [f32; 2]) -> Result<Option<(&str, u32)>> {
        // Use the actual topmost hit; never bypass occlusion, rounded corners, or scrollbars' exclusive input ownership.
        let Some(id) = self.hit_test(point) else {
            return Ok(None);
        };
        let Some(item) = self.text.items().iter().find(|item| item.node_id() == id) else {
            return Ok(None);
        };
        let Some(position) = item.selection_start(point)? else {
            return Ok(None);
        };
        Ok(Some((id, position)))
    }
    pub fn text_selection_dragging(&self) -> bool {
        self.selection.as_ref().is_some_and(|s| s.dragging)
    }
    pub fn text_selection_keyboard_ready(&self, node: &str, extend: bool) -> bool {
        self.selection.as_ref().is_some_and(|s| {
            s.node == node && !s.dragging && (extend || (!s.cross_node() && s.anchor != s.focus))
        })
    }
    /// Preserve the current navigation anchor and move only selection focus; endpoints may enter adjacent selectable text.
    pub fn step_text_selection(&mut self, node: &str, forward: bool, extend: bool) -> Result<bool> {
        if !self.text_selection_keyboard_ready(node, extend) {
            return Ok(false);
        }
        let selection = self.selection.as_mut().unwrap();
        let Some(item) = self
            .text
            .items()
            .iter()
            .find(|item| item.node_id() == selection.focus_node && item.selectable())
        else {
            self.selection = None;
            return Ok(false);
        };
        if extend {
            let next = item.layout().step_text(selection.focus, forward)?;
            if next != selection.focus {
                selection.focus = next;
            } else {
                keyboard::adjacent(selection, &self.text, forward);
            }
        } else {
            let range = selection.range();
            selection.focus = if forward { range.end } else { range.start };
            selection.anchor = selection.focus;
        }
        selection.vertical_point = None;
        Ok(true)
    }
    pub fn text_selection_vertical_ready(&self, node: &str) -> bool {
        self.text_selection_keyboard_ready(node, true)
    }
    pub fn vertical_text_selection(&mut self, node: &str, down: bool) -> Result<bool> {
        if !self.text_selection_vertical_ready(node) {
            return Ok(false);
        }
        let selection = self.selection.as_mut().unwrap();
        keyboard::vertical(selection, &self.text, down)?;
        Ok(true)
    }
    pub(super) fn reset_text_navigation(&mut self) {
        if let Some(selection) = &mut self.selection {
            selection.vertical_point = None;
        }
    }
    pub fn line_edge_text_selection(&mut self, node: &str, end: bool) -> Result<bool> {
        if !self.text_selection_keyboard_ready(node, true) {
            return Ok(false);
        }
        let selection = self.selection.as_mut().unwrap();
        let Some(item) = self
            .text
            .items()
            .iter()
            .find(|item| item.node_id() == selection.focus_node && item.selectable())
        else {
            self.selection = None;
            return Ok(false);
        };
        let (focus, point) =
            item.layout()
                .line_edge(selection.focus, end, selection.vertical_point)?;
        selection.focus = focus;
        selection.vertical_point = Some(point);
        Ok(true)
    }
    pub fn update_text_selection(&mut self, point: [f32; 2]) -> Result<bool> {
        self.update_text_selection_scoped(point, true)
    }
    /// Captured drags continue across gaps and beyond the end of shorter lines.
    pub(crate) fn update_ocr_selection(&mut self, point: [f32; 2], finish: bool) -> Result<bool> {
        let Some(s) = self.selection.as_mut().filter(|s| s.dragging) else {
            return Ok(false);
        };
        let before = (s.anchor, s.focus);
        let Some(item) = s
            .ocr
            .as_ref()
            .and_then(|order| order.target(&self.text, point))
        else {
            return Ok(false);
        };
        let node_changed = s.focus_node != item.node_id();
        if node_changed {
            item.node_id().clone_into(&mut s.focus_node);
        }
        let point = ocr_geometry::layout_point(item, point);
        if !self.update_text_selection_scoped(point, false)? {
            return Ok(false);
        }
        self.snap_formula_endpoints();
        if !finish {
            // Moving within a cluster or an atomic formula keeps the same highlight.
            let after = self.selection.as_ref().unwrap();
            return Ok(node_changed || before != (after.anchor, after.focus));
        }
        Ok(self.end_selection())
    }
    /// Overlay text follows the mainline and locks to the initially hit selectable root without expanding across blocks.
    pub(crate) fn update_root_text_selection(
        &mut self,
        point: [f32; 2],
        finish: bool,
    ) -> Result<bool> {
        let changed = self.update_text_selection_scoped(point, false)?;
        if finish && changed {
            let selection = self.selection.as_mut().unwrap();
            selection.dragging = false;
            selection.word = None;
            return Ok(selection.anchor != selection.focus);
        }
        Ok(changed)
    }
    fn update_text_selection_scoped(&mut self, point: [f32; 2], cross: bool) -> Result<bool> {
        let hit = if cross {
            self.text_selection_hit(point)?
        } else {
            None
        }
        .and_then(|(node, _)| {
            self.selection
                .as_ref()
                .filter(|s| s.dragging && s.focus_node != node)
                .map(|_| node.to_owned())
        });
        let Some(selection) = self.selection.as_mut().filter(|s| s.dragging) else {
            return Ok(false);
        };
        if let Some(node) = hit {
            selection.focus_node = node;
        }
        let Some(item) = self
            .text
            .items()
            .iter()
            .find(|item| item.node_id() == selection.focus_node && item.selectable())
        else {
            self.selection = None;
            return Ok(false);
        };
        let focus = item.selection_position(point)?;
        let caret = item.selection_caret(point)?;
        word::extend(selection, item, focus, &self.text, point)?;
        selection.vertical_point = Some(caret);
        Ok(true)
    }
    /// On release, finish selection before releasing HWND capture so synchronous WM_CAPTURECHANGED cannot clear completed selection.
    pub fn finish_text_selection(&mut self, point: [f32; 2]) -> Result<bool> {
        if !self.update_text_selection(point)? {
            return Ok(false);
        }
        Ok(self.end_selection())
    }
    fn end_selection(&mut self) -> bool {
        let selection = self.selection.as_mut().unwrap();
        selection.dragging = false;
        selection.word = None;
        selection.cross_node() || selection.anchor != selection.focus
    }
    pub fn clear_text_selection(&mut self) {
        self.selection = None;
    }
    pub fn cancel_text_drag(&mut self) {
        if self.text_selection_dragging() {
            self.selection = None;
        }
    }
    fn copyable_text_range(&self) -> Option<(&TextItem, Range<u32>)> {
        let selection = self
            .selection
            .as_ref()
            .filter(|s| !s.cross_node() && s.anchor != s.focus)?;
        self.text
            .items()
            .iter()
            .find(|item| item.node_id() == selection.node && item.selectable())
            .map(|item| (item, selection.range()))
    }
    pub(crate) fn has_copyable_text(&self) -> bool {
        // Layouts come from valid UTF-16; valid-range checks require no transcoding or string allocation.
        self.copyable_text_range()
            .is_some_and(|(item, range)| item.layout().validate_range(range).is_ok())
    }
    pub fn selected_text(&self) -> Result<Option<String>> {
        self.copyable_text_range()
            .map(|(item, range)| item.layout().selected_text(range))
            .transpose()
    }
}
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-surface")))]
#[path = "surface_presentation_selection_tests.rs"]
mod tests;
