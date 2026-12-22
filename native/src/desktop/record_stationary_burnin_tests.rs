//! Shared WGC cache identity and actual staged admission on an idle desktop.
use super::*;
use crate::desktop::record_entry::ux_tests::TempDir;
use otter_core::record_burnin_model::{BurninState, Modifiers, RippleButton};

const SIZE: [u32; 2] = [160, 96];

fn input(color: u8) -> Pixels {
    [color, 65, 110, 255]
        .repeat((SIZE[0] * SIZE[1]) as usize)
        .into()
}

#[test]
fn cached_desktop_admits_animation_then_exactly_one_clean_frame() {
    let dir = TempDir::new("otter-stationary");
    let cancel = AtomicBool::new(false);
    let mut session = Session::start(&dir.0, [160, 96], 30, 5_000, 8 << 20, 0, &cancel).unwrap();
    let base = input(20);
    let mut stationary = Stationary::default();
    let mut model = BurninState::default();
    for (time, expected, changed) in [
        (0, 1, None),
        (40, 1, None),
        (180, 2, Some(true)),
        (220, 3, Some(true)),
        (640, 4, Some(false)),
        (680, 4, None),
    ] {
        if time == 180 {
            model.push_click(75.0, 40.0, RippleButton::Left, 100);
            model.release_button(RippleButton::Left, 160);
        }
        let snap = model.snapshot(time, 1.0, true, true);
        session = session
            .tick_if(time, || {
                let candidate = stationary.admit(base.clone(), SIZE, 1.0, &snap);
                match changed {
                    Some(true) => {
                        let rendered = candidate.as_ref().unwrap();
                        assert!(!rendered.same_storage(&base));
                        assert_ne!(&**rendered, &*base);
                        assert!(rendered.chunks_exact(4).all(|p| p[3] == 255));
                    }
                    Some(false) => assert!(candidate.as_ref().unwrap().same_storage(&base)),
                    None if time != 0 => assert!(candidate.is_none()),
                    None => assert!(candidate.as_ref().unwrap().same_storage(&base)),
                }
                Ok(candidate)
            })
            .unwrap();
        assert_eq!(session.admitted_frames(), expected, "wall time {time}");
    }
    let recording = session.finish(720).unwrap();
    assert!(!recording.direct_mp4());
    let mut decoder = image_webp::WebPDecoder::new(std::io::BufReader::new(recording)).unwrap();
    assert!(decoder.num_frames() >= 3);
    let mut decoded = vec![0; decoder.output_buffer_size().unwrap()];
    for _ in 0..decoder.num_frames() {
        decoder.read_frame(&mut decoded).unwrap();
    }
    let channels = if decoder.has_alpha() { 4 } else { 3 };
    assert!(decoded
        .chunks_exact(channels)
        .all(|p| p[..3] == [110, 65, 20]));
}

#[test]
fn fresh_source_and_resumed_generation_are_admitted_without_a_deep_copy() {
    let (a, b) = (input(4), input(8));
    let mut compositor = Stationary::default();
    let mut model = BurninState::default();
    let clean = BurninSnapshot::default();
    assert!(compositor
        .admit(a.clone(), SIZE, 1.0, &clean)
        .unwrap()
        .same_storage(&a));
    assert!(compositor.admit(a.clone(), SIZE, 1.0, &clean).is_none());
    assert!(compositor
        .admit(b.clone(), SIZE, 1.0, &clean)
        .unwrap()
        .same_storage(&b));
    model.push_key(0x74, Modifiers::default(), 0);
    let painted = compositor
        .admit(b.clone(), SIZE, 1.0, &model.snapshot(30, 1.0, true, true))
        .unwrap();
    assert_ne!(&*painted, &*b);
    // The worker discards both the dirty bit and the leased clean cache on a control edge.
    compositor = Stationary::default();
    assert!(compositor
        .admit(b.clone(), SIZE, 1.0, &clean)
        .unwrap()
        .same_storage(&b));
    assert!(compositor.admit(b, SIZE, 1.0, &clean).is_none());
}

#[test]
fn editable_camera_reserves_keycap_space_without_baking_the_image() {
    use otter_core::record_webcam_pip::{PipCorner, PipStyle};
    let mut model = BurninState::default();
    assert!(model.push_key(0x74, Modifiers::default(), 0));
    let mut editable = FrameCompositor::default();
    let style = PipStyle {
        corner: PipCorner::BottomLeft,
        ..Default::default()
    };
    assert_eq!(editable.defer_camera(Some(style)), (0., 1.));
    let canvas: Pixels = [8u8, 65, 110, 255].repeat(480 * 320).into();
    let key = model.snapshot(30, 1.0, true, true);
    let right = editable
        .admit_all(canvas.clone(), [480, 320], 1., &key, None)
        .unwrap();
    let changed = |p: &Pixels, half: usize| {
        p.chunks_exact(480 * 4).any(|row| {
            row[half * 240 * 4..(half + 1) * 240 * 4]
                .chunks_exact(4)
                .any(|px| px != [8, 65, 110, 255])
        })
    };
    assert!(!changed(&right, 0) && changed(&right, 1));
    let (u, v) = editable.defer_camera(Some(PipStyle::default()));
    assert!(u > 0. && u < 1. && v == 1.);
    editable.defer_camera(None);
    let left = editable
        .admit_all(canvas, [480, 320], 1., &key, None)
        .unwrap();
    assert!(changed(&left, 0) && !changed(&left, 1));
}

#[test]
fn staged_size_reads_at_hud_rate_even_while_paused_and_never_catches_up() {
    let (mut next, bytes, mut reads) = (0, AtomicU64::new(0), 0);
    for frame in 0..120 {
        sample_staged(&mut next, frame * 1000 / 60, &bytes, || {
            reads += 1;
            frame.min(60)
        });
    }
    assert_eq!((reads, bytes.load(Ordering::Relaxed)), (20, 60));
    for _ in 0..10 {
        sample_staged(&mut next, 10_000, &bytes, || {
            reads += 1;
            999
        });
    }
    assert_eq!((reads, bytes.load(Ordering::Relaxed)), (21, 999));
}

#[test]
fn expired_keycap_clears_once_without_replacing_clean_storage() {
    let base = input(52);
    let mut model = BurninState::default();
    let mut compositor = Stationary::default();
    assert!(model.push_key(0x74, Modifiers::default(), 0));
    for t in [10, 800, 1_600] {
        let snap = model.snapshot(t, 1.0, true, true);
        let painted = compositor.admit(base.clone(), SIZE, 1.0, &snap).unwrap();
        assert!(!painted.same_storage(&base));
    }
    let expired = model.snapshot(1_801, 1.0, true, true);
    assert!(compositor
        .admit(base.clone(), SIZE, 1.0, &expired)
        .unwrap()
        .same_storage(&base));
    assert!(compositor.admit(base, SIZE, 1.0, &expired).is_none());
}
