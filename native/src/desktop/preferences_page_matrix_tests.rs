//! Walk every scroll range, including partially visible rows and the last shortcut cells.
use super::*;
use crate::app_settings_document::ProxyMode;
use otter_core::wave2_prefs::WindowCaptureMode;
use preferences_geometry::compute_layout;
use preferences_layout::{EditSlot, Layout, PrefsState, ShortcutRow, UpdateUi, NAMING_CHIPS};
use preferences_shortcuts_catalog::{Category, CATALOG};

fn contains(outer: RECT, inner: RECT) -> bool {
    inner.left >= outer.left
        && inner.right <= outer.right
        && inner.left < inner.right
        && inner.top >= outer.top
        && inner.bottom <= outer.bottom
        && inner.top < inner.bottom
}

fn cards(layout: &Layout, counts: &[usize]) {
    assert_eq!(layout.cards.len(), counts.len());
    let mut start = 0;
    for (card, &count) in layout.cards.iter().zip(counts) {
        let rows = &layout.rows[start..start + count];
        assert_eq!(card.top, rows[0].top);
        assert_eq!(card.bottom, rows[count - 1].bottom);
        assert!(rows.iter().all(|&r| contains(*card, r)));
        if start > 0 {
            assert!(card.top > layout.rows[start - 1].bottom);
        }
        start += count;
    }
    assert_eq!(start, layout.rows.len());
}

fn shortcuts(layout: &Layout) {
    let mut headers = Vec::new();
    let mut items = Vec::new();
    for &row in &layout.shortcut_rows {
        match row {
            ShortcutRow::Header(key) => headers.push(key),
            ShortcutRow::Pair(left, right) => {
                items.push(left);
                if let Some(right) = right {
                    assert_eq!(CATALOG[left].category, CATALOG[right].category);
                    items.push(right);
                }
            }
        }
    }
    let sections = Category::All.sections();
    assert_eq!(
        headers,
        sections
            .iter()
            .map(|c| c.section_title_key())
            .collect::<Vec<_>>()
    );
    assert_eq!(items.len(), 67);
    items.sort_unstable();
    assert_eq!(items, (0..CATALOG.len()).collect::<Vec<_>>());
    for hit in (0..6)
        .map(Hit::ShortcutCat)
        .chain([Hit::ShortcutPresetSelect, Hit::ShortcutReset])
    {
        assert!(layout.rect_of(hit).unwrap().bottom <= layout.grid_viewport.top);
    }
}

fn expected_rows(page: Page) -> Vec<Vec<Hit>> {
    use Hit::*;
    match page {
        Page::General => vec![
            vec![], // Theme uses three native radio buttons, not duplicate parent hits.
            vec![LangSelect],
            vec![AutostartToggle],
            vec![CloseToTrayToggle],
            vec![Fullscreen(0), Fullscreen(1), Fullscreen(2)],
            vec![BeautifyConfig, BeautifyToggle],
            vec![WmConfig, WmToggle],
            vec![
                AiEdgeOriginal,
                AiEdgeOptimal1568,
                AiEdgeCompact1092,
                AiTrimMarginsToggle,
            ],
        ],
        Page::Interactions => vec![
            vec![DblClickSelect],
            vec![QaAfterPin, QaAfterQuickAccess],
            vec![QaCornerSelect, QaMaxCountSelect, QaAutoFoldSelect],
            vec![QaHoverExpand, QaMirrorCaptures, QaCollectClipboard],
            vec![
                EdgeHideLeft,
                EdgeHideRight,
                EdgeHideTop,
                EdgeHideBottom,
                EdgeHideToggle,
            ],
            vec![OpacityLockToggle],
            vec![RulerKindSelect, RulerVisSelect, RulerSingleToggle],
            vec![WinCapModeClean, WinCapModeLegacy, WinCapShadowToggle],
            vec![HideDesktopIconsToggle],
            vec![RedactToggle],
            vec![RedactStyleAutoFill, RedactStyleMosaic, RedactStyleSolid],
            vec![AutoCopyOcrSelection],
        ],
        Page::Naming => vec![
            vec![NamingPresetSelect, NamingReset],
            vec![],
            vec![],
            vec![],
            vec![],
            (0..10).map(NamingChip).collect(),
            vec![],
            vec![VaultBrowse],
            vec![
                VaultPresetObsidian,
                VaultPresetMarkdown,
                VaultFmtPng,
                VaultFmtWebp,
            ],
        ],
        Page::Cache => vec![
            vec![CacheLimitSelect, CacheDaysSelect, CacheClear],
            vec![RecycleLimitSelect, RecycleDaysSelect, RecycleClear],
            vec![FavClear],
            vec![HistoryClear],
        ],
        Page::Network => vec![vec![NetModeSelect], vec![NetProtoSelect]],
        Page::About => vec![
            vec![AboutCheckUpdate],
            vec![AboutRetryUpdate],
            vec![AboutAutoUpdateToggle],
            vec![AboutLogSelect, AboutOpenDir],
            vec![AboutGithub],
        ],
        Page::Shortcuts => Vec::new(),
        Page::Recycle => unreachable!(),
    }
}

fn visit(
    layout: &Layout,
    page: Page,
    rows: &[Vec<Hit>],
    seen: &mut Vec<Hit>,
    edits: &mut Vec<EditSlot>,
) {
    use Hit::*;
    for &(hit, rc) in &layout.hits {
        let clip = match hit {
            Tab(_) | Close => layout.header,
            Apply | Cancel => layout.footer,
            ShortcutCell(i) => {
                assert!(CATALOG[i].editable());
                layout.grid_viewport
            }
            _ => layout.sheet,
        };
        let visible = RECT {
            top: rc.top.max(clip.top),
            bottom: rc.bottom.min(clip.bottom),
            ..rc
        };
        let x = (rc.left + rc.right) / 2;
        let y = (visible.top + visible.bottom) / 2;
        assert!(
            contains(clip, visible),
            "{page:?} {hit:?} {rc:?} in {clip:?} @ {}",
            layout.dpi
        );
        assert_eq!(
            layout.hit_at(x, y),
            Some((hit, visible)),
            "{page:?} @ {}",
            layout.dpi
        );
        if rc != visible {
            for y in [rc.top, rc.bottom - 1] {
                if y < clip.top || y >= clip.bottom {
                    assert_ne!(layout.hit_test(x, y), Some(hit));
                }
            }
            continue;
        }
        if !matches!(hit, Tab(_) | Close | Apply | Cancel | Scrollbar) && page != Page::Shortcuts {
            let row = rows
                .iter()
                .position(|hits| hits.contains(&hit))
                .unwrap_or_else(|| panic!("unexpected {hit:?} on {page:?}"));
            assert!(
                contains(layout.rows[row], rc),
                "{page:?} {hit:?} not in row {row}"
            );
        }
        if !seen.contains(&hit) {
            seen.push(hit);
        }
    }
    for edit in &layout.edits {
        assert!(contains(edit.box_rc, edit.edit_rc));
        if edit.visible {
            assert!(contains(layout.sheet, edit.box_rc));
            let row = match edit.slot {
                EditSlot::NameSave | EditSlot::NetAddress => 1,
                EditSlot::NameDrag => 2,
                EditSlot::NameClip => 3,
                EditSlot::NameTitleLen => 4,
                EditSlot::VaultDir => 7,
                EditSlot::VaultTemplate => 8,
            };
            assert!(
                contains(layout.rows[row], edit.box_rc),
                "{:?} in {page:?}",
                edit.slot
            );
            if !edits.contains(&edit.slot) {
                edits.push(edit.slot);
            }
        }
    }
}

fn check_page(page: Page, dpi: u32) {
    let client = RECT {
        right: px(dpi, 860),
        bottom: px(dpi, 580),
        ..Default::default()
    };
    let mut state = PrefsState::new(page, draft());
    state.draft.general.autostart = Some(false);
    state.draft.runtime_prefs.interactions.edge_hide.enabled = true;
    state.draft.runtime_prefs.interactions.window_capture.mode = WindowCaptureMode::Clean;
    let stats = &mut state.draft.storage_stats;
    stats.temp_files = 1;
    stats.favorite_count = 2;
    stats.history_count = 3;
    stats.recycle_count = 4;
    if page == Page::Network {
        let auto = compute_layout(&state, client, dpi);
        assert_eq!(auto.rows.len(), 1);
        assert!(auto.rect_of(Hit::NetProtoSelect).is_none() && auto.edits.is_empty());
        state.draft.runtime_prefs.proxy.mode = ProxyMode::Custom;
    } else if page == Page::About {
        assert_eq!(compute_layout(&state, client, dpi).rows.len(), 4);
        state.update = UpdateUi::Failed("fixture".into());
    }
    let first = compute_layout(&state, client, dpi);
    assert!(contains(client, first.header) && contains(client, first.footer));
    assert!(first.header.bottom <= first.sheet.top && first.sheet.bottom <= first.footer.top);
    let rows = expected_rows(page);
    assert_eq!(first.rows.len(), rows.len(), "{page:?} @ {dpi}");
    assert!(first.rows.windows(2).all(|p| p[0].bottom <= p[1].top));
    match page {
        Page::General => {
            cards(&first, &[5, 3]);
            assert!(first
                .rows
                .iter()
                .all(|&r| contains(first.sheet, r) && r.bottom - r.top == px(dpi, 54)));
        }
        Page::Interactions => cards(&first, &[4, 5, 3]),
        Page::Naming => {
            cards(&first, &[7, 2]);
            assert_eq!(first.cards[1].top - first.cards[0].bottom, px(dpi, 12));
            for (i, row) in first.rows.iter().enumerate() {
                assert_eq!(row.bottom - row.top, px(dpi, if i == 5 { 72 } else { 52 }));
            }
        }
        Page::Shortcuts => shortcuts(&first),
        _ => {}
    }
    let max = first.scroll_thumb.map_or(0, |(_, _, max)| max);
    let scrolls = matches!(page, Page::Shortcuts | Page::Interactions | Page::Naming);
    assert_eq!(max > 0, scrolls, "{page:?} @ {dpi}");
    assert_eq!(first.scroll_thumb.is_some(), scrolls);
    let (mut seen, mut edits) = (Vec::new(), Vec::new());
    // Overlap viewports so a control clipped at one step must be usable at the next.
    let stride = (first.grid_viewport.bottom - first.grid_viewport.top) / 2;
    loop {
        let layout = compute_layout(&state, client, dpi);
        visit(&layout, page, &rows, &mut seen, &mut edits);
        if state.scroll == max {
            assert!(layout
                .rows
                .last()
                .is_none_or(|&r| contains(layout.sheet, r)));
            break;
        }
        state.scroll = (state.scroll + stride.max(1)).min(max);
    }
    for hit in rows
        .into_iter()
        .flatten()
        .chain((0..7).map(Hit::Tab))
        .chain([Hit::Close, Hit::Cancel, Hit::Apply])
    {
        assert!(seen.contains(&hit), "unreachable {page:?} {hit:?} @ {dpi}");
    }
    for slot in EditSlot::ALL {
        let expected = if slot == EditSlot::NetAddress {
            Page::Network
        } else {
            Page::Naming
        };
        assert_eq!(
            edits.contains(&slot),
            page == expected,
            "{page:?} {slot:?} @ {dpi}"
        );
    }
    if page == Page::Shortcuts {
        for (i, entry) in CATALOG.iter().enumerate() {
            assert_eq!(
                seen.contains(&Hit::ShortcutCell(i)),
                entry.editable(),
                "shortcut {i} @ {dpi}"
            );
        }
    }
}

#[test]
fn preferences_seven_pages_keep_every_control_reachable_at_each_dpi() {
    assert_eq!((WIN_W, WIN_H), (860, 580));
    assert_eq!(
        Page::TABS,
        [
            Page::General,
            Page::Shortcuts,
            Page::Interactions,
            Page::Naming,
            Page::Cache,
            Page::Network,
            Page::About
        ]
    );
    assert_eq!(
        NAMING_CHIPS,
        [
            "{date}",
            "{time}",
            "{timestamp}",
            "{width}",
            "{height}",
            "{sourceApp}",
            "{windowTitle}",
            "{title}",
            "{app}",
            "{shortId}"
        ]
    );
    for dpi in [96, 120, 144, 192] {
        for page in Page::TABS {
            check_page(page, dpi);
        }
    }
}
