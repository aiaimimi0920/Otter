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
    zoom_ui::update_controls(h, s);
    beautify_ui::update_labels(h, s);
    let summary = span.map_or_else(String::new, |[a, b]| {
        ui_text::format1(
            "record-trim-summary",
            "seconds",
            format!("{:.2}", f64::from(b - a) / 1000.0),
        )
    });
    let (width, height) = s.preview.dimensions;
    let mut metadata = format!("{width} × {height}  ·  {} fps", s.preview.fps);
    if !summary.is_empty() {
        metadata.push_str("  ·  ");
        metadata.push_str(&summary);
    }
    let _ = SetDlgItemTextW(h, i32::from(layout::ID_METADATA), &HSTRING::from(metadata));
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
    player::invalidate_player_views(h);
}

pub(super) unsafe fn init_dialog(h: HWND, s: &State) -> Result<()> {
    // Unlike the live HUD, the editor is ordinary desktop content, including its video.
    crate::desktop::record_entry::appearance::attach(h)?;
    s.paint
        .set(crate::desktop::buffered_paint::Session::new()?)
        .map_err(|_| fail("record studio paint session already initialized"))?;
    let mut btns = vec![
        20,
        21,
        22,
        i32::from(layout::ID_FORMAT_APNG),
        i32::from(ID_PLAY),
        i32::from(layout::ID_REWIND),
        i32::from(layout::ID_SEG_CLEAR_SPEED),
        i32::from(layout::ID_SEG_AUTO_IDLE),
        i32::from(layout::ID_SEG_2X),
        i32::from(layout::ID_SEG_4X),
        i32::from(layout::ID_SEG_8X),
        i32::from(layout::ID_SEG_CUT),
        i32::from(layout::ID_SEG_DELETE_SPEED),
        i32::from(ID_SCALE_100),
        i32::from(ID_SCALE_75),
        i32::from(ID_SCALE_50),
        i32::from(ID_SAVE_AS),
        2,
        1,
    ];
    btns.extend(zoom_ui::zoom_buttons());
    btns.extend(beautify_ui::beautify_buttons());
    modal_shell::install(h, &[32, 34, i32::from(ID_FILENAME)], &[], &btns)?;
    modal_shell::segments::register(
        h,
        &[
            &[22, 20, 21, i32::from(layout::ID_FORMAT_APNG)],
            &[78, 79, 80, 81, 82],
            &zoom_ui::ZOOM_SCALES.map(|(id, _)| i32::from(id)),
            &[
                i32::from(layout::ID_SEG_2X),
                i32::from(layout::ID_SEG_4X),
                i32::from(layout::ID_SEG_8X),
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
    seek::install(h, s)?;
    zoom_ui::install_subclasses(h, s)?;
    beautify_ui::install_sliders(h, s)?;
    if let Some(anchor) = s.anchor {
        layout::place_near_anchor(h, anchor);
    }
    SendMessageW(h, DM_SETDEFID, Some(WPARAM(1)), None);
    let _ = SetDlgItemTextW(h, i32::from(ID_FILENAME), &HSTRING::from(&*s.stem.borrow()));
    let _ = SetDlgItemTextW(h, 34, &HSTRING::from(s.preview.duration.to_string()));
    s.ready.set(true);
    update(h, s);
    Ok(())
}

unsafe fn draw_header_label(item: &DRAWITEMSTRUCT) {
    let (dc, mut rc) = (item.hDC, item.rcItem);
    let c = crate::desktop::strip_theme::current().colors();
    modal_shell::aa::fill(dc, rc, c.panel);
    let mut buf = [0u16; 160];
    let n = GetWindowTextW(item.hwndItem, &mut buf) as usize;
    if n == 0 {
        return;
    }
    let saved = SaveDC(dc);
    if saved == 0 {
        return;
    }
    let font = SendMessageW(item.hwndItem, WM_GETFONT, None, None);
    if font.0 != 0 {
        SelectObject(dc, HGDIOBJ(font.0 as _));
    }
    SetBkMode(dc, TRANSPARENT);
    let flags = DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX;
    SetTextColor(dc, modal_shell::bgr(c.muted));
    DrawTextW(dc, &mut buf[..n], &mut rc, flags | DT_LEFT);
    let _ = RestoreDC(dc, saved);
}

pub(super) unsafe fn draw_item(h: HWND, s: &State, lp: LPARAM) -> isize {
    let item = &*(lp.0 as *const DRAWITEMSTRUCT);
    let cid = item.CtlID as u16;
    if cid == layout::ID_METADATA {
        draw_header_label(item);
        return 1;
    }
    if item.CtlID == 30 {
        paint_preview(h, s, item);
        return 1;
    }
    if zoom_ui::draw_icon_button(h, item, cid, s) || beautify_ui::draw_swatch(h, item, s, cid) {
        return 1;
    }
    let (style, bg) = match cid {
        1 => (Style::Primary, modal_shell::BG_CARD),
        20 | 21 | 22 | layout::ID_FORMAT_APNG => (
            Style::Segment {
                active: segments_ui::UI_FORMATS
                    .iter()
                    .any(|(i, f)| *i == item.CtlID as u16 && *f == s.selected.get()),
            },
            modal_shell::BG_CARD,
        ),
        x if SCALES.iter().any(|p| p.0 == x) => (
            Style::Segment {
                active: SCALES.iter().any(|(i, sc)| *i == x && *sc == s.scale.get()),
            },
            modal_shell::BG_CARD,
        ),
        x if segments_ui::style_for_segment_button(s, x).is_some() => {
            segments_ui::style_for_segment_button(s, x).unwrap()
        }
        x if zoom_ui::style_for_button(s, x).is_some() => zoom_ui::style_for_button(s, x).unwrap(),
        x if beautify_ui::style_for_button(s, x).is_some() => {
            beautify_ui::style_for_button(s, x).unwrap()
        }
        2 | ID_SAVE_AS => (Style::Ghost, modal_shell::BG_CARD),
        _ => return 0,
    };
    modal_shell::controls::draw(item, style, bg);
    1
}

pub(super) unsafe fn paint_preview(h: HWND, s: &State, item: &DRAWITEMSTRUCT) {
    match compose_preview(h, s, item) {
        Ok(Some((buffer, map))) => match buffer.commit() {
            Ok(()) => s.preview_map.set(map),
            Err(error) => eprintln!("native-record-preview-commit: {error}"),
        },
        Ok(None) => {}
        Err(error) => eprintln!("native-record-preview-paint: {error}"),
    }
}

// The stage, video and badges form one frame. In particular the black letterbox
// must never reach the visible DC before the image; a failed blit keeps the last frame.
pub(super) unsafe fn compose_preview(
    h: HWND,
    s: &State,
    target: &DRAWITEMSTRUCT,
) -> Result<
    Option<(
        crate::desktop::buffered_paint::Frame,
        Option<preview_input::PreviewMap>,
    )>,
> {
    let Some(span) = range(h, s) else {
        return Ok(None);
    };
    let Some(buffer) = crate::desktop::buffered_paint::Frame::begin(target.hDC, &target.rcItem)?
    else {
        return Ok(None);
    };
    let item = &DRAWITEMSTRUCT {
        hDC: buffer.dc,
        ..*target
    };
    let effects = render::ExportEffects {
        zoom: *s.zoom.borrow(),
        beautify: s.beautify.get(),
        cursor_hidden: s.preview.cursor_hidden,
        pip_shrink: s.pip_shrink.get(),
        pip_edit: s.pip_edit.get(),
    };
    let src = s
        .scale
        .get()
        .target_size([s.preview.dimensions.0, s.preview.dimensions.1]);
    let [ow, oh] = otter_core::record_video_beautify::output_dimensions(
        src,
        effects.beautify,
        s.selected.get() == Format::Mp4,
    );
    let mut stage = *item;
    stage.rcItem = modal_shell::aa::inset(item.rcItem, modal_shell::px(item.hwndItem, 8));
    let t = preview_ms(s.focus.get(), span);
    let base = s.preview.at(t);
    let (rendered, map) = {
        let mut cache = s.bake_cache.borrow_mut();
        match render::render_preview_frame(
            base,
            src,
            [ow, oh],
            t,
            &effects,
            s.preview.pointer_log.as_ref(),
            s.preview.webcam_at(t),
            &mut cache,
        ) {
            Ok(frame) => {
                let map = preview_input::PreviewMap::new(
                    stage.rcItem,
                    &frame,
                    [base.width, base.height],
                    t,
                );
                (frame.image, Some(map))
            }
            Err(_) => (base.clone(), None),
        }
    };
    // Video frames are opaque. Share the exact same letterbox inset with hit-testing.
    let c = crate::desktop::strip_theme::current().colors();
    modal_shell::aa::fill(item.hDC, item.rcItem, c.panel);
    modal_shell::aa::rounded(item.hDC, item.rcItem, modal_shell::px(h, 7), c.low, c.line);
    if !crate::desktop::thumbnail_display::paint_pixels(&stage, Some(&rendered)) {
        return Err(fail("preview image blit failed"));
    }
    let format = match s.selected.get() {
        Format::Mp4 => "MP4",
        Format::Webp => "WebP",
        Format::Gif => "GIF",
        Format::Apng => "APNG",
    };
    layout::draw_preview_badges(
        item,
        format!("{ow} × {oh}  ·  {format}  ·  {}%", s.scale.get().percent()),
        &preview_tag(s.focus.get(), span, s.preview.duration),
    );
    Ok(Some((buffer, map)))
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
    choice.zoom = *s.zoom.borrow();
    choice.pip_shrink = s.pip_shrink.get();
    choice.pip_edit = s.pip_edit.get();
    choice.beautify = s.beautify.get();
    s.choice.set(Some(choice));
    close(h);
}

pub(super) unsafe fn request_discard(h: HWND, s: &State) {
    let Some(_modal) = file_dialog::Guard::begin(&s.modal) else {
        return;
    };
    if IsWindowVisible(h).as_bool() && s.preview.duration >= 3_000 {
        let prompt = ui_text::format1(
            "record-discard-confirm",
            "seconds",
            s.preview.duration.div_ceil(1000).to_string(),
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
    if !s.ready.get() {
        return;
    }
    player::stop_play(h, s);
    s.choice.set(None);
    close(h);
}
