use super::*;
use std::{collections::HashSet, io::Cursor};

struct Chunk {
    kind: [u8; 4],
    data: Vec<u8>,
}

fn parse_chunks(bytes: &[u8]) -> Vec<Chunk> {
    assert_eq!(&bytes[..8], &PNG_SIGNATURE);
    let mut pos = 8;
    let mut out = Vec::new();
    while pos < bytes.len() {
        let len = u32::from_be_bytes(bytes[pos..pos + 4].try_into().unwrap()) as usize;
        let kind: [u8; 4] = bytes[pos + 4..pos + 8].try_into().unwrap();
        let data = bytes[pos + 8..pos + 8 + len].to_vec();
        let crc = u32::from_be_bytes(bytes[pos + 8 + len..pos + 12 + len].try_into().unwrap());
        assert_eq!(
            crc,
            crate::record_apng_chunks::crc32_parts(&[&kind, &data]),
            "bad CRC for {:?}",
            std::str::from_utf8(&kind)
        );
        out.push(Chunk { kind, data });
        pos += 12 + len;
    }
    assert_eq!(pos, bytes.len());
    out
}

fn gradient_frame(w: usize, h: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for x in 0..w {
            let r = ((x * 4 + y) & 0xFF) as u8;
            let g = ((y * 4 + x / 2) & 0xFF) as u8;
            let b = (((x * 3) ^ (y * 5)) & 0xFF) as u8;
            out.extend_from_slice(&[b, g, r, 255]);
        }
    }
    out
}

fn paint_patch(buf: &mut [u8], canvas_w: usize, x0: usize, y0: usize, size: usize, rgb: [u8; 3]) {
    for y in y0..y0 + size {
        for x in x0..x0 + size {
            let i = (y * canvas_w + x) * 4;
            buf[i] = rgb[2];
            buf[i + 1] = rgb[1];
            buf[i + 2] = rgb[0];
            buf[i + 3] = 255;
        }
    }
}

#[test]
fn true_color_incremental_apng_merges_stationary_frames_and_decodes_bit_exact() {
    let stop = AtomicBool::new(false);
    let (w, h) = (96usize, 96usize);
    let f0 = gradient_frame(w, h);
    let unique_colors: HashSet<[u8; 3]> = f0.chunks_exact(4).map(|p| [p[2], p[1], p[0]]).collect();
    assert!(
        unique_colors.len() > 4096,
        "must test true-color >256 colors"
    );

    let mut f1 = f0.clone();
    paint_patch(&mut f1, w, 12, 18, 8, [250, 40, 10]);
    let mut f2 = f1.clone();
    paint_patch(&mut f2, w, 64, 52, 8, [20, 220, 180]);

    let mut enc = Apng::start(
        Cursor::new(Vec::new()),
        [w as u16, h as u16],
        1 << 20,
        &stop,
    )
    .unwrap()
    .frame(f0.clone().into(), 40)
    .unwrap()
    .frame(f1.clone().into(), 30)
    .unwrap();
    // Five identical stationary frames must merge into frame 1's fcTL delay.
    for _ in 0..5 {
        enc = enc.frame(f1.clone().into(), 25).unwrap();
    }
    let data = enc
        .frame(f2.clone().into(), 60)
        .unwrap()
        .finish()
        .unwrap()
        .into_inner();

    let chunks = parse_chunks(&data);
    assert_eq!(&chunks.first().unwrap().kind, b"IHDR");
    assert_eq!(&chunks[0].data[8..], &[8, 2, 0, 0, 0]);
    assert_eq!(&chunks[1].kind, b"acTL");
    assert_eq!(&chunks[2].kind, b"fcTL");
    assert_eq!(&chunks[3].kind, b"IDAT");
    assert_eq!(&chunks.last().unwrap().kind, b"IEND");
    let actl = chunks.iter().find(|c| &c.kind == b"acTL").unwrap();
    assert_eq!(u32::from_be_bytes(actl.data[0..4].try_into().unwrap()), 3);

    let fctls: Vec<&Chunk> = chunks.iter().filter(|c| &c.kind == b"fcTL").collect();
    let fdats: Vec<&Chunk> = chunks.iter().filter(|c| &c.kind == b"fdAT").collect();
    assert_eq!(
        fctls.len(),
        3,
        "stationary frames must merge without extra fcTL"
    );
    assert!(fdats.len() >= 2);
    for (seq, chunk) in chunks
        .iter()
        .filter(|c| matches!(&c.kind, b"fcTL" | b"fdAT"))
        .enumerate()
    {
        assert_eq!(&chunk.data[..4], &(seq as u32).to_be_bytes());
    }
    assert_eq!(&fctls[0].data[12..20], &[0; 8]);

    let mut dec = png::Decoder::new(Cursor::new(&data)).read_info().unwrap();
    let mut canvas = vec![0u8; w * h * 3];
    let mut scratch = vec![0u8; dec.output_buffer_size().unwrap()];
    let expected = [(&f0, 40u16), (&f1, 155u16), (&f2, 60u16)];
    for (idx, (fctl, (exp_bgra, exp_delay))) in fctls.iter().zip(expected).enumerate() {
        let info = dec.next_frame(&mut scratch).unwrap();
        let fw = u32::from_be_bytes(fctl.data[4..8].try_into().unwrap()) as usize;
        let fh = u32::from_be_bytes(fctl.data[8..12].try_into().unwrap()) as usize;
        let fx = u32::from_be_bytes(fctl.data[12..16].try_into().unwrap()) as usize;
        let fy = u32::from_be_bytes(fctl.data[16..20].try_into().unwrap()) as usize;
        let delay = u16::from_be_bytes(fctl.data[20..22].try_into().unwrap());
        assert_eq!(&fctl.data[22..], &[3, 232, 0, 0]);
        assert_eq!(delay, exp_delay, "frame {idx} delay");
        assert_eq!((info.width as usize, info.height as usize), (fw, fh));
        for row in 0..fh {
            let src = &scratch[row * fw * 3..(row + 1) * fw * 3];
            let dst_off = ((fy + row) * w + fx) * 3;
            canvas[dst_off..dst_off + fw * 3].copy_from_slice(src);
        }
        for (rgb, bgra) in canvas.chunks_exact(3).zip(exp_bgra.chunks_exact(4)) {
            assert_eq!(
                rgb,
                &[bgra[2], bgra[1], bgra[0]],
                "frame {idx} pixel mismatch"
            );
        }
    }
    assert!(data.len() < f0.len(), "incremental APNG must stay compact");
}

#[test]
fn wide_entropy_stream_uses_multiple_chunks_and_surfaces_output_quota() {
    let stop = AtomicBool::new(false);
    let (w, h) = (256usize, 192usize);
    let mut random = 1u32;
    let mut noisy = || -> Vec<u8> {
        (0..w * h)
            .flat_map(|_| {
                random ^= random << 13;
                random ^= random >> 17;
                random ^= random << 5;
                let [b, g, r, _] = random.to_le_bytes();
                [b, g, r, 255]
            })
            .collect()
    };
    let frames = [noisy(), noisy()];
    let cancel = AtomicBool::new(false);
    let mut emitted = 0;
    let error = stream::compress(
        &frames[0],
        w as u16,
        Rect {
            x: 0,
            y: 0,
            width: w as u16,
            height: h as u16,
        },
        &cancel,
        |_| {
            emitted += 1;
            cancel.store(true, Ordering::Release);
            Ok(())
        },
    )
    .unwrap_err();
    assert!(emitted > 0);
    assert!(error.to_string().contains("recording cancelled"));
    let make =
        |quota| Apng::start(Cursor::new(Vec::new()), [w as u16, h as u16], quota, &stop).unwrap();
    let Err(error) = make(100_000).frame(frames[0].clone().into(), 20) else {
        panic!("chunk output must enforce the quota");
    };
    assert!(error.to_string().contains("APNG output quota exceeded"));
    let data = make(1_000_000)
        .frame(frames[0].clone().into(), 20)
        .unwrap()
        .frame(frames[1].clone().into(), 20)
        .unwrap()
        .finish()
        .unwrap()
        .into_inner();
    let chunks = parse_chunks(&data);
    assert!(chunks.iter().filter(|c| &c.kind == b"IDAT").count() > 1);
    assert!(chunks.iter().filter(|c| &c.kind == b"fdAT").count() > 1);
    for (kind, prefix) in [(b"IDAT", 0), (b"fdAT", 4)] {
        let sizes: Vec<_> = chunks
            .iter()
            .filter(|chunk| &chunk.kind == kind)
            .map(|chunk| chunk.data.len() - prefix)
            .collect();
        assert!(sizes.iter().all(|&size| size > 0 && size <= stream::CHUNK));
        assert!(sizes[..sizes.len() - 1]
            .iter()
            .all(|&size| size == stream::CHUNK));
    }
    // Prove the actual exported chunks pass Otter's stricter playback index,
    // not only the external PNG decoder.
    let encoded = crate::anim_encoded::Encoded::Memory(data.clone().into());
    let index = crate::anim_apng_index::Index::new(&encoded, &|| false).unwrap();
    assert_eq!(index.size, [w as u32, h as u32]);
    assert_eq!(index.frames.len(), 2);
    let mut reader = png::Decoder::new(Cursor::new(data)).read_info().unwrap();
    let mut output = vec![0; w * h * 3];
    for expected in frames {
        reader.next_frame(&mut output).unwrap();
        for (actual, bgra) in output.chunks_exact(3).zip(expected.chunks_exact(4)) {
            assert_eq!(actual, &[bgra[2], bgra[1], bgra[0]]);
        }
    }
}

#[test]
fn recording_chunk_size_fits_playback_index_at_full_output_budget() {
    let full_blocks = (5u64 << 30) / stream::CHUNK as u64;
    let controls_and_tails = 2 * crate::anim_sequence::MAX_FRAMES as u64 + 3;
    assert!(full_blocks + controls_and_tails <= crate::anim_apng_index::MAX_CHUNKS as u64);
}

#[test]
fn splits_long_stationary_holds_and_rejects_invalid_inputs_and_cancel() {
    let stop = AtomicBool::new(false);
    let px: Pixels = [12, 34, 56, 255].repeat(4).into();
    let bytes = Apng::start(Cursor::new(Vec::new()), [2, 2], 65536, &stop)
        .unwrap()
        .frame(px.clone(), 40_000)
        .unwrap()
        .frame(px, 40_000)
        .unwrap()
        .finish()
        .unwrap()
        .into_inner();
    let chunks = parse_chunks(&bytes);
    let fctls: Vec<u16> = chunks
        .iter()
        .filter(|c| &c.kind == b"fcTL")
        .map(|c| u16::from_be_bytes(c.data[20..22].try_into().unwrap()))
        .collect();
    assert_eq!(fctls, [65_535, 14_465]);

    assert!(Apng::start(Cursor::new(vec![1]), [2, 2], 1024, &stop).is_err());
    assert!(Apng::start(Cursor::new(Vec::new()), [0, 2], 1024, &stop).is_err());
    assert!(Apng::start(Cursor::new(Vec::new()), [2, 2], 1024, &stop)
        .unwrap()
        .finish()
        .is_err());
    assert!(Apng::start(Cursor::new(Vec::new()), [2, 2], 1024, &stop)
        .unwrap()
        .frame(vec![1, 2, 3, 128].repeat(4).into(), 20)
        .is_err());
    assert!(Apng::start(Cursor::new(Vec::new()), [2, 2], 1024, &stop)
        .unwrap()
        .frame(vec![1, 2, 3, 255].repeat(4).into(), 0)
        .is_err());
    assert!(Apng::start(Cursor::new(Vec::new()), [2, 2], 40, &stop).is_err());

    let cancel_enc = Apng::start(Cursor::new(Vec::new()), [2, 2], 4096, &stop)
        .unwrap()
        .frame(vec![1, 2, 3, 255].repeat(4).into(), 20)
        .unwrap();
    stop.store(true, Ordering::Release);
    assert!(cancel_enc.finish().is_err());
}
