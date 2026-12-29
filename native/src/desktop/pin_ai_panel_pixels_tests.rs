//! Use the actual D2D / GDI queue frame without an HWND or a Loom connection.
use super::*;
use crate::{
    ai_flow_contract::PresetFlow,
    desktop::pin_ai_spatial::{
        model::{AiTarget, TaskFailure},
        panel_layout::{compute_layout, compute_panel_size, hit_test, tooltip_for_hit},
    },
    software_dib::Bitmap,
};
use neuro_mini_ui::theme::Preference;
use zeroize::Zeroizing;

#[test]
fn ai_strip_offscreen_graphite_pixels_and_failed_actions_share_slots_at_both_dpis() {
    let queued = AiTask {
        id: 9,
        target: AiTarget::WholePin,
        prompt: Zeroizing::new("fixture".to_owned()),
        preset: PresetFlow::None,
        references: Vec::new(),
        status: TaskStatus::Queued,
        failure: None,
    };
    let mut failed = AiTask {
        id: 8,
        ..queued.clone()
    };
    failed.fail(TaskFailure::Source);
    let tasks = [failed, queued];
    let slot = PrimarySlot::SendAll { queued: 1 };
    let state = PaintState {
        mask_hint: true,
        auto_hint: true,
        editor_on_pin: false,
        polish_enabled: false,
        batch_mode: true,
        extra_expand: false,
        slot,
        tasks: &tasks,
        scroll_index: 0,
        editing_id: None,
        editing_has_text: false,
        hover: None,
        pressed: None,
    };
    for mode in [Preference::Light, Preference::Dark] {
        skin::test_mode(mode);
        for dpi in [96, 144] {
            let case = format!("{mode:?} @ {dpi}");
            let (w, h) = compute_panel_size(432, 1200, tasks.len(), slot, dpi);
            let rect = RECT {
                right: w,
                bottom: h,
                ..Default::default()
            };
            let layout = compute_layout(w, &tasks, None, false, false, slot, 0, dpi);
            let row = &layout.rows[0];
            let actions = [
                (
                    row.retry.unwrap(),
                    HitPart::TaskRetry(8),
                    "pin-ai-task-retry",
                ),
                (
                    row.reedit.unwrap(),
                    HitPart::TaskPrompt(8),
                    "pin-ai-task-reedit",
                ),
                (row.delete, HitPart::TaskDelete(8), "pin-ai-task-remove"),
            ];
            assert!(layout.rows[1].retry.is_none() && layout.rows[1].reedit.is_none());
            assert!(
                row.prompt.right < row.status_area.left
                    && row.status_area.right < actions[0].0.left
            );
            let dib = Bitmap::new(D2D_SIZE_U {
                width: w as u32,
                height: h as u32,
            })
            .unwrap();
            unsafe {
                assert!(paint_panel(dib.dc(), rect, &layout, &state, dpi), "{case}");
                GdiFlush().ok().unwrap();
            }
            let pixels = dib.pixels();
            if let Some(dir) = std::env::var_os("OTTER_TEST_EXPORT_LAYOUT_DIR") {
                let rgb: Vec<_> = pixels.iter().flat_map(|p| [p[2], p[1], p[0]]).collect();
                crate::desktop::modal_bitmap_fixture::save(
                    &dir,
                    &format!("ai-queue-{mode:?}-{dpi}"),
                    skin::panel(),
                    rect,
                    &rgb,
                );
            }
            let sample = |x: i32, y: i32| {
                let [b, g, r, _] = pixels[(y * w + x) as usize];
                u32::from_be_bytes([0, r, g, b])
            };
            for (x, y) in [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)] {
                assert_eq!(sample(x, y), skin::panel(), "{case} outside corner");
            }
            let divider = layout.top_divider_x.unwrap();
            let y = dip_px(19, dpi);
            assert_eq!(sample(divider, y), skin::line(), "{case} divider");
            assert_eq!(
                sample(divider + 1, y),
                skin::panel(),
                "{case} divider width"
            );
            assert_eq!(
                sample(w / 2, dip_px(38, dpi)),
                skin::line(),
                "{case} queue line"
            );
            let primary = layout.primary.unwrap();
            let bg = |r: RECT| sample((r.left + r.right) / 2, r.top + dip_px(5, dpi));
            let fill = |face| skin::face(face, true, false, false, false).fill;
            assert_eq!(bg(primary), fill(Face::Primary), "{case} send");
            assert_eq!(
                bg(layout.toggles[3].1),
                fill(Face::Segment { selected: true }),
                "{case} queue"
            );
            let painted = |r: RECT, accepts: &dyn Fn(u32) -> bool| {
                (r.top..r.bottom).any(|py| (r.left..r.right).any(|px| accepts(sample(px, py))))
            };
            assert!(
                painted(row.prompt, &|rgb| {
                    let [_, red, green, blue] = rgb.to_be_bytes();
                    red.saturating_sub(green.max(blue)) > 36
                }),
                "{case} failure reason missing"
            );
            for (r, hit, key) in actions {
                let center = POINT {
                    x: (r.left + r.right) / 2,
                    y: (r.top + r.bottom) / 2,
                };
                assert_eq!(hit_test(&layout, center), Some(hit), "{case} {key}");
                assert_eq!(
                    tooltip_for_hit(hit, slot).as_deref(),
                    Some(tr(key)),
                    "{case} {key}"
                );
                assert!(
                    painted(r, &|rgb| rgb != skin::low()),
                    "{case} no glyph: {key}"
                );
            }
        }
    }
}
