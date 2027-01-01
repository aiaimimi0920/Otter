//! Exercise the production D2D and ClearType passes without foreground windows,
//! profile I/O, or capturing the user's screen. Native EDITs are tested separately.
use super::super::preferences_layout::{Draft, StorageStats, WIN_H, WIN_W};
use super::*;
use neuro_mini_ui::theme::Graphite;

fn sample() -> PrefsState {
    PrefsState::new(
        Page::General,
        Draft {
            general: Default::default(),
            watermark: Default::default(),
            interactions: Default::default(),
            naming: Default::default(),
            cache: Default::default(),
            recycle: Default::default(),
            shortcuts: Default::default(),
            runtime_prefs: Default::default(),
            storage_stats: StorageStats {
                history_count: 2,
                ..Default::default()
            },
            restart_for_update: None,
        },
    )
}

unsafe fn pixels(client: RECT, dpi: u32, state: &PrefsState) -> Vec<u32> {
    use crate::software_dib::Bitmap;
    use windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U;
    let (width, height) = (client.right as u32, client.bottom as u32);
    let bitmap = Bitmap::new(D2D_SIZE_U { width, height }).unwrap();
    paint_client(client, state, dpi, None, bitmap.dc());
    let mut out = vec![0; (width * height * 4) as usize];
    bitmap.copy_rect(0, 0, width, &mut out).unwrap();
    out.chunks_exact(4)
        .map(|c| u32::from_le_bytes(c.try_into().unwrap()))
        .collect()
}

#[test]
fn graphite_fullscreen_and_storage_controls_render_the_actual_active_and_hot_faces() {
    for (mode, active, hot) in [
        (Graphite::Dark, 0x2b313a, 0x3d1d27),
        (Graphite::Light, 0x232d21, 0xf9d7de),
    ] {
        let _frame = Frame::page(mode);
        for dpi in [96, 144] {
            let client = RECT {
                right: px(dpi, WIN_W),
                bottom: px(dpi, WIN_H),
                ..Default::default()
            };
            let mut state = sample();
            let idx = |x: i32, y: i32| (y * client.right + x) as usize;
            let sample = |image: &[u32], rc: RECT| {
                image[idx(rc.left + px(dpi, 8), (rc.top + rc.bottom) / 2)] & 0xffffff
            };
            super::super::preferences_fullscreen::choose(&mut state, 1);
            let lay = compute_layout(&state, client, dpi);
            let image = unsafe { pixels(client, dpi, &state) };
            let selected = lay.rect_of(Hit::Fullscreen(1)).unwrap();
            assert_eq!(sample(&image, selected), active, "{mode:?} @ {dpi}");
            assert_ne!(
                sample(&image, lay.rect_of(Hit::Fullscreen(0)).unwrap()),
                active
            );
            assert_eq!(sample(&image, lay.rect_of(Hit::Apply).unwrap()), 0xd9ff38);
            // Count lime text pixels inside the selected face, excluding the edge.
            let has_lime = (selected.top + 3..selected.bottom - 3).any(|y| {
                (selected.left + 4..selected.right - 4).any(|x| {
                    let [b, g, r, _] = image[idx(x, y)].to_le_bytes();
                    r > 165 && g > 195 && b < 110
                })
            });
            assert!(has_lime, "missing selected caption: {mode:?} @ {dpi}");
            state.page = Page::Cache;
            state.hover = Some(Hit::HistoryClear);
            let lay = compute_layout(&state, client, dpi);
            let rc = lay.rect_of(Hit::HistoryClear).unwrap();
            assert_eq!(
                sample(&unsafe { pixels(client, dpi, &state) }, rc),
                hot,
                "{mode:?} @ {dpi}"
            );
            state.draft.storage_stats.history_count = 0;
            let empty = unsafe { pixels(client, dpi, &state) };
            assert_ne!(sample(&empty, rc), hot);
            assert_eq!(
                sample(&empty, rc),
                sample(&empty, lay.rect_of(Hit::FavClear).unwrap())
            );
        }
    }
}
