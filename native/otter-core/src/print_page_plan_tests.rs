use super::*;

#[test]
fn smart_split_avoids_text_and_covers_source_without_gaps() {
    let (w, h) = (1200, 3400);
    let mut pixels = vec![255u8; w * h * 4];
    for (y, row) in pixels.chunks_exact_mut(w * 4).enumerate() {
        if !(1584..1598).contains(&y) {
            for p in row.chunks_exact_mut(4).step_by(2) {
                p[..3].fill(0);
            }
        }
    }
    let settings = Settings {
        footer: false,
        ..Settings::recommend(w as u32, h as u32)
    };
    // Device hard margins chosen to put the theoretical cut through row 1620.
    let device = Device {
        dpi: [300, 300],
        paper: [2480, 3508],
        printable: Rect {
            x: 240,
            y: 420,
            w: 2000,
            h: 2700,
        },
    };
    let p = plan([w as u32, h as u32], &pixels, settings, device, || false).unwrap();
    assert!((1585..1598).contains(&p.pages[0].source.h));
    let mut end = 0;
    for page in p.pages {
        assert_eq!(
            (page.source.x, page.source.y, page.source.w),
            (0, end, w as u32)
        );
        assert!(page.target.y + page.target.h <= p.content.y + p.content.h);
        end += page.source.h;
    }
    assert_eq!(end, h as u32);
}

#[test]
fn nominal_paper_and_tail_fit_do_not_depend_on_device_resolution() {
    let (w, h) = (100, 151);
    let pixels = vec![255; w * h * 4];
    let settings = Settings {
        footer: false,
        ..Settings::recommend(w as u32, h as u32)
    };
    for dpi in [[300, 300], [600, 600], [300, 600]] {
        let d = Device::nominal(settings, dpi);
        let p = plan([w as u32, h as u32], &pixels, settings, d, || false).unwrap();
        assert_eq!(p.pages.len(), 1);
        assert_eq!(p.pages[0].source.h, h as u32);
    }
    assert_eq!(
        Settings::recommend(1920, 1080).orientation,
        Orientation::Landscape
    );
    assert_eq!(
        Settings::recommend(3000, 600).orientation,
        Orientation::Portrait
    );
}

#[test]
fn actual_size_tiles_exact_pixels_and_cancellation_rejects_the_result() {
    let settings = Settings {
        paper: PaperKind::Letter,
        mode: PaginationMode::ActualSize,
        footer: false,
        ..Settings::recommend(1200, 1300)
    };
    let d = Device::nominal(settings, [100, 100]);
    let pixels = vec![255; 1200 * 1300 * 4];
    let p = plan([1200, 1300], &pixels, settings, d, || false).unwrap();
    assert_eq!(d.paper, [850, 1100]);
    assert_eq!(p.pages.len(), 4);
    assert_eq!(
        p.pages.iter().map(|p| p.source.w * p.source.h).sum::<u32>(),
        1200 * 1300
    );
    for p in p.pages {
        assert_eq!((p.source.w, p.source.h), (p.target.w, p.target.h));
    }
    assert!(matches!(
        plan([1200, 1300], &pixels, settings, d, || true),
        Err(Failure::Cancelled)
    ));
}
