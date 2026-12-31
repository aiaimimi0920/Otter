//! The rendered edit and its preview use identical source-pixel geometry.
use crate::desktop::{
    image::Image,
    translation_blocks::Blocks,
    translation_export_bake::{Data, Map},
    translation_overrides::Table,
    Apartment,
};

fn rows(stop: usize, below: usize) -> (Image, Blocks) {
    let mut raw = vec![255; 480 * 120 * 4];
    for y in 10..30 {
        // An unrecognised divider, not another OCR box, ends the text field.
        let edge = (y * 480 + stop) * 4;
        raw[edge..edge + 3].fill(65);
        for x in [26, 39, 52, 65, 78] {
            let at = (y * 480 + x) * 4;
            raw[at..at + 3].fill(45);
        }
    }
    // A few antialiased pixels from the last stroke cross the OCR edge.
    for y in 13..16 {
        let at = (y * 480 + 84) * 4;
        raw[at..at + 3].fill(45);
        raw[at + 4..at + 7].fill(115);
    }
    let image = Image {
        width: 480,
        height: 120,
        pixels: raw.into(),
    };
    let blocks = Blocks::read_local_ocr(
        &serde_json::json!({"sourceWidth":480,"sourceHeight":120,"textBlocks":[
            {"left":20,"top":10,"width":65,"height":20,"text":"12345"},
            {"left":20,"top":below,"width":50,"height":20,"text":"Next"}
        ]}),
        "source-metrics",
        1,
        (480, 120),
        crate::crop_geometry::Rect {
            x: 0.,
            y: 0.,
            width: 480.,
            height: 120.,
        },
    )
    .unwrap();
    (image, blocks)
}

#[test]
fn ocr_grows_into_verified_paper_then_wraps_without_moving_or_resizing_the_source() {
    let _apt = Apartment::new().unwrap();
    for (stop, replacement, lines) in [
        (440, "129876543210987654345", 1),
        (130, "129876543210987654345", 3),
        (130, "123\n45", 2),
    ] {
        let (image, blocks) = rows(stop, 90);
        let data = Data::prepare(&image, &blocks, Map::new(None), None).unwrap();
        let row = &data.blocks[0].glyphs;
        assert_eq!(row.spare_width(), stop - 86);
        assert_eq!(row.spare_height(), 60);
        let original = row.draft(1, "12345".encode_utf16().collect()).unwrap();
        let units: Vec<u16> = replacement.encode_utf16().collect();
        let (draft, preview) = row
            .draft_frame(1, units.clone(), &Default::default())
            .unwrap();
        let context = format!("{stop}, {replacement:?}");
        assert_eq!(
            draft.insertion_geometry(1).unwrap(),
            original.insertion_geometry(1).unwrap(),
            "{context}"
        );
        assert_eq!(draft.baseline(), original.baseline(), "{context}");
        assert_eq!(draft.text_for_test(), replacement);
        assert_eq!(preview.unwrap().size()[1], 20 * lines, "{context}");
        let mut table = Table::default();
        assert!(table.change(&blocks.key, 0, Some(replacement.into())));
        let edits = table.load(&blocks.key);
        let committed = data.edit_ocr(&image, &blocks, edits, 0, None).unwrap();
        let exported = Data::prepare(&image, &blocks, data.map, edits).unwrap();
        for state in [&committed, &exported] {
            let glyphs = &state.blocks[0].glyphs;
            let visible = glyphs.occupied_rect();
            assert_eq!(
                (visible.x, visible.y, visible.height),
                (20, 10, lines * 20),
                "{context}"
            );
            assert!(glyphs.fit.fully_visible, "{context}");
            assert_eq!(glyphs.selection_line_height(), 20);
            if lines == 1 {
                assert!(visible.width > 65 + 6 * 20 && visible.right() < stop);
            } else {
                assert_eq!(visible.right(), stop);
            }
            let baked = glyphs.draft(1, units.clone()).unwrap();
            for i in 0..=units.len() as u32 {
                assert_eq!(
                    baked.insertion_geometry(i).unwrap(),
                    draft.insertion_geometry(i).unwrap(),
                    "{context}: {i}"
                );
            }
        }
    }
}

#[test]
fn ocr_baseline_tracks_source_ink_not_box_center_or_replacement_descenders() {
    let _apt = Apartment::new().unwrap();
    // Identical OCR bounds and text, but different amounts of blank padding
    // above the strokes. Shifting only the ink must shift the baseline too.
    let [upper, lower] = [0, 4].map(|dy| {
        let (mut image, blocks) = rows(130, 90);
        let mut pixels = image.pixels.to_vec();
        for y in 10..30 {
            if !(10 + dy..25 + dy).contains(&y) {
                let start = (y * 480 + 20) * 4;
                pixels[start..start + 66 * 4].fill(255);
            }
        }
        image.pixels = pixels.into();
        let data = Data::prepare(&image, &blocks, Map::new(None), None).unwrap();
        let row = &data.blocks[0].glyphs;
        let draft = |s: &str| row.draft(1, s.encode_utf16().collect()).unwrap();
        let baseline = draft("12345").baseline();
        for text in ["123451", "12311451", "12gp345\n111"] {
            assert_eq!(draft(text).baseline(), baseline, "{dy}, {text:?}");
        }
        baseline
    });
    assert_eq!(lower - upper, 4.);
}

#[test]
fn ocr_overflow_never_covers_the_next_row_or_truncates_the_edit_buffer() {
    let _apt = Apartment::new().unwrap();
    let (image, blocks) = rows(130, 59);
    let mut table = Table::default();
    let text = "129876543210987654345";
    assert!(table.change(&blocks.key, 0, Some(text.into())));
    let data = Data::prepare(&image, &blocks, Map::new(None), table.load(&blocks.key)).unwrap();
    let row = &data.blocks[0];
    assert_eq!(row.text, text);
    assert_eq!(row.glyphs.occupied_rect().bottom(), 50);
    assert!(!row.glyphs.fit.fully_visible);
    assert!(row.glyphs.ocr_overflow());
    assert!(row.glyphs.selection_font(1., 1.).unwrap().wrap);
    assert_eq!(
        data.base.pixels[50 * 480 * 4..],
        image.pixels[50 * 480 * 4..]
    );
}
