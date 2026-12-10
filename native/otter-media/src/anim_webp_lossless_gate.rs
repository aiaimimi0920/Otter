//! Allocation-free admission for a bounded subset of the pinned lossless codec.
//! Reject meta Huffman groups and nonconstant transform images before decoding:
//! set_memory_limit does not bound those trees. One group fits the charged
//! 512 KiB slack (five <= 2 KiB primary + 64 KiB secondary tables, cache and scratch).
struct Bits<'a> {
    bytes: &'a [u8],
    position: usize,
}

impl Bits<'_> {
    fn read(&mut self, count: usize) -> Option<u16> {
        let mut value = 0;
        for i in 0..count {
            let byte = *self.bytes.get(self.position / 8)?;
            value |= u16::from((byte >> (self.position % 8)) & 1) << i;
            self.position += 1;
        }
        Some(value)
    }

    fn constant_image(&mut self) -> Option<()> {
        // A singleton literal in all four channels consumes no image-data bits.
        // Do not skip arbitrary transform streams by assuming their pixel length.
        if self.read(1)? != 0 {
            return None;
        }
        for alphabet in [256, 256, 256, 256, 40] {
            if self.read(1)? != 1 || self.read(1)? != 0 {
                return None;
            }
            let width = if self.read(1)? == 0 { 1 } else { 8 };
            if self.read(width)? >= alphabet {
                return None;
            }
        }
        Some(())
    }
}

/// Input begins after the VP8L header, or after the ALPH flags for implicit size.
/// This deliberately rejects some valid WebP files rather than bypassing leases.
pub(crate) fn bounded(input: &[u8]) -> Option<()> {
    let mut bits = Bits {
        bytes: input,
        position: 0,
    };
    let mut seen = 0u8;
    while bits.read(1)? != 0 {
        let kind = bits.read(2)?;
        let mask = 1 << kind;
        if seen & mask != 0 {
            return None;
        }
        seen |= mask;
        match kind {
            0 | 1 => {
                bits.read(3)?;
                bits.constant_image()?;
            }
            3 => {
                bits.read(8)?;
                bits.constant_image()?;
            }
            _ => {}
        }
    }
    if bits.read(1)? != 0 && !(1..=11).contains(&bits.read(4)?) {
        return None;
    }
    // The main image can use arbitrary Huffman codes, but exactly one group.
    (bits.read(1)? == 0).then_some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Writer(Vec<u8>, usize);
    impl Writer {
        fn put(&mut self, value: u16, count: usize) {
            for i in 0..count {
                if self.1 % 8 == 0 {
                    self.0.push(0);
                }
                self.0[self.1 / 8] |= (((value >> i) & 1) as u8) << (self.1 % 8);
                self.1 += 1;
            }
        }
        fn constant(&mut self) {
            self.put(0, 1);
            for value in [2, 0, 0, 0, 0] {
                self.put(1, 1);
                self.put(0, 1);
                self.put(1, 1);
                self.put(value, 8);
            }
        }
    }

    #[test]
    fn anim_webp_lossless_gate_rejects_meta_groups_and_nonconstant_transforms() {
        for (name, bytes, accepted) in [
            ("no transforms or meta", vec![0], true),
            ("meta groups", vec![4], false),
            ("truncated predictor", vec![1], false),
            ("nonconstant predictor", vec![1, 0], false),
            ("duplicate subtract green", vec![45], false),
            ("empty", vec![], false),
        ] {
            assert_eq!(bounded(&bytes).is_some(), accepted, "{name}");
        }
        let mut bits = Writer::default();
        for kind in [2, 0, 1, 3] {
            bits.put(1, 1);
            bits.put(kind, 2);
            match kind {
                0 | 1 => bits.put(0, 3),
                3 => bits.put(255, 8),
                _ => continue,
            }
            bits.constant();
        }
        bits.put(0, 1);
        bits.put(1, 1);
        bits.put(11, 4);
        let meta = bits.1;
        bits.put(0, 1);
        assert!(bounded(&bits.0).is_some());
        bits.0[meta / 8] |= 1 << (meta % 8);
        assert!(bounded(&bits.0).is_none());
    }
}
