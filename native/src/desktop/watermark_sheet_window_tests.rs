//! Exercise the shared sheet on its owning UI thread. Only read the host between messages;
//! edits, navigation, validation and acceptance all go through actual HWNDs and hit testing.
use super::{
    preferences_theme::px,
    preferences_watermark_modal::ModalHost,
    preferences_watermark_modal_layout::{WHit, WLayout, WSlot},
};
use crate::win_prelude::windowsandmessaging::*;
use crate::{
    desktop::{modal_bitmap_fixture::print_with_surface, pin_layer_tree_paint::gdi_rgb},
    software_dib::Bitmap,
    ui_text,
};
use neuro_mini_ui::theme::Graphite;
use std::path::PathBuf;
use windows::core::{w, HSTRING};
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U;
use windows::Win32::Graphics::Gdi::{ClientToScreen, GdiFlush, GetBkColor, GetPixel, GetTextColor};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

#[path = "watermark_sheet_detection_tests.rs"]
mod detection;

pub(in crate::desktop) struct Scratch(pub(in crate::desktop) PathBuf);

impl Scratch {
    pub(in crate::desktop) unsafe fn new() -> Self {
        let root = crate::test_temp_root().join(format!(
            "wm-{:?}",
            windows::Win32::System::Com::CoCreateGuid().unwrap()
        ));
        std::fs::create_dir(&root).unwrap();
        Self(root)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        std::fs::remove_dir_all(crate::temp_root::fixture_directory(&self.0)).unwrap();
    }
}

unsafe fn host(hwnd: HWND) -> *mut ModalHost {
    assert_eq!(GetWindowThreadProcessId(hwnd, None), GetCurrentThreadId());
    let mut class = [0u16; 64];
    let len = GetClassNameW(hwnd, &mut class) as usize;
    assert_eq!(
        String::from_utf16_lossy(&class[..len]),
        "Otter.PrefsWatermarkModal"
    );
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut ModalHost;
    assert!(!ptr.is_null());
    ptr
}

unsafe fn text(hwnd: HWND) -> String {
    let mut buf = vec![0u16; GetWindowTextLengthW(hwnd) as usize + 1];
    let len = GetWindowTextW(hwnd, &mut buf) as usize;
    String::from_utf16_lossy(&buf[..len])
}

unsafe fn client(hwnd: HWND) -> RECT {
    let mut rc = RECT::default();
    GetClientRect(hwnd, &mut rc).unwrap();
    rc
}

unsafe fn layout(hwnd: HWND) -> WLayout {
    (*host(hwnd)).layout(client(hwnd))
}

unsafe fn edit(hwnd: HWND, slot: WSlot) -> HWND {
    let ctl = GetDlgItem(Some(hwnd), slot.id()).unwrap();
    assert!(IsWindowVisible(ctl).as_bool(), "hidden edit {}", slot.id());
    ctl
}

unsafe fn enter(hwnd: HWND, slot: WSlot, value: &str) {
    let ctl = edit(hwnd, slot);
    SetWindowTextW(ctl, &HSTRING::from(value)).unwrap();
    assert_eq!(text(ctl), value);
}

fn center(rc: RECT) -> LPARAM {
    let xy = ((rc.top + rc.bottom) / 2) << 16 | ((rc.left + rc.right) / 2);
    LPARAM(xy as isize)
}

unsafe fn click(hwnd: HWND, hit: WHit) {
    let rect = layout(hwnd).rect_of(hit).expect("missing sheet hit target");
    SendMessageW(hwnd, WM_LBUTTONDOWN, Some(WPARAM(1)), Some(center(rect)));
    SendMessageW(hwnd, WM_LBUTTONUP, None, Some(center(rect)));
}

fn contains(outer: RECT, inner: RECT) -> bool {
    inner.left >= outer.left
        && inner.top >= outer.top
        && inner.right <= outer.right
        && inner.bottom <= outer.bottom
        && inner.left < inner.right
        && inner.top < inner.bottom
}

unsafe fn check_geometry(hwnd: HWND) {
    let bounds = client(hwnd);
    let lay = layout(hwnd);
    assert!(contains(bounds, lay.sheet) && contains(lay.footer, lay.error));
    assert!(
        lay.sheet.bottom <= lay.error.top,
        "draft and error must not overlap"
    );
    let mut origin = POINT::default();
    ClientToScreen(hwnd, &mut origin).ok().unwrap();
    for slot in WSlot::ALL {
        let control = GetDlgItem(Some(hwnd), slot.id()).unwrap();
        let expected = lay.edits.iter().find(|e| e.slot == slot);
        assert_eq!(
            IsWindowVisible(control).as_bool(),
            expected.is_some(),
            "visibility of edit {}",
            slot.id()
        );
        if let Some(item) = expected {
            let mut actual = RECT::default();
            GetWindowRect(control, &mut actual).unwrap();
            actual.left -= origin.x;
            actual.top -= origin.y;
            actual.right -= origin.x;
            actual.bottom -= origin.y;
            assert_eq!(actual, item.edit_rc, "placement of edit {}", slot.id());
            assert!(
                contains(lay.sheet, item.box_rc) && contains(item.box_rc, actual),
                "clipped edit {}",
                slot.id()
            );
        }
    }
    for hit in [
        WHit::Close,
        WHit::Tab(0),
        WHit::Tab(1),
        WHit::Tab(2),
        WHit::Cancel,
        WHit::Confirm,
        WHit::SaveDefault,
    ] {
        let Some(rc) = lay.rect_of(hit) else {
            assert!(hit == WHit::SaveDefault && (*host(hwnd)).context.is_none());
            continue;
        };
        assert!(contains(bounds, rc));
        assert!(
            rc.bottom <= lay.error.top || rc.left >= lay.error.right,
            "clipped error label"
        );
        assert!(lay.hit_test((rc.left + rc.right) / 2, (rc.top + rc.bottom) / 2) == Some(hit));
    }
}

unsafe fn tab(hwnd: HWND, index: usize) {
    click(hwnd, WHit::Tab(index));
    assert_eq!((*host(hwnd)).tab as usize, index);
    check_geometry(hwnd);
}

unsafe fn render(hwnd: HWND) -> Bitmap {
    let rc = client(hwnd);
    let dib = Bitmap::new(D2D_SIZE_U {
        width: rc.right as u32,
        height: rc.bottom as u32,
    })
    .unwrap();
    SendMessageW(
        hwnd,
        WM_PRINTCLIENT,
        Some(WPARAM(dib.dc().0 as usize)),
        None,
    );
    GdiFlush().ok().unwrap();
    dib
}

unsafe fn different(a: &Bitmap, b: &Bitmap, region: RECT) -> bool {
    (region.top..region.bottom).any(|y| {
        (region.left..region.right).any(|x| GetPixel(a.dc(), x, y) != GetPixel(b.dc(), x, y))
    })
}

unsafe fn check_chrome(hwnd: HWND, theme: Graphite, export: bool) {
    assert_eq!(text(hwnd), ui_text::text("watermark-title"));
    assert_ne!(
        GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_CAPTION.0,
        WS_CAPTION.0
    );
    let mut affinity = WINDOW_DISPLAY_AFFINITY::default();
    GetWindowDisplayAffinity(hwnd, &mut affinity.0).unwrap();
    assert_eq!(
        affinity,
        if export {
            WDA_EXCLUDEFROMCAPTURE
        } else {
            WDA_NONE
        }
    );
    assert_eq!((*host(hwnd)).context.is_some(), export);
    assert!(
        GetDlgItem(Some(hwnd), 20).is_err(),
        "obsolete global policy control"
    );
    let lay = layout(hwnd);
    assert_eq!(lay.rect_of(WHit::SaveDefault).is_some(), export);
    let cancel = lay.rect_of(WHit::Cancel).unwrap();
    let dpi = (*host(hwnd)).dpi;
    let colors = theme.colors();
    let field = edit(hwnd, WSlot::VisPattern);
    let rc = lay.edit_of(WSlot::VisPattern).unwrap();
    let face = |dib: &Bitmap| {
        GetPixel(
            dib.dc(),
            cancel.left + px(dpi, 6),
            (cancel.top + cancel.bottom) / 2,
        )
    };
    let edge = |dib: &Bitmap| GetPixel(dib.dc(), (rc.left + rc.right) / 2, rc.top);
    let _ = SetFocus(Some(hwnd));
    SendMessageW(hwnd, WM_MOUSELEAVE, None, None);
    let idle = render(hwnd);
    assert_eq!(face(&idle), gdi_rgb(colors.control));
    assert_eq!(
        GetPixel(idle.dc(), rc.left, rc.top),
        gdi_rgb(colors.panel),
        "rounded field corner"
    );
    assert_eq!(
        GetPixel(idle.dc(), rc.left + px(dpi, 5), (rc.top + rc.bottom) / 2),
        gdi_rgb(colors.field)
    );
    SendMessageW(hwnd, WM_MOUSEMOVE, None, Some(center(cancel)));
    let hover = render(hwnd);
    assert_eq!(face(&hover), gdi_rgb(colors.hot));
    assert_ne!(face(&idle), face(&hover));
    SendMessageW(hwnd, WM_MOUSELEAVE, None, None);
    let _ = SetFocus(Some(field));
    assert_eq!(GetFocus(), field);
    let focused = render(hwnd);
    assert_ne!(edge(&idle), edge(&focused));
    assert_eq!(edge(&focused), gdi_rgb(colors.accent));
    let _ = SetFocus(Some(hwnd));
    let prop = w!("Otter.Export.Light");
    let previous = RemovePropW(hwnd, prop).ok();
    for obsolete in [false, true] {
        if obsolete {
            SetPropW(hwnd, prop, Some(HANDLE(1usize as *mut _))).unwrap();
        }
        let frame = render(hwnd);
        let dc = frame.dc();
        assert_eq!(
            GetPixel(dc, px(dpi, 10), px(dpi, 10)),
            gdi_rgb(colors.background)
        );
        assert_eq!(face(&frame), gdi_rgb(colors.control));
        for message in [WM_CTLCOLOREDIT, WM_CTLCOLORSTATIC] {
            SendMessageW(
                hwnd,
                message,
                Some(WPARAM(dc.0 as usize)),
                Some(LPARAM(field.0 as isize)),
            );
            assert_eq!(GetBkColor(dc), gdi_rgb(colors.field));
            assert_eq!(GetTextColor(dc), gdi_rgb(colors.text));
        }
        let _ = RemovePropW(hwnd, prop);
    }
    if let Some(previous) = previous {
        SetPropW(hwnd, prop, Some(previous)).unwrap();
    }
    SendMessageW(hwnd, WM_THEMECHANGED, None, None);
    assert_eq!(edit(hwnd, WSlot::VisPattern), field);
}

unsafe fn check_empty_detector(hwnd: HWND, theme: Graphite) {
    let copy = layout(hwnd).rect_of(WHit::DetCopy).unwrap();
    let dpi = (*host(hwnd)).dpi;
    let dib = render(hwnd);
    assert_eq!(
        GetPixel(
            dib.dc(),
            copy.left + px(dpi, 6),
            (copy.top + copy.bottom) / 2
        ),
        gdi_rgb(theme.colors().low)
    );
    assert!(text(edit(hwnd, WSlot::DetOut)).is_empty());
}

pub(in crate::desktop) unsafe fn configure(hwnd: HWND, pass: usize) {
    let theme = if pass == 1 {
        Graphite::Light
    } else {
        Graphite::Dark
    };
    check_chrome(hwnd, theme, true);
    check_geometry(hwnd);
    assert_eq!(text(edit(hwnd, WSlot::VisPattern)), "Otter");
    let print = |name| print_with_surface(hwnd, name, theme.colors().background);
    if pass == 0 {
        print("watermark");
        click(hwnd, WHit::VisToggle);
        enter(hwnd, WSlot::VisPattern, "{sourceApp}");
        click(hwnd, WHit::VisPos(0));
        check_geometry(hwnd);
        enter(hwnd, WSlot::VisStepX, "12");
        click(hwnd, WHit::Confirm);
        assert!(!(*host(hwnd)).done && (*host(hwnd)).result.is_none());
        assert_eq!((*host(hwnd)).error, ui_text::text("watermark-invalid"));
        assert_eq!(text(edit(hwnd, WSlot::VisStepX)), "12");
        let error = layout(hwnd).error;
        let invalid = render(hwnd);
        enter(hwnd, WSlot::VisStepX, "196");
        assert!((&*host(hwnd)).error.is_empty());
        let valid = render(hwnd);
        assert!(
            different(&invalid, &valid, error),
            "error text did not paint"
        );
        print("watermark-tile");
        click(hwnd, WHit::VisPos(4));
        tab(hwnd, 1);
        click(hwnd, WHit::InvToggle);
        enter(hwnd, WSlot::InvPayload, "OtterBlind|{sourceApp}");
        click(hwnd, WHit::LensXray);
        assert!((*host(hwnd)).xray);
        return;
    }
    if pass == 1 {
        print("zh-watermark");
        click(hwnd, WHit::VisPos(0));
        check_geometry(hwnd);
        print("zh-watermark-tile");
        tab(hwnd, 1);
        print("zh-watermark-invisible");
        tab(hwnd, 2);
        check_empty_detector(hwnd, theme);
        print("zh-watermark-detector");
        tab(hwnd, 0);
        enter(hwnd, WSlot::VisPattern, "unsaved");
        click(hwnd, WHit::Cancel);
        assert!((*host(hwnd)).result.is_none());
    } else if pass == 2 {
        enter(hwnd, WSlot::VisPattern, "CANCELLED DRAFT");
        click(hwnd, WHit::VisToggle);
        click(hwnd, WHit::Confirm);
    } else {
        enter(hwnd, WSlot::VisPattern, "EXPLICIT DEFAULT");
        click(hwnd, WHit::SaveDefault);
    }
    assert!((*host(hwnd)).done);
}

pub(in crate::desktop) unsafe fn finish_lens(hwnd: HWND) -> bool {
    let h = &*host(hwnd);
    let context = h.context.as_ref().unwrap();
    let (status, quality) = context.lens_labels(h.mark.invisible.enabled, h.valid, h.xray);
    let expected = ui_text::format(
        "watermark-lens-check",
        &[
            ("alg", "DCT".into()),
            ("payload", "OtterBlind|SYNTHETIC".into()),
        ],
    );
    if status != expected {
        return false;
    }
    assert!(quality.contains("dB"));
    assert!(context.image(true).is_some());
    let lay = layout(hwnd);
    let preview = lay.preview.unwrap();
    let eye = lay.rect_of(WHit::LensEye).unwrap();
    let lens = render(hwnd);
    click(hwnd, WHit::LensEye);
    assert!(!(*host(hwnd)).xray);
    let reference = render(hwnd);
    let stage = RECT {
        right: eye.left,
        ..preview
    };
    let label = RECT {
        left: eye.left,
        top: eye.bottom,
        ..preview
    };
    assert!(
        different(&lens, &reference, stage),
        "lens image did not change"
    );
    assert!(
        different(&lens, &reference, label),
        "lens status did not change"
    );
    click(hwnd, WHit::LensXray);
    assert!((*host(hwnd)).xray);
    let theme = Graphite::Dark;
    print_with_surface(hwnd, "watermark-invisible", theme.colors().background);
    tab(hwnd, 2);
    check_empty_detector(hwnd, theme);
    print_with_surface(hwnd, "watermark-detector", theme.colors().background);
    click(hwnd, WHit::Confirm);
    assert!((*host(hwnd)).done && (*host(hwnd)).result.is_some());
    true
}
