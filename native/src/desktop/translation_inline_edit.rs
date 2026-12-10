//! Associate one native EDIT with one rendered block generation; only committed text reaches the companion table.
use super::{
    translation_editor_window::{Notice, Window, LIMIT},
    translation_export_bake::Frozen,
    translation_layer,
    translation_overrides::valid_text,
    State,
};
use windows::{
    core::{Error, Result},
    Win32::{
        Foundation::*,
        UI::{Controls::EM_SETSEL, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
};

pub(super) struct Edit {
    window: Window,
    generation: Frozen,
    index: usize,
}

pub(super) unsafe fn begin(hwnd: HWND, state: &State, position: usize) -> Result<()> {
    if state.translation_input.edit.borrow().is_some()
        || state.pin_locked.get()
        || state.group_locked.get()
        || !super::extension_overlay::current(state)
    {
        return Ok(());
    }
    let (generation, bounds, height, index, mode, text) = {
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
        let mode = (
            item.glyphs.centered(),
            block.lines == 1 && !item.text.contains('\n'),
        );
        let height = item.glyphs.em() * layer.render.0.map.scale[1] * canvas.viewport.scale;
        (
            layer.render.clone(),
            layer.rect(canvas.viewport, position),
            height,
            block.index,
            mode,
            item.text.clone(),
        )
    };
    let window = Window::new(
        hwnd,
        bounds,
        height,
        mode,
        &text,
        generation.0.theme(position),
    )?;
    let control = window.hwnd();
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
    });
    let _ = ShowWindow(control, SW_SHOW);
    let _ = SetFocus(Some(control));
    SendMessageW(control, EM_SETSEL, None, Some(LPARAM(-1)));
    translation_layer::redraw(hwnd, state)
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

unsafe fn value(hwnd: HWND) -> Result<String> {
    let mut units = vec![0; LIMIT + 2];
    let n = GetWindowTextW(hwnd, &mut units) as usize;
    if GetWindowTextLengthW(hwnd) as usize != n {
        return Err(Error::new(E_INVALIDARG, "Invalid translation edit length"));
    }
    let content = String::from_utf16(&units[..n])
        .map_err(|_| Error::from(E_INVALIDARG))?
        .replace("\r\n", "\n");
    if !valid_text(&content) {
        return Err(Error::new(E_INVALIDARG, "Invalid translation edit"));
    }
    Ok(content)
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
        value(edit.window.hwnd()).and_then(|content| {
            translation_layer::change(hwnd, state, |table, blocks| {
                let machine = blocks
                    .items
                    .iter()
                    .find(|b| b.index == edit.index)
                    .map(|b| b.machine.as_str());
                let value = (machine != Some(content.as_str())).then_some(content);
                table.change(&blocks.key, edit.index, value)
            })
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
    if let Some(layer) = state.canvas.borrow_mut().translation.as_mut() {
        layer.editing = None;
    }
    drop(edit);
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
    if let Notice::Color(result) = notice {
        return Some(result);
    }
    if let Notice::Finish { commit, blur } = notice {
        if !(blur && GetFocus() == control) {
            if let Err(error) = finish(hwnd, state, commit) {
                eprintln!("native-translation-edit: {error}");
            }
        }
    }
    Some(LRESULT(0))
}
