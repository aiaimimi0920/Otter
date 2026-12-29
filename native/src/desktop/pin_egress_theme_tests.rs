//! Real egress controls, but no spooler, network, system clipboard or worker submissions.
use super::*;
use crate::desktop::{
    image::Image, loom_mcp_push_options as push, modal_bitmap_fixture, pin_print_options as print,
    pin_print_preview_paint as paint, pin_print_work, strip_theme, Window,
};
use otter_core::{
    mcp_context_policy::ContextLeaseTtl,
    print_page_plan::{PaginationMode, Settings},
};
use std::sync::{atomic::AtomicBool, Arc};
use windows::Win32::UI::Input::KeyboardAndMouse::{IsWindowEnabled, SetKeyboardState, VK_CONTROL};

enum Preview {
    Print(paint::Sheets),
    Push(Image),
}
impl Panel for Preview {
    unsafe fn init(&mut self, _: HWND) {}
    unsafe fn command(&mut self, _: HWND, _: u16, _: u16) {}
    unsafe fn tick(&mut self, _: HWND) {}
    unsafe fn draw(&self, item: &DRAWITEMSTRUCT) {
        match self {
            Self::Print(sheets) => sheets.draw(item, "10:15"),
            Self::Push(image) => paint::thumbnail(item, Some(image)),
        }
    }
}

unsafe fn inspect(preview: Preview, check: impl FnOnce(HWND)) {
    let _language = modal_bitmap_fixture::access_language();
    let (title, accept, specific) = match &preview {
        Preview::Print(_) => (
            tr("pin-print-title"),
            tr("pin-print-confirm"),
            print::layout().to_vec(),
        ),
        Preview::Push(_) => (
            tr("pin-mcp-title"),
            tr("pin-mcp-confirm"),
            push::layout().to_vec(),
        ),
    };
    let shared = shared_items(title, accept);
    let buf = template(&shared, &specific, title);
    let slot = Slot {
        header: Header::from_items(&shared, &specific),
        panel: RefCell::new(preview),
    };
    let hwnd = CreateDialogIndirectParamW(
        None,
        buf.as_ptr().cast(),
        None,
        Some(procedure::<Preview>),
        LPARAM(&slot as *const _ as isize),
    )
    .unwrap();
    let guard = Window(hwnd);
    check(hwnd);
    drop(guard);
    assert!(!strip_theme::modeless::tracks(hwnd));
}

fn sample() -> Image {
    // Optional non-sensitive visual fixture. The normal test does not need an external file.
    if let Some(path) = std::env::var_os("OTTER_TEST_EGRESS_FRAME") {
        use std::io::Read;
        const LIMIT: u64 = 8 * 1024 * 1024;
        let mut bytes = Vec::new();
        std::fs::File::open(path)
            .unwrap()
            .take(LIMIT + 1)
            .read_to_end(&mut bytes)
            .unwrap();
        assert!(bytes.len() as u64 <= LIMIT);
        let frame = crate::capture_history::originals::decode_png(&bytes).unwrap();
        assert!(frame.width <= 1600 && frame.height <= 2400);
        return frame;
    }
    Image {
        width: 128,
        height: 220,
        pixels: [96, 78, 32, 255].repeat(128 * 220).into(),
    }
}
unsafe fn enabled(hwnd: HWND, id: u16) -> bool {
    IsWindowEnabled(GetDlgItem(Some(hwnd), id.into()).unwrap()).as_bool()
}

// Read only the drop button: the native label or the border must not satisfy the mark check.
unsafe fn verify_chevron(hwnd: HWND, id: u16) {
    use windows::Win32::UI::Controls::{GetComboBoxInfo, COMBOBOXINFO};
    let combo = GetDlgItem(Some(hwnd), id.into()).unwrap();
    let mut info = COMBOBOXINFO {
        cbSize: std::mem::size_of::<COMBOBOXINFO>() as u32,
        ..Default::default()
    };
    GetComboBoxInfo(combo, &mut info).unwrap();
    let (bounds, rgb) = modal_bitmap_fixture::client_rgb(combo);
    let r = info.rcButton;
    let ink = strip_theme::current().colors().text.to_be_bytes();
    let mut marked = 0;
    for x in r.left + 1..r.right - 1 {
        if (r.top + 1..r.bottom - 1).any(|y| {
            let pos = ((y * bounds.right + x) * 3) as usize;
            rgb[pos..pos + 3]
                .iter()
                .zip(&ink[1..])
                .all(|(a, b)| a.abs_diff(*b) < 64)
        }) {
            marked += 1;
        }
    }
    let min = modal_shell::px(combo, 7).min((r.right - r.left - 2) / 2);
    assert!(
        min > 0 && marked >= min,
        "drop mark {marked} columns; need {min}"
    );
}

pub(in crate::desktop) unsafe fn print_pair() {
    let image = sample();
    let image = Image {
        width: image.width,
        height: image.height * 2,
        pixels: image.pixels.repeat(2).into(),
    };
    let settings = Settings {
        mode: PaginationMode::SmartSplit,
        footer: true,
        ..Settings::recommend(image.width, image.height)
    };
    let sheets =
        pin_print_work::build_sheets(&image, None, settings, false, 0, &AtomicBool::new(false))
            .unwrap();
    let pages = sheets.plan.pages.len();
    assert!(pages > 1);
    inspect(Preview::Print(sheets), |hwnd| {
        print::init(hwnd, settings, false, &[]);
        print::ready(hwnd, 0, pages, false);
        modal_bitmap_fixture::dialog_pair(hwnd, "print-preview");
        verify_chevron(hwnd, print::PAPER);
        assert!(!enabled(hwnd, ACCEPT) && !enabled(hwnd, print::PREV));
        assert_eq!(enabled(hwnd, print::NEXT), pages > 2);
        let (selected, ink) = print::settings(hwnd);
        assert_eq!(selected.mode, settings.mode);
        assert_eq!(selected.orientation, settings.orientation);
        assert!(selected.footer && !ink);
        print::lock_for_spool(hwnd);
        assert!(!enabled(hwnd, print::MODE) && !enabled(hwnd, ACCEPT));
        print::spooled(hwnd, 0, pages, true);
        assert!(enabled(hwnd, print::MODE) && enabled(hwnd, ACCEPT));
        assert_eq!(enabled(hwnd, print::NEXT), pages > 2);
        print::stale(hwnd);
        modal_bitmap_fixture::dialog_pair(hwnd, "print-stale");
        assert!(!enabled(hwnd, print::MODE) && !enabled(hwnd, ACCEPT));
    });
}

// Consume commands locally so even a regression can never reach an uploader.
unsafe fn ctrl_enter(hwnd: HWND) -> usize {
    let mut keys = [0; 256];
    keys[VK_CONTROL.0 as usize] = 0x80;
    SetKeyboardState(&keys).unwrap();
    for flags in [1, 1 | (1 << 30)] {
        send(hwnd, 123, WM_KEYDOWN, 13, flags);
    }
    SetKeyboardState(&[0; 256]).unwrap();
    let mut msg = MSG::default();
    let mut count = 0;
    while PeekMessageW(&mut msg, Some(hwnd), WM_COMMAND, WM_COMMAND, PM_REMOVE).as_bool() {
        assert_eq!(msg.wParam.0, ACCEPT as usize);
        count += 1;
    }
    count
}
pub(in crate::desktop) unsafe fn push_pair(
    targets: &[Arc<crate::loom_mcp_context_client::Target>],
) {
    inspect(Preview::Push(sample()), |hwnd| {
        push::init(hwnd, true);
        assert!(!enabled(hwnd, ACCEPT));
        assert_eq!(push::confirm(hwnd).0, ContextLeaseTtl::ALL[0]);
        push::ready(hwnd, targets, "2f7160313bb03489");
        push::detail(hwnd, Some(&targets[0]), true);
        value(hwnd, 123, "Export settings");
        set_segment(hwnd, 121, 1);
        set_checked(hwnd, 122, true);
        modal_bitmap_fixture::dialog_pair(hwnd, "loom-push");
        let (ttl, note, ocr) = push::confirm(hwnd);
        assert_eq!(ttl, ContextLeaseTtl::ALL[1]);
        assert_eq!(note.as_str(), "Export settings");
        assert!(ocr && enabled(hwnd, ACCEPT));
        assert_eq!(ctrl_enter(hwnd), 1);
        push::disable(hwnd);
        failure(hwnd, tr("pin-mcp-failure"));
        modal_bitmap_fixture::dialog_pair(hwnd, "loom-uncertain");
        assert!(!enabled(hwnd, ACCEPT));
        assert_eq!(ctrl_enter(hwnd), 0);
        push::handle(hwnd, "fixture-handle", false);
        modal_bitmap_fixture::dialog_pair(hwnd, "loom-receipt");
        let note = GetDlgItem(Some(hwnd), 123).unwrap();
        assert_ne!(
            GetWindowLongW(note, GWL_STYLE) as u32 & ES_READONLY as u32,
            0
        );
        assert!(enabled(hwnd, 123) && !enabled(hwnd, ACCEPT));
        assert_eq!(ctrl_enter(hwnd), 0);
    });
}
