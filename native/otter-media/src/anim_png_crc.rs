//! CRC conversion from fdAT to synthesized IDAT without scanning compressed data on open.
use crate::record_apng_chunks::crc32_parts;
use std::sync::OnceLock;

type Operator = [u32; 32];

fn apply(operator: &Operator, mut value: u32) -> u32 {
    let mut result = 0;
    while value != 0 {
        let bit = value.trailing_zeros();
        result ^= operator[bit as usize];
        value &= value - 1;
    }
    result
}

fn powers() -> &'static [Operator; 32] {
    static POWERS: OnceLock<[Operator; 32]> = OnceLock::new();
    POWERS.get_or_init(|| {
        let mut result = [[0; 32]; 32];
        for (i, entry) in result[0].iter_mut().enumerate() {
            let mut crc = 1u32 << i;
            for _ in 0..8 {
                crc = (crc >> 1) ^ if crc & 1 != 0 { 0xEDB8_8320 } else { 0 };
            }
            *entry = crc;
        }
        for i in 1..32 {
            let previous = result[i - 1];
            result[i] = previous.map(|value| apply(&previous, value));
        }
        result
    })
}

pub(crate) fn for_idat(sequence: &[u8; 4], bytes: u32, crc: u32) -> u32 {
    // CRC(prefix || payload) differs between prefixes by the shifted CRC
    // difference alone: the identical payload contribution cancels out.
    let mut delta = crc32_parts(&[b"fdAT", sequence]) ^ crc32_parts(&[b"IDAT"]);
    for (i, operator) in powers().iter().enumerate() {
        if bytes & (1 << i) != 0 {
            delta = apply(operator, delta);
        }
    }
    crc ^ delta
}

#[cfg(test)]
#[test]
fn anim_fdat_crc_conversion_preserves_payload_integrity() {
    let sequence = 47u32.to_be_bytes();
    for n in [0, 1, 23, 255, 65_536] {
        let payload = vec![47; n];
        let original = crc32_parts(&[b"fdAT", &sequence, &payload]);
        let expected = crc32_parts(&[b"IDAT", &payload]);
        assert_eq!(for_idat(&sequence, n as u32, original), expected);
        assert_ne!(for_idat(&sequence, n as u32, original ^ 1), expected);
    }
}
