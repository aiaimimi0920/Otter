//! Synthetic physical catalog and copy callback only; never enumerate a display.
use super::*;
fn output(id: char) -> Output {
    Output::observed(
        &TileOutput {
            output_id: format!("monitor-{}", id.to_string().repeat(64)),
            name: "Synthetic".into(),
            x: -128,
            y: 0,
            width: 128,
            height: 96,
        },
        [144, 144],
    )
    .unwrap()
}
#[test]
fn disruption_before_choice_or_confirmation_cannot_be_undone_by_restoring_the_same_output() {
    for msg in [
        WM_DEVICECHANGE,
        WM_DISPLAYCHANGE,
        WM_DPICHANGED,
        WM_SETTINGCHANGE,
        WM_POWERBROADCAST,
        WM_NCDESTROY,
    ] {
        for before in [true, false] {
            let (watch, start) = Watch::begin();
            let a = output('a');
            if before {
                watch.message(msg);
            }
            let chosen = start.choose(Some(a.clone()));
            if !before {
                watch.message(msg);
            }
            assert!(
                chosen.and_then(|c| c.confirm_at(Some(&a), 5)).is_none(),
                "{msg} before={before}"
            );
        }
    }
    let (watch, start) = Watch::begin();
    drop(watch);
    assert!(start.choose(Some(output('a'))).is_none());
    let (_watch, start) = Watch::begin();
    let c = start.choose(Some(output('a'))).unwrap();
    assert!(c.confirm_at(Some(&output('b')), 5).is_none());
}
#[test]
fn monitor_copy_uses_frame_proof_and_rejects_restoration_stale_tiles_and_observer_loss() {
    for reason in [
        "unplug",
        "restore resolution",
        "dpi",
        "same size replacement",
        "unknown",
        "old time",
        "no time",
        "watch lost",
    ] {
        let (watch, start) = Watch::begin();
        let a = output('a');
        let mut c = start
            .choose(Some(a.clone()))
            .unwrap()
            .confirm_at(Some(&a), 5)
            .unwrap();
        let first = c.copy(Some(6), || Some(a.clone()), || Ok([11; 4])).unwrap();
        let second = c.copy(Some(8), || Some(a.clone()), || Ok([22; 4])).unwrap();
        assert!(first.stamp.same_selection(&second.stamp));
        assert!(c.local_pixels(&first).is_none());
        assert_eq!(c.local_pixels(&second), Some(&[22; 4]));
        let mut obs = Some(a.clone());
        match reason {
            "dpi" => obs.as_mut().unwrap().dpi = [96, 96],
            "same size replacement" => obs = Some(output('b')),
            "unknown" => obs = None,
            "watch lost" => watch.invalidate(),
            _ => {}
        }
        let time = match reason {
            "old time" => Some(8),
            "no time" => None,
            _ => Some(9),
        };
        let mut checks = [Some(a.clone()), obs].into_iter();
        let mut copied = false;
        assert!(
            c.copy(
                time,
                || checks.next().unwrap(),
                || {
                    copied = true;
                    match reason {
                        "unplug" => watch.message(WM_DEVICECHANGE),
                        "restore resolution" => watch.message(WM_DISPLAYCHANGE),
                        _ => {}
                    }
                    Ok([33; 4])
                }
            )
            .is_err(),
            "{reason}"
        );
        assert_eq!(
            copied,
            !matches!(reason, "old time" | "no time" | "watch lost"),
            "{reason}"
        );
        assert!(c.local_pixels(&second).is_none(), "{reason}");
        assert!(c
            .copy::<()>(Some(10), || Some(a.clone()), || panic!("old gate reopened"))
            .is_err());
        let (_new, start) = Watch::begin();
        let mut fresh = start
            .choose(Some(a.clone()))
            .unwrap()
            .confirm_at(Some(&a), 10)
            .unwrap();
        let third = fresh
            .copy(Some(11), || Some(a.clone()), || Ok([44; 4]))
            .unwrap();
        assert_eq!(fresh.local_pixels(&third), Some(&[44; 4]));
        assert!(fresh.local_pixels(&second).is_none());
    }
}
