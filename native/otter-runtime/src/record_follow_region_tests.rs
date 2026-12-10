use super::*;
use capture_readback::Region;

fn synthetic_slice(tex: &[u8], tex_w: u32, r: Region) -> pixels::Pixels {
    let mut out = Vec::with_capacity((r.width * r.height * 4) as usize);
    for row in r.top..r.top + r.height {
        let start = ((row * tex_w + r.left) * 4) as usize;
        out.extend_from_slice(&tex[start..start + r.width as usize * 4]);
    }
    out.into()
}

#[test]
fn record_follow_region_pans_static_desktop_across_10_positions_and_reuses_when_settled() {
    let cancel = AtomicBool::new(false);
    let (tw, th) = (64u32, 32u32);
    let mut tex_data = vec![0u8; (tw * th * 4) as usize];
    for y in 0..th {
        for x in 0..tw {
            let off = ((y * tw + x) * 4) as usize;
            tex_data[off..off + 4].copy_from_slice(&[x as u8, y as u8, 128, 255]);
        }
    }
    let mut driver = FollowRegionDriver::<Vec<u8>>::default();
    let mut readbacks = 0u32;
    let mut prev_px: Option<pixels::Pixels> = None;
    for step in 0..10 {
        let area = Region {
            left: step * 3,
            top: step,
            width: 16,
            height: 12,
        };
        let px = driver
            .next(
                area,
                &cancel,
                || Ok(()),
                |wait, c| {
                    if step == 0 {
                        assert!(wait);
                        *c = Some(tex_data.clone());
                        Ok(true)
                    } else {
                        assert!(!wait);
                        Ok(false)
                    }
                },
                |c, r| {
                    readbacks += 1;
                    Ok(synthetic_slice(c, tw, r))
                },
            )
            .unwrap();
        assert_eq!((px[0], px[1]), ((step * 3) as u8, step as u8));
        assert!(prev_px.as_ref().is_none_or(|p| !px.same_storage(p)));
        prev_px = Some(px);
    }
    assert_eq!(readbacks, 10);
    let settled = Region {
        left: 27,
        top: 9,
        width: 16,
        height: 12,
    };
    let reused = driver
        .next(
            settled,
            &cancel,
            || Ok(()),
            |_, _| Ok(false),
            |_, _| unreachable!(),
        )
        .unwrap();
    assert!(reused.same_storage(prev_px.as_ref().unwrap()));
    assert_eq!(readbacks, 10);
}

#[test]
fn record_follow_region_fails_closed_on_cancel_and_target_invalidation() {
    let cancel = AtomicBool::new(false);
    let mut driver = FollowRegionDriver::<u8>::default();
    let area = Region {
        left: 0,
        top: 0,
        width: 4,
        height: 4,
    };
    driver
        .next(
            area,
            &cancel,
            || Ok(()),
            |_, c| {
                *c = Some(1);
                Ok(true)
            },
            |_, _| Ok(vec![1u8; 64].into()),
        )
        .unwrap();
    cancel.store(true, Ordering::Release);
    assert!(driver
        .next(
            area,
            &cancel,
            || Ok(()),
            |_, _| Ok(false),
            |_, _| unreachable!()
        )
        .is_err());
    assert!(driver.cached_tex.is_none());
    assert!(driver.last_crop.is_none());
    cancel.store(false, Ordering::Release);
    assert!(driver
        .next(
            area,
            &cancel,
            {
                let mut first = true;
                move || {
                    if std::mem::take(&mut first) {
                        Ok(())
                    } else {
                        Err(io::Error::other("target invalidated during readback"))
                    }
                }
            },
            |wait, cached| {
                assert!(wait);
                *cached = Some(2);
                Ok(true)
            },
            |_, _| Ok(vec![2u8; 64].into())
        )
        .is_err());
    assert!(driver.cached_tex.is_none());
    assert!(driver.last_crop.is_none());
}
