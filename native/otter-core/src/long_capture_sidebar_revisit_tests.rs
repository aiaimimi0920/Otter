//! A physical turn changes the crop, then wheel steps move only the document.
use super::*;

const HEIGHT: u32 = 285;

fn turned(dx: i64, bottom: u32, offset: u32, limit: u32) -> Frame {
    let fixed = sample(bottom, HEIGHT, limit, false);
    let page = sample(offset, HEIGHT, 0, false);
    let mut data = vec![255; fixed.bytes().len()];
    for y in 0..HEIGHT {
        for x in 0..W {
            let local = i64::from(x) - dx;
            if !(0..i64::from(W)).contains(&local) {
                continue;
            }
            let src = if x >= 320 && y + bottom - END < limit {
                &fixed
            } else {
                &page
            };
            let a = ((y * W + x) * 4) as usize;
            let b = ((y * W + local as u32) * 4) as usize;
            data[b..b + 4].copy_from_slice(&src.bytes()[a..a + 4]);
        }
    }
    Frame::new(W, HEIGHT, data.into()).unwrap()
}

fn capture(dx: i64, bottom: u32, limit: u32, changed_label: bool) {
    let cancel = AtomicBool::new(false);
    let mut s = PanoramicSession::new(
        sample(0, HEIGHT, limit, false),
        Default::default(),
        OutputTarget::Document,
    )
    .unwrap();
    let mut prev = 0;
    for y in [96, 221, 343, 472, 573, 682, END, 827, 862, 930, 990] {
        if y > bottom {
            break;
        }
        let dy = y.saturating_sub(prev.max(END));
        assert_eq!(
            s.append_at(sample(y, HEIGHT, limit, false), (0, dy.into()), &cancel)
                .unwrap(),
            SpatialAppend::Added { x: 0, y: y.into() }
        );
        prev = y;
    }
    let mut expected = sample(0, HEIGHT + bottom, limit, false).bytes().to_vec();
    for up in [0, 91, 188, 301, 403] {
        let y = bottom - up;
        let (movement, axis) = if up == 0 {
            ((dx, 0), Axis::Horizontal)
        } else {
            ((0, 0), Axis::Vertical)
        };
        let mut frame = turned(dx, bottom, y, limit);
        if changed_label && up > 0 {
            // The first wheel step reveals a new label in a row whose index
            // matches the rejoined tail. It then travels with the page, not
            // the dock. Keep the whole row, not only its diff.
            let mut bytes = frame.bytes().to_vec();
            for line in 300..309 {
                let world = line + END - 91;
                let local = world - y;
                if local >= HEIGHT {
                    continue;
                }
                let from = ((local * W + 320) as i64 - dx) as usize * 4;
                let to = (world * W + 320) as usize * 4;
                if up == 91 {
                    for pixel in bytes[from + 220..from + 280].chunks_exact_mut(4) {
                        pixel[..3].fill(55);
                    }
                    expected[to..to + 440].copy_from_slice(&bytes[from..from + 440]);
                } else {
                    bytes[from..from + 440].copy_from_slice(&expected[to..to + 440]);
                }
            }
            frame = Frame::new(W, HEIGHT, bytes.into()).unwrap();
        }
        assert_eq!(
            s.append_on_axis(frame, movement, Some(axis), &cancel)
                .unwrap(),
            SpatialAppend::Added { x: dx, y: y.into() },
            "dx={dx} bottom={bottom} up={up}"
        );
        let map = s.preview_minimap(&cancel).unwrap().image;
        let out = s.compose(&cancel).unwrap();
        assert_eq!((out.width, out.height), (W, HEIGHT + bottom));
        for (image, width, left) in [
            (&out, W, 0),
            (&map, W + dx.unsigned_abs() as u32, dx.min(0)),
        ] {
            for (i, p) in image.pixels.chunks_exact(4).enumerate() {
                let x = i64::from((2 * (i as u32 % image.width) + 1) * width / (2 * image.width))
                    + left;
                let y = (2 * (i as u32 / image.width) + 1) * out.height / (2 * image.height);
                if (0..i64::from(W)).contains(&x) && x != 293 {
                    let j = ((y * W + x as u32) * 4) as usize;
                    assert_eq!(
                        p,
                        &expected[j..j + 4],
                        "dx={dx} bottom={bottom} up={up} {}px {x},{y}",
                        image.width
                    );
                }
            }
        }
    }
}

#[test]
fn wheel_after_turn_keeps_one_rejoined_list() {
    for dx in [-32, -96, 32] {
        capture(dx, 990, 340, false);
        capture(dx, 862, 340, false);
    }
}

#[test]
fn wheel_after_turn_keeps_one_uncut_list() {
    for dx in [-32, -96, 32] {
        capture(dx, END, 260, false);
    }
}

#[test]
fn wheel_after_turn_preserves_changed_label_and_its_index() {
    capture(-32, 990, 340, true);
}
