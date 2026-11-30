//! Freeze only the two confirmed display surfaces. For effects, the link must
//! address the primary image port and the displayed result must be formal.
use super::*;
use crate::desktop::{display_snapshot, document_window::DocumentWindow};
#[path = "pin_compare_window.rs"]
mod window;
pub(super) use window::Window;
pub(super) const PINS: usize = 0x21e0;
pub(super) const EFFECT: usize = 0x21e1;
pub(super) fn handles(cmd: usize) -> bool {
    matches!(cmd, PINS | EFFECT)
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
fn formal_display(doc: &DocumentWindow, port: Option<&str>) -> bool {
    let s = &doc.state;
    let frame = s.resolved_display.borrow();
    let Some(frame) = frame.as_ref() else {
        return false;
    };
    let canvas = s.canvas.borrow();
    s.execution_results.borrow().ports().iter().any(|p| {
        port.is_none_or(|name| name == p.name)
            && p.value.image().is_some_and(|image| {
                frame.matches(&s.unit_id, image, None, false)
                    || frame.matches(&s.unit_id, image, Some(&canvas.editor), true)
            })
    })
}
fn before(app: &Application, id: &UnitId) -> Option<Pair> {
    let doc = document(app, id)?;
    let state = &doc.state;
    if !state.is_art() || !formal_display(doc, None) {
        return None;
    }
    let primary = if let Some(local) = state.local_art_id.as_ref() {
        match local.ports.borrow().as_ref() {
            Some(record) => record.ports.primary_input()?.to_owned(),
            None => "input_image".to_owned(),
        }
    } else {
        let selection = state.selected_art.borrow();
        let selected = selection.as_ref()?;
        let cap = selected
            .catalog
            .handshake
            .arts()
            .iter()
            .filter_map(crate::loom_capability::Capability::new)
            .find(|cap| cap.id == selected.parameters.art_id())?;
        let name = cap
            .shader_input_port()
            .or_else(|| cap.inputs().find(|p| p.is_image_like()).map(|p| p.name))?;
        if !cap.inputs().any(|p| p.name == name && p.is_image_like()) {
            return None;
        }
        name.to_owned()
    };
    let mut links = app
        .workspace
        .links()
        .iter()
        .filter(|l| &l.to_unit == id && l.to_port == primary);
    let link = links.next()?;
    if links.next().is_some() {
        return None;
    }
    let source = document(app, &link.from_unit)?;
    if source.state.is_art() {
        if !formal_display(source, Some(&link.from_port)) {
            return None;
        }
    } else if link.from_port != "output" {
        return None;
    }
    pair(app, &link.from_unit, id)
}
#[derive(Clone)]
pub(super) struct Choices {
    pins: Option<Pair>,
    effect: Option<Pair>,
}
impl Choices {
    pub(super) fn capture(app: &Application, id: &UnitId, selection: &[Target]) -> Self {
        Self {
            pins: match selection {
                [a, b] if &a.id == id || &b.id == id => pair(app, &a.id, &b.id),
                _ => None,
            },
            effect: before(app, id),
        }
    }
    pub(super) unsafe fn append(&self, menu: HMENU) -> Result<()> {
        for (pair, cmd, key) in [
            (&self.pins, PINS, "compare-pins"),
            (&self.effect, EFFECT, "compare-effect"),
        ] {
            if pair.is_some() {
                AppendMenuW(
                    menu,
                    MF_STRING,
                    cmd,
                    &HSTRING::from(crate::ui_text::text(key)),
                )?;
            }
        }
        Ok(())
    }
    pub(super) unsafe fn execute(
        &self,
        app: &mut Application,
        _id: &UnitId,
        fresh: &Self,
        cmd: usize,
    ) -> Result<bool> {
        let (old, new) = match cmd {
            PINS => (&self.pins, &fresh.pins),
            EFFECT => (&self.effect, &fresh.effect),
            _ => return Ok(false),
        };
        let (old, new) = old.as_ref().zip(new.as_ref()).ok_or_else(stale)?;
        if old.ids != new.ids || !old.stamps.iter().zip(&new.stamps).all(|(a, b)| a.same(b)) {
            return Err(stale());
        }
        // A pair of image ports is not proof of a pixel-comparison capability.
        // Never send either source or run a local replacement for a missing node.
        if cmd == PINS {
            return Err(Error::new(
                E_NOTIMPL,
                crate::ui_text::text("compare-node-unavailable"),
            ));
        }
        let capture = |id| stitch::Source::capture(&document(app, id).ok_or_else(stale)?.state);
        let window = Window::open([capture(&new.ids[0])?, capture(&new.ids[1])?])?;
        app.pin_layout.comparison = Some(window);
        Ok(true)
    }
}
