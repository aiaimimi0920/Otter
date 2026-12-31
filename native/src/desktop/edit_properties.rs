//! Secondary edit-strip target evidence, field commits, and toolbar wiring; the theme library exclusively owns controls/shells.
use super::{
    canvas::Canvas, popup_menu::target::MenuTarget, tool_panel_availability::Availability,
    translation_hud, State,
};
use crate::desktop::foundation::*;
use windows::core::Result;
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::UI::WindowsAndMessaging::{
    IsWindowVisible, PostMessageW, MB_ICONWARNING, MB_OK, MSG, WM_NULL, WM_SYSKEYDOWN,
};
#[path = "edit_property_align.rs"]
pub(in crate::desktop) mod align;
#[path = "edit_property_apply.rs"]
pub(in crate::desktop) mod apply;
#[path = "edit_property_badge.rs"]
pub(in crate::desktop) mod badge;
#[path = "edit_property_chrome.rs"]
pub(in crate::desktop) mod chrome;
#[path = "edit_property_color.rs"]
mod color_picker;
#[path = "crop_properties.rs"]
pub(in crate::desktop) mod crop;
#[path = "edit_property_dash.rs"]
pub(in crate::desktop) mod dash;
#[path = "edit_property_fields.rs"]
pub(in crate::desktop) mod fields;
#[path = "edit_property_font.rs"]
pub(in crate::desktop) mod font_picker;
#[path = "edit_property_inpaint.rs"]
pub(in crate::desktop) mod inpaint;
#[path = "edit_property_menus.rs"]
mod menus;
#[path = "edit_property_multi.rs"]
pub(in crate::desktop) mod multi;
#[path = "edit_property_preset_capture.rs"]
mod preset_capture;
#[path = "edit_property_preset_selection.rs"]
pub(super) mod preset_selection;
#[path = "edit_property_preset_values.rs"]
mod preset_values;
#[path = "edit_property_presets.rs"]
pub(super) mod presets;
#[path = "pixel_ruler_properties.rs"]
pub(super) mod rulers;
#[path = "edit_property_split.rs"]
pub(in crate::desktop) mod split;
// The shared ruler fixture is also consumed by the unconditionally built
// edit-strip tests. Only its domain-specific test cases need feature gating.
#[cfg(test)]
#[path = "redaction_output_tests.rs"]
pub(super) mod redaction_output_tests;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
#[path = "edit_property_tests.rs"]
mod tests;
#[cfg(test)]
pub(in crate::desktop) unsafe fn finish_for_test(
    owner: HWND,
    state: &State,
    id: u16,
) -> Result<()> {
    finish(owner, state, id)
}
pub(in crate::desktop) const STROKE: u16 = 1;
pub(in crate::desktop) const FILL: u16 = 2;
pub(in crate::desktop) const WIDTH: u16 = 3;
pub(in crate::desktop) const RADIUS: u16 = 4;
pub(in crate::desktop) const DASH: u16 = 5;
pub(in crate::desktop) const CONSTRAIN: u16 = 6;
pub(in crate::desktop) const RATIO: u16 = 7;
pub(in crate::desktop) const STEP: u16 = 8;
pub(in crate::desktop) const SIDES: u16 = 9;
pub(in crate::desktop) const ARROW: u16 = 10;
pub(in crate::desktop) const ANGLE: u16 = 11;
pub(in crate::desktop) const OPACITY: u16 = 12;
pub(in crate::desktop) const SMOOTH: u16 = 13;
pub(in crate::desktop) const GLOW: u16 = 14;
pub(in crate::desktop) const SIZE: u16 = 15;
pub(in crate::desktop) const SERIAL_RADIUS: u16 = 16;
pub(in crate::desktop) const FONT: u16 = 17;
pub(in crate::desktop) const CELL: u16 = 18;
pub(in crate::desktop) const STRENGTH: u16 = 19;
pub(in crate::desktop) const ONLY_MARKS: u16 = 20;
pub(in crate::desktop) const EFFECT_RECT: u16 = 21;
pub(in crate::desktop) const SPOT_DENSITY: u16 = 25;
pub(in crate::desktop) const LENS_ZOOM: u16 = 26;
pub(in crate::desktop) const SHAPE: u16 = 27;
pub(in crate::desktop) const SOLID_MASK: u16 = 28;
pub(in crate::desktop) const SOLID_COLOR: u16 = 29;
pub(in crate::desktop) const REVIEW_MARK: u16 = 30;
#[allow(dead_code)]
pub(in crate::desktop) const CALLOUT: u16 = 31;
pub(in crate::desktop) const RULER_LINE: u16 = 33;
pub(in crate::desktop) const RULER_VISIBILITY: u16 = 34;
pub(in crate::desktop) const RULER_SINGLE: u16 = 35;
pub(in crate::desktop) const RULER_ANGLE: u16 = 36;
pub(in crate::desktop) const LEADER_COLOR: u16 = 37;
pub(in crate::desktop) const CALLOUT_CURVE: u16 = 38;
pub(in crate::desktop) const TEXT_ALIGN_H: u16 = 39;
pub(in crate::desktop) const TEXT_ALIGN_V: u16 = 40;
pub(in crate::desktop) const CROP_SEAM_HINT: u16 = 44;
pub(in crate::desktop) const CROP_FILL_MODE: u16 = 45;
pub(in crate::desktop) const SPOT_BLUR: u16 = 46;
pub(in crate::desktop) const TEXT_SAMPLE: u16 = 53;
pub(in crate::desktop) const MOSAIC_MODE: u16 = 54;
#[derive(Default)]
pub(super) struct Session {
    target: Option<MenuTarget>,
    translation: Option<translation_hud::Target>,
    context: u64,
}
pub(super) unsafe fn refresh(state: &State) {
    let panel = state.tool_panel.get();
    if !neuro_mini_ui::ready(panel) || super::tool_panel::popup::active(state) {
        return;
    }
    let Ok(c) = state.canvas.try_borrow() else {
        return;
    };
    let Ok(mut session) = state.edit_properties.try_borrow_mut() else {
        return;
    };
    let translation = translation_hud::Target::capture(&c);
    if !session.target.as_ref().is_some_and(|t| t.matches(&c)) || session.translation != translation
    {
        session.context = session.context.wrapping_add(1);
        session.target = Some(MenuTarget::capture(&c));
        session.translation = translation;
    }
    let mut fields = fields::fields_for(&c, panel);
    let previews = presets::append(state, &c, &mut fields);
    let context = session.context;
    let enabled = ready_with(
        state,
        &c,
        Availability::capture(state).map(Availability::presentation),
    );
    drop(session);
    drop(c);
    let active = !fields.is_empty();
    let captions = super::property_panel_captions::Captions::new(fields.iter());
    let result = (|| -> Result<()> {
        neuro_mini_ui::set_properties(panel, context, fields, enabled)?;
        presets::sync(panel, previews);
        split::sync_buttons(
            panel,
            &[
                REVIEW_MARK,
                RULER_VISIBILITY,
                TEXT_ALIGN_H,
                TEXT_ALIGN_V,
                CROP_FILL_MODE,
            ],
        );
        let (Some(owner), Some(root)) = (
            neuro_mini_ui::owner(panel),
            neuro_mini_ui::property_window(panel),
        ) else {
            return Ok(());
        };
        chrome::sync(panel, root, active)?;
        captions.sync(root, owner, || {
            state.lifetime.owns(owner)
                && state.tool_panel.get() == panel
                && neuro_mini_ui::owner(panel) == Some(owner)
                && neuro_mini_ui::property_window(panel) == Some(root)
                && state
                    .edit_properties
                    .try_borrow()
                    .is_ok_and(|s| s.context == context)
        })?;
        Ok(())
    })();
    if let Err(e) = result {
        eprintln!("native-edit-properties-refresh: {e}");
    }
}
fn ready(state: &State, c: &Canvas) -> bool {
    ready_with(state, c, Availability::capture(state))
}
fn ready_with(state: &State, c: &Canvas, available: Option<Availability>) -> bool {
    !state.session_end.paused()
        && !state.pin_locked.get()
        && !state.group_locked.get()
        && !state.group_hidden.get()
        && !c.blocks_wheel()
        && super::capture_input::exclusive_available(state)
        && available.is_some_and(|a| a.allows(super::context_menu::COLOR))
}
pub(super) unsafe fn execute(owner: HWND, state: &State, id: u16) -> Result<()> {
    let panel = state.tool_panel.get();
    let Some(edit) = neuro_mini_ui::take_property_edit(panel, id) else {
        return Ok(());
    };
    if !state.lifetime.owns(owner) || !IsWindowVisible(panel).as_bool() {
        return Ok(());
    }
    let target = {
        let c = state.canvas.borrow();
        let session = state.edit_properties.borrow();
        if edit.context != session.context
            || !session.target.as_ref().is_some_and(|t| t.matches(&c))
            || translation_hud::handles(id)
                && session.translation != translation_hud::Target::capture(&c)
            || !ready(state, &c)
        {
            return Ok(());
        }
        if if presets::index(id).is_some() {
            preset_capture::target(&c).is_none()
        } else {
            !fields::fields_for(&c, panel).iter().any(|f| f.id == id)
        } {
            return Ok(());
        }
        MenuTarget::capture(&c)
    };
    if id == TEXT_SAMPLE {
        if !super::pin_palette_source::Source::display_available(state) {
            return Ok(());
        }
        if state.inline_text.borrow().is_some() {
            super::text_input::inline::finish(owner, state, true)?;
        }
        if state.lifetime.owns(owner) && super::display_snapshot::ready(state) {
            let mut c = state.canvas.borrow_mut();
            if c.tool == crate::editor::Tool::Text && !c.tool_profiles.callout && !c.crop_mode {
                c.text_sample_armed = !c.text_sample_armed;
            }
        }
        refresh(state);
        return Ok(());
    }
    if translation_hud::handles(id) {
        return translation_hud::execute(owner, state, id);
    }
    if inpaint::handles(id) {
        let mut canvas = state.canvas.borrow_mut();
        inpaint::apply(&mut canvas, id, edit.value.as_deref());
        drop(canvas);
        return finish(owner, state, id);
    }
    let menu_req = split::take_menu_request(panel, id);
    if let Some(i) = presets::index(id) {
        presets::apply(owner, state, i)?;
    } else if id == CROP_FILL_MODE && menu_req {
        let _expanded = split::ExpandedGuard::enter(panel, CROP_FILL_MODE);
        refresh(state);
        super::tool_panel::popup::preserve(state, || {
            crop::execute(owner, state, id, &target, true)
        })?;
    } else if matches!(id, CROP_SEAM_HINT | CROP_FILL_MODE) {
        crop::execute(owner, state, id, &target, false)?;
    } else if id == RULER_VISIBILITY && menu_req {
        let _expanded = split::ExpandedGuard::enter(panel, RULER_VISIBILITY);
        refresh(state);
        super::tool_panel::popup::preserve(state, || {
            rulers::execute(owner, state, id, &target, true)
        })?;
    } else if matches!(
        id,
        RULER_LINE | RULER_ANGLE | RULER_VISIBILITY | RULER_SINGLE
    ) {
        rulers::execute(owner, state, id, &target, false)?;
    } else if id == REVIEW_MARK && menu_req {
        let _expanded = split::ExpandedGuard::enter(panel, REVIEW_MARK);
        refresh(state);
        super::tool_panel::popup::preserve(state, || badge::execute_menu(owner, state, &target))?;
    } else if matches!(id, TEXT_ALIGN_H | TEXT_ALIGN_V) && menu_req {
        let _expanded = split::ExpandedGuard::enter(panel, id);
        refresh(state);
        super::tool_panel::popup::preserve(state, || {
            align::execute_menu(owner, state, id, &target)
        })?;
    } else if matches!(
        id,
        STROKE | FILL | SOLID_COLOR | LEADER_COLOR | DASH | FONT | SHAPE
    ) {
        super::tool_panel::popup::preserve(state, || menus::execute(owner, state, id, &target))?;
    } else if id == STRENGTH && state.canvas.borrow().tool == crate::editor::Tool::Select {
        return apply::selected_blur(owner, state, edit.value.as_deref());
    } else if id == SPOT_BLUR {
        if super::spotlight_blur_input::apply(owner, state, edit.value.as_deref())? {
            return Ok(());
        }
    } else if multi::handles(id) {
        multi::execute(&mut state.canvas.borrow_mut(), id);
    } else {
        let mut canvas = state.canvas.borrow_mut();
        apply::value(&mut canvas, id, edit.value.as_deref())?;
        if id == RATIO {
            if let Some(active) = edit.active {
                canvas.tool_profiles.shapes.lock_aspect = active;
            }
        }
    }
    finish(owner, state, id)
}

pub(super) unsafe fn finish(owner: HWND, state: &State, id: u16) -> Result<()> {
    if state.lifetime.owns(owner) {
        if !translation_hud::handles(id)
            && !multi::handles(id)
            && (!inpaint::handles(id) || id == inpaint::MAGIC_REFILL)
            && !matches!(
                id,
                CROP_SEAM_HINT
                    | CROP_FILL_MODE
                    | RULER_LINE
                    | RULER_ANGLE
                    | RULER_VISIBILITY
                    | RULER_SINGLE
            )
        {
            state
                .appearance
                .remember_from_canvas(&mut state.canvas.borrow_mut());
        }
        if id == STRENGTH {
            super::blur_input::start(owner, state);
        }
        if id == GLOW
            && state
                .canvas
                .borrow()
                .tool_profiles
                .brush_highlighter_enabled()
        {
            super::local_ocr_job::warm_cache(owner, state);
        }
        super::text_input::inline::sync_active(owner, state);
        super::hit_region::update(owner, state)?;
        let _ = InvalidateRect(Some(owner), None, false);
        super::tool_panel::refresh(owner);
    }
    Ok(())
}
