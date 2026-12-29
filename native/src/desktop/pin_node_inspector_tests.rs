//! Exercise the real node projection, GDI font and offscreen D2D pass without touching the desktop.
use super::*;
use crate::{
    desktop::{
        capability_job, capability_selection, document_state, modal_bitmap_fixture,
        pin_node_inspector_layout::{hit_test, select_anchor, value_split},
        pin_node_inspector_model::capture,
        strip_theme, State,
    },
    ui_text::{self, DisplayLanguage},
};
use neuro_mini_ui::theme::Preference;
use std::rc::Rc;

fn client(dpi: u32) -> RECT {
    RECT {
        right: px(164 - 8, dpi),
        bottom: px(182, dpi),
        ..Default::default()
    }
}

#[test]
fn node_inspector_select_menu_follows_clicked_row_and_visible_edge() {
    let select = RowControl::Select {
        options: vec![],
        current: String::new(),
        enabled: true,
    };
    let controls = [&select; 12];
    for dpi in [96, 144] {
        let layout = compute_layout(client(dpi), controls.len(), dpi);
        let scroll = layout.row_stride * 3 + px(9, dpi);
        for (case, idx) in [("clipped top", 3), ("middle", 5), ("clipped bottom", 7)] {
            let r = row_rect(&layout, idx, scroll);
            let pt = POINT {
                x: r.right - px(6, dpi),
                y: (r.top.max(layout.list.top) + r.bottom.min(layout.list.bottom)) / 2,
            };
            assert_eq!(
                hit_test(&layout, &controls, scroll, pt),
                Some(HitPart::RowBody(idx)),
                "{case} {dpi}"
            );
            let anchor = select_anchor(&layout, idx, scroll, dpi).unwrap();
            assert_eq!(anchor.x, value_split(&layout, r, dpi) + px(2, dpi));
            assert_eq!(anchor.y, r.bottom.min(layout.list.bottom), "{case} {dpi}");
            assert!(anchor.y > pt.y && anchor.x < pt.x);
        }
        for hidden in [2, 8] {
            assert!(select_anchor(&layout, hidden, scroll, dpi).is_none());
        }
    }
}

fn art() -> State {
    let (_listener, identity, _) = crate::loom_bridge_client::tests::fixture();
    let mut value = crate::loom_handshake::tests::fixture();
    value["capabilities"]["artDefinitions"][0]["parameters"] = serde_json::json!([
        {"id":"empty", "widget":"color", "default":""},
        {"id":"tint", "widget":"color", "default":"#ef4477"},
        {"id":"file", "widget":"file", "default":""}
    ]);
    let handshake = crate::loom_handshake::response(&serde_json::to_vec(&value).unwrap())
        .unwrap()
        .unwrap();
    let state = State::new(None, true).unwrap();
    *state.selected_art.borrow_mut() = Some(capability_selection::Selection {
        identity: document_state::new_unit_id().unwrap(),
        execution: Default::default(),
        parameters: crate::loom_parameter_state::Parameters::new(&handshake.capability(0).unwrap())
            .unwrap(),
        catalog: Rc::new(capability_job::Loaded {
            identity,
            handshake,
        }),
    });
    state
}

unsafe fn fits(dc: HDC, dpi: u32, area: RECT, caption: &str) {
    let mut units: Vec<_> = caption.encode_utf16().collect();
    let font = ui_font(dpi, 11);
    assert!(!font.is_invalid());
    let old = SelectObject(dc, font.into());
    let mut needed = area;
    let height = DrawTextW(
        dc,
        &mut units,
        &mut needed,
        DT_SINGLELINE | DT_NOPREFIX | DT_CALCRECT,
    );
    SelectObject(dc, old);
    assert!(DeleteObject(font.into()).as_bool());
    assert!(
        height > 0 && needed.right <= area.right && needed.bottom <= area.bottom,
        "{dpi} dpi: {caption} requires {needed:?}, has {area:?}"
    );
}

#[test]
fn node_inspector_image_and_color_actions_fit_both_languages_with_scrollbar() {
    let _restore = modal_bitmap_fixture::access_language();
    let image = State::new(None, true).unwrap();
    let art = art();
    for (language, upload, choose) in [
        (DisplayLanguage::English, "Upload image", "Choose color"),
        (DisplayLanguage::SimplifiedChinese, "上传图片", "选择颜色"),
    ] {
        ui_text::set_language(language);
        let sticker = capture(&image);
        let params = capture(&art);
        let image = &sticker.rows[0];
        assert_eq!(image.label, "image");
        assert!(matches!(&image.control, RowControl::StickerImage { text, .. } if text == upload));
        let row = |id: &str| params.rows.iter().find(|r| r.id == id).unwrap();
        let empty = row("empty");
        let tint = row("tint");
        assert!(
            matches!(&empty.control, RowControl::Trigger { text, swatch: None, clear_idx: Some(_), .. } if text == choose)
        );
        assert!(
            matches!(&tint.control, RowControl::Trigger { text, swatch: Some(0xef4477), clear_idx: Some(_), .. } if text == "#ef4477")
        );
        assert!(
            matches!(&row("file").control, RowControl::Trigger { text, swatch: None, clear_idx: None, .. } if text == ui_text::text("parameter-choose-file"))
        );
        for dpi in [96, 144] {
            let layout = compute_layout(client(dpi), params.rows.len(), dpi);
            assert!(layout.list.right < client(dpi).right);
            let r = row_rect(&layout, 0, 0);
            unsafe {
                let dib = crate::software_dib::Bitmap::new(D2D_SIZE_U {
                    width: 1,
                    height: 1,
                })
                .unwrap();
                for (row, caption) in [(image, upload), (empty, choose), (tint, "#ef4477")] {
                    let parts = trigger_layout(&layout, r, &row.control, dpi);
                    fits(dib.dc(), dpi, parts.label, &row.label);
                    fits(dib.dc(), dpi, parts.value, caption);
                    assert!(parts.label.right < parts.button.left && parts.button.right < r.right);
                }
            }
        }
    }
}

#[test]
fn node_inspector_active_face_swatch_and_output_ink_follow_graphite() {
    let _restore = modal_bitmap_fixture::access_language();
    let snap = capture(&art());
    let sticker = capture(&State::new(None, true).unwrap());
    let active = snap.top.iter().position(|t| t.enabled && t.active).unwrap();
    let tint = snap.rows.iter().position(|r| r.id == "tint").unwrap();
    let output = snap.rows.iter().find(|r| r.id == "out:output").unwrap();
    for (theme, ink) in [(Preference::Light, 0x7e22ce), (Preference::Dark, 0xc084fc)] {
        strip_theme::publish(theme);
        for dpi in [96, 144] {
            let cr = client(dpi);
            let layout = compute_layout(cr, snap.rows.len(), dpi);
            let cell = layout.top_cells[active];
            let r = row_rect(&layout, tint, 0);
            let (chip, _) = trigger_layout(&layout, r, &snap.rows[tint].control, dpi)
                .swatch
                .unwrap();
            unsafe {
                let dib = crate::software_dib::Bitmap::new(D2D_SIZE_U {
                    width: cr.right as u32,
                    height: cr.bottom as u32,
                })
                .unwrap();
                let dc = dib.dc();
                paint(dc, cr, &snap, 0, None, None, None, dpi);
                assert_eq!(
                    GetPixel(dc, cell.left + px(8, dpi), (cell.top + cell.bottom) / 2),
                    gdi_rgb(0x232d21),
                    "{theme:?} {dpi} active"
                );
                assert_eq!(
                    GetPixel(
                        dc,
                        (chip.left + chip.right) / 2,
                        (chip.top + chip.bottom) / 2
                    ),
                    gdi_rgb(0xef4477),
                    "{theme:?} {dpi} swatch"
                );
                let mut bgra = vec![0; (cr.right * cr.bottom * 4) as usize];
                dib.copy_into(&mut bgra).unwrap();
                let inset = px(4, dpi);
                let icon = (cell.top + inset..cell.bottom - inset).any(|y| {
                    (cell.left + inset..cell.right - inset).any(|x| {
                        let i = ((y * cr.right + x) * 4) as usize;
                        bgra[i] < 85 && bgra[i + 1] > 185 && bgra[i + 2] > 150
                    })
                });
                assert!(icon, "{theme:?} {dpi}: missing lime active icon");
                if let Some(dir) = std::env::var_os("OTTER_TEST_EXPORT_LAYOUT_DIR") {
                    let export = |name: &str, pixels: &[u8]| {
                        let rgb: Vec<_> = pixels
                            .chunks_exact(4)
                            .flat_map(|p| [p[2], p[1], p[0]])
                            .collect();
                        modal_bitmap_fixture::save(
                            &dir,
                            &format!("node-{name}-{theme:?}-{dpi}"),
                            skin::panel(),
                            cr,
                            &rgb,
                        );
                    };
                    export("inspector", &bgra);
                    paint(dc, cr, &sticker, 0, None, None, None, dpi);
                    dib.copy_into(&mut bgra).unwrap();
                    export("sticker", &bgra);
                }
                paint_row_text(dc, &layout, 0, r, output, None, false, dpi);
                assert_eq!(GetTextColor(dc), gdi_rgb(ink), "{theme:?} {dpi} badge");
            }
        }
    }
}
