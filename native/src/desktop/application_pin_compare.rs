//! Freeze the confirmed display surfaces or the paired formal result of a declared Art preview.
use super::*;
use crate::desktop::{display_snapshot, document_window::DocumentWindow};
#[path = "pin_compare_window.rs"]
mod window;
pub(super) use window::Window;
pub(super) const PINS: usize = 0x21e0;
pub(super) const EFFECT: usize = 0x21e1;
const ART_WIPE: usize = 0x21e8;
pub(super) fn handles(cmd: usize) -> bool {
    matches!(cmd, PINS | EFFECT | ART_WIPE)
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
    art_wipe: Option<crate::desktop::loom_result_state::OutputStamp>,
}
impl Choices {
    pub(super) fn capture(app: &Application, id: &UnitId, selection: &[Target]) -> Self {
        Self {
            pins: match selection {
                [a, b] if &a.id == id || &b.id == id => pair(app, &a.id, &b.id),
                _ => None,
            },
            effect: before(app, id),
            art_wipe: document(app, id)
                .filter(|doc| doc.state.is_art())
                .and_then(|doc| {
                    doc.state
                        .execution_results
                        .borrow()
                        .image_wipe_stamp(&doc.state)
                }),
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
        if self.art_wipe.is_some() {
            AppendMenuW(
                menu,
                MF_STRING,
                ART_WIPE,
                &HSTRING::from(crate::ui_text::text("compare-art-result")),
            )?;
        }
        Ok(())
    }
    pub(super) unsafe fn execute(
        &self,
        app: &mut Application,
        id: &UnitId,
        fresh: &Self,
        cmd: usize,
    ) -> Result<bool> {
        if cmd == ART_WIPE {
            let expected = self.art_wipe.as_ref().ok_or_else(stale)?;
            let doc = document(app, id)
                .filter(|doc| doc.state.is_art())
                .ok_or_else(stale)?;
            let images = doc
                .state
                .execution_results
                .borrow()
                .image_wipe_frames(&doc.state, expected)
                .ok_or_else(stale)?;
            app.pin_layout.comparison = Some(Window::open_images(images)?);
            return Ok(true);
        }
        let (old, new) = match cmd {
            PINS => (&self.pins, &fresh.pins),
            EFFECT => (&self.effect, &fresh.effect),
            _ => return Ok(false),
        };
        let (old, new) = old.as_ref().zip(new.as_ref()).ok_or_else(stale)?;
        if old.ids != new.ids || !old.stamps.iter().zip(&new.stamps).all(|(a, b)| a.same(b)) {
            return Err(stale());
        }
        let capture = |id| stitch::Source::capture(&document(app, id).ok_or_else(stale)?.state);
        let sources = [capture(&new.ids[0])?, capture(&new.ids[1])?];
        let window = if cmd == PINS {
            use crate::desktop::art_bundled::{resolve, COMPARE};
            Window::open_with(sources, Some(resolve(COMPARE)?))?
        } else {
            Window::open(sources)?
        };
        app.pin_layout.comparison = Some(window);
        Ok(true)
    }
}
