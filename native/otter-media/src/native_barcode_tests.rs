use super::*;
fn raster(widths: &str) -> Vec<u8> {
    let mut pixels = vec![255; 15];
    for (i, digit) in widths.bytes().enumerate() {
        pixels.extend(std::iter::repeat_n(
            if i % 2 == 0 { 0 } else { 255 },
            (digit - b'0') as usize * 2,
        ));
    }
    pixels.extend([255; 15]);
    pixels
}
#[test]
fn scans_checksummed_linear_symbols_and_rejects_damaged_checks() {
    for (format, expected, sequence) in [
        (
            "CODE_128",
            "123456",
            "2112321122321311233311211321312331112",
        ),
        (
            "EAN_8",
            "96385074",
            "1113112111414111213111111231321113121132111",
        ),
        (
            "UPC_A",
            "036000291452",
            "11132111411111432113211321111111212231122221113212312122111",
        ),
        (
            "EAN_13",
            "4006381333931",
            "11132111123111414113121122211111141114111411311214112221111",
        ),
    ] {
        let mut row = raster(sequence);
        for _ in 0..2 {
            let mut found = Vec::new();
            linear(
                &row,
                row.len(),
                1,
                [1., 1.],
                &AtomicBool::new(false),
                &mut found,
            );
            assert_eq!(found.len(), 1, "{format} {found:?}");
            assert_eq!(found[0].format, format);
            assert_eq!(found[0].text, expected);
            row.reverse();
        }
    }
    let row = raster("2112321122321311233311211131232331112");
    let mut found = Vec::new();
    linear(
        &row,
        row.len(),
        1,
        [1., 1.],
        &AtomicBool::new(false),
        &mut found,
    );
    assert!(found.is_empty());
}
