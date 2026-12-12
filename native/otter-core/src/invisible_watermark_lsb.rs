//! Keyed pseudo-random spatial LSB steganography on opaque green-channel pixels.
//! Channel index 1 (Green) is invariant across BGRA and RGBA lossless codecs.
use super::{decode_votes, shuffle, Algorithm, Detection, Error};

const DOMAIN: &[u8] = b"LSB-G1";

fn opaque_count(pixels: &[u8]) -> usize {
    pixels.chunks_exact(4).filter(|p| p[3] == 255).count()
}

fn write_bits<T>(
    pixels: &mut [u8],
    bits: &[u8],
    key: &str,
    mut carriers: Vec<T>,
    index: impl Fn(T) -> usize,
) {
    shuffle(&mut carriers, key, DOMAIN);
    for (idx, pixel) in carriers.into_iter().enumerate() {
        let green = &mut pixels[index(pixel) * 4 + 1];
        *green = (*green & !1) | (bits[idx % bits.len()] & 1);
    }
}

pub(super) fn embed(pixels: &mut [u8], bits: &[u8], key: &str) -> Result<(), Error> {
    let count = opaque_count(pixels);
    if count < bits.len() {
        return Err(Error::ImageTooSmall);
    }
    // A carrier is an absolute pixel index, not its rank among opaque pixels.
    // Keep the wider path for inputs outside the desktop image size limits.
    let total = pixels.len() / 4;
    let opaque = (0..total).filter(|&i| pixels[i * 4 + 3] == 255);
    if let Ok(n) = u32::try_from(total) {
        let mut carriers = Vec::with_capacity(count);
        if count == total {
            carriers.extend(0..n);
        } else {
            carriers.extend(opaque.map(|i| i as u32));
        }
        write_bits(pixels, bits, key, carriers, |i| i as usize);
    } else {
        let mut carriers = Vec::with_capacity(count);
        carriers.extend(opaque);
        write_bits(pixels, bits, key, carriers, |i| i);
    }
    Ok(())
}

pub(super) fn detect(pixels: &[u8], key: &str) -> Option<Detection> {
    let count = opaque_count(pixels);
    if count < 56 {
        return None;
    }
    let vote = |bit: u8| if bit & 1 == 1 { 1.0 } else { -1.0 };
    if count == pixels.len() / 4 {
        let mut votes: Vec<_> = pixels.chunks_exact(4).map(|p| vote(p[1])).collect();
        shuffle(&mut votes, key, DOMAIN);
        return decode_votes(&votes, Algorithm::Lsb, key);
    }
    // Pair each opaque bit with the bit at its raw rank for early mixed-alpha
    // marks. Both travel through the same shuffle, without storing two maps.
    let mut pairs = Vec::with_capacity(count);
    for (rank, p) in pixels.chunks_exact(4).filter(|p| p[3] == 255).enumerate() {
        pairs.push((p[1] & 1) | ((pixels[rank * 4 + 1] & 1) << 1));
    }
    shuffle(&mut pairs, key, DOMAIN);
    let mut votes: Vec<_> = pairs.iter().map(|&pair| vote(pair)).collect();
    if let Some(hit) = decode_votes(&votes, Algorithm::Lsb, key) {
        return Some(hit);
    }
    for (value, pair) in votes.iter_mut().zip(pairs) {
        *value = vote(pair >> 1);
    }
    decode_votes(&votes, Algorithm::Lsb, key)
}
