//! Trim dialog initialization, form validation, and owner-drawn presentation.
use super::*;

pub(super) unsafe fn value(h: HWND, id: i32) -> Option<u32> {
    let mut buf = [0u16; 24];
    let n = GetDlgItemTextW(h, id, &mut buf) as usize;
    (1..24)
        .contains(&n)
        .then(|| parse_timecode_or_ms(&String::from_utf16_lossy(&buf[..n])))
        .flatten()
}

pub(in crate::desktop::record_entry) unsafe fn range(h: HWND, s: &State) -> Option<[u32; 2]> {
    let (a, b) = (value(h, 32)?, value(h, 34)?);
    (a < b && b <= s.preview.duration).then_some([a, b])
}

pub(super) unsafe fn read_item_string(h: HWND, id: i32) -> String {
    let mut buf = [0u16; 160];
    let n = GetDlgItemTextW(h, id, &mut buf) as usize;
    String::from_utf16_lossy(&buf[..n])
}

pub(super) unsafe fn update(h: HWND, s: &State) {
    let span = range(h, s);
    segments_ui::sync_plan_trim(s, span);
    segments_ui::update_segment_controls(h, s);
    let summary = span.map_or_else(String::new, |[a, b]| {
        ui_text::format(
            "record-trim-summary",
            &[(
                "seconds",
                format!("{:.2}", f64::from(b - a) / 1000.0).into(),
            )],
        )
    });
    let _ = SetDlgItemTextW(h, 39, &HSTRING::from(summary));
    let valid_stem = deliver::validated_stem(&read_item_string(h, i32::from(ID_FILENAME))).is_ok();
    let valid_plan = {
        let plan = s.plan.borrow();
        plan.is_empty() || plan.is_valid_export()
    };
    for btn_id in [1, i32::from(ID_SAVE_AS)] {
        if let Ok(button) = GetDlgItem(Some(h), btn_id) {
            let _ = EnableWindow(button, span.is_some() && valid_stem && valid_plan);
        }
    }
    let text = segments_ui::summary_info_text(s, span, valid_stem);
    let _ = SetDlgItemTextW(h, 35, &HSTRING::from(text));
    let note = if s.preview.audio && s.selected.get() != Format::Mp4 {
        ui_text::text("record-export-silent-note")
    } else {
        ""
    };
    let _ = SetDlgItemTextW(h, i32::from(ID_AUDIO_NOTE), &HSTRING::from(note));
    for id in [30, i32::from(TIMELINE_ID)] {
        if let Ok(panel) = GetDlgItem(Some(h), id) {
            let _ = InvalidateRect(Some(panel), None, false);
        }
    }
}

pub(super) unsafe fn init_dialog(h: HWND, s: &State) -> Result<()> {
    SetWindowDisplayAffinity(h, WDA_EXCLUDEFROMCAPTURE)?;
    let mut affinity = 0;
    GetWindowDisplayAffinity(h, &mut affinity)?;
    if affinity != WDA_EXCLUDEFROMCAPTURE.0 {
        return Err(Error::from(E_ACCESSDENIED));
    }
    modal_shell::install(
        h,
        &[32, 34, i32::from(ID_FILENAME)],
        &[],
        &[
            20,
            21,
            22,
            i32::from(layout::ID_FORMAT_APNG),
            i32::from(ID_PLAY),
            i32::from(layout::ID_SEG_AUTO_IDLE),
            i32::from(layout::ID_SEG_2X),
            i32::from(layout::ID_SEG_4X),
            i32::from(layout::ID_SEG_8X),
            i32::from(layout::ID_SEG_CUT),
            i32::from(layout::ID_SEG_RESET),
            i32::from(ID_SCALE_100),
            i32::from(ID_SCALE_75),
            i32::from(ID_SCALE_50),
            i32::from(ID_SAVE_AS),
            2,
            1,
        ],
    )?;
    modal_shell::segments::register(
        h,
        &[
            &[22, i32::from(layout::ID_FORMAT_APNG), 20, 21],
            &[
                i32::from(layout::ID_SEG_2X),
                i32::from(layout::ID_SEG_4X),
                i32::from(layout::ID_SEG_8X),
                i32::from(layout::ID_SEG_CUT),
                i32::from(layout::ID_SEG_RESET),
            ],
            &[
                i32::from(ID_SCALE_100),
                i32::from(ID_SCALE_75),
                i32::from(ID_SCALE_50),
            ],
        ],
    )?;
    if let Ok(bar) = GetDlgItem(Some(h), i32::from(TIMELINE_ID)) {
        let _ = SetWindowSubclass(
            bar,
            Some(timeline_proc),
            TIMELINE_SUB,
            (s as *const State) as usize,
        );
    }
    if let Some(anchor) = s.anchor {
        layout::place_near_anchor(h, anchor);
    }
    let _ = SetDlgItemTextW(
        h,
        37,
        &HSTRING::from(ui_text::format(
            "record-trim-total",
            &[("ms", s.preview.duration.into())],
        )),
    );
    SendMessageW(h, DM_SETDEFID, Some(WPARAM(1)), None);
    let _ = SetDlgItemTextW(h, i32::from(ID_FILENAME), &HSTRING::from(&*s.stem.borrow()));
    let _ = SetDlgItemTextW(h, 34, &HSTRING::from(s.preview.duration.to_string()));
    s.ready.set(true);
    update(h, s);
    Ok(())
}

pub(super) unsafe fn draw_item(h: HWND, s: &State, lp: LPARAM) -> isize {
    let item = &*(lp.0 as *const DRAWITEMSTRUCT);
    if item.CtlID == 30 {
        let span = range(h, s);
        crate::desktop::dialog_controls::skin::preview(
            item,
            span.map(|sp| s.preview.at(preview_ms(s.focus.get(), sp))),
        );
        let [ow, oh] = s
            .scale
            .get()
            .target_size([s.preview.dimensions.0, s.preview.dimensions.1]);
        layout::draw_preview_badges(
            item,
            ow,
            oh,
            &span
                .map(|sp| preview_tag(s.focus.get(), sp))
                .unwrap_or_default(),
        );
        return 1;
    }
    let (style, bg) = match item.CtlID as u16 {
        1 => (Style::Primary, modal_shell::BG_FOOTER),
        20 | 21 | 22 | layout::ID_FORMAT_APNG => (
            Style::Segment {
                active: segments_ui::UI_FORMATS
                    .iter()
                    .any(|(i, f)| *i == item.CtlID as u16 && *f == s.selected.get()),
            },
            modal_shell::bg_modal(),
        ),
        x if SCALES.iter().any(|p| p.0 == x) => (
            Style::Segment {
                active: SCALES.iter().any(|(i, sc)| *i == x && *sc == s.scale.get()),
            },
            modal_shell::bg_modal(),
        ),
        x if segments_ui::style_for_segment_button(s, x).is_some() => {
            segments_ui::style_for_segment_button(s, x).unwrap()
        }
        ID_PLAY => (
            Style::Pill {
                active: s.playing.get(),
            },
            modal_shell::bg_modal(),
        ),
        2 | ID_SAVE_AS => (Style::Ghost, modal_shell::BG_FOOTER),
        _ => return 0,
    };
    modal_shell::controls::draw(item, style, bg);
    1
}

pub(super) unsafe fn commit_choice(
    h: HWND,
    s: &State,
    span: [u32; 2],
    stem: String,
    plan: otter_core::record_timeline_edits::TimelinePlan,
) {
    *s.stem.borrow_mut() = stem;
    let mut choice = Choice::full(s.selected.get());
    choice.scale = s.scale.get();
    choice.strip_audio = s.preview.audio && choice.format != Format::Mp4;
    if span != [0, s.preview.duration] {
        choice.range = Some(span);
    }
    if !plan.is_empty() {
        choice.plan = Some(plan);
    }
    s.choice.set(Some(choice));
    let _ = EndDialog(h, 1);
}

pub(super) unsafe fn request_discard(h: HWND, s: &State) {
    if IsWindowVisible(h).as_bool() && s.preview.duration >= 3_000 {
        let prompt = ui_text::format(
            "record-discard-confirm",
            &[(
                "seconds",
                s.preview.duration.div_ceil(1000).to_string().into(),
            )],
        );
        if crate::desktop::modal_message::show(
            Some(h),
            prompt,
            ui_text::text("record-discard-btn"),
            MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
        ) != IDYES
        {
            return;
        }
    }
    player::stop_play(h, s);
    s.choice.set(None);
    let _ = EndDialog(h, 0);
}
