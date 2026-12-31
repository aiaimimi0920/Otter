//! OCR uses one reading order and one clipping policy for selection, masking,
//! plain copying and formula recognition. No recognition runs on pointer moves.
use super::*;
use crate::surface_clip::Rect;

fn formula(id: &str) -> bool {
    id.starts_with("ocr-formula-")
}

pub(super) fn run(item: &TextItem) -> bool {
    item.node_id().starts_with("ocr-text-") || formula(item.node_id())
}

pub(super) fn rects(item: &TextItem, range: Range<u32>) -> Result<Vec<Rect>> {
    // A matrix cannot be selected by its hidden, single-line LaTeX layout.
    if formula(item.node_id()) {
        let r = item.clip();
        return Ok((!r.empty()).then_some(r).into_iter().collect());
    }
    Ok(item
        .layout()
        .selection_rects(range)?
        .into_iter()
        .map(|rect| ocr_geometry::frame_rect(item, rect))
        .filter(|rect| !rect.empty())
        .collect())
}

impl Presentation {
    pub(crate) fn begin_ocr_selection(
        &mut self,
        node: &str,
        point: [f32; 2],
        word: bool,
    ) -> Result<bool> {
        self.selection = None;
        let Some(item) = self
            .text
            .items()
            .iter()
            .find(|item| item.node_id() == node && ocr_geometry::visible(item))
        else {
            return Ok(false);
        };
        let point = ocr_geometry::layout_point(item, point);
        self.selection = Some(Selection::at(
            node,
            item.selection_position(point)?,
            item.selection_caret(point)?,
            Some(ocr_geometry::Order::new(&self.text)),
        ));
        if word {
            self.select_initial_word(point)?;
        }
        Ok(true)
    }

    pub(super) fn snap_formula_endpoints(&mut self) {
        let Some(s) = self.selection.as_mut() else {
            return;
        };
        if !formula(&s.node) && !formula(&s.focus_node) {
            return;
        }
        let forward = !s.cross_node() || s.forward(&self.text);
        let end = |id: &str| {
            self.text
                .items()
                .iter()
                .find(|t| t.node_id() == id)
                .map_or(0, |t| t.layout().text_len())
        };
        if formula(&s.node) {
            s.anchor = if forward { 0 } else { end(&s.node) };
        }
        if formula(&s.focus_node) {
            s.focus = if forward { end(&s.focus_node) } else { 0 };
        }
    }

    fn completed_ocr(&self) -> Option<cross_node::ProjectedSelection<'_>> {
        self.selection
            .as_ref()
            .filter(|s| !s.dragging && s.ocr.is_some())?
            .project(&self.text)
    }

    pub(crate) fn ocr_formula_selected(&self) -> bool {
        let Some(projected) = self.completed_ocr() else {
            return false;
        };
        self.text.items().iter().enumerate().any(|(i, item)| {
            formula(item.node_id())
                && !item.clip().empty()
                && projected.item_range(i, item).is_some_and(|r| !r.is_empty())
        })
    }

    /// Only trusted OCR roots opt into combining nodes. Ordinary extension
    /// surfaces retain the single-node clipboard boundary.
    fn visit_ocr(
        &self,
        mut visit: impl FnMut(&TextItem, Range<u32>, Vec<Rect>, &'static str) -> Result<()>,
    ) -> Result<bool> {
        let Some(projected) = self.completed_ocr() else {
            return Ok(false);
        };
        let Some(order) = projected.ocr else {
            return Ok(false);
        };
        let mut previous: Option<(usize, Rect)> = None;
        for (line, i) in order.runs() {
            let item = &self.text.items()[i];
            let Some(range) = projected.item_range(i, item).filter(|r| !r.is_empty()) else {
                continue;
            };
            let boxes = rects(item, range.clone())?;
            if !boxes.is_empty() {
                // A WinRT run boundary is not always a line break. Keep both
                // copy paths in sync, adding a space only for visible gaps.
                let separator = match previous {
                    Some((last, _)) if last != line => "\n",
                    Some((_, r)) if item.clip().left - r.right > (r.bottom - r.top) * 0.12 => " ",
                    _ => "",
                };
                previous = Some((line, item.clip()));
                visit(item, range, boxes, separator)?;
            }
        }
        Ok(true)
    }

    pub(crate) fn selected_ocr_ranges(&self) -> Result<Option<(String, Vec<Rect>)>> {
        let mut text = String::new();
        let mut boxes = Vec::new();
        let valid = self.visit_ocr(|item, range, rects, separator| {
            text.push_str(separator);
            text.push_str(&item.layout().selected_text(range)?);
            boxes.extend(rects);
            Ok(())
        })?;
        Ok((valid && !boxes.is_empty()).then_some((text, boxes)))
    }

    pub(crate) fn selected_ocr_fragments(&self) -> Result<Vec<(String, Rect, bool)>> {
        let mut parts = Vec::new();
        let valid = self.visit_ocr(|item, range, rects, separator| {
            if !separator.is_empty() {
                parts.push((separator.into(), Rect::from_box([0.; 2], [0.; 2]), false));
            }
            let layout = item.layout();
            if formula(item.node_id()) {
                parts.push((layout.selected_text(range)?, rects[0], true));
                return Ok(());
            }
            // DirectWrite offsets are UTF-16. Never split surrogate pairs,
            // combining marks or ligatures, and retain clipped text as text.
            let mut start = range.start;
            while start < range.end {
                let end = layout.step_text(start, true)?.min(range.end);
                let rect = ocr_geometry::frame_rect(item, layout.cluster_rect(start)?);
                parts.push((layout.selected_text(start..end)?, rect, false));
                start = end;
            }
            Ok(())
        })?;
        Ok(if valid { parts } else { Vec::new() })
    }
}
