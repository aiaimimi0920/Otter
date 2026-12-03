//! One-stop Neuro-themed image export dialog: select format, quality, folder, and filename in a single view.
use crate::desktop::{
    dialog_controls,
    export::codec::{Format, Source},
    session_asset_dialog,
};
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
};
use windows::{
    core::{Result, HSTRING},
    Win32::{
        Foundation::*,
        Graphics::Gdi::InvalidateRect,
        UI::{
            Controls::DRAWITEMSTRUCT,
            Input::KeyboardAndMouse::{EnableWindow, SetFocus},
            WindowsAndMessaging::*,
        },
    },
};

#[path = "beautify_panel.rs"]
mod beautify;
#[path = "export_panel_destination.rs"]
mod destination;
#[path = "export_save_template.rs"]
mod layout;
#[path = "export_panel_template.rs"]
mod template;
use destination::{swap_extension, unique_filename};
#[path = "export_beautify_preference.rs"]
pub(super) mod preference;
#[path = "export_split.rs"]
mod split;
#[path = "watermark_dialog.rs"]
mod watermark;
#[path = "export_preview.rs"]
mod worker;
use crate::desktop::export::watermark::Settings as Mark;

const USER: WINDOW_LONG_PTR_INDEX =
    WINDOW_LONG_PTR_INDEX((2 * std::mem::size_of::<isize>()) as i32);
const TIMER: usize = 1;
const PATH_LIMIT: usize = 4096;

thread_local! {
    static LAST_DIR: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
}

pub(super) struct Choice {
    split: Option<crate::image_smart_split::Page>,
    pub format: Format,
    draft: crate::desktop::export::preview_surface::Draft,
    pub path: PathBuf,
}

struct Panel<'a> {
    before: bool,
    preference: &'a preference::Preference,
    mark: Mark,
    resolve: &'a dyn Fn() -> Option<String>,
    beautify: beautify::Controls,
    preview: worker::Preview,
    slider: Option<layout::QualitySlider>,
    shadow: Option<layout::QualitySlider>,
    quality: u8,
    default_dir: PathBuf,
    stem: String,
    custom_status: Option<String>,
    settled_size_text: Option<String>,
    pending_since: Option<std::time::Instant>,
    shown_format: Option<Format>,
    shown_slider_enabled: Option<bool>,
    shown_ok_enabled: Option<bool>,
    shown_quality_label: String,
    shown_status_label: String,
    value: Option<Choice>,
    fatal: Option<windows::core::Error>,
}

pub(super) unsafe fn choose(
    hwnd: HWND,
    source: Source,
    stem: String,
    default_dir: PathBuf,
    preference: &preference::Preference,
    resolve: &dyn Fn() -> Option<String>,
) -> Result<Option<Choice>> {
    let initial_dir = LAST_DIR
        .with_borrow(|d| d.clone())
        .filter(|d| d.is_dir())
        .unwrap_or(default_dir);
    let dimensions = crate::desktop::export::dimensions(&source.image, Some(&source.editor))?;
    let template =
        template::template(dimensions.0.max(dimensions.1) > crate::image_smart_split::THRESHOLD);
    let app = std::cell::OnceCell::new();
    let resolve = || app.get_or_init(resolve).clone();
    let mut panel = Panel {
        before: false,
        preference,
        mark: preference.mark.clone(),
        resolve: &resolve,
        beautify: Default::default(),
        preview: worker::Preview::new(source),
        slider: None,
        shadow: None,
        quality: 85,
        default_dir: initial_dir,
        stem,
        custom_status: None,
        settled_size_text: None,
        pending_since: Some(std::time::Instant::now()),
        shown_format: None,
        shown_slider_enabled: None,
        shown_ok_enabled: None,
        shown_quality_label: String::new(),
        shown_status_label: String::new(),
        value: None,
        fatal: None,
    };
    panel.beautify.request(&mut panel.preview)?;
    panel.preview.mark(&panel.mark, &resolve);
    let result = DialogBoxIndirectParamW(
        None,
        template.as_ptr().cast(),
        Some(hwnd),
        Some(procedure),
        LPARAM(&mut panel as *mut Panel as isize),
    );
    if let Some(e) = panel.fatal {
        return Err(e);
    }
    if result == -1 {
        return Err(windows::core::Error::from_win32());
    }
    Ok(panel.value)
}

unsafe fn read_field(hwnd: HWND, id: i32) -> String {
    let mut buf = vec![0u16; PATH_LIMIT + 2];
    let len = GetDlgItemTextW(hwnd, id, &mut buf) as usize;
    String::from_utf16_lossy(&buf[..len])
}

unsafe fn label(hwnd: HWND, id: i32, s: &str) -> Result<()> {
    SetDlgItemTextW(hwnd, id, &HSTRING::from(s))
}

unsafe fn update(hwnd: HWND, p: &mut Panel) -> Result<()> {
    let previous_image = p.preview.thumbnail.is_some();
    let active = p.preview.poll();
    if previous_image != p.preview.thumbnail.is_some() {
        let _ = InvalidateRect(
            Some(GetDlgItem(Some(hwnd), layout::PREVIEW_ID)?),
            None,
            false,
        );
    }
    let fmt = p.preview.desired;
    let slider_enabled = matches!(fmt, Format::Jpeg(_) | Format::WebpLossy(_));
    if p.shown_slider_enabled != Some(slider_enabled) {
        p.shown_slider_enabled = Some(slider_enabled);
        if let Some(slider) = p.slider.as_ref() {
            slider.set_enabled(slider_enabled);
        }
    }
    let prev_id = p.shown_format.map(|old| unsafe { active_format_id(old) });
    let next_id = active_format_id(fmt);
    if prev_id != Some(next_id) {
        p.shown_format = Some(fmt);
        for id in prev_id.into_iter().chain(std::iter::once(next_id)) {
            if let Ok(btn) = GetDlgItem(Some(hwnd), id) {
                let _ = InvalidateRect(Some(btn), None, false);
            }
        }
    }
    if let Some(Ok(())) = &p.preview.result {
        p.settled_size_text = Some(crate::ui_text::text("export-preview-ready").into());
        p.pending_since = None;
    }
    let numbers_valid = p.beautify.valid_numbers(hwnd);
    let msg = if !numbers_valid {
        crate::ui_text::text("beautify-numbers-invalid").into()
    } else if let Some(err) = p.custom_status.as_ref() {
        err.clone()
    } else {
        match &p.preview.result {
            Some(Err(e)) => {
                crate::ui_text::format("export-size-failed", &[("error", e.clone().into())])
            }
            Some(Ok(_)) => p.settled_size_text.clone().unwrap_or_default(),
            None => {
                let debounce = p
                    .pending_since
                    .is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(250));
                if debounce {
                    if let Some(prev) = p.settled_size_text.as_ref() {
                        prev.clone()
                    } else {
                        crate::ui_text::text("export-size-pending").into()
                    }
                } else {
                    crate::ui_text::text("export-size-pending").into()
                }
            }
        }
    };
    // Keep Export enabled across quick format/quality switches so IDOK never flashes disabled/enabled.
    let ok = numbers_valid && !matches!(p.preview.result, Some(Err(_)));
    if p.shown_ok_enabled != Some(ok) {
        p.shown_ok_enabled = Some(ok);
        if let Ok(btn) = GetDlgItem(Some(hwnd), IDOK.0) {
            let _ = EnableWindow(btn, ok);
            let _ = InvalidateRect(Some(btn), None, false);
        }
    }
    if p.shown_status_label != msg {
        p.shown_status_label = msg.clone();
        label(hwnd, 201, &msg)?;
    }
    if active {
        if SetTimer(Some(hwnd), TIMER, 16, None) == 0 {
            return Err(windows::core::Error::from_win32());
        }
    } else {
        let _ = KillTimer(Some(hwnd), TIMER);
    }
    Ok(())
}

unsafe fn active_format_id(fmt: Format) -> i32 {
    match fmt {
        Format::Png => 101,
        Format::Jpeg(_) => 102,
        Format::WebpLossless => 103,
        Format::WebpLossy(_) => 104,
    }
}

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    if let Some(reply) = dialog_controls::skin::message(hwnd, msg, wp, lp) {
        return reply;
    }
    if msg == WM_INITDIALOG {
        SetWindowLongPtrW(hwnd, USER, lp.0);
    }
    if let Some(bg) = dialog_controls::background_for(hwnd, msg, wp, lp) {
        return bg;
    }
    let p = GetWindowLongPtrW(hwnd, USER) as *mut Panel;
    if p.is_null() {
        return 0;
    }
    if msg == WM_NCDESTROY {
        SetWindowLongPtrW(hwnd, USER, 0);
        return 0;
    }
    let panel = &mut *p;
    if msg == WM_DRAWITEM {
        let item = &*(lp.0 as *const DRAWITEMSTRUCT);
        let id = item.CtlID as i32;
        if id == layout::PREVIEW_ID {
            use windows::Win32::Graphics::Gdi::{
                GetStockObject, SetDCBrushColor, DC_BRUSH, HBRUSH,
            };
            SetDCBrushColor(
                item.hDC,
                dialog_controls::color(dialog_controls::skin::palette(hwnd).surface),
            );
            crate::desktop::thumbnail_display::paint_on(
                item,
                if panel.before {
                    panel.preview.before()
                } else {
                    panel.preview.thumbnail.as_ref()
                },
                HBRUSH(GetStockObject(DC_BRUSH).0),
            );
            return 1;
        }
        let active = (id == 332 && panel.before)
            || (id == 333 && !panel.before)
            || id == IDOK.0
            || id == active_format_id(panel.preview.desired)
            || id == panel.beautify.active_preset()
            || (id == 330 && panel.mark.enabled);
        dialog_controls::skin::button::draw(item, active);
        return 1;
    }
    let id = (wp.0 & 0xffff) as i32;
    let notify = ((wp.0 >> 16) & 0xffff) as u16;
    if msg == WM_CLOSE || (msg == WM_COMMAND && id == IDCANCEL.0) {
        let _ = EndDialog(hwnd, 0);
        return 1;
    }
    let result = (|| -> Result<bool> {
        match msg {
            WM_INITDIALOG => {
                dialog_controls::skin::install(hwnd, &[302, 303, 307, 321])?;
                split::initialize(hwnd)?;
                panel.beautify.initialize(hwnd)?;
                panel.beautify.render(hwnd)?;
                SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE)?;
                for btn_id in [308, 309, 332, 333].into_iter().chain([
                    330,
                    101,
                    102,
                    103,
                    104,
                    layout::BROWSE_ID,
                    IDOK.0,
                    IDCANCEL.0,
                ]) {
                    if let Ok(btn) = GetDlgItem(Some(hwnd), btn_id) {
                        dialog_controls::button(btn)?;
                    }
                }
                for edit_id in [layout::DIR_EDIT_ID, layout::FILE_EDIT_ID] {
                    if let Ok(edit) = GetDlgItem(Some(hwnd), edit_id) {
                        dialog_controls::edit(edit)?;
                        SendMessageW(edit, 0x00C5, Some(WPARAM(PATH_LIMIT)), Some(LPARAM(0)));
                    }
                }
                let mut rect = RECT {
                    left: 12,
                    top: 82,
                    right: 268,
                    bottom: 98,
                };
                MapDialogRect(hwnd, &mut rect)?;
                panel.slider = Some(layout::QualitySlider::create(hwnd, rect, panel.quality)?);
                let mut shadow = RECT {
                    left: 12,
                    top: 229,
                    right: 74,
                    bottom: 242,
                };
                MapDialogRect(hwnd, &mut shadow)?;
                panel.shadow = Some(layout::QualitySlider::range(hwnd, shadow, 35, 313, 0)?);
                let dir_str = panel.default_dir.to_string_lossy().into_owned();
                label(hwnd, layout::DIR_EDIT_ID, &dir_str)?;
                let initial_file =
                    unique_filename(&panel.default_dir, &panel.stem, panel.preview.desired.ext());
                label(hwnd, layout::FILE_EDIT_ID, &initial_file)?;
                if let Ok(edit) = GetDlgItem(Some(hwnd), layout::FILE_EDIT_ID) {
                    let _ = SetFocus(Some(edit));
                }
            }
            WM_COMMAND if matches!(id, 332 | 333) && notify == BN_CLICKED as u16 => {
                panel.before = id == 332;
                for ctl in [332, 333, layout::PREVIEW_ID] {
                    let _ = InvalidateRect(Some(GetDlgItem(Some(hwnd), ctl)?), None, false);
                }
            }
            WM_COMMAND if id == 330 => {
                if let Some(mark) = watermark::choose(
                    hwnd,
                    &panel.mark,
                    panel.preference,
                    panel.preview.fork(),
                    panel.resolve,
                )? {
                    panel.preview.mark(&mark, panel.resolve);
                    panel.mark = mark;
                    panel.custom_status = None;
                    panel.settled_size_text = None;
                    panel.pending_since = Some(std::time::Instant::now());
                    for ctl in [330, layout::PREVIEW_ID] {
                        let _ = InvalidateRect(Some(GetDlgItem(Some(hwnd), ctl)?), None, false);
                    }
                }
            }
            WM_COMMAND
                if panel.beautify.event(
                    hwnd,
                    id,
                    notify,
                    panel.shadow.as_ref().map(|s| s.value()),
                ) =>
            {
                panel.beautify.request(&mut panel.preview)?;
                panel.beautify.render(hwnd)?;
                panel.custom_status = None;
                let _ = InvalidateRect(
                    Some(GetDlgItem(Some(hwnd), layout::PREVIEW_ID)?),
                    None,
                    false,
                );
                panel.settled_size_text = None;
                panel.pending_since = Some(std::time::Instant::now());
            }
            WM_COMMAND if id == beautify::ASPECT && notify == CBN_EDITCHANGE as u16 => {}
            WM_COMMAND
                if matches!(id, beautify::PADDING | beautify::RADIUS)
                    && notify == EN_CHANGE as u16 => {}
            WM_COMMAND if (101..=104).contains(&id) => {
                panel.custom_status = None;
                let next = match id {
                    101 => Format::Png,
                    102 => Format::Jpeg(panel.quality),
                    103 => Format::WebpLossless,
                    _ => Format::WebpLossy(panel.quality),
                };
                if panel.preview.desired != next {
                    panel.pending_since = Some(std::time::Instant::now());
                    panel.preview.request(next);
                }
                let dir = PathBuf::from(read_field(hwnd, layout::DIR_EDIT_ID).trim());
                let cur_file = read_field(hwnd, layout::FILE_EDIT_ID);
                let updated = swap_extension(&cur_file, next.ext(), &dir, &panel.stem);
                if cur_file != updated {
                    label(hwnd, layout::FILE_EDIT_ID, &updated)?;
                }
            }
            WM_COMMAND if id == layout::QUALITY_ID && notify == layout::QUALITY_CHANGED => {
                if let Some(slider) = panel.slider.as_ref() {
                    let q = slider.value();
                    panel.quality = q;
                    panel.custom_status = None;
                    if matches!(
                        panel.preview.desired,
                        Format::Jpeg(_) | Format::WebpLossy(_)
                    ) {
                        panel.pending_since = Some(std::time::Instant::now());
                        panel.preview.request(
                            if matches!(panel.preview.desired, Format::WebpLossy(_)) {
                                Format::WebpLossy(q)
                            } else {
                                Format::Jpeg(q)
                            },
                        );
                    }
                }
            }
            WM_COMMAND if id == layout::BROWSE_ID => {
                if let Ok(Some(picked)) = session_asset_dialog::choose_path(
                    hwnd,
                    crate::ui_text::text("export-folder-label"),
                ) {
                    panel.custom_status = None;
                    let picked_str = picked.to_string_lossy().into_owned();
                    label(hwnd, layout::DIR_EDIT_ID, &picked_str)?;
                    let cur_file = read_field(hwnd, layout::FILE_EDIT_ID);
                    let updated = swap_extension(
                        &cur_file,
                        panel.preview.desired.ext(),
                        &picked,
                        &panel.stem,
                    );
                    label(hwnd, layout::FILE_EDIT_ID, &updated)?;
                    LAST_DIR.with_borrow_mut(|slot| *slot = Some(picked));
                }
            }
            WM_COMMAND
                if matches!(id, layout::DIR_EDIT_ID | layout::FILE_EDIT_ID)
                    && notify == EN_CHANGE as u16 =>
            {
                if panel.custom_status.take().is_some() {
                    update(hwnd, panel)?;
                }
                return Ok(true);
            }
            WM_TIMER if wp.0 == TIMER => {}
            WM_COMMAND if id == IDOK.0 => return destination::confirm(hwnd, panel),
            _ => return Ok(false),
        }
        if msg != WM_TIMER {
            let text: String = match panel.preview.desired {
                Format::Jpeg(_) => crate::ui_text::format(
                    "export-quality-white",
                    &[("quality", panel.quality.to_string().into())],
                ),
                Format::WebpLossy(_) => crate::ui_text::format(
                    "export-quality-webp",
                    &[("quality", panel.quality.to_string().into())],
                ),
                Format::Png | Format::WebpLossless => {
                    crate::ui_text::text("export-quality-lossless").into()
                }
            };
            if panel.shown_quality_label != text {
                panel.shown_quality_label = text.clone();
                label(hwnd, 200, &text)?;
            }
        }
        update(hwnd, panel)?;
        Ok(true)
    })();
    match result {
        Ok(used) => used as isize,
        Err(e) => {
            panel.fatal = Some(e);
            let _ = EndDialog(hwnd, 0);
            1
        }
    }
}

#[cfg(test)]
#[path = "export_save_dialog_tests.rs"]
mod tests;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "watermark_window_tests.rs"]
mod watermark_window_tests;
