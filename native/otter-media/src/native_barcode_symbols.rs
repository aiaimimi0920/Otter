//! ISO 15417 symbol widths and EAN/UPC parity. Require guards, quiet zones and checksum.
const SYMBOLS: [u32; 106] = [
    212222, 222122, 222221, 121223, 121322, 131222, 122213, 122312, 132212, 221213, 221312, 231212,
    112232, 122132, 122231, 113222, 123122, 123221, 223211, 221132, 221231, 213212, 223112, 312131,
    311222, 321122, 321221, 312212, 322112, 322211, 212123, 212321, 232121, 111323, 131123, 131321,
    112313, 132113, 132311, 211313, 231113, 231311, 112133, 112331, 132131, 113123, 113321, 133121,
    313121, 211331, 231131, 213113, 213311, 213131, 311123, 311321, 331121, 312113, 312311, 332111,
    314111, 221411, 431111, 111224, 111422, 121124, 121421, 141122, 141221, 112214, 112412, 122114,
    122411, 142112, 142211, 241211, 221114, 413111, 241112, 134111, 111242, 121142, 121241, 114212,
    124112, 124211, 411212, 421112, 421211, 212141, 214121, 412121, 111143, 111341, 131141, 114113,
    114311, 411113, 411311, 113141, 114131, 311141, 411131, 211412, 211214, 211232,
];
const DIGITS: [u32; 10] = [3211, 2221, 2122, 1411, 1132, 1231, 1114, 1312, 1213, 3112];
const PARITY: [u8; 10] = [0, 11, 13, 14, 19, 25, 28, 21, 22, 26];

fn widths(r: &[usize], reverse: bool, unit: f64) -> Option<u32> {
    let mut value = 0;
    for i in 0..r.len() {
        let exact = r[if reverse { r.len() - 1 - i } else { i }] as f64 / unit;
        let n = exact.round();
        if !(1.0..=4.0).contains(&n) || (exact - n).abs() > 0.46 {
            return None;
        }
        value = value * 10 + n as u32;
    }
    Some(value)
}
fn ean(r: &[usize], half: usize) -> Option<(&'static str, String, usize)> {
    let count = 11 + 8 * half;
    let unit = r.get(..count)?.iter().sum::<usize>() as f64 / (11 + 14 * half) as f64;
    if (*r.get(count)? as f64) < 5. * unit
        || widths(&r[..3], false, unit)? != 111
        || widths(&r[count - 3..count], false, unit)? != 111
        || widths(&r[3 + 4 * half..8 + 4 * half], false, unit)? != 11111
    {
        return None;
    }
    let mut parity = 0u8;
    let mut digits = Vec::with_capacity(13);
    for n in 0..2 * half {
        let i = 3 + n * 4 + if n >= half { 5 } else { 0 };
        let part = &r[i..i + 4];
        let pattern = widths(part, false, unit)?;
        if let Some(index) = DIGITS.iter().position(|&p| p == pattern) {
            digits.push(index);
        } else if half == 6 && n < half {
            parity |= 1 << (5 - n);
            let rev = widths(part, true, unit)?;
            digits.push(DIGITS.iter().position(|&p| p == rev)?);
        } else {
            return None;
        }
    }
    let format = if half == 4 {
        "EAN_8"
    } else if parity == 0 {
        "UPC_A"
    } else {
        digits.insert(0, PARITY.iter().position(|&p| p == parity)?);
        "EAN_13"
    };
    let sum: usize = digits
        .iter()
        .rev()
        .enumerate()
        .map(|(i, d)| d * if i % 2 == 0 { 1 } else { 3 })
        .sum();
    (sum % 10 == 0).then(|| {
        (
            format,
            digits.iter().map(|d| (b'0' + *d as u8) as char).collect(),
            count,
        )
    })
}
fn code128(r: &[usize]) -> Option<(&'static str, String, usize)> {
    let unit = r[..6].iter().sum::<usize>() as f64 / 11.;
    let start = widths(&r[..6], false, unit)?;
    let mut set = SYMBOLS[103..].iter().position(|&s| s == start)?;
    let mut sum = 103 + set;
    let mut text = String::new();
    let mut shifted = None;
    for i in 1..=144 {
        let pos = i * 6;
        let pattern = widths(r.get(pos..pos + 6)?, false, unit)?;
        let v = SYMBOLS[..103].iter().position(|&p| p == pattern)?;
        if widths(r.get(pos + 6..pos + 13)?, false, unit) == Some(2331112) {
            if v != sum % 103
                || shifted.is_some()
                || text.is_empty()
                || (*r.get(pos + 13)? as f64) < 5. * unit
            {
                return None;
            }
            return Some(("CODE_128", text, pos + 13));
        }
        sum += v * i;
        let current = shifted.take().unwrap_or(set);
        match (current, v) {
            (2, 0..=99) => {
                text.push((b'0' + (v / 10) as u8) as char);
                text.push((b'0' + (v % 10) as u8) as char);
            }
            (0, 64..=95) => text.push((v - 64) as u8 as char),
            (_, 0..=95) => text.push((32 + v) as u8 as char),
            (_, 98) => shifted = Some(1 - current),
            (_, 99) => set = 2,
            (0 | 2, 100) => set = 1,
            (1 | 2, 101) => set = 0,
            (_, 102) if text.is_empty() => {}
            (_, 102) => text.push(char::from(29)),
            _ => return None,
        }
    }
    None
}
pub(super) fn decode(r: &[usize]) -> Option<(&'static str, String, usize)> {
    if r.len() < 26 {
        return None;
    }
    code128(r).or_else(|| ean(r, 6)).or_else(|| ean(r, 4))
}
