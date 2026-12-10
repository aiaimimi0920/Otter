//! Synthetic containers exercise the actual production codecs without files or a desktop.
use super::*;
#[path = "anim_checkpoint_tests.rs"]
mod checkpoints;
#[cfg(windows)]
#[path = "anim_disk_source_tests.rs"]
mod disk;
#[path = "anim_container_edge_tests.rs"]
mod edges;

const RED: [u8; 4] = [0, 0, 255, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [255, 0, 0, 255];
const CLEAR: [u8; 4] = [0; 4];

fn apng(count: u32) -> Vec<u8> {
    let mut bytes = vec![];
    let mut encoder = png::Encoder::new(&mut bytes, 2, 1);
    encoder.set_color(png::ColorType::Rgba);
    if count > 1 {
        encoder.set_animated(count, 0).unwrap();
    }
    let mut writer = encoder.write_header().unwrap();
    for i in 0..count {
        if count > 1 {
            writer
                .set_frame_delay([0, 5, 10, 23][i as usize % 4], 1000)
                .unwrap();
        }
        if i == 0 {
            writer
                .write_image_data(&[255, 0, 0, 255, 255, 0, 0, 255])
                .unwrap();
            if count > 1 {
                writer.set_frame_dimension(1, 1).unwrap();
            }
        } else {
            let (x, color, dispose) = match i % 4 {
                1 => (0, [0, 255, 0, 255], png::DisposeOp::Previous),
                2 => (1, [0, 0, 255, 255], png::DisposeOp::Background),
                3 => (0, [0, 0, 0, 0], png::DisposeOp::None),
                _ => (0, [255, i as u8, 0, 255], png::DisposeOp::None),
            };
            writer.set_frame_position(x, 0).unwrap();
            writer.set_dispose_op(dispose).unwrap();
            writer.set_blend_op(png::BlendOp::Over).unwrap();
            writer.write_image_data(&color).unwrap();
        }
    }
    writer.finish().unwrap();
    bytes
}

fn riff_chunk(bytes: &mut Vec<u8>, id: &[u8; 4], data: &[u8]) {
    bytes.extend(id);
    bytes.extend((data.len() as u32).to_le_bytes());
    bytes.extend(data);
    if data.len() & 1 != 0 {
        bytes.push(0);
    }
}

fn webp(finish: usize) -> Vec<u8> {
    let mut bytes = b"RIFF\0\0\0\0WEBP".to_vec();
    riff_chunk(&mut bytes, b"VP8X", &[0x12, 0, 0, 0, 3, 0, 0, 0, 0, 0]);
    riff_chunk(&mut bytes, b"ANIM", &[0; 6]);
    for (x, width, rgba, ms, flags) in [
        (0, 4, [255, 0, 0, 255], 0, 2),
        (1, 2, [0, 255, 0, 255], 5, 1),
        (0, 2, [0, 0, 0, 0], 10, 0),
        (1, 2, [0, 0, 255, 255], 23, 2),
    ]
    .into_iter()
    .cycle()
    .take(finish)
    {
        let mut out = Vec::new();
        image_webp::WebPEncoder::new(&mut out)
            .encode(
                &rgba.repeat(width),
                width as u32,
                1,
                image_webp::ColorType::Rgba8,
            )
            .unwrap();
        let mut body = vec![
            x,
            0,
            0,
            0,
            0,
            0,
            width as u8 - 1,
            0,
            0,
            0,
            0,
            0,
            ms,
            0,
            0,
            flags,
        ];
        body.extend(&out[12..]);
        riff_chunk(&mut bytes, b"ANMF", &body);
    }
    let len = (bytes.len() - 8) as u32;
    bytes[4..8].copy_from_slice(&len.to_le_bytes());
    bytes
}

#[cfg(windows)]
fn gif(count: usize) -> Vec<u8> {
    let mut bytes = b"GIF89a\x02\x00\x01\x00\x81\x00\x00".to_vec();
    bytes.extend([0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0, 255]);
    for (x, width, index, delay, disposal) in [
        (0, 2, 1, 0, 1),
        (0, 1, 2, 1, 3),
        (1, 1, 3, 1, 2),
        (0, 1, 0, 3, 1),
    ]
    .into_iter()
    .cycle()
    .take(count)
    {
        bytes.extend([0x21, 0xf9, 4, disposal << 2 | 1, delay, 0, 0, 0]);
        bytes.extend([0x2c, x, 0, 0, 0, width, 0, 1, 0, 0]);
        let codes: u16 = 4
            | (index << 3)
            | if width == 2 {
                (index << 6) | (5 << 9)
            } else {
                5 << 6
            };
        bytes.extend([2, 2, codes as u8, (codes >> 8) as u8, 0]);
    }
    bytes.push(0x3b);
    bytes
}

fn expect(data: Vec<u8>, format: AnimFormat, colors: &[[[u8; 4]; 4]], times: [u32; 4]) {
    let sequence = Sequence::decode(data.into_boxed_slice().into_vec().into(), &|| false)
        .unwrap()
        .unwrap();
    assert_eq!(sequence.format(), format);
    assert_eq!(sequence.len(), 4);
    for (i, (color, ms)) in colors.iter().zip(times).enumerate() {
        let frame = sequence.frame(i).unwrap();
        assert_eq!(
            &*frame.pixels,
            &color.concat()[..frame.pixels.len()],
            "frame {i}"
        );
        assert_eq!(frame.delay_ms, ms);
        assert_eq!(
            otter_core::anim_playback_model::Speed::Normal.delay(ms),
            if ms <= 10 { 100 } else { ms }
        );
    }
}

#[test]
fn anim_decode_three_formats_pixels_and_short_delays() {
    let expected = [
        [RED, RED, CLEAR, CLEAR],
        [GREEN, RED, CLEAR, CLEAR],
        [RED, BLUE, CLEAR, CLEAR],
        [RED, CLEAR, CLEAR, CLEAR],
    ];
    expect(apng(4), AnimFormat::Apng, &expected, [0, 5, 10, 23]);
    expect(
        webp(4),
        AnimFormat::Webp,
        &[
            [RED; 4],
            [RED, RED, GREEN, GREEN],
            [RED, RED, CLEAR, CLEAR],
            [RED, RED, BLUE, BLUE],
        ],
        [0, 5, 10, 23],
    );
    #[cfg(windows)]
    expect(gif(4), AnimFormat::Gif, &expected, [0, 10, 10, 30]);
}

#[test]
fn anim_sniff_keeps_single_frames_on_the_static_decoder() {
    assert_eq!(sniff_animated(&apng(1)), None);
    assert_eq!(sniff_animated(&webp(1)), None);
    #[cfg(windows)]
    assert_eq!(sniff_animated(&gif(1)), None);
}

#[test]
fn anim_window_replay_matches_direct_in_both_directions_and_releases_generations() {
    let bytes: Pixels = apng(42).into_boxed_slice().into_vec().into();
    let direct = Sequence::decode(bytes.clone(), &|| false).unwrap().unwrap();
    let window = Sequence::decode_with_limit(bytes, &|| false, 0)
        .unwrap()
        .unwrap();
    let retained = window.budget.0.used();
    assert_eq!(window.checkpoint_plan(), Some((16, 16, 2)));
    for (reverse, indices) in [
        (false, (1..=40).collect::<Vec<_>>()),
        (true, (15..40).rev().collect()),
    ] {
        for i in indices {
            let generation = window.replay(i, reverse, &|| false).unwrap();
            let frame = &generation.iter().find(|(j, _)| *j == i).unwrap().1;
            assert_eq!(&*frame.pixels, &*direct.frame(i).unwrap().pixels);
            assert!(window.budget.0.used() <= PIXEL_LIMIT);
        }
    }
    assert_eq!(window.budget.0.used(), retained);
    assert_eq!(
        window.replay(40, false, &|| true).err().unwrap().kind(),
        io::ErrorKind::Interrupted
    );
    assert_eq!(window.budget.0.used(), retained);
}
