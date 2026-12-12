//! A second, transient SDR sample of the original physical rectangle. Never
//! map the moved/zoomed pin's HWND or a persisted source path back to a screen.
use super::*;
use crate::desktop::{capture_input, capture_monitors::RepeatArea, export, image::Image};

#[derive(Clone)]
pub(super) struct Choice {
    id: UnitId,
    area: RepeatArea,
    stamp: display_snapshot::Stamp,
}
impl Choice {
    pub(super) fn capture(app: &Application, id: &UnitId) -> Option<Self> {
        let state = &document(app, id)?.state;
        if !display_snapshot::static_pin_ready(state)
            || !capture_input::exclusive_available(state)
            || state.pending_adoption.borrow().is_some()
        {
            return None;
        }
        let canvas = state.canvas.borrow();
        let source = canvas.capture_source()?;
        let area = source.repeat.as_ref()?;
        let [x, y, right, bottom] = area.rect;
        if canvas.editor.crop_view().is_some()
            || canvas.editor.annotation_frame().is_some()
            || canvas.editor.mirror_state() != Default::default()
            || display_snapshot::dimensions(&canvas, None)?
                != (right.abs_diff(x), bottom.abs_diff(y))
        {
            return None;
        }
        Some(Self {
            id: id.clone(),
            area: area.clone(),
            stamp: display_snapshot::Stamp::capture(&canvas, None),
        })
    }

    fn check(&self, current: &Self) -> Result<()> {
        if self.id != current.id || self.area != current.area || !self.stamp.same(&current.stamp) {
            return Err(stale());
        }
        if !self.area.current() {
            return Err(failure("compare-retake-changed"));
        }
        Ok(())
    }

    pub(super) unsafe fn open(
        &self,
        app: &mut Application,
        current: &Self,
        sample: impl FnOnce(i32, i32, i32, i32) -> Result<Image>,
    ) -> Result<()> {
        self.check(current)?;
        let doc = document(app, &self.id).ok_or_else(stale)?;
        // Flatten the same display snapshot as two-pin comparison (including
        // committed redactions), not the file kept for HDR original export.
        let before = stitch::Source::capture(&doc.state)?;
        let [x, y, right, bottom] = self.area.rect;
        let width = right.checked_sub(x).ok_or_else(stale)?;
        let height = bottom.checked_sub(y).ok_or_else(stale)?;
        let image = capture_input::without_hosts(doc.window.0, &doc.state, || {
            if !doc.is_alive() || !self.stamp.matches(&doc.state.canvas.borrow(), None) {
                return Err(stale());
            }
            if !self.area.current() {
                return Err(failure("compare-retake-changed"));
            }
            sample(x, y, width, height)
        })?;
        // ShowWindow can pump messages. Re-resolve the exact pin before publication.
        self.check(&Self::capture(app, &self.id).ok_or_else(stale)?)?;
        let after = stitch::Source::from_snapshot(
            image,
            crate::editor::Editor::default(),
            export::style::Snapshot::default(),
            1.,
        );
        app.pin_layout.comparison = Some(Window::open_with([before, after], None)?);
        Ok(())
    }
}
