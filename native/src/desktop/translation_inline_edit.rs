//! Associate one native EDIT with one rendered block generation; only committed text reaches the companion table.
use super::{
    translation_editor_window::{self as ui, Notice, Window},
    translation_export_bake::Frozen,
    translation_layer, State,
};
use windows::core::Result;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{
    SetWindowPos, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER,
};

pub(super) struct Edit {
    window: Window,
    generation: Frozen,
    index: usize,
    pub(super) temporary_ocr: bool,
}

pub(super) unsafe fn begin(hwnd: HWND, state: &State, position: usize) -> Result<()> {
    begin_at(hwnd, state, position, None)
}
pub(super) unsafe fn begin_at(
    hwnd: HWND,
    state: &State,
    position: usize,
    click: Option<POINT>,
) -> Result<()> {
    if state.translation_input.edit.borrow().is_some()
        || !super::translation_gesture::can_interact(state)
        || !super::extension_overlay::current(state)
    {
        return Ok(());
    }
    let (generation, bounds, scale, index, lines, item, theme) = {
        let canvas = state.canvas.borrow();
        let Some(layer) = canvas
            .translation
            .as_ref()
            .filter(|l| l.current(&canvas, None) && !l.peek())
        else {
            return Ok(());
        };
        let Some(item) = layer.render.0.blocks.get(position) else {
            return Ok(());
        };
        let block = &layer.blocks.items[position];
        (
            layer.render.clone(),
            layer.rect(canvas.viewport, position),
            layer.render.0.map.scale.map(|s| s * canvas.viewport.scale),
            block.index,
            block.lines,
            item.clone(),
            layer.render.0.theme(position),
        )
    };
    let window = Window::new(hwnd, bounds, scale, lines, item, theme)?;
    if click.is_some() {
        window.enable_ocr_selection()?;
    }
    let view = window.view.clone();
    let control = window.hwnd();
    let (popup, _) = window.placement();
    {
        let mut canvas = state.canvas.borrow_mut();
        let Some(layer) = canvas
            .translation
            .as_mut()
            .filter(|l| l.render == generation)
        else {
            return Ok(());
        };
        layer.editing = Some(position);
    }
    *state.translation_input.edit.borrow_mut() = Some(Edit {
        window,
        generation,
        index,
        temporary_ocr: false,
    });
    if let Err(error) = ui::show(popup, control, click.is_none()).and_then(|_| {
        if let Some(point) = click {
            view.place_caret(point)?;
        }
        Ok(())
    }) {
        let _ = finish(hwnd, state, false);
        return Err(error);
    }
    // The redirected view overlays the committed scene; draft layout never enters export.
    super::extension_visuals::invalidate(hwnd);
    Ok(())
}

pub(super) unsafe fn follow(hwnd: HWND, state: &State) -> Result<()> {
    let placement = state
        .translation_input
        .edit
        .borrow()
        .as_ref()
        .map(|e| e.window.placement());
    if let Some((popup, mut origin)) = placement {
        ClientToScreen(hwnd, &mut origin).ok()?;
        SetWindowPos(
            popup,
            None,
            origin.x,
            origin.y,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        )?;
    }
    Ok(())
}

#[cfg(test)]
pub(super) fn handles(state: &State) -> Option<(HWND, HWND)> {
    let edit = state.translation_input.edit.borrow();
    let window = &edit.as_ref()?.window;
    Some((window.placement().0, window.hwnd()))
}

#[cfg(test)]
pub(super) fn layout_for_test(state: &State) -> (crate::surface_text::Layout, [f32; 2]) {
    state
        .translation_input
        .edit
        .borrow()
        .as_ref()
        .unwrap()
        .window
        .view
        .layout_for_test()
}

fn same(state: &State, generation: &Frozen) -> bool {
    if state.pin_locked.get() || state.group_locked.get() {
        return false;
    }
    let canvas = state.canvas.borrow();
    canvas
        .translation
        .as_ref()
        .is_some_and(|l| l.current(&canvas, None) && &l.render == generation && !canvas.crop_mode)
}

pub(super) unsafe fn finish(hwnd: HWND, state: &State, commit: bool) -> Result<()> {
    // Take the edit before moving focus: WM_KILLFOCUS may synchronously re-enter the host.
    let Some(edit) = state.translation_input.edit.borrow_mut().take() else {
        return Ok(());
    };
    let focused = GetFocus() == edit.window.hwnd();
    if focused && state.lifetime.owns(hwnd) {
        let _ = SetFocus(Some(hwnd));
    }
    let result = if commit && same(state, &edit.generation) && !state.session_end.paused() {
        edit.window.value().and_then(|content| {
            translation_layer::change_inline(
                hwnd,
                state,
                Some((edit.index, edit.window.repair.ready())),
                |table, blocks| {
                    let machine = blocks
                        .items
                        .iter()
                        .find(|b| b.index == edit.index)
                        .map(|b| b.machine.as_str());
                    let value = (machine != Some(content.as_str())).then_some(content);
                    table.change(&blocks.key, edit.index, value)
                },
            )
        })
    } else {
        Ok(())
    };
    if result.is_err() && focused && same(state, &edit.generation) {
        // A bad Enter commit keeps the user's draft; the queued blur from SetFocus is stale.
        let control = edit.window.hwnd();
        *state.translation_input.edit.borrow_mut() = Some(edit);
        let _ = SetFocus(Some(control));
        return result;
    }
    let mut clipped = false;
    {
        let mut c = state.canvas.borrow_mut();
        if let Some(layer) = c.translation.as_mut() {
            // A changed commit replaces the render. Cancel/no-op must instead
            // give input back to the attachment without retaining a draft layer.
            if edit.temporary_ocr && layer.render == edit.generation {
                c.translation = None;
            } else {
                layer.editing = None;
                clipped = commit
                    && result.is_ok()
                    && layer.render != edit.generation
                    && layer
                        .blocks
                        .items
                        .iter()
                        .zip(&layer.render.0.blocks)
                        .any(|(b, r)| b.index == edit.index && r.glyphs.ocr_overflow());
            }
        }
    }
    drop(edit);
    if clipped && state.lifetime.owns(hwnd) {
        use super::silent_capture_toast::{show, Action, Tone};
        let _ = show(
            hwnd,
            None,
            Tone::Warning,
            crate::ui_text::text("toast-ocr-edit-clipped"),
            "",
            Action::None,
            Some(2300),
        );
    }
    result.and(translation_layer::redraw(hwnd, state))
}

pub(super) unsafe fn message(
    hwnd: HWND,
    state: &State,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> Option<LRESULT> {
    let (notice, control) = {
        let edit = state.translation_input.edit.borrow();
        let edit = edit.as_ref()?;
        (edit.window.notify(msg, wp, lp)?, edit.window.hwnd())
    };
    let Notice { commit, blur } = notice;
    if !(blur && GetFocus() == control) {
        if let Err(error) = finish(hwnd, state, commit) {
            eprintln!("native-translation-edit: {error}");
        }
    }
    Some(LRESULT(0))
}
