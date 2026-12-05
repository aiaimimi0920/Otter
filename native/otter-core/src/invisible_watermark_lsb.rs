//! Keyed pseudo-random spatial LSB steganography on opaque green-channel pixels.
//! Channel index 1 (Green) is invariant across BGRA and RGBA lossless codecs.
use super::{permute, Error};

const DOMAIN: &[u8] = b"LSB-G1";

fn opaque_pixels(pixels: &[u8]) -> Vec<usize> {
    (0..pixels.len() / 4)
        .filter(|&i| pixels[i * 4 + 3] == 255)
        .collect()
}

pub(super) fn embed(pixels: &mut [u8], bits: &[u8], key: &str) -> Result<(), Error> {
    let slots = opaque_pixels(pixels);
    if slots.len() < bits.len() {
        return Err(Error::ImageTooSmall);
    }
    let order = permute(slots.len(), key, DOMAIN);
    for (idx, &pix) in order.iter().enumerate() {
        let bit = bits[idx % bits.len()] & 1;
        let green = &mut pixels[pix * 4 + 1];
        *green = (*green & !1) | bit;
    }
    Ok(())
}

pub(super) fn extract(pixels: &[u8], key: &str) -> Option<Vec<f32>> {
    let slots = opaque_pixels(pixels);
    if slots.len() < 56 {
        return None;
    }
    let order = permute(slots.len(), key, DOMAIN);
    let mut votes = Vec::with_capacity(order.len());
    for pix in order {
        let bit = pixels[pix * 4 + 1] & 1;
        votes.push(if bit == 1 { 1.0 } else { -1.0 });
    }
    Some(votes)
}
