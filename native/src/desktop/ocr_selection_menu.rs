//! Resolve pixel context before the normal menu changes tools or clears selection.
use super::{label, Menu, State};
use crate::desktop::extension_commands::formula::{self, CopyTarget};
use crate::{desktop as d, surface_clip::Rect, ui_text::text as tr, viewport::Point};
use std::rc::Rc;
use windows::core::Result;
use windows::Win32::Foundation::{HWND, LPARAM, POINT};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{CreatePopupMenu, MF_STRING};
#[path = "ocr_selection_actions.rs"]
mod actions;
#[cfg(test)]
pub(in crate::desktop) use actions::mask;
const COPY: usize = 0x61a0;
const OPEN: usize = 0x61a1;
const TRANSLATE: usize = 0x61a2;
const MASK: usize = 0x61a3;
const COPY_WORD: usize = 0x61a4;
const COPY_LATEX: usize = 0x61a5;

unsafe fn client(hwnd: HWND, lp: LPARAM, screen: bool) -> Option<Point> {
    let mut p = POINT {
        x: lp.0 as i16 as i32,
        y: (lp.0 >> 16) as i16 as i32,
    };
    if screen && !ScreenToClient(hwnd, &mut p).as_bool() {
        return None;
    }
    let f = 96. / GetDpiForWindow(hwnd).max(96) as f32;
    Some(Point {
        x: p.x as f32 * f,
        y: p.y as f32 * f,
    })
}
fn contains(rects: &[Rect], p: Point) -> bool {
    rects.iter().any(|r| {
        p.x >= r.left - 4. && p.y >= r.top - 4. && p.x <= r.right + 4. && p.y <= r.bottom + 4.
    })
}
pub(in crate::desktop) unsafe fn preserve(
    hwnd: HWND,
    state: &State,
    lp: LPARAM,
    screen: bool,
) -> bool {
    client(hwnd, lp, screen)
        .zip(d::extension_input::views(state))
        .is_some_and(|(p, v)| {
            v.ocr_selection()
                .ok()
                .flatten()
                .is_some_and(|(_, r)| contains(&r, p))
        })
}
fn same(state: &State, v: &Rc<d::extension_visuals::Views>, text: &str) -> bool {
    d::extension_input::views(state).is_some_and(|new| Rc::ptr_eq(v, &new))
        && v.ocr_selection()
            .ok()
            .flatten()
            .is_some_and(|(t, _)| t == text)
}
pub(in crate::desktop) unsafe fn copy_selection(
    hwnd: HWND,
    state: &State,
    v: &Rc<d::extension_visuals::Views>,
) -> Result<()> {
    if let Some((text, _)) = v.ocr_selection()? {
        actions::copy(hwnd, &text, || {
            state.lifetime.owns(hwnd) && same(state, v, &text)
        })?;
    }
    Ok(())
}
fn code(state: &State, p: Point) -> Option<(u64, String)> {
    let q = state.canvas.borrow().viewport.image_point(p);
    d::local_ocr_job::code_at(state, [q.x, q.y])
}
// Return only the commands sent to the renderer. Passing an HMENU through
// the whole-pin popup path would append the recycle bin and favorites.
unsafe fn build_items(
    text: &str,
    selected: bool,
    formula_capable: bool,
) -> Result<Vec<crate::native_menu::Item>> {
    let m = Menu(CreatePopupMenu()?);
    if selected && formula_capable {
        label(m.0, COPY_WORD, tr("pin-ocr-copy-word"), MF_STRING)?;
        label(m.0, COPY_LATEX, tr("pin-ocr-copy-latex"), MF_STRING)?;
    } else if selected {
        label(
            m.0,
            COPY,
            &format!("{}\tCtrl+C", tr("pin-ocr-copy-selection")),
            MF_STRING,
        )?;
    }
    let link = actions::web_url(text).is_some();
    if link {
        label(m.0, OPEN, &format!("{}\t↗", tr("pin-ocr-open")), MF_STRING)?;
    }
    if selected {
        // An offline selection still offers a route to connect Loom. Authority
        // and the selected-text limit are checked on invocation, not here.
        label(m.0, TRANSLATE, tr("pin-ocr-translate"), MF_STRING)?;
        label(m.0, MASK, tr("pin-ocr-mask"), MF_STRING)?;
    } else {
        label(
            m.0,
            COPY,
            tr(if link {
                "pin-ocr-copy-link"
            } else {
                "pin-ocr-copy-code"
            }),
            MF_STRING,
        )?;
    }
    crate::native_menu::snapshot(m.0)
}
pub(in crate::desktop) unsafe fn code_items(text: &str) -> Result<Vec<crate::native_menu::Item>> {
    build_items(text, false, false)
}
pub(in crate::desktop) unsafe fn selection_items(
    text: &str,
    model_or_formula_node: bool,
) -> Result<Vec<crate::native_menu::Item>> {
    build_items(
        text,
        true,
        model_or_formula_node || formula::math_hint(text),
    )
}
pub(super) unsafe fn show(hwnd: HWND, state: &State, lp: LPARAM) -> Result<bool> {
    if !d::display_snapshot::static_pin_ready(state) || state.anim_pin.borrow().is_some() {
        return Ok(false);
    }
    let Some(p) = client(hwnd, lp, true) else {
        return Ok(false);
    };
    let point = POINT {
        x: lp.0 as i16 as i32,
        y: (lp.0 >> 16) as i16 as i32,
    };
    let stamp = state.canvas.borrow().editor.document_stamp();
    let valid = || {
        state.lifetime.owns(hwnd)
            && stamp.matches(&state.canvas.borrow().editor)
            && d::display_snapshot::static_pin_ready(state)
            && !state.group_hidden.get()
            && !state.session_end.paused()
    };
    // A QR module can look like a selectable OCR “0”. Prefer actual symbol
    // geometry at the pointer and revalidate its content before dispatch.
    if let Some(found) = code(state, p) {
        let current = || valid() && code(state, p).as_ref() == Some(&found);
        let items = code_items(&found.1)?;
        match d::popup_menu::track_commands(hwnd, state, items, point, current)? {
            OPEN => actions::open(hwnd, &found.1)?,
            COPY => actions::copy(hwnd, &found.1, current)?,
            _ => {}
        }
        return Ok(true);
    }
    if let Some(v) = d::extension_input::views(state) {
        if let Some((text, boxes)) = v.ocr_selection()?.filter(|(_, r)| contains(r, p)) {
            let current = || {
                valid()
                    && same(state, &v, &text)
                    && v.ocr_selection()
                        .ok()
                        .flatten()
                        .is_some_and(|(_, r)| r == boxes)
            };
            let split = v.ocr_formula_selected()
                || formula::available(state)
                || formula::scanned_formula(state, &boxes);
            let items = selection_items(&text, split)?;
            match d::popup_menu::track_commands(hwnd, state, items, point, current)? {
                COPY => actions::copy(hwnd, &text, current)?,
                COPY_WORD => formula::request(hwnd, state, CopyTarget::Word, text, boxes)?,
                COPY_LATEX => formula::request(hwnd, state, CopyTarget::Latex, text, boxes)?,
                OPEN => actions::open(hwnd, &text)?,
                TRANSLATE => d::extension_commands::selection::request(hwnd, state, text)?,
                MASK => actions::mask(hwnd, state, &boxes)?,
                _ => {}
            }
            return Ok(true);
        }
    }
    Ok(false)
}
#[test]
fn ocr_selection_menu_distinguishes_code_selection_and_web_links() {
    for (text, link) in [
        ("https://cli.im/text/other", true),
        ("http://example.org", true),
        ("file:///C:/a", false),
        ("javascript:alert(1)", false),
        ("https://user@example.org", false),
        ("WIFI:S:abc", false),
    ] {
        let items = unsafe { code_items(text) }.unwrap();
        let expected = if link { vec![OPEN, COPY] } else { vec![COPY] };
        assert_eq!(
            items.iter().map(|i| i.command).collect::<Vec<_>>(),
            expected,
            "{text}"
        );
        assert!(
            items
                .iter()
                .all(|i| i.enabled && !i.separator && i.children.is_none() && i.delete.is_none()),
            "{text}"
        );
        if link {
            assert_eq!(items[0].label, format!("{}\t↗", tr("pin-ocr-open")));
        }
        assert_eq!(
            items.last().unwrap().label,
            tr(if link {
                "pin-ocr-copy-link"
            } else {
                "pin-ocr-copy-code"
            })
        );
    }
}

#[test]
fn ocr_selection_menu_offline_formulas_offer_both_formats_without_affecting_codes_or_prose() {
    for (text, node) in [
        ("一般一元二次方程 ax² + bx + c = 0", false),
        ("xₙ₊₁", false),
        ("Δ ≥ 0", false),
        (r"\frac{a}{b}", false),
        ("???", true),
    ] {
        let items = unsafe { selection_items(text, node) }.unwrap();
        assert_eq!(
            items.iter().map(|i| i.command).collect::<Vec<_>>(),
            [COPY_WORD, COPY_LATEX, TRANSLATE, MASK],
            "{text}"
        );
    }
    for text in [
        "2026-12-30 价格 $100",
        "plain words",
        "see https://arxiv.org/abs/2401.00001?x=1",
    ] {
        let items = unsafe { selection_items(text, false) }.unwrap();
        assert_eq!(items[0].command, COPY, "{text}");
    }
    let code = unsafe { code_items("x²=3") }.unwrap();
    assert_eq!(code.len(), 1);
    assert_eq!(code[0].command, COPY);
}

#[test]
fn ocr_selection_menu_shows_translation_without_library_and_splits_copy_only_for_formula_capability(
) {
    for (text, capable, expected) in [
        ("text", false, vec![COPY, TRANSLATE, MASK]),
        (
            "https://example.org",
            false,
            vec![COPY, OPEN, TRANSLATE, MASK],
        ),
        ("text", true, vec![COPY_WORD, COPY_LATEX, TRANSLATE, MASK]),
        (
            "https://example.org",
            true,
            vec![COPY_WORD, COPY_LATEX, OPEN, TRANSLATE, MASK],
        ),
    ] {
        let items = unsafe { selection_items(text, capable) }.unwrap();
        assert_eq!(
            items.iter().map(|i| i.command).collect::<Vec<_>>(),
            expected,
            "{text}, {capable}"
        );
        assert!(items.iter().all(|i| i.enabled && i.children.is_none()));
        if capable {
            assert_eq!(items[0].label, tr("pin-ocr-copy-word"));
            assert_eq!(items[1].label, tr("pin-ocr-copy-latex"));
        } else {
            assert_eq!(
                items[0].label,
                format!("{}\tCtrl+C", tr("pin-ocr-copy-selection"))
            );
        }
    }
}
