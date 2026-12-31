//! Modeless recording studio with interactive dual-handle trim bar,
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
use otter_core::record_timecode::{format_timecode, ScalePreset};
use otter_core::record_timeline_edits::TimelinePlan;
use otter_core::record_webcam_pip::PipEdit;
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

#[path = "record_export_beautify_ui.rs"]
pub(super) mod beautify_ui;
#[path = "record_export_deliver.rs"]
pub(super) mod deliver;
#[path = "record_export_layout.rs"]
pub(super) mod layout;
#[path = "record_export_player.rs"]
pub(super) mod player;
#[path = "record_export_preview_input.rs"]
mod preview_input;
#[path = "record_export_seek.rs"]
mod seek;
#[path = "record_export_segments_ui.rs"]
pub(super) mod segments_ui;
#[path = "record_export_studio.rs"]
pub(in crate::desktop) mod studio;
#[path = "record_export_timing.rs"]
mod timing;
#[path = "record_export_zoom_ui.rs"]
pub(super) mod zoom_ui;

#[cfg(test)]
use layout::template;
use layout::{
    CARDS, ID_AUDIO_NOTE, ID_FILENAME, ID_PLAY, ID_SAVE_AS, ID_SCALE_100, ID_SCALE_50, ID_SCALE_75,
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
    modal: std::rc::Rc<Cell<bool>>,
    paint: std::cell::OnceCell<crate::desktop::buffered_paint::Session>,
    drag_end: Cell<Option<segments_ui::TimelineDrag>>,
    pub(in crate::desktop::record_entry::export_dialog) zoom_drag: Cell<Option<zoom_ui::ZoomDrag>>,
    pub(super) focus: Cell<ScrubFocus>,
    pub(super) playing: Cell<bool>,
    seeking: Cell<Option<HWND>>,
    trim_fields: timing::TrimFields,
    selected: Cell<Format>,
    scale: Cell<ScalePreset>,
    pub(super) plan: RefCell<TimelinePlan>,
    pub(super) zoom: RefCell<otter_core::record_auto_zoom::ZoomPlan>,
    suggestions: [otter_core::record_auto_zoom::ZoomPlan; 2],
    pip_shrink: Cell<bool>,
    pip_edit: Cell<PipEdit>,
    preview_drag: Cell<Option<preview_input::Drag>>,
    pub(super) selected_zoom: Cell<Option<usize>>,
    pub(super) default_zoom_scale: Cell<otter_core::wave3_prefs::ZoomScalePreset>,
    pub(super) beautify: Cell<otter_core::record_video_beautify::VideoBeautifyConfig>,
    sliders: RefCell<Vec<crate::desktop::modal_slider::RangeSlider>>,
    pub(in crate::desktop::record_entry::export_dialog) bake_cache:
        RefCell<Option<render::PreviewBakeCache>>,
    preview_map: Cell<Option<preview_input::PreviewMap>>,
    selected_seg: Cell<Option<usize>>,
    folder: RefCell<Option<std::path::PathBuf>>,
    stem: RefCell<String>,
    pub(super) choice: Cell<Option<Choice>>,
    error: Cell<Option<Error>>,
}

impl State {
    #[cfg(test)]
    pub(super) fn new(preview: preview::Preview) -> Self {
        Self::with_anchor(preview, None, Default::default())
    }
    fn with_anchor(
        preview: preview::Preview,
        anchor: Option<RECT>,
        prefs: otter_core::wave3_prefs::AutoZoomPrefs,
    ) -> Self {
        let dur = preview.duration;
        // The log is immutable. Cluster once, not on each slider or playback tick.
        let suggestions = preview
            .pointer_log
            .as_ref()
            .filter(|_| preview.auto_zoom_enabled)
            .map(|log| {
                use otter_core::record_auto_zoom::ZoomPlan;
                let scale = prefs.default_scale.as_f32();
                [
                    ZoomPlan::cluster_clicks(log, dur, scale, false),
                    ZoomPlan::cluster_right_clicks(log, dur, scale),
                ]
            })
            .unwrap_or_default();
        let initial_zoom = suggestions[0];
        let initial_sel = (!initial_zoom.is_empty()).then_some(0);
        let beautify = otter_core::record_video_beautify::VideoBeautifyConfig {
            enabled: prefs.beautify_enabled,
            preset: prefs.beautify_preset,
            aspect_ratio: prefs.aspect_ratio,
            smooth_cursor: prefs.smooth_cursor,
            ..Default::default()
        };
        Self {
            preview,
            anchor,
            ready: Cell::new(false),
            modal: Default::default(),
            paint: Default::default(),
            drag_end: Cell::new(None),
            zoom_drag: Cell::new(None),
            focus: Cell::new(ScrubFocus::Start),
            playing: Cell::new(false),
            seeking: Cell::new(None),
            trim_fields: Default::default(),
            selected: Cell::new(Format::Mp4),
            scale: Cell::new(ScalePreset::Original),
            plan: RefCell::new(TimelinePlan::full(dur)),
            zoom: RefCell::new(initial_zoom),
            suggestions,
            pip_shrink: Cell::new(true),
            pip_edit: Cell::default(),
            preview_drag: Cell::new(None),
            selected_zoom: Cell::new(initial_sel),
            default_zoom_scale: Cell::new(prefs.default_scale),
            beautify: Cell::new(beautify),
            sliders: RefCell::new(Vec::new()),
            bake_cache: RefCell::new(None),
            preview_map: Cell::new(None),
            selected_seg: Cell::new(None),
            folder: RefCell::new(None),
            stem: RefCell::new(deliver::default_recording_stem()),
            choice: Cell::new(None),
            error: Cell::new(None),
        }
    }

    pub(super) fn updated_prefs(
        &self,
        initial: otter_core::wave3_prefs::AutoZoomPrefs,
        mut current: otter_core::wave3_prefs::AutoZoomPrefs,
    ) -> otter_core::wave3_prefs::AutoZoomPrefs {
        // Settings can now change while this window is open. Only commit edited fields.
        let b = self.beautify.get();
        if b.smooth_cursor != initial.smooth_cursor {
            current.smooth_cursor = b.smooth_cursor;
        }
        if self.default_zoom_scale.get() != initial.default_scale {
            current.default_scale = self.default_zoom_scale.get();
        }
        if b.enabled != initial.beautify_enabled {
            current.beautify_enabled = b.enabled;
        }
        if b.preset != initial.beautify_preset {
            current.beautify_preset = b.preset;
        }
        if b.aspect_ratio != initial.aspect_ratio {
            current.aspect_ratio = b.aspect_ratio;
        }
        current
    }
}

unsafe fn confirm(h: HWND, s: &State, save_as: bool) {
    let Some(_modal) = file_dialog::Guard::begin(&s.modal) else {
        return;
    };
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
            Ok(Some(folder)) if s.ready.get() => s.folder.replace(Some(folder)),
            Err(e) if s.ready.get() => {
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
    if msg == WM_NCHITTEST && preview_input::is_drag_area(h, lp) {
        SetWindowLongPtrW(
            h,
            WINDOW_LONG_PTR_INDEX(DWLP_MSGRESULT as i32),
            HTCAPTION as isize,
        );
        return 1;
    }
    if msg == WM_ERASEBKGND && wp.0 != 0 {
        modal_shell::paint_surface_with_dividers(
            h,
            HDC(wp.0 as _),
            &CARDS,
            &layout::DIVIDERS,
            None,
        );
        return 1;
    }
    if let Some(r) = modal_shell::handle_chrome(h, msg, wp, lp, &CARDS, None) {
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
                close(h);
            }
            1
        }
        WM_TIMER if wp.0 == PLAY_TIMER_ID && s.ready.get() => {
            player::on_play_tick(h, s);
            1
        }
        WM_COMMAND if s.ready.get() && !s.modal.get() => {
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
            } else if clicked && zoom_ui::handle_command(s, id) {
                player::stop_play(h, s);
            } else if (clicked && beautify_ui::handle_command(s, id))
                || beautify_ui::slider_change(h, s, id, notify, lp)
            {
                // Redraws preview below.
            } else if id == ID_PLAY && clicked {
                player::toggle_play(h, s);
            } else if id == layout::ID_REWIND && clicked {
                player::stop_play(h, s);
                s.focus.set(ScrubFocus::Start);
            } else if (id == 1 || id == ID_SAVE_AS)
                && notify == BN_CLICKED
                && (lp.0 == 0 || clicked)
            {
                confirm(h, s, id == ID_SAVE_AS);
                return 1;
            } else if matches!(id, 32 | 34) && notify == EN_KILLFOCUS {
                s.trim_fields.normalize(h, id);
                return 1;
            } else if matches!(id, 32 | 34) && notify == EN_CHANGE {
                if !s.trim_fields.edited(id) {
                    return 1;
                }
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
        WM_CLOSE if s.ready.get() => {
            request_discard(h, s);
            1
        }
        WM_NCDESTROY => {
            let was_open = s.ready.replace(false);
            s.sliders.borrow_mut().clear();
            player::stop_play(h, s);
            SetWindowLongPtrW(h, USER, 0);
            if was_open && s.anchor.is_some() {
                // A synchronous SendMessage can close the studio outside GetMessage's dispatch.
                let _ = PostMessageW(None, WM_NULL, WPARAM(0), LPARAM(0));
            }
            0
        }
        _ => 0,
    }
}

unsafe fn close(h: HWND) {
    if let Err(error) = DestroyWindow(h) {
        eprintln!("native-record-studio-close: {error}");
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "record_auto_zoom_export_tests.rs"]
mod auto_zoom_export_tests;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "record_export_tests.rs"]
mod tests;
