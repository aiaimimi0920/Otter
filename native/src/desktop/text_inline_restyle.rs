//! Live style/font/alignment synchronization for an active inline text session so secondary-bar edits apply immediately while typing.
use super::{paint, resize, window, Session, State};
use crate::{desktop, editor::Tool};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::{
    DeleteObject, RedrawWindow, HGDIOBJ, RDW_ALLCHILDREN, RDW_FRAME, RDW_INVALIDATE, RDW_UPDATENOW,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetParent, GetWindowDisplayAffinity, GetWindowLongPtrW, IsWindowVisible,
    SendMessageW, SetWindowDisplayAffinity, SetWindowLongPtrW, ShowWindow, GWLP_USERDATA,
    GWL_EXSTYLE, SW_SHOWNOACTIVATE, WINDOW_DISPLAY_AFFINITY, WM_SETFONT, WS_EX_LAYERED,
};

pub(in crate::desktop) unsafe fn sync_active(hwnd: HWND, state: &State) {
    super::super::callout::sync_active(hwnd, state);
    let Some(session) = state.inline_text.borrow().clone() else {
        return;
    };
    if !session.ui.alive() {
        return;
    }
    let scale = {
        let c = state.canvas.borrow();
        let mut p = session.pending.borrow_mut();
        // The eraser's controls are not text controls. Never copy their paint
        // or the saved annotation font over an inferred, draft-only style.
        if p.tool == Tool::MagicEraser && p.index.is_none() {
            return;
        }
        if let Some(i) = p.index {
            if let Some(stroke) = c.editor.elements().get(i).filter(|s| s.tool == Tool::Text) {
                p.style = stroke.style();
                p.stamp = c.editor.document_stamp();
                if let Some(t) = &stroke.text {
                    p.font = t.font().clone();
                    p.align_h = t.align_h();
                    p.align_v = t.align_v();
                    p.leader_color = t.leader_color();
                    p.geometry = t.geometry();
                    p.text = Some(t.clone());
                }
            }
        } else {
            let mut st = c.editor.style();
            if p.geometry.is_some()
                && st.corner_radius() == 0.0
                && (c.tool_profiles.callout || st.fill().is_some())
            {
                if let Some(rounded) = st.with_corner_radius(6.0) {
                    st = rounded;
                }
            }
            p.style = st;
            p.font = c.tool_profiles.text_font.clone();
            p.align_h = c.tool_profiles.text_align_h;
            p.align_v = c.tool_profiles.text_align_v;
            if p.leader_color.is_some() || c.tool_profiles.callout {
                p.leader_color = Some((
                    c.tool_profiles.callout_style.leader_color,
                    c.tool_profiles.callout_style.leader_alpha,
                ));
            }
        }
        c.viewport.scale * GetDpiForWindow(hwnd).max(96) as f32 / 96.0
    };
    let (font, style, geometry) = {
        let p = session.pending.borrow();
        (p.font.clone(), p.style, p.geometry)
    };
    if let Err(err) = apply_window(hwnd, &session, &font, style, scale, geometry)
        .and_then(|()| resize(hwnd, state, &session))
    {
        eprintln!("native-inline-text-restyle: {err}");
        return;
    }
    let _ = RedrawWindow(
        Some(session.ui.popup_hwnd()),
        None,
        None,
        RDW_INVALIDATE | RDW_FRAME | RDW_ALLCHILDREN | RDW_UPDATENOW,
    );
    restore_edit_focus(state, session.ui.edit_hwnd());
}

unsafe fn apply_window(
    owner: HWND,
    session: &Session,
    font: &crate::text_annotation::TextFont,
    style: crate::stroke_style::StrokeStyle,
    scale: f32,
    geometry: Option<crate::text_annotation::TextBox>,
) -> windows::core::Result<()> {
    let ui = &session.ui;
    let popup = ui.popup_hwnd();
    let paint = paint::Style::new(style);
    let was_keyed = ui.keyed.get();
    if paint.keyed() != was_keyed {
        let ex = GetWindowLongPtrW(popup, GWL_EXSTYLE);
        let next_ex = if paint.keyed() {
            ex | WS_EX_LAYERED.0 as isize
        } else {
            ex & !(WS_EX_LAYERED.0 as isize)
        };
        SetWindowLongPtrW(popup, GWL_EXSTYLE, next_ex);
        ui.keyed.set(paint.keyed());
    }
    paint.install(popup)?;
    ui.radius_px.set(if geometry.is_some() && paint.has_fill() {
        (style.corner_radius() * scale).round() as i32
    } else {
        0
    });
    let mut affinity = 0;
    let _ = GetWindowDisplayAffinity(owner, &mut affinity);
    let new_backing = paint.backing(windows::core::w!("Otter.Native.Annotation.Inline"), owner)?;
    if let Some(b) = &new_backing {
        let _ = SetWindowDisplayAffinity(b.0, WINDOW_DISPLAY_AFFINITY(affinity));
        if IsWindowVisible(popup).as_bool() {
            let _ = ShowWindow(b.0, SW_SHOWNOACTIVATE);
        }
    }
    let old_backing = ui.backing.replace(new_backing);
    drop(old_backing);
    let new_font = window::make_font(font, scale, paint.keyed())?;
    SendMessageW(
        ui.edit_hwnd(),
        WM_SETFONT,
        Some(WPARAM(new_font.0 as usize)),
        Some(LPARAM(1)),
    );
    let old_font = ui.font.replace(new_font);
    if !old_font.is_invalid() {
        let _ = DeleteObject(HGDIOBJ(old_font.0));
    }
    if let Some(view) = ui.boxed_view() {
        view.set_keyed(paint.keyed());
    }
    Ok(())
}

unsafe fn restore_edit_focus(state: &State, edit: HWND) {
    if !IsWindowVisible(edit).as_bool() || state.file_dialog.get() {
        return;
    }
    let focus = GetFocus();
    let panel = state.tool_panel.get();
    if !focus.is_invalid() && !panel.is_invalid() && neuro_mini_ui::property_contains(panel, focus)
    {
        let mut cls = [0u16; 16];
        let n = GetClassNameW(focus, &mut cls) as usize;
        if String::from_utf16_lossy(&cls[..n]).eq_ignore_ascii_case("edit") {
            return;
        }
    }
    if desktop::host_lifetime::owns(HWND(GetWindowLongPtrW(
        GetParent(edit).unwrap_or_default(),
        GWLP_USERDATA,
    ) as *mut _))
    {
        let _ = SetFocus(Some(edit));
    }
}
