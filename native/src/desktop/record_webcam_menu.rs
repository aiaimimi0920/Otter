//! Explicit opt-in webcam session control and native PiP settings popup menu.
//! Calls `list_video_devices` / `WebcamSession::start` ONLY on explicit user action.
use super::*;
use crate::desktop::modal_shell;
use otter_core::record_webcam_pip::{PipShape, PipSize};
use otter_media::record_webcam_capture::{
    list_video_devices, preferred_video_device, WebcamDeviceInfo, WebcamSession,
};

const CMD_CIRCLE: usize = 1;
const CMD_SQUIRCLE: usize = 2;
const CMD_SIZE_S: usize = 3;
const CMD_SIZE_M: usize = 4;
const CMD_SIZE_L: usize = 5;
const CMD_MIRROR: usize = 6;
const CMD_OFF: usize = 7;
const CMD_DEV_BASE: usize = 100;

fn menu_item(
    command: usize,
    label: String,
    enabled: bool,
    checked: bool,
    radio: bool,
) -> crate::native_menu::Item {
    crate::native_menu::Item {
        command,
        label,
        enabled,
        checked,
        radio,
        default: false,
        separator: false,
        children: None,
        delete: None,
        preview: None,
        thumbnail: None,
        accent: None,
    }
}

fn menu_sep() -> crate::native_menu::Item {
    crate::native_menu::Item {
        separator: true,
        ..menu_item(0, String::new(), false, false, false)
    }
}

pub(in crate::desktop::record_entry::hud) unsafe fn stop_webcam(h: HWND, s: &Hud) {
    let sess = s.ui.webcam_session.borrow_mut().take();
    drop(sess);
    let prev = s.ui.webcam_preview.borrow_mut().take();
    drop(prev);
    s.flags.webcam_frame.set_active(false);
    s.flags.webcam_frame.clear();
    sync_excluded_hwnds(h, s);
    modal_shell::present_atomic(h);
}

unsafe fn start_webcam(h: HWND, s: &Hud, device: WebcamDeviceInfo) -> Result<()> {
    hints::protected(h)?;
    stop_webcam(h, s);
    if !can_configure(h, s) {
        return Ok(());
    }
    let Ok(preview) = webcam_preview::WebcamPreview::spawn(h, s.active_rect(), s.flags.clone())
    else {
        return Ok(());
    };
    let remembered = device.clone();
    if let Ok(session) = WebcamSession::start(device, s.flags.webcam_frame.clone()) {
        s.ui.webcam_device.replace(Some(remembered));
        s.ui.webcam_session.replace(Some(session));
        s.ui.webcam_preview.replace(Some(std::rc::Rc::new(preview)));
        sync_excluded_hwnds(h, s);
        modal_shell::present_atomic(h);
    }
    Ok(())
}

fn can_configure(h: HWND, s: &Hud) -> bool {
    (unsafe { IsWindow(Some(h)).as_bool() })
        && s.ui.interactive.get()
        && !s.closing.get()
        && !s.flags.finish.load(Ordering::Acquire)
}

pub(in crate::desktop::record_entry::hud) unsafe fn toggle_webcam(h: HWND, s: &Hud) -> Result<()> {
    if !can_configure(h, s) {
        return Ok(());
    }
    hints::protected(h)?;
    if s.flags.webcam_frame.is_active() || s.ui.webcam_session.borrow().is_some() {
        stop_webcam(h, s);
        Ok(())
    } else {
        let device = preferred_video_device(
            list_video_devices().unwrap_or_default(),
            s.ui.webcam_device.borrow().as_ref(),
        );
        if let Some(device) = device {
            start_webcam(h, s, device)
        } else {
            show_at_btn(h, s)
        }
    }
}

unsafe fn show_at_btn(h: HWND, s: &Hud) -> Result<()> {
    let mut rc = RECT::default();
    if let Ok(ctl) = GetDlgItem(Some(h), layout::ID_WEBCAM_PIP) {
        let _ = GetWindowRect(ctl, &mut rc);
    } else {
        let _ = GetWindowRect(h, &mut rc);
    }
    show_webcam_menu(
        h,
        s,
        POINT {
            x: rc.left,
            y: rc.bottom + 2,
        },
    )
}

pub(in crate::desktop::record_entry::hud) unsafe fn show_at_cursor(h: HWND, s: &Hud) -> Result<()> {
    let mut pt = POINT::default();
    if GetCursorPos(&mut pt).is_err() {
        return show_at_btn(h, s);
    }
    show_webcam_menu(h, s, pt)
}

pub(in crate::desktop::record_entry::hud) unsafe fn handle_context_menu(
    h: HWND,
    s: &Hud,
    lp: LPARAM,
) -> Result<bool> {
    let Ok(cam_btn) = GetDlgItem(Some(h), layout::ID_WEBCAM_PIP) else {
        return Ok(false);
    };
    let (x, y) = (lp.0 as i16 as i32, (lp.0 >> 16) as i16 as i32);
    let mut rc = RECT::default();
    if GetWindowRect(cam_btn, &mut rc).is_err() {
        return Ok(false);
    }
    let hit = if x == -1 && y == -1 {
        windows::Win32::UI::Input::KeyboardAndMouse::GetFocus() == cam_btn
    } else {
        PtInRect(&rc, POINT { x, y }).as_bool()
    };
    if !hit {
        return Ok(false);
    }
    let pt = if x == -1 && y == -1 {
        POINT {
            x: rc.left,
            y: rc.bottom + 2,
        }
    } else {
        POINT { x, y }
    };
    show_webcam_menu(h, s, pt)?;
    Ok(true)
}

unsafe fn show_webcam_menu(h: HWND, s: &Hud, pt: POINT) -> Result<()> {
    if !can_configure(h, s) {
        return Ok(());
    }
    hints::protected(h)?;
    let style = s.flags.pip_style.lock().map(|st| *st).unwrap_or_default();
    let devices = list_video_devices().unwrap_or_default();
    let active = s.flags.webcam_frame.is_active() || s.ui.webcam_session.borrow().is_some();

    let radio = |id, label: &str, checked| menu_item(id, label.to_owned(), true, checked, true);
    let circle = ui_text::text("record-webcam-circle");
    let squircle = ui_text::text("record-webcam-squircle");
    let small = ui_text::text("record-webcam-size-s");
    let medium = ui_text::text("record-webcam-size-m");
    let large = ui_text::text("record-webcam-size-l");
    let mirror = ui_text::text("record-webcam-mirror").to_owned();
    let mut items = vec![
        radio(CMD_CIRCLE, circle, style.shape == PipShape::Circle),
        radio(CMD_SQUIRCLE, squircle, style.shape == PipShape::Squircle),
        menu_sep(),
        radio(CMD_SIZE_S, small, style.size == PipSize::Small),
        radio(CMD_SIZE_M, medium, style.size == PipSize::Medium),
        radio(CMD_SIZE_L, large, style.size == PipSize::Large),
        menu_sep(),
        menu_item(CMD_MIRROR, mirror, true, style.mirror, false),
        menu_sep(),
    ];
    if devices.is_empty() {
        items.push(menu_item(
            0,
            ui_text::text("record-webcam-none").to_owned(),
            false,
            false,
            false,
        ));
    } else {
        for dev in &devices {
            items.push(menu_item(
                CMD_DEV_BASE + dev.index,
                dev.friendly_name.clone(),
                true,
                active
                    && s.ui
                        .webcam_device
                        .borrow()
                        .as_ref()
                        .is_some_and(|selected| selected.same_device(dev)),
                true,
            ));
        }
    }
    if active {
        items.push(menu_sep());
        items.push(menu_item(
            CMD_OFF,
            ui_text::text("record-webcam-off").to_owned(),
            true,
            false,
            false,
        ));
    }
    let Ok(Some(chosen)) = crate::native_menu::cascade::track_live(h, items, pt, |_| Ok(())) else {
        return Ok(());
    };
    if !can_configure(h, s) {
        return Ok(());
    }
    match chosen {
        CMD_CIRCLE => set_style(s, |st| st.shape = PipShape::Circle),
        CMD_SQUIRCLE => set_style(s, |st| st.shape = PipShape::Squircle),
        CMD_SIZE_S => set_style(s, |st| st.size = PipSize::Small),
        CMD_SIZE_M => set_style(s, |st| st.size = PipSize::Medium),
        CMD_SIZE_L => set_style(s, |st| st.size = PipSize::Large),
        CMD_MIRROR => set_style(s, |st| st.mirror = !st.mirror),
        CMD_OFF => stop_webcam(h, s),
        idx if idx >= CMD_DEV_BASE => {
            if let Some(device) = devices.into_iter().find(|d| d.index == idx - CMD_DEV_BASE) {
                start_webcam(h, s, device)?;
            }
        }
        _ => {}
    }
    Ok(())
}

unsafe fn set_style(s: &Hud, f: impl FnOnce(&mut otter_core::record_webcam_pip::PipStyle)) {
    if let Ok(mut style) = s.flags.pip_style.lock() {
        f(&mut style);
    }
    let preview = s.ui.webcam_preview.borrow().clone();
    if let Some(prev) = preview {
        prev.sync_style();
    }
}
