//! Blind/steganographic image watermarks (DCT mid-band, Haar DWT subband, keyed LSB)
//! operating on 32bpp premultiplied BGRA/RGBA buffers without Win32 coupling.
use ring::digest::{digest, SHA256};
use serde::Serialize;

#[path = "invisible_watermark_dct.rs"]
mod dct;
#[path = "invisible_watermark_dwt.rs"]
mod dwt;
#[path = "invisible_watermark_lsb.rs"]
mod lsb;
#[cfg(test)]
#[path = "invisible_watermark_tests.rs"]
mod tests;

pub const MAX_PAYLOAD_BYTES: usize = 64;
pub const MAX_KEY_UNITS: usize = 128;
const MAGIC_0: u8 = 0x4F; // 'O'
const MAGIC_1: u8 = 0x54; // 'T'
const HEADER_BYTES: usize = 6;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Algorithm {
    #[default]
    Dct,
    Dwt,
    Lsb,
}
crate::impl_json_enum! {
    for Algorithm { "dct" => Dct, "dwt" => Dwt, "lsb" => Lsb }
}

impl Algorithm {
    pub fn code(self) -> &'static str {
        match self {
            Self::Dct => "DCT",
            Self::Dwt => "DWT",
            Self::Lsb => "LSB",
        }
    }
    pub fn from_index(index: usize) -> Self {
        match index {
            1 => Self::Dwt,
            2 => Self::Lsb,
            _ => Self::Dct,
        }
    }
    pub fn index(self) -> usize {
        match self {
            Self::Dct => 0,
            Self::Dwt => 1,
            Self::Lsb => 2,
        }
    }
    fn tag(self) -> u8 {
        0x10 | (self.index() as u8)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Strength {
    Gentle,
    #[default]
    Standard,
    Robust,
}
crate::impl_json_enum! {
    for Strength { "gentle" => Gentle, "standard" => Standard, "robust" => Robust }
}

impl Strength {
    pub fn from_index(index: usize) -> Self {
        match index {
            0 => Self::Gentle,
            2 => Self::Robust,
            _ => Self::Standard,
        }
    }
    pub fn index(self) -> usize {
        match self {
            Self::Gentle => 0,
            Self::Standard => 1,
            Self::Robust => 2,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Config {
    pub enabled: bool,
    pub algorithm: Algorithm,
    pub strength: Strength,
    pub pattern: String,
    pub key: String,
}
crate::impl_json_object! {
    for Config (allow_unknown) {
        def "enabled" => enabled: bool,
        def "algorithm" => algorithm: Algorithm,
        def "strength" => strength: Strength,
        def "pattern" => pattern: String [default default_pattern()],
        def "key" => key: String,
    }
}

fn default_pattern() -> String {
    "Otter|{date}|{time}".into()
}

impl Default for Config {
    fn default() -> Self {
        Self {
            enabled: false,
            algorithm: Algorithm::Dct,
            strength: Strength::Standard,
            pattern: default_pattern(),
            key: String::new(),
        }
    }
}

impl Config {
    pub fn valid(&self) -> bool {
        crate::watermark_text::validate(&self.pattern).is_ok()
            && self.key.encode_utf16().count() <= MAX_KEY_UNITS
            && !self.key.chars().any(char::is_control)
    }
    /// Upgrade LSB to DCT automatically when exporting to a lossy codec (JPEG / lossy WebP).
    pub fn effective_algorithm(&self, lossy_format: bool) -> Algorithm {
        if lossy_format && self.algorithm == Algorithm::Lsb {
            Algorithm::Dct
        } else {
            self.algorithm
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Detection {
    pub algorithm: Algorithm,
    pub payload: String,
    pub confidence: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    EmptyPayload,
    InvalidKey,
    BufferMismatch,
    ImageTooSmall,
}

fn crc16(bytes: &[u8]) -> u16 {
    let mut crc = 0xFFFFu16;
    for &b in bytes {
        crc ^= u16::from(b) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x1021
            } else {
                crc << 1
            };
        }
    }
    crc
}

fn keystream(key: &str, alg: Algorithm, len: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(len);
    let mut counter = 0u32;
    while out.len() < len {
        let mut msg = Vec::with_capacity(32 + key.len());
        msg.extend_from_slice(b"Otter.IWM.Mask.v1\0");
        msg.push(alg.tag());
        msg.extend_from_slice(key.as_bytes());
        msg.extend_from_slice(&counter.to_le_bytes());
        let block = digest(&SHA256, &msg);
        let take = (len - out.len()).min(block.as_ref().len());
        out.extend_from_slice(&block.as_ref()[..take]);
        counter = counter.wrapping_add(1);
    }
    out
}

// The v1 byte stream and descending swaps are part of the on-image format.
// Shuffle the actual carriers instead of allocating a second index table.
fn shuffle<T>(carriers: &mut [T], key: &str, domain: &[u8]) {
    if carriers.len() <= 1 {
        return;
    }
    let mut msg = Vec::with_capacity(32 + domain.len() + key.len());
    msg.extend_from_slice(b"Otter.IWM.Perm.v1\0");
    msg.extend_from_slice(domain);
    msg.push(0);
    msg.extend_from_slice(key.as_bytes());
    let prefix = msg.len();
    let mut pool = [0u8; 32];
    let mut offset = 32usize;
    let mut block = 0u32;
    for i in (1..carriers.len()).rev() {
        if offset + 8 > 32 {
            msg.truncate(prefix);
            msg.extend_from_slice(&block.to_le_bytes());
            pool.copy_from_slice(digest(&SHA256, &msg).as_ref());
            offset = 0;
            block = block.wrapping_add(1);
        }
        let rand = u64::from_le_bytes(pool[offset..offset + 8].try_into().unwrap());
        offset += 8;
        let j = (rand % (i as u64 + 1)) as usize;
        carriers.swap(i, j);
    }
}

// DCT and DWT both use complete, row-major blocks with the same alpha floor.
// Store one byte offset per eligible block, not a coordinate pair and an index.
fn opaque_starts<const SIDE: usize>(pixels: &[u8], width: usize, height: usize) -> Vec<usize> {
    if width < SIDE || height < SIDE {
        return Vec::new();
    }
    let mut starts = Vec::with_capacity((width / SIDE) * (height / SIDE));
    for by in 0..height / SIDE {
        for bx in 0..width / SIDE {
            let start = (by * width + bx) * SIDE * 4;
            let solid = (0..SIDE).all(|dy| {
                let row = start + dy * width * 4;
                (0..SIDE).all(|dx| pixels[row + dx * 4 + 3] >= 245)
            });
            if solid {
                starts.push(start);
            }
        }
    }
    starts
}

fn truncate_utf8(payload: &str) -> &[u8] {
    let trimmed = payload.trim();
    if trimmed.len() <= MAX_PAYLOAD_BYTES {
        return trimmed.as_bytes();
    }
    let mut end = MAX_PAYLOAD_BYTES;
    while end > 0 && !trimmed.is_char_boundary(end) {
        end -= 1;
    }
    &trimmed.as_bytes()[..end]
}

fn pack_bits(payload: &str, alg: Algorithm, key: &str) -> Result<Vec<u8>, Error> {
    if key.encode_utf16().count() > MAX_KEY_UNITS || key.chars().any(char::is_control) {
        return Err(Error::InvalidKey);
    }
    let body = truncate_utf8(payload);
    if body.is_empty() {
        return Err(Error::EmptyPayload);
    }
    let crc = crc16(body);
    let mut packet = Vec::with_capacity(HEADER_BYTES + body.len());
    packet.extend_from_slice(&[
        MAGIC_0,
        MAGIC_1,
        alg.tag(),
        body.len() as u8,
        (crc >> 8) as u8,
        crc as u8,
    ]);
    packet.extend_from_slice(body);
    let mask = keystream(key, alg, packet.len());
    for (b, m) in packet.iter_mut().zip(mask) {
        *b ^= m;
    }
    let mut bits = Vec::with_capacity(packet.len() * 8);
    for byte in packet {
        for shift in (0..8).rev() {
            bits.push((byte >> shift) & 1);
        }
    }
    Ok(bits)
}

// Sum the same contiguous part of each repetition in carrier order. A truncated
// final copy contributes just its available votes, as in the v1 modulo fold.
fn fold_segment(sums: &mut [f32], votes: &[f32], stride: usize) {
    for copy in votes.chunks(stride) {
        for (sum, &v) in sums.iter_mut().zip(copy) {
            *sum += v;
        }
    }
}

fn vote_byte(bits: &[f32]) -> u8 {
    bits.iter()
        .fold(0, |byte, &sum| (byte << 1) | u8::from(sum >= 0.0))
}

pub(super) fn decode_votes(votes: &[f32], alg: Algorithm, key: &str) -> Option<Detection> {
    let min_bits = (HEADER_BYTES + 1) * 8;
    if votes.len() < min_bits {
        return None;
    }
    let abs_sum = votes.iter().map(|v| v.abs()).sum::<f32>();
    if abs_sum <= f32::EPSILON {
        return None;
    }
    let mask_full = keystream(key, alg, HEADER_BYTES + MAX_PAYLOAD_BYTES);
    let mut best: Option<Detection> = None;
    const PREFIX_BYTES: usize = HEADER_BYTES - 2; // The last two header bytes hold the CRC.
    const PREFIX_BITS: usize = PREFIX_BYTES * 8;
    for body_len in 1..=MAX_PAYLOAD_BYTES {
        let total_bits = (HEADER_BYTES + body_len) * 8;
        if votes.len() < total_bits {
            break;
        }
        // Most lengths fail the fixed prefix. Check all its repetitions before
        // touching the CRC or payload, without sampling or changing tie votes.
        let mut prefix = [0.0; PREFIX_BITS];
        fold_segment(&mut prefix, votes, total_bits);
        if prefix
            .chunks_exact(8)
            .zip(&mask_full)
            .map(|(bits, mask)| vote_byte(bits) ^ mask)
            .ne([MAGIC_0, MAGIC_1, alg.tag(), body_len as u8])
        {
            continue;
        }
        let mut rest = vec![0.0; total_bits - PREFIX_BITS];
        fold_segment(&mut rest, &votes[PREFIX_BITS..], total_bits);
        let mut bytes = [0; 2 + MAX_PAYLOAD_BYTES];
        for (i, bits) in rest.chunks_exact(8).enumerate() {
            bytes[i] = vote_byte(bits) ^ mask_full[PREFIX_BYTES + i];
        }
        let expected_crc = u16::from_be_bytes([bytes[0], bytes[1]]);
        let body = &bytes[2..2 + body_len];
        if crc16(body) != expected_crc {
            continue;
        }
        let Ok(text) = std::str::from_utf8(body) else {
            continue;
        };
        if text.is_empty() || text.chars().any(char::is_control) {
            continue;
        }
        let agree = prefix.iter().chain(&rest).map(|v| v.abs()).sum::<f32>();
        let confidence = (agree / abs_sum).clamp(0.5, 1.0);
        if best.as_ref().is_none_or(|b| confidence > b.confidence) {
            best = Some(Detection {
                algorithm: alg,
                payload: text.to_owned(),
                confidence,
            });
        }
    }
    best
}

pub fn embed_bgra(
    pixels: &mut [u8],
    width: u32,
    height: u32,
    payload: &str,
    alg: Algorithm,
    strength: Strength,
    key: &str,
) -> Result<(), Error> {
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or(Error::BufferMismatch)?;
    if pixels.len() != expected {
        return Err(Error::BufferMismatch);
    }
    let bits = pack_bits(payload, alg, key)?;
    match alg {
        Algorithm::Dct => dct::embed(
            pixels,
            width as usize,
            height as usize,
            &bits,
            strength,
            key,
        ),
        Algorithm::Dwt => dwt::embed(
            pixels,
            width as usize,
            height as usize,
            &bits,
            strength,
            key,
        ),
        Algorithm::Lsb => lsb::embed(pixels, &bits, key),
    }
}

pub fn detect_bgra(pixels: &[u8], width: u32, height: u32, key: &str) -> Option<Detection> {
    detect_bgra_with_cancel(pixels, width, height, key, || false)
}

// Only the quantization step depends on strength. Drop the carrier table before
// allocating scratch votes, then release both buffers before the next algorithm.
fn frequency_candidates(
    alg: Algorithm,
    key: &str,
    stopped: &impl Fn() -> bool,
    extract: impl FnOnce() -> Vec<f32>,
    step_size: fn(Strength) -> f32,
) -> Option<[Option<Detection>; 3]> {
    if stopped() {
        return None;
    }
    let diffs = extract();
    let mut votes = Vec::with_capacity(diffs.len());
    let mut hits = [None, None, None];
    let strengths = [Strength::Standard, Strength::Robust, Strength::Gentle];
    for (i, strength) in strengths.into_iter().enumerate() {
        if i != 0 && stopped() {
            return None;
        }
        let step = step_size(strength);
        votes.clear();
        votes.extend(
            diffs
                .iter()
                .map(|&value| -(value * std::f32::consts::PI * 2.0 / step).cos()),
        );
        hits[i] = decode_votes(&votes, alg, key);
    }
    Some(hits)
}

fn best_detection(
    dct: [Option<Detection>; 3],
    dwt: [Option<Detection>; 3],
    lsb: Option<Detection>,
) -> Option<Detection> {
    // max_by takes the last equal score. Preserve v1's interleaved tie order.
    dct.into_iter()
        .zip(dwt)
        .flat_map(|(a, b)| [a, b])
        .flatten()
        .chain(lsb)
        .max_by(|a, b| a.confidence.total_cmp(&b.confidence))
}

/// Check cancellation between extraction passes without changing the carrier order.
pub fn detect_bgra_with_cancel(
    pixels: &[u8],
    width: u32,
    height: u32,
    key: &str,
    stopped: impl Fn() -> bool,
) -> Option<Detection> {
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4))?;
    if pixels.len() != expected
        || key.encode_utf16().count() > MAX_KEY_UNITS
        || key.chars().any(char::is_control)
    {
        return None;
    }
    let (w, h) = (width as usize, height as usize);
    let dct = frequency_candidates(
        Algorithm::Dct,
        key,
        &stopped,
        || dct::differences(pixels, w, h, key),
        dct::step_size,
    )?;
    let dwt = frequency_candidates(
        Algorithm::Dwt,
        key,
        &stopped,
        || dwt::differences(pixels, w, h, key),
        dwt::step_size,
    )?;
    if stopped() {
        return None;
    }
    let lsb = lsb::detect(pixels, key);
    if stopped() {
        return None;
    }
    best_detection(dct, dwt, lsb)
}

/// Render a high-contrast ×`gain` carrier diagnostic map in 32bpp PBGRA for the detector lens UI.
pub fn residual_map_bgra(original: &[u8], embedded: &[u8], gain: u8) -> Vec<u8> {
    let len = original.len().min(embedded.len()) & !3;
    let mut out = vec![0u8; len];
    let g = u32::from(gain.max(1));
    for i in (0..len).step_by(4) {
        let db = u32::from(original[i].abs_diff(embedded[i]));
        let dg = u32::from(original[i + 1].abs_diff(embedded[i + 1]));
        let dr = u32::from(original[i + 2].abs_diff(embedded[i + 2]));
        let energy = ((db + dg * 2 + dr) * g / 2).min(255) as u8;
        // Dark forest base (#0B120D) highlighted with Otter electric lime (#D9FF38) on carrier energy.
        out[i] = 13u8.saturating_add((u16::from(energy) * 56 / 255) as u8);
        out[i + 1] = 18u8.saturating_add(energy);
        out[i + 2] = 11u8.saturating_add((u16::from(energy) * 217 / 255) as u8);
        out[i + 3] = 255;
    }
    out
}
