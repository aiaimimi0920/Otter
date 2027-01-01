//! Pin-specific settings projection; the theme library owns only vertical controls, while this module owns targets, geometry, commands, and lifecycle.
use super::{popup_menu::target::MenuTarget, tool_panel_availability::Availability, State};
use crate::desktop::foundation::*;
use crate::win_prelude::windowsandmessaging::*;
use crate::{
    editor::{DocumentStamp, Tool},
    pin_geometry::PinRect,
};
use neuro_mini_ui::{PropertyField as Field, PropertyKind as Kind, PropertyPanel};
use std::rc::Rc;
use windows::core::{Error, Result};
use windows::Win32::Foundation::E_BOUNDS;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
#[path = "pin_settings_connections.rs"]
mod connections;
#[path = "pin_settings_fields.rs"]
mod fields;
#[path = "pin_settings_frame.rs"]
pub(in crate::desktop) mod frame;
#[path = "pin_settings_opacity_lock.rs"]
mod opacity_lock;
#[path = "pin_settings_position.rs"]
mod position;
#[path = "pin_settings_tabs.rs"]
mod tabs;
pub(in crate::desktop) use connections::connection_popup_idle;
#[cfg(test)]
pub(in crate::desktop) fn snapshot_mode(state: &State) -> bool {
    state.pin_settings.borrow().connections.snapshot_mode
}
#[cfg(test)]
pub(in crate::desktop) use connections::target_list::tests::Confirmed as ConfirmedTargets;
pub(in crate::desktop) use connections::translate_targets;
pub(in crate::desktop) use position::{follow, moving_position};
#[cfg(test)]
pub(in crate::desktop) use tabs::open_node;
pub(in crate::desktop) use tabs::{adopt_layer_document, open_layers};
#[path = "pin_settings_text.rs"]
pub(in crate::desktop) mod text;
pub(super) use text::{timer as text_timer, TIMER as TEXT_TIMER};
pub(super) const WIDTH: u16 = 101;
pub(in crate::desktop) const TAB_SETTINGS: u16 = 91;
pub(in crate::desktop) const TAB_LAYERS: u16 = 92;
pub(in crate::desktop) const TAB_NODE: u16 = 93;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::desktop) enum Tab {
    #[default]
    Settings,
    Layers,
    Node,
}
pub(super) const HEIGHT: u16 = 102;
pub(super) const OPACITY: u16 = 103;
pub(super) const FLIP_X: u16 = 104;
pub(super) const FLIP_Y: u16 = 105;
pub(super) const FIT: u16 = 106;
pub(super) const BORDER: u16 = 107;
pub(super) const RADIUS: u16 = 108;
pub(super) const OPACITY_LOCK: u16 = 111;
pub(super) const ROTATE_CCW: u16 = 112;
pub(super) const ROTATE_CW: u16 = 113;
pub(super) const PIXEL_CRISP: u16 = 114;
pub(super) const PIXEL_GRID: u16 = 115;

#[derive(Default)]
pub(super) struct Session {
    panel: Option<Rc<PropertyPanel>>,
    open: bool,
    switching: bool,
    captions: Rc<super::property_panel_captions::Cache>,
    context: u64,
    target: Option<MenuTarget>,
    document: Option<DocumentStamp>,
    tool: Option<(Tool, bool)>,
    frame: Option<PinRect>,
    opacity: f32,
    mini: bool,
    display: Option<std::sync::Arc<()>>,
    style: crate::pin_frame_style::Style,
    pixel_view: otter_core::pin_pixel_view::PixelViewConfig,
    text_stamp: Option<text::Stamp>,
    text_feedback: Option<text::Feedback>,
    connections: connections::Session,
    pub(in crate::desktop) tab: Tab,
    pub(in crate::desktop) pending_layer_cmd:
        Option<super::pin_layer_tree_actions::DeferredLayerCommand>,
}
impl Session {
    pub(in crate::desktop) unsafe fn contains_panel(&self, hit: HWND) -> bool {
        self.open && self.panel.as_ref().is_some_and(|p| p.contains(hit))
    }
    pub(in crate::desktop) fn is_layers_open(&self) -> bool {
        self.open && self.tab == Tab::Layers
    }
}
pub(super) fn ready(state: &State) -> bool {
    ready_with(state, Availability::capture(state))
}
fn ready_with(state: &State, available: Option<Availability>) -> bool {
    !state.session_end.paused()
        && !state.group_hidden.get()
        && !state.group_locked.get()
        && super::capture_input::exclusive_available(state)
        && available.is_some_and(|a| a.allows(super::context_menu::OPEN))
        && state
            .canvas
            .try_borrow()
            .is_ok_and(|c| c.pinned && !c.blocks_wheel() && c.editor.draft().is_none())
}
pub(super) unsafe fn window(state: &State) -> Option<HWND> {
    state
        .pin_settings
        .try_borrow()
        .ok()?
        .panel
        .as_ref()?
        .window()
}
pub(super) fn is_open(state: &State) -> bool {
    state.pin_settings.try_borrow().is_ok_and(|s| s.open)
}
pub(super) unsafe fn close(state: &State) {
    connections::close_targets(state);
    let panel = {
        let mut s = state.pin_settings.borrow_mut();
        s.open = false;
        s.target = None;
        if let Some(owner) = neuro_mini_ui::owner(state.tool_panel.get()) {
            text::clear(owner, &mut s);
        }
        s.panel.clone()
    };
    if let Ok(mut c) = state.canvas.try_borrow_mut() {
        c.layer_tree_edit = false;
        c.layer_canvas_drag = None;
    }
    if let Some(p) = panel {
        p.show(false);
    }
}

pub(super) unsafe fn toggle(owner: HWND, state: &State) -> Result<()> {
    if is_open(state) {
        close(state);
        return Ok(());
    }
    open(owner, state, None)
}

unsafe fn open(owner: HWND, state: &State, initial: Option<Tab>) -> Result<()> {
    if !ready(state) || !IsWindowVisible(state.tool_panel.get()).as_bool() {
        return Ok(());
    }
    super::menu_transition::prepare(owner, state)?;
    let panel = state.pin_settings.borrow().panel.clone();
    let panel = match panel {
        Some(p) if p.window().is_some() => p,
        _ => {
            let panel = Rc::new(PropertyPanel::new(state.tool_panel.get(), 164)?);
            super::strip_theme::watch(&panel)?;
            panel
        }
    };
    super::application::chrome::collapse_for_settings(state, owner)?;
    {
        let c = state.canvas.borrow();
        let mut s = state.pin_settings.borrow_mut();
        if let Some(tab) = initial {
            s.tab = tab;
        }
        s.panel = Some(panel);
        s.open = true;
        if !s
            .document
            .as_ref()
            .is_some_and(|d| d.same_document(&c.editor))
        {
            s.connections.receive = connections::source(state).is_some();
        }
        s.document = Some(c.editor.document_stamp());
        s.tool = Some((c.tool, c.crop_mode));
        s.target = None;
    }
    if state.pin_settings.borrow().is_layers_open() {
        super::pin_layer_tree_actions::enter_edit(state);
    }
    if let Err(e) = refresh_at(owner, state) {
        close(state);
        return Err(e);
    }
    Ok(())
}
pub(super) unsafe fn refresh(state: &State) {
    if super::tool_panel::popup::active(state)
        || !state.pin_settings.try_borrow().is_ok_and(|s| !s.switching)
    {
        return;
    }
    let Some(owner) = neuro_mini_ui::owner(state.tool_panel.get()) else {
        return;
    };
    if super::pin_window::animation::wheel_spinning(state) {
        position::follow(owner, state);
        return;
    }
    if !connections::connection_popup_idle(state) {
        connections::poll_targets(owner, state);
    }
    if let Err(e) = refresh_at(owner, state) {
        eprintln!("native-pin-settings-refresh: {e}");
        close(state);
    }
}
#[cfg(test)]
thread_local! {
    pub(in crate::desktop) static REFRESHES: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}
unsafe fn refresh_at(owner: HWND, state: &State) -> Result<()> {
    #[cfg(test)]
    REFRESHES.set(REFRESHES.get() + 1);
    let Ok(c) = state.canvas.try_borrow() else {
        return Ok(());
    };
    super::extension_document::observe(state);
    let Ok(mut s) = state.pin_settings.try_borrow_mut() else {
        return Ok(());
    };
    if !s.open {
        return Ok(());
    }
    if !IsWindowVisible(state.tool_panel.get()).as_bool()
        || (s.tab == Tab::Settings && s.tool != Some((c.tool, c.crop_mode)))
        || (s.tab != Tab::Settings && c.crop_mode)
        || !s
            .document
            .as_ref()
            .is_some_and(|d| d.same_document(&c.editor))
    {
        drop(s);
        drop(c);
        close(state);
        return Ok(());
    }
    if s.tab != Tab::Settings && s.tool != Some((c.tool, c.crop_mode)) {
        s.tool = Some((c.tool, c.crop_mode));
    }
    let Some(panel) = s.panel.clone() else {
        return Ok(());
    };
    if s.target.is_some() && !panel.is_open() {
        drop(s);
        drop(c);
        close(state);
        return Ok(());
    }
    // A bound panel already has the fixed shell and all three tabs.
    if s.tab != Tab::Settings && s.target.is_some() {
        let active_tab = s.tab;
        let switching = s.switching;
        drop(s);
        drop(c);
        if !switching {
            position::place(owner, state, &panel)?;
        }
        if let Some(root) = panel
            .window()
            .filter(|_| state.lifetime.owns(owner) && panel.is_open())
        {
            tabs::sync_custom_page(active_tab, root, owner, state)?;
        }
        return Ok(());
    }
    let frame = super::pin_settings_history::frame(owner)?;
    if !s
        .text_stamp
        .as_ref()
        .is_some_and(|stamp| stamp.matches(state))
    {
        s.context = s.context.wrapping_add(1);
        s.text_stamp = Some(text::Stamp::capture(state));
        text::clear(owner, &mut s);
    }
    let dpi = GetDpiForWindow(owner).max(96);
    let mini = c.minified.is_some();
    let identity = state
        .resolved_display
        .borrow()
        .as_ref()
        .map(|f| f.identity.clone());
    let same_display = match (&s.display, &identity) {
        (None, None) => true,
        (Some(a), Some(b)) => std::sync::Arc::ptr_eq(a, b),
        _ => false,
    };
    if !s.target.as_ref().is_some_and(|t| t.matches(&c))
        || s.frame
            .is_none_or(|old| old.width != frame.width || old.height != frame.height)
        || s.opacity != c.window_opacity
        || s.mini != mini
        || !same_display
        || s.style != c.frame_style
        || s.pixel_view != state.pixel_view.get()
    {
        s.context = s.context.wrapping_add(1);
        s.target = Some(MenuTarget::capture(&c));
        s.opacity = c.window_opacity;
        s.mini = mini;
        s.display = identity;
        s.style = c.frame_style;
        s.pixel_view = state.pixel_view.get();
    }
    // Translation does not change field semantics or retire drafts; commits still validate the latest screen rectangle, and size changes still advance generation.
    s.frame = Some(frame);
    let mirror = state
        .resolved_display
        .borrow()
        .as_ref()
        .and_then(|f| f.editor.as_deref())
        .unwrap_or(&c.editor)
        .mirror_state();
    let tab = s.tab;
    let mut sections = vec![
        tabs::row(),
        fields::with_pixel_view(
            frame,
            dpi,
            c.window_opacity,
            c.frame_style,
            mirror,
            state.pixel_view.get(),
        )
        .into_iter()
        .map(|f| (f, true))
        .collect(),
        text::fields(state, s.text_feedback.as_ref())
            .into_iter()
            .map(|f| (f, true))
            .collect(),
    ];
    let projection = connections::refresh(state, &mut s)?;
    sections.extend(projection.sections);
    let cache = s.captions.clone();
    let context = s.context;
    let can_flip = super::rotate_input::settings_can_orient(state, &c);
    let can_fit = !mini && fields::image_size(state, &c).is_some();
    drop(s);
    drop(c);
    let enabled = ready_with(
        state,
        Availability::capture(state).map(Availability::presentation),
    );
    let sections: Vec<Vec<(Field, bool)>> = sections
        .into_iter()
        .map(|fields| {
            fields
                .into_iter()
                .map(|(field, permitted)| {
                    let available = enabled
                        && permitted
                        && match field.id {
                            FLIP_X | FLIP_Y | ROTATE_CCW | ROTATE_CW => can_flip,
                            FIT => can_fit,
                            WIDTH | HEIGHT => !mini,
                            text::OCR | text::TRANSLATION => text::available(state, field.id),
                            _ => true,
                        };
                    (field, available)
                })
                .collect()
        })
        .collect();
    let captions = super::property_panel_captions::Captions::new(
        sections.iter().flatten().map(|(field, _)| field),
    );
    frame::sync_status(&panel, tab, projection.status, &sections)?;
    panel.update_sections(context, sections)?;
    let toolbar = state.tool_panel.get();
    let current = || {
        state.lifetime.owns(owner)
            && state.tool_panel.get() == toolbar
            && neuro_mini_ui::owner(toolbar) == Some(owner)
            && state.pin_settings.try_borrow().is_ok_and(|session| {
                session.open
                    && session.context == context
                    && session
                        .panel
                        .as_ref()
                        .is_some_and(|p| Rc::ptr_eq(p, &panel))
            })
    };
    let Some(root) = panel.window() else {
        return Ok(());
    };
    match cache.sync(captions, root, owner, || {
        current() && panel.window() == Some(root)
    }) {
        Ok(false) => return Ok(()),
        Err(error) => eprintln!("native-pin-settings-captions: {error}"),
        Ok(true) => {}
    }
    if !current() || panel.window() != Some(root) {
        return Ok(());
    }
    position::place(owner, state, &panel)?;
    if current() && panel.window() == Some(root) {
        if !panel.is_open() {
            super::file_drop::attach_panel(root, owner)?;
        }
        tabs::sync_active_page(tab, root, owner, state, enabled)?;
        if current() && !panel.is_open() {
            panel.show(true);
        }
    }
    Ok(())
}
pub(super) unsafe fn execute(owner: HWND, state: &State, id: u16) -> Result<()> {
    execute_with(owner, state, id, |owner, state, id| {
        text::copy(owner, state, id)
    })
}
pub(in crate::desktop) unsafe fn execute_with(
    owner: HWND,
    state: &State,
    id: u16,
    copy: impl FnOnce(HWND, &State, u16) -> Result<()>,
) -> Result<()> {
    if matches!(id, TAB_SETTINGS | TAB_LAYERS | TAB_NODE) {
        return tabs::execute_tab_switch(owner, state, id);
    }
    if id == OPACITY_LOCK {
        if ready(state)
            && state.lifetime.owns(owner)
            && IsWindowVisible(state.tool_panel.get()).as_bool()
        {
            state
                .opacity_floor_locked
                .set(!state.opacity_floor_locked.get());
            state.ruler_update_requested.set(true);
            let _ = PostMessageW(None, WM_NULL, WPARAM(0), LPARAM(0));
            super::tool_panel::refresh(owner);
        }
        return Ok(());
    }
    let panel = state.pin_settings.borrow().panel.clone();
    let Some(edit) = panel.and_then(|p| p.take_edit(id)) else {
        return Ok(());
    };
    if !ready(state)
        || !state.lifetime.owns(owner)
        || !IsWindowVisible(state.tool_panel.get()).as_bool()
    {
        return Ok(());
    }
    let current = super::pin_settings_history::frame(owner)?;
    {
        let c = state.canvas.borrow();
        let s = state.pin_settings.borrow();
        let display = state.resolved_display.borrow();
        let same_display = match (&s.display, display.as_ref()) {
            (None, None) => true,
            (Some(a), Some(b)) => std::sync::Arc::ptr_eq(a, &b.identity),
            _ => false,
        };
        if !s.open
            || edit.context != s.context
            || s.frame != Some(current)
            || s.opacity != c.window_opacity
            || s.mini != c.minified.is_some()
            || !same_display
            || s.style != c.frame_style
            || s.pixel_view != state.pixel_view.get()
            || !s.target.as_ref().is_some_and(|t| t.matches(&c))
            || !s
                .text_stamp
                .as_ref()
                .is_some_and(|stamp| stamp.matches(state))
        {
            return Ok(());
        }
    }
    if connections::execute(owner, state, id)? {
        super::tool_panel::refresh(owner);
        return Ok(());
    }
    commands::apply(owner, state, id, current, edit.value, copy)
}
#[path = "pin_settings_commands.rs"]
mod commands;
pub(super) use commands::translate;
