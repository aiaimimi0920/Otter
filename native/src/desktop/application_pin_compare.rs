//! Freeze the confirmed display surfaces of two explicitly selected pins.
use super::*;
use crate::desktop::{display_snapshot, document_window::DocumentWindow};
#[path = "pin_compare_window.rs"]
mod window;
pub(super) use window::Window;
pub(super) const PINS: usize = 0x21e0;
pub(super) fn handles(cmd: usize) -> bool {
    cmd == PINS
}
#[derive(Clone)]
struct Pair {
    ids: [UnitId; 2],
    stamps: [display_snapshot::Stamp; 2],
}
fn document<'a>(app: &'a Application, id: &UnitId) -> Option<&'a DocumentWindow> {
    app.documents
        .iter()
        .find(|d| &d.state.unit_id == id && app.workspace.contains(id) && unsafe { d.is_alive() })
}
fn pair(app: &Application, a: &UnitId, b: &UnitId) -> Option<Pair> {
    if a == b {
        return None;
    }
    let stamp = |id| {
        let d = document(app, id)?;
        let s = &d.state;
        let canvas = s.canvas.borrow();
        let frame = s.resolved_display.borrow();
        if !display_snapshot::ready(s)
            || s.pending_adoption.borrow().is_some()
            || frame.as_ref().is_some_and(|f| !f.current_producer())
            || display_snapshot::dimensions(&canvas, frame.as_ref()).is_none()
        {
            return None;
        }
        Some(display_snapshot::Stamp::capture(&canvas, frame.as_ref()))
    };
    Some(Pair {
        ids: [a.clone(), b.clone()],
        stamps: [stamp(a)?, stamp(b)?],
    })
}
#[derive(Clone)]
pub(super) struct Choices(Option<Pair>);
impl Choices {
    pub(super) fn capture(app: &Application, id: &UnitId, selection: &[Target]) -> Self {
        Self(match selection {
            [a, b] if &a.id == id || &b.id == id => pair(app, &a.id, &b.id),
            _ => None,
        })
    }
    pub(super) unsafe fn append(&self, menu: HMENU) -> Result<()> {
        if self.0.is_some() {
            AppendMenuW(
                menu,
                MF_STRING,
                PINS,
                &HSTRING::from(crate::ui_text::text("compare-pins")),
            )?;
        }
        Ok(())
    }
    pub(super) unsafe fn execute(&self, app: &mut Application, fresh: &Self) -> Result<bool> {
        let (old, new) = self.0.as_ref().zip(fresh.0.as_ref()).ok_or_else(stale)?;
        if old.ids != new.ids || !old.stamps.iter().zip(&new.stamps).all(|(a, b)| a.same(b)) {
            return Err(stale());
        }
        let capture = |id| stitch::Source::capture(&document(app, id).ok_or_else(stale)?.state);
        let sources = [capture(&new.ids[0])?, capture(&new.ids[1])?];
        use crate::desktop::art_bundled::{resolve, COMPARE};
        let window = Window::open_with(sources, Some(resolve(COMPARE)?))?;
        app.pin_layout.comparison = Some(window);
        Ok(true)
    }
}
