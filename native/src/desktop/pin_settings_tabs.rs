//! Row-1 pure-icon `[ Common | Layers | Node ]` (`[ 常用 | 图层 | 节点 ]`) segmented tabs and zero-resize tab switching for PinSettings.
use super::{
    frame, is_open, opacity_lock, ready, refresh_at, Field, Kind, State, Tab, TAB_LAYERS, TAB_NODE,
    TAB_SETTINGS,
};
use crate::editor::DocumentStamp;
use windows::{
    core::Result,
    Win32::{
        Foundation::HWND, Graphics::Gdi::InvalidateRect, UI::WindowsAndMessaging::IsWindowVisible,
    },
};

// Pure icon-only tabs preserve the exact 125 DIP panel width (`38 + 1 + 39 + 1 + 38 = 117 DIP`).
pub(super) fn row() -> Vec<(Field, bool)> {
    let tab = |id, key, svg, width| {
        (
            Field {
                id,
                label: crate::ui_text::text(key),
                icon: Some(neuro_mini_ui::Icon::svg(svg)),
                kind: Kind::Action {
                    value: String::new(),
                    active: false,
                    width,
                },
            },
            true,
        )
    };
    vec![
        tab(
            TAB_SETTINGS,
            "pin-tab-settings",
            include_str!("../../assets/edit-strip/Settings.svg"),
            38,
        ),
        tab(
            TAB_LAYERS,
            "pin-tab-layers",
            include_str!("../../assets/edit-strip/SettingsLayers.svg"),
            39,
        ),
        tab(
            TAB_NODE,
            "pin-tab-node",
            include_str!("../../assets/edit-strip/SettingsNode.svg"),
            38,
        ),
    ]
}

pub(super) unsafe fn sync_custom_page(
    tab: Tab,
    root: HWND,
    owner: HWND,
    state: &State,
) -> Result<()> {
    match tab {
        Tab::Layers => {
            super::super::pin_node_inspector_view::hide_if_present(root);
            super::super::pin_layer_tree_view::sync(root, owner, state)
        }
        Tab::Node => super::super::pin_node_inspector_view::sync(root, owner, state),
        Tab::Settings => Ok(()),
    }
}

pub(super) unsafe fn sync_active_page(
    tab: Tab,
    root: HWND,
    owner: HWND,
    state: &State,
    enabled: bool,
) -> Result<()> {
    match tab {
        Tab::Layers | Tab::Node => sync_custom_page(tab, root, owner, state),
        Tab::Settings => {
            super::super::pin_layer_tree_view::hide_if_present(root)?;
            opacity_lock::sync(root, owner, state.opacity_floor_locked.get(), enabled);
            Ok(())
        }
    }
}

pub(in crate::desktop) fn adopt_layer_document(state: &State, stamp: DocumentStamp) {
    if let Ok(mut s) = state.pin_settings.try_borrow_mut() {
        if s.open && s.tab == Tab::Layers {
            s.document = Some(stamp);
        }
    }
}

pub(in crate::desktop) unsafe fn open_layers(owner: HWND, state: &State) -> Result<()> {
    if !is_open(state) {
        return super::open(owner, state, Some(Tab::Layers));
    }
    switch(owner, state, Tab::Layers)
}

#[allow(dead_code)]
pub(in crate::desktop) unsafe fn open_node(owner: HWND, state: &State) -> Result<()> {
    if !is_open(state) {
        return super::open(owner, state, Some(Tab::Node));
    }
    switch(owner, state, Tab::Node)
}

pub(super) unsafe fn execute_tab_switch(owner: HWND, state: &State, id: u16) -> Result<()> {
    let panel = state
        .pin_settings
        .try_borrow()
        .ok()
        .filter(|s| s.open && !s.switching)
        .and_then(|s| s.panel.clone());
    if panel.and_then(|p| p.take_edit(id)).is_none() {
        return Ok(());
    }
    switch(
        owner,
        state,
        match id {
            TAB_LAYERS => Tab::Layers,
            TAB_NODE => Tab::Node,
            _ => Tab::Settings,
        },
    )
}

unsafe fn switch(owner: HWND, state: &State, target: Tab) -> Result<()> {
    if !ready(state)
        || !state.lifetime.owns(owner)
        || !IsWindowVisible(state.tool_panel.get()).as_bool()
    {
        return Ok(());
    }
    let Some(panel) = state
        .pin_settings
        .try_borrow()
        .ok()
        .filter(|s| s.open && !s.switching && s.tab != target)
        .and_then(|s| s.panel.clone())
        .filter(|p| p.is_open())
    else {
        return Ok(());
    };
    let _frame = frame::Frame::begin(state, panel, target)?;
    if !state.lifetime.owns(owner) || !is_open(state) {
        return Ok(());
    }
    {
        let mut s = state.pin_settings.borrow_mut();
        s.tab = target;
        s.context = s.context.wrapping_add(1);
    }
    let visual = || {
        let c = state.canvas.borrow();
        (
            (c.tool, c.selection_enabled),
            c.layer_tree_edit,
            c.selected_indices(),
            c.layer_canvas_drag.is_some() || c.layer_preview.is_some(),
        )
    };
    let before = visual();
    if target == Tab::Layers {
        super::super::pin_layer_tree_actions::enter_edit(state);
    } else {
        let mut c = state.canvas.borrow_mut();
        c.layer_tree_edit = false;
        c.layer_canvas_drag = None;
        c.layer_preview = None;
    }
    let after = visual();
    {
        let c = state.canvas.borrow();
        state.pin_settings.borrow_mut().tool = Some((c.tool, c.crop_mode));
    }
    if before != after {
        state.hit_region.borrow_mut().invalidate();
        let _ = InvalidateRect(Some(owner), None, false);
    }
    if let Err(e) = refresh_at(owner, state) {
        super::close(state);
        return Err(e);
    }
    if before.0 != after.0 && state.lifetime.owns(owner) {
        super::super::tool_panel::refresh(owner);
    }
    Ok(())
}
