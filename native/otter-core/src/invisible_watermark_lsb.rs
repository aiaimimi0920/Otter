//! Keyed pseudo-random spatial LSB steganography on opaque green-channel pixels.
//! Channel index 1 (Green) is invariant across BGRA and RGBA lossless codecs.
use super::{decode_votes, permute, Algorithm, Detection, Error};

const DOMAIN: &[u8] = b"LSB-G1";

fn opaque_pixels(pixels: &[u8]) -> Option<Vec<usize>> {
    let mut chunks = pixels.chunks_exact(4);
    let first_gap = chunks.position(|pixel| pixel[3] != 255)?;
    // Fully opaque captures use identity slots and need no extra pixel table.
    Some(
        (0..first_gap)
            .chain(
                chunks
                    .enumerate()
                    .filter(|(_, pixel)| pixel[3] == 255)
                    .map(|(i, _)| first_gap + 1 + i),
            )
            .collect(),
    )
}

fn carrier(slots: Option<&[usize]>, slot: usize) -> usize {
    slots.map_or(slot, |pixels| pixels[slot])
}

pub(super) fn embed(pixels: &mut [u8], bits: &[u8], key: &str) -> Result<(), Error> {
    let slots = opaque_pixels(pixels);
    let slots = slots.as_deref();
    let count = slots.map_or(pixels.len() / 4, <[usize]>::len);
    if count < bits.len() {
        return Err(Error::ImageTooSmall);
    }
    let order = permute(count, key, DOMAIN);
    for (idx, slot) in order.into_iter().enumerate() {
        let bit = bits[idx % bits.len()] & 1;
        let green = &mut pixels[carrier(slots, slot) * 4 + 1];
        *green = (*green & !1) | bit;
    }
    Ok(())
}

pub(super) fn detect(pixels: &[u8], key: &str) -> Option<Detection> {
    let slots = opaque_pixels(pixels);
    let slots = slots.as_deref();
    let count = slots.map_or(pixels.len() / 4, <[usize]>::len);
    if count < 56 {
        return None;
    }
    let order = permute(count, key, DOMAIN);
    let vote = |pix: usize| {
        if pixels[pix * 4 + 1] & 1 == 1 {
            1.0
        } else {
            -1.0
        }
    };
    let mut votes: Vec<_> = order
        .iter()
        .map(|&slot| vote(carrier(slots, slot)))
        .collect();
    let result = decode_votes(&votes, Algorithm::Lsb, key);
    if result.is_some() || slots.is_none() {
        return result;
    }
    // Early internal builds used the opaque count but read the permuted
    // indices directly. Keep reading those marks without writing new ones.
    for (value, pix) in votes.iter_mut().zip(order) {
        *value = vote(pix);
    }
    decode_votes(&votes, Algorithm::Lsb, key)
}
