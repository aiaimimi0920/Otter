//! Exercise the strip on a private DIB, with no mouse hooks, desktop pixels or activation.
use super::*;
use otter_core::sop_document::MAX_SOP_STEPS;

/// Exercise the capture-excluded HWND rather than manually drawing a new surface.
pub(in crate::desktop) unsafe fn check_live_theme(hud: &mut HudWindow) {
    use crate::desktop::strip_theme;
    use neuro_mini_ui::theme::Preference;
    let hwnd = hud.hwnd;
    let bounds = || {
        let mut r = RECT::default();
        GetWindowRect(hwnd, &mut r).unwrap();
        r
    };
    let original = bounds();
    let layout = LAYOUT.get();
    let location = |btn| {
        let r = layout.button(HudButton::ALL.iter().position(|&b| b == btn).unwrap());
        let center = |a: f32, b: f32| ((a + b) * layout.dpi as f32 / 192.).round() as isize;
        LPARAM(center(r.left, r.right) | (center(r.top, r.bottom) << 16))
    };
    hud.state.unavailable = None;
    hud.state.step_count = 2;
    for (mode, btn, paused) in [
        (Preference::Light, HudButton::Pause, false),
        (Preference::Dark, HudButton::Snap, true),
    ] {
        hud.state.paused = paused;
        sync_hud(hud);
        SendMessageW(hwnd, WM_LBUTTONDOWN, None, Some(location(btn)));
        let down = LIVE.get();
        assert_eq!(down.pressed, Some(btn));
        strip_theme::publish(mode);
        assert_eq!(LIVE.get(), down);
        assert_eq!(take_action(), None);
        assert_eq!(original, bounds());
        assert!(available(hwnd));
        let [_, r, g, b] = strip_theme::current().colors().panel.to_be_bytes();
        SURFACE.with_borrow(|s| {
            let pixels = s.as_ref().unwrap().bitmap.pixels();
            assert!(pixels.iter().filter(|&&p| p == [b, g, r, 255]).count() > pixels.len() / 10);
        });
        SendMessageW(hwnd, WM_LBUTTONUP, None, Some(location(btn)));
        assert_eq!(take_action(), Some(HudAction::Button(btn)));
        assert_eq!(take_action(), None);
    }
}

#[test]
fn sop_hud_layout_binds_dpi_hit_boxes_and_keeps_strip_on_monitor() {
    for (width, dpi) in [
        (1920, 96),
        (1920, 120),
        (2560, 144),
        (3840, 192),
        (1080, 240),
        (720, 192),
        (480, 288),
    ] {
        let layout = Layout::new(width, dpi);
        let size = layout.pixels();
        let work = RECT {
            left: -width,
            top: -100,
            right: 0,
            bottom: 970,
        };
        assert!(size.cx <= width, "{layout:?}");
        for point in [
            dock(work, layout),
            clamp(work, size, POINT { x: 120, y: 7600 }),
            clamp(work, size, POINT { x: -9999, y: -400 }),
        ] {
            assert!(
                point.x >= work.left && point.x + size.cx <= work.right,
                "{layout:?}"
            );
            assert!(
                point.y >= work.top && point.y + size.cy <= work.bottom,
                "{layout:?}"
            );
        }
        let px = |value: f32| (value * layout.dpi as f32 / 96.0).round() as i32;
        for (index, button) in HudButton::ALL.into_iter().enumerate() {
            let r = layout.button(index);
            let x = px((r.left + r.right) * 0.5);
            let y = px((r.top + r.bottom) * 0.5);
            assert!(r.left >= 7.0 && r.right <= layout.width as f32 - 7.0);
            assert_eq!(layout.hit(POINT { x, y }), Some(button), "{layout:?}");
            assert_eq!(layout.hit(POINT { x, y: 5 }), None, "grip: {layout:?}");
            assert_eq!(
                layout.hit(POINT {
                    x: px(r.right + 2.0),
                    y
                }),
                None,
                "gutter: {layout:?}"
            );
        }
    }
}

#[test]
fn sop_hud_offscreen_frames_expose_state_and_review_availability() {
    use crate::ui_text::{current_language, set_language, DisplayLanguage};
    struct Restore(DisplayLanguage);
    impl Drop for Restore {
        fn drop(&mut self) {
            set_language(self.0);
        }
    }
    let _restore = Restore(current_language());
    let _apt = crate::desktop::Apartment::new().unwrap();
    use neuro_mini_ui::theme::Preference;
    for (mode, suffix) in [(Preference::Light, "-light"), (Preference::Dark, "")] {
        crate::desktop::strip_theme::publish(mode);
        check_frames(suffix);
    }
}

fn check_frames(suffix: &str) {
    use crate::ui_text::{set_language, DisplayLanguage};
    let [_, r, g, b] = crate::desktop::strip_theme::current()
        .colors()
        .panel
        .to_be_bytes();
    for (width, dpi) in [(1920, 96), (2560, 144), (720, 192)] {
        set_language(if dpi == 144 {
            DisplayLanguage::SimplifiedChinese
        } else {
            DisplayLanguage::English
        });
        let layout = Layout::new(width, dpi);
        let surface = unsafe { paint::Surface::new(layout).unwrap() };
        let live = HudSnapshot {
            step_count: 2,
            ..Default::default()
        };
        let mut unavailable = live;
        unavailable.notify(Notice::Target);
        let mut previous = None;
        for (name, state) in [
            (
                "warming",
                HudSnapshot {
                    unavailable: Some(Notice::Warmup),
                    ..Default::default()
                },
            ),
            ("empty", HudSnapshot::default()),
            ("live", live),
            (
                "paused",
                HudSnapshot {
                    paused: true,
                    scope: StepCaptureScope::Region,
                    crop_mode: StepCropMode::Full,
                    ..live
                },
            ),
            ("target", unavailable),
            (
                "limit",
                HudSnapshot {
                    step_count: MAX_SOP_STEPS,
                    ..live
                },
            ),
            (
                "auto-mask",
                HudSnapshot {
                    auto_mask: true,
                    hover: Some(HudButton::AutoMask),
                    ..live
                },
            ),
            (
                "drain",
                HudSnapshot {
                    phase: Phase::Finishing,
                    pending: 1,
                    ..live
                },
            ),
        ] {
            unsafe {
                surface.draw(state).unwrap();
            }
            let pixels = surface.bitmap.pixels();
            assert!(previous.as_ref() != Some(&pixels), "{name} {layout:?}");
            let face = pixels.iter().filter(|&&p| p == [b, g, r, 255]).count();
            assert!(
                face > pixels.len() / 10,
                "{name}{suffix} {layout:?} header: {face}"
            );
            let rc = layout.button(5);
            let index = ((rc.top + 4.0) * layout.dpi as f32 / 96.0) as usize
                * surface.bitmap.size.width as usize
                + ((rc.left + 8.0) * layout.dpi as f32 / 96.0) as usize;
            let [blue, green, red, alpha] = pixels[index];
            assert!(alpha >= 249, "missing surface: {name} {layout:?}");
            assert_eq!(
                red > 140 && green > 180 && blue < 100,
                state.phase == Phase::Recording && !state.empty(),
                "review: {name} {layout:?}"
            );
            if let Some(dir) = std::env::var_os("OTTER_TEST_EXPORT_LAYOUT_DIR") {
                let file = std::fs::File::create_new(
                    std::path::Path::new(&dir).join(format!("sop-hud-{dpi}-{name}{suffix}.png")),
                )
                .unwrap();
                let mut png =
                    png::Encoder::new(file, surface.bitmap.size.width, surface.bitmap.size.height);
                png.set_color(png::ColorType::Rgba);
                let rgba: Vec<_> = pixels
                    .iter()
                    .flat_map(|&[b, g, r, a]| [r, g, b, a])
                    .collect();
                png.write_header().unwrap().write_image_data(&rgba).unwrap();
            }
            previous = Some(pixels);
        }
    }
}
