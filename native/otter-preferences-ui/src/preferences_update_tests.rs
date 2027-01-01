//! Deterministic progress text, movement and layout without a window or network.
use super::*;

#[test]
fn preferences_download_bytes_drive_label_and_fraction_until_exact_completion() {
    const MB: usize = 1024 * 1024;
    let mut d = Download::from("0.4.0");
    for (case, received, total, label, end) in [
        ("empty", 0, 400, "0 / 400 B (0%)", 0),
        ("first bytes", 32, MB, "32 B / 1.0 MB (0%)", 0),
        (
            "partial",
            42 * MB / 10,
            118 * MB / 10,
            "4.2 / 11.8 MB (36%)",
            36,
        ),
        ("last byte pending", 999, 1000, "999 / 1000 B (99%)", 99),
        ("complete", 1024, 1024, "1.0 / 1.0 KB (100%)", 100),
    ] {
        let bytes = DownloadBytes {
            received,
            total: Some(total),
        };
        assert!(d.refresh(bytes), "{case}");
        assert_eq!(d.label(), label, "{case}");
        assert_eq!(d.span(100, Duration::ZERO), (0, end), "{case}");
        assert!(!d.refresh(bytes), "{case}");
    }
}

#[test]
fn preferences_unknown_download_shows_received_bytes_and_a_moving_segment() {
    let mut d = Download::from("0.4.0");
    let bytes = DownloadBytes {
        received: 4096,
        total: None,
    };
    assert!(d.refresh(bytes));
    assert!(d.refresh(bytes));
    assert_eq!(d.label(), "4.0 KB (4096 B)");
    for (ms, left) in [(0, 0), (500, 75), (1000, 150), (1500, 75), (2000, 0)] {
        assert_eq!(
            d.span(200, Duration::from_millis(ms)),
            (left, left + 50),
            "{ms} ms"
        );
    }
    assert_eq!(Download::from("0.4.0").label(), "0 B");
}

#[test]
fn preferences_update_band_dpi_bounds_and_zero_fill() {
    for dpi in [96, 120, 144, 192] {
        let row = rect(0, 0, px(dpi, 860), px(dpi, 44));
        let inset = px(dpi, 38);
        let band = Band::new(row, inset, row.right - inset, dpi);
        let track = band.track;
        assert!(
            band.title.right < track.left && track.left < track.right,
            "{dpi}"
        );
        assert!(
            track.right < band.label.left && band.label.right < band.status.left,
            "{dpi}"
        );
        assert!(row.top < track.top && track.bottom < row.bottom, "{dpi}");
        assert_eq!(band.fill(&UpdateUi::Idle), None, "{dpi}");
        let mut d = Download::from("0.4.0");
        d.refresh(DownloadBytes {
            received: 0,
            total: Some(100),
        });
        assert_eq!(band.fill(&UpdateUi::Downloading(d.clone())), None, "{dpi}");
        d.refresh(DownloadBytes {
            received: 25,
            total: Some(100),
        });
        let fill = band.fill(&UpdateUi::Downloading(d)).unwrap();
        let width = track.right - track.left;
        assert_eq!(fill.left, track.left, "{dpi}");
        assert_eq!(fill.right - fill.left, (width + 2) / 4, "{dpi}");
        assert_eq!(
            band.fill(&UpdateUi::ReadyToRestart("0.4.0".into())),
            Some(track),
            "{dpi}"
        );
    }
}
