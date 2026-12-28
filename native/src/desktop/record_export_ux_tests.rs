//! Export preview and atomic delivery regression cases.
use super::ux_tests::TempDir;
use super::*;
use crate::desktop::Window;
use otter_runtime::record_session::Session;
use std::path::PathBuf;

fn two_color_recording(dir: &PathBuf, stop: &AtomicBool) -> Recording {
    let s = Session::start(dir, [64, 64], 30, 600, 65536, 0, stop).unwrap();
    let s = s
        .tick(0, || Ok([1, 12, 33, 255].repeat(64 * 64).into()))
        .unwrap();
    s.tick(100, || Ok([22, 77, 88, 255].repeat(64 * 64).into()))
        .unwrap()
        .finish(300)
        .unwrap()
}

#[test]
fn export_player_end_handle_scrubs_end_frame_not_frozen_start_frame() {
    let dir = TempDir::new("otter-player");
    let stop = AtomicBool::new(false);
    let (_, p) = preview::prepare(two_color_recording(&dir.0, &stop), &stop).unwrap();
    let s = export_dialog::State::new(p);
    unsafe {
        let h = CreateDialogIndirectParamW(
            None,
            export_dialog::layout::template().as_ptr().cast(),
            None,
            Some(export_dialog::proc),
            LPARAM(&s as *const _ as isize),
        )
        .unwrap();
        let _win = Window(h);
        assert_eq!(s.focus.get(), export_dialog::player::ScrubFocus::Start);
        assert_eq!(
            &s.preview
                .at(export_dialog::player::preview_ms(s.focus.get(), [0, 300]))
                .pixels[..4],
            &[1, 12, 33, 255]
        );
        SetDlgItemTextW(h, 34, w!("00:00.2")).unwrap();
        assert_eq!(export_dialog::range(h, &s), Some([0, 200]));
        assert_eq!(s.focus.get(), export_dialog::player::ScrubFocus::End);
        assert_eq!(
            &s.preview
                .at(export_dialog::player::preview_ms(s.focus.get(), [0, 200]))
                .pixels[..4],
            &[22, 77, 88, 255]
        );
        SetDlgItemTextW(h, 32, w!("00:00.1")).unwrap();
        assert_eq!(s.focus.get(), export_dialog::player::ScrubFocus::Start);
        SetDlgItemTextW(h, 34, w!("00:00.3")).unwrap();
        assert_eq!(export_dialog::range(h, &s), Some([100, 300]));
        assert_eq!(s.focus.get(), export_dialog::player::ScrubFocus::End);
        let play_btn = GetDlgItem(Some(h), i32::from(export_dialog::layout::ID_PLAY)).unwrap();
        SendMessageW(
            h,
            WM_COMMAND,
            Some(WPARAM(usize::from(export_dialog::layout::ID_PLAY))),
            Some(LPARAM(play_btn.0 as isize)),
        );
        assert!(s.playing.get());
        export_dialog::player::on_play_tick(h, &s);
        export_dialog::player::stop_play(h, &s);
        assert!(!s.playing.get());
    }
}

#[test]
fn recording_archive_reserves_unique_names_and_hidden_cancel_needs_no_confirmation() {
    let profile = TempDir::new("otter-deliver");
    let target = crate::desktop::export_image_autosave::grant_default(&profile.0).unwrap();
    assert!(profile.0.join("saved").is_dir());
    assert!(export_dialog::deliver::validated_stem("../evil").is_err());
    assert!(export_dialog::deliver::validated_stem("CON").is_err());
    assert_eq!(
        export_dialog::deliver::validated_stem("Clip_One").as_deref(),
        Ok("Clip_One")
    );
    let stop = AtomicBool::new(false);
    let out1 = export_dialog::deliver::publish_recording_to_target(
        &target,
        two_color_recording(&profile.0, &stop),
        codec::Choice::full(codec::Format::Webp),
        "Clip_One",
        &stop,
    )
    .unwrap();
    let out2 = export_dialog::deliver::publish_recording_to_target(
        &target,
        two_color_recording(&profile.0, &stop),
        codec::Choice::full(codec::Format::Webp),
        "Clip_One",
        &stop,
    )
    .unwrap();
    assert!(out1.starts_with(profile.0.join("saved")) && out1.is_file());
    assert!(out2.starts_with(profile.0.join("saved")) && out2.is_file() && out2 != out1);
    let saved = std::fs::read(&out1).unwrap();
    direct_toast::check_receipt(out1.clone());
    assert_eq!(std::fs::read(&out1).unwrap(), saved);
    let (_, p) = preview::prepare(two_color_recording(&profile.0, &stop), &stop).unwrap();
    let s = export_dialog::State::new(p);
    unsafe {
        let h = CreateDialogIndirectParamW(
            None,
            export_dialog::layout::template().as_ptr().cast(),
            None,
            Some(export_dialog::proc),
            LPARAM(&s as *const _ as isize),
        )
        .unwrap();
        let _win = Window(h);
        SendMessageW(
            h,
            WM_COMMAND,
            Some(WPARAM(2)),
            Some(LPARAM(GetDlgItem(Some(h), 2).unwrap().0 as isize)),
        );
        assert!(s.choice.get().is_none());
    }
}
