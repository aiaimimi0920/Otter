//! Dark-glass screen-recording export modal with interactive dual-handle trim bar,
//! loop preview playback, output scaling, validated filename, and direct save-and-copy.
#[path = "record_export_panel.rs"]
mod export_panel;
pub(super) use export_panel::range;
use export_panel::{
    commit_choice, draw_item, init_dialog, read_item_string, request_discard, update,
};

use super::{
    codec::{Choice, Format},
    *,
};
use crate::desktop::modal_shell::{self, controls::Style};
use otter_core::record_timecode::{parse_timecode_or_ms, ScalePreset};
use otter_core::record_timeline_edits::TimelinePlan;
use std::cell::{Cell, RefCell};
use windows::Win32::{
    System::SystemServices::SS_OWNERDRAW,
    UI::{
        Controls::DRAWITEMSTRUCT, Input::KeyboardAndMouse::EnableWindow, Shell::SetWindowSubclass,
    },
};

const USER: WINDOW_LONG_PTR_INDEX =
    WINDOW_LONG_PTR_INDEX((2 * std::mem::size_of::<isize>()) as i32);
const TIMELINE_ID: u16 = 36;
const TIMELINE_SUB: usize = 0x5245_4354;

#[path = "record_export_deliver.rs"]
pub(super) mod deliver;
#[path = "record_export_layout.rs"]
pub(super) mod layout;
#[path = "record_export_player.rs"]
pub(super) mod player;
#[path = "record_export_segments_ui.rs"]
pub(super) mod segments_ui;

use layout::{
    template, CARDS, FOOTER_Y, ID_AUDIO_NOTE, ID_FILENAME, ID_PLAY, ID_SAVE_AS, ID_SCALE_100,
    ID_SCALE_50, ID_SCALE_75,
};
use player::{preview_ms, preview_tag, timeline_proc, ScrubFocus, PLAY_TIMER_ID};

#[cfg(test)]
const FORMATS: [(u16, Format); 3] = [(20, Format::Webp), (21, Format::Gif), (22, Format::Mp4)];
const SCALES: [(u16, ScalePreset); 3] = [
    (ID_SCALE_100, ScalePreset::Original),
    (ID_SCALE_75, ScalePreset::Scale75),
    (ID_SCALE_50, ScalePreset::Scale50),
];

pub(super) struct State {
    pub(super) preview: preview::Preview,
    anchor: Option<RECT>,
    ready: Cell<bool>,
    drag_end: Cell<Option<segments_ui::TimelineDrag>>,
    pub(super) focus: Cell<ScrubFocus>,
    pub(super) playing: Cell<bool>,
    selected: Cell<Format>,
    scale: Cell<ScalePreset>,
    pub(super) plan: RefCell<TimelinePlan>,
    selected_seg: Cell<Option<usize>>,
    folder: RefCell<Option<std::path::PathBuf>>,
    stem: RefCell<String>,
    pub(super) choice: Cell<Option<Choice>>,
    error: Cell<Option<Error>>,
}

impl State {
    #[cfg(test)]
    pub(super) fn new(preview: preview::Preview) -> Self {
        Self::with_anchor(preview, None)
    }
    fn with_anchor(preview: preview::Preview, anchor: Option<RECT>) -> Self {
        let dur = preview.duration;
        Self {
            preview,
            anchor,
            ready: Cell::new(false),
            drag_end: Cell::new(None),
            focus: Cell::new(ScrubFocus::Start),
            playing: Cell::new(false),
            selected: Cell::new(Format::Mp4),
            scale: Cell::new(ScalePreset::Original),
            plan: RefCell::new(TimelinePlan::full(dur)),
            selected_seg: Cell::new(None),
            folder: RefCell::new(None),
            stem: RefCell::new(deliver::default_recording_stem()),
            choice: Cell::new(None),
            error: Cell::new(None),
        }
    }
}

unsafe fn confirm(h: HWND, s: &State, save_as: bool) {
    if let Err(e) = hints::protected(h) {
        s.choice.set(None);
        s.error.set(Some(e));
        let _ = EndDialog(h, 0);
        return;
    }
    player::stop_play(h, s);
    let Some(span) = range(h, s) else { return };
    let stem = read_item_string(h, i32::from(ID_FILENAME));
    if deliver::validated_stem(&stem).is_err() {
        return;
    }
    let mut plan = *s.plan.borrow();
    plan.set_trim(span[0], span[1]);
    if !plan.is_empty() && !plan.is_valid_export() {
        return;
    }
    if save_as {
        match crate::desktop::session_asset_dialog::choose_path(h, ui_text::text("record-folder")) {
            Ok(Some(folder)) if IsWindow(Some(h)).as_bool() => s.folder.replace(Some(folder)),
            Err(e) if IsWindow(Some(h)).as_bool() => {
                crate::desktop::modal_message::show(
                    Some(h),
                    e.to_string(),
                    ui_text::text("record-folder"),
                    MB_OK | MB_ICONERROR,
                );
                return;
            }
            _ => return,
        };
    }
    commit_choice(h, s, span, stem, plan);
}

pub(super) unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    if let Some(r) = modal_shell::handle_chrome(h, msg, wp, lp, &CARDS, Some(FOOTER_Y)) {
        return r;
    }
    if msg == WM_INITDIALOG {
        SetWindowLongPtrW(h, USER, lp.0);
    }
    let Some(s) = (GetWindowLongPtrW(h, USER) as *const State).as_ref() else {
        return 0;
    };
    match msg {
        WM_INITDIALOG => {
            if let Err(e) = init_dialog(h, s) {
                s.error.set(Some(e));
                let _ = EndDialog(h, 0);
            }
            1
        }
        WM_TIMER if wp.0 == PLAY_TIMER_ID && s.ready.get() => {
            player::on_play_tick(h, s);
            1
        }
        WM_COMMAND if s.ready.get() => {
            let (id, notify) = ((wp.0 & 0xffff) as u16, (wp.0 >> 16) as u32);
            let clicked = notify == BN_CLICKED
                && GetDlgItem(Some(h), i32::from(id)).is_ok_and(|b| b.0 as isize == lp.0);
            if let Some(&(_, fmt)) = segments_ui::UI_FORMATS
                .iter()
                .find(|f| f.0 == id && clicked)
            {
                s.selected.set(fmt);
            } else if let Some(&(_, sc)) = SCALES.iter().find(|p| p.0 == id && clicked) {
                s.scale.set(sc);
            } else if clicked && segments_ui::handle_segment_command(h, s, id) {
                player::stop_play(h, s);
            } else if id == ID_PLAY && clicked {
                player::toggle_play(h, s);
            } else if (id == 1 || id == ID_SAVE_AS)
                && notify == BN_CLICKED
                && (lp.0 == 0 || clicked)
            {
                confirm(h, s, id == ID_SAVE_AS);
                return 1;
            } else if matches!(id, 32 | 34) && notify == EN_CHANGE {
                player::stop_play(h, s);
                s.focus.set(if id == 34 {
                    ScrubFocus::End
                } else {
                    ScrubFocus::Start
                });
                update(h, s);
                return 1;
            } else if id == ID_FILENAME && notify == EN_CHANGE {
                update(h, s);
                return 1;
            } else if id == 2 && notify == BN_CLICKED && (lp.0 == 0 || clicked) {
                request_discard(h, s);
                return 1;
            } else {
                return 0;
            }
            update(h, s);
            modal_shell::present_atomic(h);
            1
        }
        WM_DRAWITEM if lp.0 != 0 && s.ready.get() => draw_item(h, s, lp),
        WM_CLOSE => {
            request_discard(h, s);
            1
        }
        WM_NCDESTROY => {
            player::stop_play(h, s);
            SetWindowLongPtrW(h, USER, 0);
            0
        }
        _ => 0,
    }
}

pub(super) unsafe fn choose_delivery(
    owner: HWND,
    preview: preview::Preview,
    anchor: Option<RECT>,
) -> Result<Option<deliver::Delivery>> {
    let s = State::with_anchor(preview, anchor);
    let code = DialogBoxIndirectParamW(
        None,
        template().as_ptr().cast(),
        Some(owner),
        Some(proc),
        LPARAM(&s as *const _ as isize),
    );
    if code == -1 {
        return Err(Error::from_win32());
    }
    if let Some(e) = s.error.take() {
        return Err(e);
    }
    Ok(s.choice
        .get()
        .filter(|_| code == 1)
        .map(|choice| deliver::Delivery {
            choice,
            stem: s.stem.borrow().clone(),
            folder: s.folder.borrow_mut().take(),
        }))
}

#[cfg(test)]
#[path = "record_export_tests.rs"]
mod tests;
