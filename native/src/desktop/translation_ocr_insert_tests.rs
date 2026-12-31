//! Exercise actual draft, incremental commit and export pixels. The oracle
//! searches the original image, never the renderer’s move or color plan.
use super::{pixels, row, Apartment, Blocks, Data, Image, Map, PixelRect, Rgb, Table, GRAY, GREEN};
use crate::desktop::translation_layer_paint::transformed;
use std::ops::Range;

struct Frame<'a> {
    stage: &'a str,
    original: &'a Image,
    painted: &'a [u8],
    r: PixelRect,
}

impl Frame<'_> {
    // One common integer translation for every pixel, including subpixel AA.
    fn preserved(&self, columns: Range<usize>, offsets: Range<usize>) -> usize {
        let w = self.original.width as usize;
        offsets
            .clone()
            .find(|&dx| {
                (self.r.y..self.r.bottom()).all(|y| {
                    let i = (y * w + columns.start) * 4;
                    let j = i + dx * 4;
                    let n = columns.len() * 4;
                    self.original.pixels[i..i + n] == self.painted[j..j + n]
                })
            })
            .unwrap_or_else(|| {
                panic!(
                    "{}: redrawn or clipped source {columns:?}, offsets {offsets:?}",
                    self.stage
                )
            })
    }

    // Count separate upright strokes of the requested color across the body
    // of the digits. A dot, leftover fringe or a blank gap must not pass.
    fn ones(&self, columns: Range<usize>, count: usize, ink: Rgb) {
        let mut matching = 0;
        for y in self.r.y..self.r.bottom() {
            let mut strokes = 0;
            let mut previous = false;
            for x in columns.clone() {
                let i = (y * self.original.width as usize + x) * 4;
                let on = self.painted[i..i + 3]
                    .iter()
                    .rev()
                    .zip(ink)
                    .all(|(&v, c)| v.abs_diff(c) <= 64);
                strokes += usize::from(on && !previous);
                previous = on;
            }
            matching += usize::from(strokes == count);
        }
        assert!(
            matching >= self.r.height / 3,
            "{}: {columns:?}, expected {count} stems in {ink:?}, got {matching} scanlines",
            self.stage
        );
    }

    fn url(&self, middle: bool) {
        let dx = if middle {
            // Dot ends at x593, the i of im starts at x596. Exclude one
            // fringe column at each side, not whole letters surrounding it.
            self.preserved(482..593, 0..1);
            let dx = self.preserved(597..749, 12..43);
            self.ones(594..596 + dx, 2, [0; 3]);
            dx
        } else {
            self.preserved(482..749, 0..1)
        };
        let tail = 750 + dx..811 + dx;
        self.ones(tail.clone(), 3, [0; 3]);
        let bottom = |bytes: &[u8], xs: Range<usize>| {
            (self.r.y..self.r.bottom())
                .rev()
                .find(|&y| {
                    xs.clone()
                        .any(|x| bytes[(y * self.original.width as usize + x) * 4 + 1] < 160)
                })
                .expect("missing visible URL ink")
        };
        let other = bottom(&self.original.pixels, 688..750);
        assert_eq!(other, 206);
        let digits = bottom(self.painted, tail);
        assert!(
            digits.abs_diff(other) <= 1,
            "{}: visible bottom of other={other}, appended 111={digits}",
            self.stage
        );
    }
}

fn edit(
    image: &Image,
    blocks: &Blocks,
    before: &Data,
    text: &str,
    check: impl Fn(Frame<'_>),
) -> Data {
    let (layout, preview) = before.blocks[0]
        .glyphs
        .draft_frame(1, text.encode_utf16().collect(), &Default::default())
        .unwrap();
    let preview = preview.unwrap();
    let mut table = Table::default();
    assert!(table.change(&blocks.key, 0, Some(text.to_owned())));
    let edits = table.load(&blocks.key);
    let commit = before.edit_ocr(image, blocks, edits, 0, None).unwrap();
    let export = Data::prepare(image, blocks, before.map, edits).unwrap();
    assert!(
        commit.base.pixels[..] == export.base.pixels[..],
        "stale baked pixels"
    );
    let r = blocks.items[0].rect;
    let verify = |stage, painted: Vec<u8>| {
        check(Frame {
            stage,
            original: image,
            painted: &painted,
            r,
        })
    };
    unsafe {
        let draft = pixels(Some(image), |target, brush| {
            transformed(target, [r.x as f32, r.y as f32], [1.; 2], || {
                preview.draw(target, brush, &layout)
            })
            .unwrap();
        });
        verify("draft", draft);
        for (stage, state) in [("commit", &commit), ("export", &export)] {
            assert_eq!(state.blocks[0].text, text, "{stage}");
            verify(
                stage,
                pixels(Some(&state.base), |target, brush| {
                    state.blocks[0].glyphs.draw(target, brush, 1.).unwrap();
                }),
            );
        }
    }
    commit
}

#[test]
fn ocr_insert_preserves_disjoint_raster_and_visible_baseline() {
    let _apt = Apartment::new().unwrap();
    // Deliberately not glyphs: retypesetting even a single unchanged letter
    // cannot match the four gray/green marker bars from the fixture.
    let (image, blocks) = row();
    let mut data = Data::prepare(&image, &blocks, Map::new(None), None).unwrap();
    for (text, middle) in [("灰灰绿111绿", false), ("灰11灰绿111绿", true)] {
        data = edit(&image, &blocks, &data, text, |frame| {
            frame.preserved(4..22, 0..1);
            let dx = frame.preserved(26..62, if middle { 12..40 } else { 0..1 });
            let tail = frame.preserved(66..84, dx + 20..dx + 52);
            if middle {
                frame.ones(24..24 + dx, 2, GRAY);
            }
            frame.ones(64 + dx..64 + tail, 3, GREEN);
        });
    }

    // Optional local-only replay. Keep WinRT's mistakes in the edit buffer:
    // these must never replace the actual 扫、填、速 pixels in the screenshot.
    if let Some(path) = std::env::var_os("OTTER_TEST_EDIT_PNG") {
        let image = Image::open(std::path::Path::new(&path)).unwrap();
        assert_eq!((image.width, image.height), (1800, 861));
        let line = |[x, y, w, h]: [usize; 4], text: &str| {
            Blocks::read_local_ocr(
                &serde_json::json!({"sourceWidth":1800,"sourceHeight":861,"textBlocks":[
                    {"left":x,"top":y,"width":w,"height":h,"text":text}
                ]}),
                "local-insertion",
                1,
                (image.width, image.height),
                crate::crop_geometry::Rect {
                    x: 0.,
                    y: 0.,
                    width: 1800.,
                    height: 861.,
                },
            )
            .unwrap()
        };
        let url = line([481, 188, 269, 25], "https://cli.im/text/other");
        let mut data = Data::prepare(&image, &url, Map::new(None), None).unwrap();
        for (text, middle) in [
            ("https://cli.im/text/other111", false),
            ("https://cli.11im/text/other111", true),
        ] {
            data = edit(&image, &url, &data, text, |frame| frame.url(middle));
        }

        let source = "草料还能实现扌彐码展示丰富内容、壇表收集信息等场景，快涑体验案例>";
        let mixed = line([28, 799, 617, 20], source);
        let data = Data::prepare(&image, &mixed, Map::new(None), None).unwrap();
        edit(
            &image,
            &mixed,
            &data,
            &source.replace("体验", "体111验"),
            |frame| {
                // The true 体|验 seam is x574; not one full column is blank.
                frame.preserved(29..572, 0..1);
                let dx = frame.preserved(576..644, 20..52);
                frame.ones(576..572 + dx, 3, GREEN);
            },
        );
    }
}
