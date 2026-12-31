//! Overlay gestures: one selectable root, or a trusted OCR surface's visual lines.
use super::*;
use crate::{surface_click_event::Modifiers, surface_clip::Rect};
pub(super) struct Press {
    index: usize,
    node: String,
    start: [f32; 2],
    text: bool,
    ocr: bool,
    row: Option<usize>,
    formula: bool,
    moved: bool,
    double: bool,
}
pub(in crate::desktop) struct Hit {
    pub(in crate::desktop) index: usize,
    pub(in crate::desktop) node: String,
    pub(in crate::desktop) text: bool,
}
pub(in crate::desktop) enum Outcome {
    None,
    Edit(usize),
    Selected,
    Copy(String),
    Command {
        command: String,
        input: serde_json::Value,
    },
}
impl Views {
    pub(in crate::desktop) fn identity(self: &Rc<Self>) -> usize {
        Rc::as_ptr(self) as usize
    }
    pub(in crate::desktop) fn hit(&self, point: [f32; 2]) -> Option<Hit> {
        let mut gap = None;
        for (index, (v, p)) in self.items.iter().enumerate().rev() {
            if self.suppressed(v) {
                continue;
            }
            let [x, y, w, h] = v.bounds.resolve(self.size.get());
            let local = [point[0] - x, point[1] - y];
            if local[0] < 0. || local[1] < 0. || local[0] >= w || local[1] >= h {
                continue;
            }
            let p = p.borrow();
            let target = p.hit_test(local);
            if let Some(node) = target {
                let text = p
                    .text()
                    .items()
                    .iter()
                    .any(|item| item.node_id() == node && item.selectable());
                if text || p.click_route(local).next().is_some() {
                    return Some(Hit {
                        index,
                        node: node.into(),
                        text,
                    });
                }
            }
            // A nearby OCR run is a fallback, never a reason to steal a real
            // hit from another overlay or a command under the pointer.
            if gap.is_none()
                && ocr_surface(v)
                && target.is_none_or(|id| {
                    matches!(id, "ocr-overlay-root" | "ocr-formula-root")
                        || id.starts_with("ocr-block-")
                })
            {
                gap = p.ocr_nearby_run(local).map(|node| Hit {
                    index,
                    node: node.into(),
                    text: true,
                });
            }
        }
        gap
    }
    pub(in crate::desktop) fn begin(&self, point: [f32; 2], double: bool) -> Result<bool> {
        let hit = self.hit(point);
        self.cancel(true);
        let Some(hit) = hit else { return Ok(false) };
        let formula = self.ocr_formula(&hit);
        let ocr = self.ocr_run(&hit);
        if hit.text {
            let (v, p) = &self.items[hit.index];
            let bounds = v.bounds.resolve(self.size.get());
            let point = [point[0] - bounds[0], point[1] - bounds[1]];
            let mut p = p.borrow_mut();
            if ocr {
                if !p.begin_ocr_selection(&hit.node, point, double && !formula)? {
                    return Ok(false);
                }
            } else {
                p.begin_root_text_selection(point, double)?;
            }
        }
        *self.press.borrow_mut() = Some(Press {
            row: self.ocr_row(&hit),
            ocr,
            formula,
            index: hit.index,
            node: hit.node,
            start: point,
            text: hit.text,
            moved: false,
            double,
        });
        Ok(true)
    }
    pub(in crate::desktop) fn ocr_row(&self, hit: &Hit) -> Option<usize> {
        let visual = &self.items[hit.index].0;
        if !hit.text || visual.plugin != crate::extension_visual::OCR || !ocr_surface(visual) {
            return None;
        }
        let id = hit.node.strip_prefix("ocr-text-")?;
        // The local formula projector splits prose around an expression. Its
        // suffix distinguishes DOM nodes, not new editable source rows.
        if let Some((row, part)) = id.split_once("-part-") {
            if visual.attachment != "otter.local/ocr.result"
                || !(2..=128).contains(&part.parse::<usize>().ok()?)
            {
                return None;
            }
            return row.parse().ok();
        }
        id.parse().ok()
    }
    pub(in crate::desktop) fn ocr_formula(&self, hit: &Hit) -> bool {
        hit.text && hit.node.starts_with("ocr-formula-") && ocr_surface(&self.items[hit.index].0)
    }
    pub(in crate::desktop) fn ocr_run(&self, hit: &Hit) -> bool {
        hit.text
            && (hit.node.starts_with("ocr-text-") || hit.node.starts_with("ocr-formula-"))
            && ocr_surface(&self.items[hit.index].0)
    }
    pub(in crate::desktop) fn dragging(&self) -> bool {
        self.press.borrow().is_some()
    }
    pub(in crate::desktop) fn update(&self, point: [f32; 2]) -> Result<bool> {
        let mut press = self.press.borrow_mut();
        let Some(press) = press.as_mut() else {
            return Ok(false);
        };
        press.moved |= (point[0] - press.start[0]).hypot(point[1] - press.start[1]) >= 3.;
        if press.text {
            let (v, p) = &self.items[press.index];
            let bounds = v.bounds.resolve(self.size.get());
            let local = [point[0] - bounds[0], point[1] - bounds[1]];
            if press.ocr {
                return Ok(press.moved && p.borrow_mut().update_ocr_selection(local, false)?);
            }
            p.borrow_mut().update_root_text_selection(local, false)?;
        }
        Ok(true)
    }
    pub(in crate::desktop) fn finish(
        &self,
        point: [f32; 2],
        modifiers: Modifiers,
    ) -> Result<Outcome> {
        self.update(point)?;
        let Some(press) = self.press.borrow_mut().take() else {
            return Ok(Outcome::None);
        };
        let (v, p) = &self.items[press.index];
        let bounds = v.bounds.resolve(self.size.get());
        let local = [point[0] - bounds[0], point[1] - bounds[1]];
        let mut p = p.borrow_mut();
        if press.formula || press.ocr && press.moved {
            return Ok(if p.update_ocr_selection(local, true)? {
                Outcome::Selected
            } else {
                Outcome::None
            });
        }
        if press.ocr {
            p.clear_text_selection();
            let Some(row) = press.row else {
                return Ok(Outcome::None);
            };
            let plain = !(modifiers.alt_key
                || modifiers.ctrl_key
                || modifiers.shift_key
                || modifiers.meta_key);
            return Ok(if plain && p.hit_test(local) == Some(press.node.as_str()) {
                Outcome::Edit(row)
            } else {
                Outcome::None
            });
        }
        let selected = press.text && p.update_root_text_selection(local, true)?;
        if selected || press.moved || press.double {
            return Ok(Outcome::None);
        }
        let same = p.hit_test(local) == Some(press.node.as_str());
        if !same {
            return Ok(Outcome::None);
        }
        if press.text && v.local_copy {
            return Ok(p
                .scene()
                .root()
                .visible_node(&press.node)
                .and_then(|n| n.props().get("text"))
                .and_then(serde_json::Value::as_str)
                .filter(|t| !t.trim().is_empty())
                .map(|t| Outcome::Copy(t.into()))
                .unwrap_or(Outcome::None));
        }
        let Some(action) = p.click_route(local).next() else {
            return Ok(Outcome::None);
        };
        let payload = action
            .node
            .props()
            .get("eventPayload")
            .filter(|v| !v.is_null())
            .cloned()
            .unwrap_or_else(|| serde_json::Value::Object(serde_json::Map::new()));
        let mods = serde_json::to_value(modifiers).unwrap();
        let input = otter_core::json_obj_lit! {
            "surfaceEvent" => otter_core::json_obj_lit! {
                "attachmentId" => v.attachment.as_str(),
                "nodeId" => action.node.id(),
                "event" => "click",
                "action" => action.action,
                "class" => "discrete",
                "generation" => v.generation,
                "baseRevision" => v.revision,
                "modifiers" => mods,
                "payload" => payload,
            },
        };
        if crate::json_utf8::to_vec(&input).map_or(true, |b| {
            b.len() > crate::surface_click_event::MAX_EVENT_BYTES
        }) {
            return Err(windows::core::Error::new(
                E_INVALIDARG,
                "Extension surface event exceeds budget",
            ));
        }
        Ok(Outcome::Command {
            command: action.action.into(),
            input,
        })
    }
    pub(in crate::desktop) fn ocr_selection(&self) -> Result<Option<(String, Vec<Rect>)>> {
        for (v, p) in &self.items {
            if !ocr_surface(v) || self.suppressed(v) {
                continue;
            }
            if let Some((text, rects)) = p.borrow().selected_ocr_ranges()? {
                let bounds = v.bounds.resolve(self.size.get());
                let clip = Rect::from_box([0., 0.], [bounds[2], bounds[3]]);
                let rects: Vec<_> = rects
                    .into_iter()
                    .map(|r| r.intersect(clip))
                    .filter(|r| !r.empty())
                    .map(|r| translated(r, bounds))
                    .collect();
                if !rects.is_empty() {
                    return Ok(Some((text, rects)));
                }
            }
        }
        Ok(None)
    }
    pub(in crate::desktop) fn ocr_formula_selected(&self) -> bool {
        self.items.iter().any(|(v, p)| {
            ocr_surface(v) && !self.suppressed(v) && p.borrow().ocr_formula_selected()
        })
    }
    /// Only explicit formula copy asks for cluster geometry. Plain Ctrl+C and
    /// move/paint continue to work with whole text runs.
    pub(in crate::desktop) fn ocr_fragments(&self) -> Result<Vec<(String, Rect, bool)>> {
        for (v, p) in &self.items {
            if !ocr_surface(v) || self.suppressed(v) {
                continue;
            }
            let mut fragments = p.borrow().selected_ocr_fragments()?;
            if fragments.is_empty() {
                continue;
            }
            let bounds = v.bounds.resolve(self.size.get());
            let clip = Rect::from_box([0., 0.], [bounds[2], bounds[3]]);
            for (_, rect, _) in &mut fragments {
                *rect = translated(rect.intersect(clip), bounds);
            }
            return Ok(fragments);
        }
        Ok(Vec::new())
    }
    pub(in crate::desktop) fn selected_text(&self) -> Result<Option<String>> {
        if let Some((text, _)) = self.ocr_selection()? {
            return Ok(Some(text));
        }
        for (_, p) in &self.items {
            if let Some(text) = p.borrow().selected_text()? {
                return Ok(Some(text));
            }
        }
        Ok(None)
    }
    pub(in crate::desktop) fn cancel(&self, completed: bool) -> bool {
        let captured = self.press.borrow_mut().take().is_some();
        for (_, p) in &self.items {
            if completed {
                p.borrow_mut().clear_text_selection();
            } else {
                p.borrow_mut().cancel_text_drag();
            }
        }
        captured
    }
    /// HRGN supplements only selectable roots and declared click nodes; text blocks do not occupy full overlay bounds outside themselves.
    pub(in crate::desktop) fn rects(&self) -> std::cell::Ref<'_, [Rect]> {
        std::cell::Ref::map(self.regions.borrow(), |r| r.as_slice())
    }
    // Transparent PNGs need the same small hit tolerance in the window region;
    // keep it out of the actual selection, masking and editing geometry.
    pub(in crate::desktop) fn ocr_hit_boxes(&self) -> Vec<Rect> {
        let mut extra = Vec::new();
        for (v, p) in &self.items {
            if !ocr_surface(v) || self.suppressed(v) {
                continue;
            }
            let bounds = v.bounds.resolve(self.size.get());
            let clip = Rect::from_box([0., 0.], [bounds[2], bounds[3]]);
            extra.extend(
                p.borrow()
                    .ocr_hit_boxes()
                    .map(|r| translated(r.intersect(clip), bounds)),
            );
        }
        extra
    }
    pub(super) fn build_regions(&self) -> Vec<Rect> {
        let mut rects = Vec::new();
        for (v, p) in &self.items {
            if self.suppressed(v) {
                continue;
            }
            let p = p.borrow();
            let v = v.bounds.resolve(self.size.get());
            let bounds = Rect::from_box([0., 0.], [v[2], v[3]]);
            for node in p.geometry().nodes() {
                if p.text()
                    .items()
                    .iter()
                    .any(|item| item.node_id() == node.id() && item.selectable())
                    || crate::surface_click_route::ClickRoute::new(p.scene(), Some(node.id()))
                        .next()
                        .is_some()
                {
                    rects.push(translated(node.clip().intersect(bounds), v));
                }
            }
        }
        rects
    }
}
fn ocr_surface(v: &Visual) -> bool {
    v.local_copy
        && !v.placeholder
        && v.unavailable.is_none()
        && match v.plugin.as_str() {
            crate::extension_visual::OCR => matches!(
                v.attachment.as_str(),
                "otter.local/ocr.result" | "neuro.official/ocr.result"
            ),
            crate::extension_visual::OCR_STRUCTURED => v.descriptor == "otter.local/ocr-formulas",
            _ => false,
        }
}
fn translated(r: Rect, v: [f32; 4]) -> Rect {
    Rect {
        left: r.left + v[0],
        top: r.top + v[1],
        right: r.right + v[0],
        bottom: r.bottom + v[1],
    }
}
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-loom")))]
#[path = "extension_visual_input_tests.rs"]
mod tests;
