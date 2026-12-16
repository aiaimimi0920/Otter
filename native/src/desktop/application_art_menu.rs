//! Menu row IDs index the exact loaded handshake, never a refreshed catalog.
use super::*;
use crate::{
    desktop::{
        self as d,
        node_menu::art_picker::{self, model},
    },
    loom_capability::Capability,
    ui_text::text as tr,
    workspace_id::UnitId,
};

pub(super) const BASE: usize = 0x8500;
const END: usize = 0xa500;

pub(super) fn ports(a: &Capability<'_>) -> Option<[String; 2]> {
    if let Some(pair) = a.image_wipe_inputs() {
        return Some(pair.map(str::to_owned));
    }
    if a.shader_requires_reference() {
        return Some([
            a.shader_input_port()?.into(),
            a.shader_reference_port()?.into(),
        ]);
    }
    let mut ports = a
        .inputs()
        .filter(|p| p.is_image_like() || p.is_primary_image());
    let first = ports.next()?;
    let second = ports.next()?;
    if ports.next().is_some() {
        return None;
    }
    let names = if second.name == "input" || first.name == "reference" {
        [second.name, first.name]
    } else {
        [first.name, second.name]
    };
    Some(names.map(str::to_owned))
}
fn offered(a: &Capability<'_>, pair: bool, live: bool) -> bool {
    if !a.enabled {
        return false;
    }
    if live {
        return true;
    } // As in the Live picker, model::route also checks Surface authority.
    if pair {
        return !a.runtime().surface && ports(a).is_some();
    }
    !a.shader_requires_reference()
        && a.image_wipe_inputs().is_none()
        && a.inputs()
            .filter(|p| p.is_image_like() || p.is_primary_image())
            .count()
            == 1
}

pub(in crate::desktop) unsafe fn append(root: HMENU, state: &State, pair: bool) -> Result<()> {
    let sub = d::context_menu::Menu(CreatePopupMenu()?);
    let c = state.catalog.borrow();
    let auth = state.authorization.borrow();
    let live = state.canvas.borrow().live_pin;
    if let Some(cat) = &c.loaded {
        for i in 0..cat.handshake.arts().len().min(END - BASE) {
            let Some(a) = cat.handshake.capability(i) else {
                continue;
            };
            if offered(&a, pair, live) && model::route(Some(cat), i, &auth.origin, &auth).is_some()
            {
                let label: String = a
                    .label
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(100)
                    .collect();
                AppendMenuW(
                    sub.0,
                    MF_STRING,
                    BASE + i,
                    &HSTRING::from(label.replace('&', "&&")),
                )?;
            }
        }
    }
    if GetMenuItemCount(Some(sub.0)) > 0 {
        AppendMenuW(sub.0, MF_SEPARATOR, 0, None)?
    }
    AppendMenuW(
        sub.0,
        MF_STRING,
        d::capability_catalog::COMMAND,
        &HSTRING::from(format!("{}\tShift+1", tr("pin-art-all"))),
    )?;
    AppendMenuW(
        root,
        MF_POPUP,
        sub.0 .0 as usize,
        &HSTRING::from(tr("pin-art-node-menu")),
    )?;
    std::mem::forget(sub);
    Ok(())
}
fn pair(app: &Application, id: &UnitId) -> Option<Vec<UnitId>> {
    let ids = unsafe { app.chrome.selected_units() }?;
    let valid = |unit: &UnitId| {
        app.documents.iter().any(|d| {
            let state = &d.state;
            if &state.unit_id != unit
                || !unsafe { d.is_alive() }
                || state.is_art()
                || state.anim_active.get()
            {
                return false;
            }
            let c = state.canvas.borrow();
            c.pinned && !c.live_pin && c.image.is_some()
        })
    };
    (ids.len() == 2 && ids.contains(id) && ids.iter().all(valid)).then_some(ids)
}
pub(super) struct Snapshot {
    picker: model::Snapshot,
    ids: Option<Vec<UnitId>>,
}
impl Snapshot {
    pub(super) fn capture(app: &Application, id: &UnitId) -> Result<Self> {
        let d = app
            .documents
            .iter()
            .find(|d| &d.state.unit_id == id)
            .ok_or_else(|| Error::from(E_ABORT))?;
        Ok(Self {
            picker: model::Snapshot::capture(d.window.0, &d.state),
            ids: pair(app, id),
        })
    }
    pub(super) fn pair(&self) -> bool {
        self.ids.is_some()
    }
    pub(super) unsafe fn execute(
        &self,
        app: &mut Application,
        id: &UnitId,
        command: usize,
    ) -> Result<bool> {
        if !(BASE..END).contains(&command) && command != d::capability_catalog::COMMAND {
            return Ok(false);
        }
        let doc = app
            .documents
            .iter()
            .find(|d| &d.state.unit_id == id && d.is_alive())
            .ok_or_else(|| Error::from(E_ABORT))?;
        let (hwnd, state) = (doc.window.0, &doc.state);
        if !self.picker.current(hwnd, state) || pair(app, id) != self.ids {
            return Err(E_ABORT.into());
        }
        if command == d::capability_catalog::COMMAND {
            art_picker::choose(hwnd, state, |s| art_picker::dialog::show(hwnd, state, s))?;
            return Ok(true);
        }
        let i = command - BASE;
        let req = self
            .picker
            .request(i, state)
            .ok_or_else(|| Error::from(E_ABORT))?;
        let art = req
            .catalog
            .handshake
            .capability(i)
            .ok_or_else(|| Error::from(E_ABORT))?;
        if !offered(&art, self.pair(), state.canvas.borrow().live_pin) {
            return Err(E_ABORT.into());
        }
        if let Some(ids) = &self.ids {
            let a = add_art::source::Source::capture(app, &ids[0])?;
            let b = add_art::source::Source::capture(app, &ids[1])?;
            app.create_art_inputs(&a, Some(&b), req.catalog.clone(), i, |app| {
                pair(app, id) == self.ids
                    && app
                        .documents
                        .iter()
                        .any(|d| &d.state.unit_id == id && req.current(d.window.0, &d.state))
            })?;
        } else {
            req.queue(hwnd, state)?;
        }
        Ok(true)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn menu_filters_single_and_orders_pair_by_port_name() {
        let c = art_picker::tests::catalog(|v| {
            let a = &mut v["capabilities"]["artDefinitions"][0];
            let mut port = a["inputs"][1].clone();
            port["name"] = "reference".into();
            let mut p = port.clone();
            p["name"] = "input".into();
            a["inputs"] = serde_json::json!([port, p]);
        });
        let art = c.handshake.capability(0).unwrap();
        assert!(offered(&art, true, false));
        assert!(!offered(&art, false, false));
        assert_eq!(ports(&art).unwrap(), ["input", "reference"]);
    }
}
