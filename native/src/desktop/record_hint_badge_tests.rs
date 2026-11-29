//! Encode only our own generated frames. Masks are explicit fixture metadata,
//! never inferred from colours. Neither encoder nor decoder gets a real surface.
use super::*;
use std::io::Cursor;
const W: usize = 24;
const H: usize = 20;
const TILE: RECT = RECT {
    left: 4,
    top: 2,
    right: 20,
    bottom: 18,
};
const INK: [u8; 4] = [41, 161, 211, 255];
fn base() -> Vec<u8> {
    (0..W * H)
        .flat_map(|i| [(i % W) as u8, (i / W) as u8, 87, 255])
        .collect()
}
fn composite(a: Option<hints::Action>, blocked: Option<&[RECT]>) -> Vec<u8> {
    let mut out = base();
    badge::spans(a, TILE, blocked, |l, r, y| {
        assert!((TILE.top..TILE.bottom).contains(&y) && l >= TILE.left && r <= TILE.right && l < r);
        for x in l..r {
            let i = (y as usize * W + x as usize) * 4;
            out[i..i + 4].copy_from_slice(&INK);
        }
    });
    out
}
#[test]
fn unknown_intersecting_or_invalid_mask_never_contributes_ink() {
    let a = Some(hints::Action::Start);
    let adjacent = RECT {
        left: 20,
        top: 2,
        right: 21,
        bottom: 18,
    };
    let touching = composite(a, Some(&[adjacent]));
    assert_ne!(touching, base());
    for mask in [
        None,
        Some(
            &[RECT {
                left: 19,
                ..adjacent
            }][..],
        ),
        Some(&[RECT::default()][..]),
        Some(&[adjacent; 65][..]),
    ] {
        assert_eq!(composite(a, mask), base());
    }
    badge::spans(
        a,
        RECT {
            right: i32::MAX,
            left: i32::MIN,
            ..TILE
        },
        Some(&[]),
        |_, _, _| panic!("invalid tile wrote ink"),
    );
}
#[test]
fn private_recording_receipts_burn_only_in_synthetic_frames_and_clear_static_holds() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let s = state();
        let win = dialog(&s);
        let h = win.0;
        let p = &s.flags.proof;
        let blank = base();
        let mut frames = Vec::new();
        let stamp = |blocked: Option<&[RECT]>, now| composite(s.hint.symbol(h, p, now), blocked);
        let clear = || stamp(Some(&[]), Instant::now());
        assert_eq!(clear(), blank);
        click(h, 15);
        click(h, 12);
        tick(h);
        frames.push(clear()); // Start has executed, but no accepted frame.
        assert_eq!(frames[0], blank);
        p.admitted(p.ticket());
        tick(h);
        let start = clear();
        assert_ne!(start, blank);
        frames.extend([start.clone(), clear()]);
        frames.push(stamp(Some(&[TILE]), Instant::now()));
        click(h, 12);
        frames.push(clear()); // paused
        click(h, 12);
        tick(h);
        frames.push(clear()); // new Resume needs a new receipt
        assert!(frames[3..6].iter().all(|f| f == &blank));
        p.admitted(p.ticket());
        tick(h);
        let resume = clear();
        assert_ne!(resume, blank);
        assert_ne!(resume, start);
        frames.push(resume.clone());
        frames.push(stamp(Some(&[]), Instant::now() + Duration::from_secs(1)));
        click(h, 15);
        frames.push(clear());
        click(h, 2);
        frames.push(clear());
        assert!(frames[7..].iter().all(|f| f == &blank));
        let stop = AtomicBool::new(false);
        let mut webp = otter_media::record_webp::Webp::start(
            Cursor::new(Vec::new()),
            [W as u16, H as u16],
            65536,
            &stop,
        )
        .unwrap();
        for f in frames {
            webp = webp.frame(f.into(), 20).unwrap();
        }
        let mut dec =
            image_webp::WebPDecoder::new(Cursor::new(webp.finish().unwrap().into_inner())).unwrap();
        assert_eq!(dec.num_frames(), 5); // a static base; only mark changes make deltas
        let mut dst = vec![0; dec.output_buffer_size().unwrap()];
        let step = dst.len() / (W * H);
        assert!([3, 4].contains(&step));
        for (expected, ms) in [
            (&blank, 20),
            (&start, 40),
            (&blank, 60),
            (&resume, 20),
            (&blank, 60),
        ] {
            assert_eq!(dec.read_frame(&mut dst).unwrap(), ms);
            for (rgb, bgra) in dst.chunks_exact(step).zip(expected.chunks_exact(4)) {
                assert_eq!(rgb[..3], [bgra[2], bgra[1], bgra[0]]);
            }
        }
    });
}
