//! Prepare-phase control state transitions (`fps`, `direct_mp4`, `audio` loopback) for Region Recording `Hud`,
//! gating `EnableWindow` on actual state changes to prevent synchronous Win32 button flicker before `present_atomic`.
use super::*;
use crate::desktop::modal_shell;
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, IsWindowEnabled};

pub(super) unsafe fn enable_if_changed(ctl: HWND, enable: bool) {
    if IsWindowEnabled(ctl).as_bool() != enable {
        let _ = EnableWindow(ctl, enable);
    }
}

pub(super) unsafe fn set_direct(h: HWND, s: &Hud, requested: bool) -> Result<()> {
    let valid_size = otter_runtime::capture_target::dimensions(s.active_rect())
        .ok()
        .is_some_and(|(w, h)| Session::supports_direct_size([w, h]));
    let available = valid_size
        && s.fps.get() == 60
        && *s
            .flags
            .audio
            .lock()
            .map_err(|_| fail("audio control unavailable"))?
            != otter_runtime::record_session::audio::Source::Microphone;
    let direct = requested && available;
    s.flags.direct_mp4.store(direct, Ordering::Release);
    enable_if_changed(GetDlgItem(Some(h), 19)?, available);
    if let Ok(md) = GetDlgItem(Some(h), layout::ID_MODE_DIRECT) {
        enable_if_changed(md, valid_size);
    }
    SendDlgItemMessageW(h, 19, BM_SETCHECK, WPARAM(direct as usize), LPARAM(0));
    Ok(())
}

pub(super) unsafe fn set_fps(h: HWND, s: &Hud, next: u32, prefer_direct_on_60: bool) -> Result<()> {
    s.fps.set(next);
    SetDlgItemTextW(h, 11, &HSTRING::from(format!("{next} fps")))?;
    let want_direct = if next == 60 {
        prefer_direct_on_60 || s.flags.direct_mp4.load(Ordering::Acquire)
    } else {
        false
    };
    set_direct(h, s, want_direct)?;
    layout::status(h, s)?;
    modal_shell::present_atomic(h);
    Ok(())
}

pub(super) unsafe fn set_audio_source(
    h: HWND,
    s: &Hud,
    source: otter_runtime::record_session::audio::Source,
) -> Result<()> {
    use otter_runtime::record_session::audio::Source;
    let key = {
        let mut value = s
            .flags
            .audio
            .lock()
            .map_err(|_| fail("audio control unavailable"))?;
        *value = source;
        match source {
            Source::Loopback => "record-audio-system",
            _ => "record-audio-off",
        }
    };
    SetDlgItemTextW(h, 14, &HSTRING::from(ui_text::text(key)))?;
    layout::status(h, s)?;
    modal_shell::present_atomic(h);
    Ok(())
}
