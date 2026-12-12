//! A signed, flattened PNG can carry an explicitly previewed UTF-8 text card.
//! Never read arbitrary PNG comments, inflate metadata, or infer text via OCR.
use super::{accept::MAX_PNG, sender::Error};
use crate::pixels::Pixels;

const HEADER: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";
const INSERT: usize = 33; // PNG signature and the complete 13-byte IHDR.
const PREFIX: &[u8] = b"Otter-Snapshot-Text-v1\0\0\0\0\0";
const MAX_TEXT: usize = 8192;

pub(crate) fn allowed(text: &str) -> bool {
    text.len() <= MAX_TEXT
        && !text.trim().is_empty()
        && !text.chars().any(|ch| {
            (ch.is_control() && !matches!(ch, '\n' | '\r' | '\t'))
                || matches!(ch, '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
        })
}

// Only the bounded uncompressed iTXt chunk uses this PNG polynomial. WIC
// validates the actual image; the envelope digest binds the complete PNG.
fn crc(data: &[u8]) -> u32 {
    let mut value = !0u32;
    for byte in data {
        value ^= u32::from(*byte);
        for _ in 0..8 {
            value = (value >> 1) ^ (0xedb88320 & 0u32.wrapping_sub(value & 1));
        }
    }
    !value
}

pub(crate) fn attach(png: &[u8], text: &str) -> Result<Pixels, Error> {
    if !allowed(text) || !png.starts_with(HEADER) || png.len() <= INSERT || png.len() > MAX_PNG {
        return Err(Error::Snapshot);
    }
    let payload = PREFIX.len() + text.len();
    let total = png.len() + 12 + payload;
    if total > MAX_PNG {
        return Err(Error::Limit);
    }
    let mut lease = crate::pixels::reserve(total).ok_or(Error::Limit)?;
    let mut out = Vec::new();
    out.try_reserve_exact(total).map_err(|_| Error::Limit)?;
    if !lease.grow_to(out.capacity()) {
        return Err(Error::Limit);
    }
    out.extend_from_slice(&png[..INSERT]);
    out.extend_from_slice(&(payload as u32).to_be_bytes());
    out.extend_from_slice(b"iTXt");
    out.extend_from_slice(PREFIX);
    out.extend_from_slice(text.as_bytes());
    let checksum = crc(&out[INSERT + 4..]);
    out.extend_from_slice(&checksum.to_be_bytes());
    out.extend_from_slice(&png[INSERT..]);
    if read(&out) != Some(text) {
        return Err(Error::Snapshot);
    }
    Ok(Pixels::from_reserved(out, lease))
}

/// Caller supplies the exact, digest-verified first revision, not an exported
/// image or the base pixels of a subsequently edited document.
pub(crate) fn read(png: &[u8]) -> Option<&str> {
    if !png.starts_with(HEADER) || png.len() > MAX_PNG {
        return None;
    }
    let chunk = png.get(INSERT..)?;
    let size = u32::from_be_bytes(chunk.get(..4)?.try_into().ok()?) as usize;
    if size > PREFIX.len() + MAX_TEXT || chunk.get(4..8)? != b"iTXt" {
        return None;
    }
    let content = chunk.get(8..8 + size)?.strip_prefix(PREFIX)?;
    let checksum = chunk.get(8 + size..12 + size)?;
    if checksum != crc(&chunk[4..8 + size]).to_be_bytes() {
        return None;
    }
    let text = std::str::from_utf8(content).ok()?;
    // Reject ambiguous payloads (including duplicate iTXt), malformed chunk
    // boundaries and trailing bytes, without scanning or allocating pixel data.
    let mut rest = chunk.get(12 + size..)?;
    let mut image = false;
    for _ in 0..4096 {
        let length = u32::from_be_bytes(rest.get(..4)?.try_into().ok()?) as usize;
        match rest.get(4..8)? {
            b"IHDR" | b"iTXt" | b"tEXt" | b"zTXt" => return None,
            b"IDAT" => image = true,
            b"IEND" => {
                return (image && length == 0 && rest.len() == 12 && allowed(text)).then_some(text)
            }
            _ => {}
        }
        rest = rest.get(length.checked_add(12)?..)?;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_card_rejects_tampering_duplicates_and_unsafe_text() {
        assert_eq!(crc(b"123456789"), 0xcbf43926);
        let png = crate::projection_delivery::accept::tests::png();
        let value = "中文 🦦\n\tcode";
        let packet = attach(&png, value).unwrap();
        assert_eq!(read(&packet), Some(value));
        assert_eq!(read(&png), None);
        assert!(attach(&packet, value).is_err());
        let mut bad = packet.to_vec();
        bad[INSERT + 8 + PREFIX.len()] ^= 1;
        assert_eq!(read(&bad), None);
        bad[INSERT..INSERT + 4].copy_from_slice(&u32::MAX.to_be_bytes());
        assert_eq!(read(&bad), None);
        assert_eq!(read(&packet[..packet.len() - 1]), None);
        for rejected in [" ", "a\0b", "a\u{202e}b", &"x".repeat(MAX_TEXT + 1)] {
            assert!(attach(&png, rejected).is_err());
        }
    }
}
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "projection_snapshot_card_tests.rs"]
mod flow;
