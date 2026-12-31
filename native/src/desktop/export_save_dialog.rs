//! Modeless export draft with a scrolling parameter column and fixed live preview.
use crate::desktop::foundation::*;
use crate::desktop::{
    dialog_controls,
    export::codec::{Format, Source},
    modal_shell,
    modal_slider::{RangeSlider, SLIDER_CHANGED},
    session_asset_dialog,
};
use crate::win_prelude::windowsandmessaging::*;
use otter_core::invisible_watermark::Algorithm;
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
};
use windows::core::{Result, HSTRING};
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::UI::Controls::DRAWITEMSTRUCT;
use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;

#[path = "beautify_panel.rs"]
mod beautify;
#[path = "export_panel_destination.rs"]
mod destination;
#[path = "export_footer.rs"]
mod footer;
#[path = "export_save_template.rs"]
mod layout;
#[path = "beautify_remember_button.rs"]
mod remember;
#[path = "export_panel_scroll.rs"]
mod scroll;
#[path = "export_panel_template.rs"]
mod template;
#[path = "export_zoom_controls.rs"]
mod zoom;
use destination::{swap_extension, unique_filename};
#[path = "export_beautify_preference.rs"]
pub(super) mod preference;
#[path = "export_split.rs"]
mod split;
#[path = "watermark_dialog.rs"]
pub(super) mod watermark;
#[path = "export_panel_window.rs"]
pub(super) mod window;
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
    replace: Option<destination::Overwrite>,
    pub format: Format,
    draft: crate::desktop::export::preview_surface::Draft,
    pub path: PathBuf,
}

struct Panel<'a> {
    footer: footer::Footer,
    zoom: zoom::Controls,
    long: bool,
    before: bool,
    overwrite: bool,
    watermark_editor: watermark::Editor,
    mark: Mark,
    resolve: Box<dyn Fn() -> Option<String> + 'a>,
    beautify: beautify::Controls,
    remember: remember::Button,
    preview: worker::Preview,
    slider: Option<RangeSlider>,
    quality: u8,
    default_dir: PathBuf,
    stem: String,
    custom_status: Option<String>,
    settled_size_text: Option<String>,
    pending_since: Option<std::time::Instant>,
    applied_flags: Option<layout::LayoutFlags>,
    viewport: scroll::Viewport,
    shown_format: Option<Format>,
    shown_ok_enabled: Option<bool>,
    shown_quality_label: String,
    shown_status_label: String,
    value: Option<Choice>,
    fatal: Option<windows::core::Error>,
}

impl Panel<'_> {
    fn layout_flags(&self) -> layout::LayoutFlags {
        let lossy = matches!(self.preview.desired, Format::Jpeg(_) | Format::WebpLossy(_));
        let lsb_hint =
            lossy && self.mark.invisible.enabled && self.mark.invisible.algorithm == Algorithm::Lsb;
        layout::LayoutFlags {
            zoom_height: self.zoom.height(),
            lossy,
            beautify: self.beautify.enabled,
            custom_bg: self.beautify.is_custom_bg(),
            lsb_hint,
            long: self.long,
        }
    }
}

#[cfg(test)]
pub(super) unsafe fn choose_zoom(
    hwnd: HWND,
    source: Source,
    stem: String,
    default_dir: PathBuf,
    preference: &preference::Preference,
    resolve: &dyn Fn() -> Option<String>,
    snapshot: Option<otter_core::export_zoom_policy::PinZoomSnapshot>,
) -> Result<Option<Choice>> {
    choose_remembered(
        hwnd,
        source,
        stem,
        default_dir,
        preference,
        resolve,
        snapshot,
        None,
        None,
    )
}

#[cfg(test)]
use window::choose_remembered;

unsafe fn prepare<'a>(
    hwnd: HWND,
    source: Source,
    stem: String,
    default_dir: PathBuf,
    preference: &preference::Preference,
    resolve: impl Fn() -> Option<String> + 'a,
    snapshot: Option<otter_core::export_zoom_policy::PinZoomSnapshot>,
    profile: Option<&crate::desktop::application::appearance::Shared>,
) -> Result<Panel<'a>> {
    let initial_dir = LAST_DIR
        .with_borrow(|d| d.clone())
        .filter(|d| d.is_dir())
        .unwrap_or(default_dir);
    let dimensions = crate::desktop::export::dimensions(&source.image, Some(&source.editor))?;
    let long = dimensions.0.max(dimensions.1) > crate::image_smart_split::THRESHOLD;
    let app = std::cell::OnceCell::new();
    let resolve = move || app.get_or_init(&resolve).clone();
    let mut panel = Panel {
        footer: footer::Footer::new(
            hwnd,
            profile
                .map(|owner| owner.ui_theme())
                .unwrap_or(neuro_mini_ui::theme::Preference::Dark),
        )?,
        zoom: zoom::Controls::new(snapshot),
        long,
        before: false,
        overwrite: false,
        watermark_editor: watermark::Editor::new(&preference.mark),
        mark: preference.mark.clone(),
        resolve: Box::new(resolve),
        beautify: remember::initial(
            profile.and_then(crate::desktop::application::appearance::Shared::saved_template),
            profile
                .map(crate::desktop::application::appearance::Shared::beautify_presets)
                .unwrap_or_default(),
        ),
        remember: remember::Button::new(profile),
        preview: worker::Preview::new(source),
        slider: None,
        quality: 85,
        default_dir: initial_dir,
        stem,
        custom_status: None,
        settled_size_text: None,
        pending_since: Some(std::time::Instant::now()),
        applied_flags: None,
        viewport: scroll::Viewport::default(),
        shown_format: None,
        shown_ok_enabled: None,
        shown_quality_label: String::new(),
        shown_status_label: String::new(),
        value: None,
        fatal: None,
    };
    panel.beautify.request(&mut panel.preview)?;
    panel.preview.mark(&panel.mark, &panel.resolve);
    Ok(panel)
}

unsafe fn read_field(hwnd: HWND, id: i32) -> String {
    let mut buf = vec![0u16; PATH_LIMIT + 2];
    let len = GetDlgItemTextW(hwnd, id, &mut buf) as usize;
    String::from_utf16_lossy(&buf[..len])
}

unsafe fn label(hwnd: HWND, id: i32, s: &str) -> Result<()> {
    SetDlgItemTextW(hwnd, id, &HSTRING::from(s))
}

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    let p = GetWindowLongPtrW(hwnd, USER) as *mut Panel;
    if !p.is_null() {
        if let Some(result) = (*p).footer.message(
            hwnd,
            msg,
            wp,
            lp,
            (*p).custom_status.is_some() || matches!((*p).preview.result, Some(Err(_))),
        ) {
            return result;
        }
    }
    let viewport = p.as_ref().map(|p| &p.viewport);
    if msg == WM_ERASEBKGND && wp.0 != 0 && !p.is_null() {
        (*p).viewport.paint(hwnd, wp, (*p).footer.colors());
        return 1;
    }
    let cards = viewport.map_or(&[][..], |v| &v.cards[..]);
    if let Some(res) =
        modal_shell::handle_chrome(hwnd, msg, wp, lp, cards, viewport.map(|v| v.footer_y))
    {
        return res;
    }
    if msg == WM_INITDIALOG {
        SetWindowLongPtrW(hwnd, USER, lp.0);
    }
    let p = GetWindowLongPtrW(hwnd, USER) as *mut Panel;
    if p.is_null() {
        return 0;
    }
    if msg == WM_NCDESTROY {
        SetWindowLongPtrW(hwnd, USER, 0);
        return 0;
    }
    if msg == WM_DRAWITEM && lp.0 != 0 {
        let panel = &*p;
        let item = &*(lp.0 as *const DRAWITEMSTRUCT);
        if item.CtlID as i32 == layout::WM_LSB_HINT {
            dialog_controls::skin::lossy_warning(item);
            return 1;
        }
        if item.CtlID as i32 == layout::PREVIEW_ID {
            dialog_controls::skin::preview(
                item,
                if panel.before {
                    panel.preview.before()
                } else {
                    panel.preview.thumbnail.as_ref()
                },
            );
            return 1;
        }
        if panel.footer.draw(item) || panel.zoom.draw(item) || layout::draw_button(item, panel) {
            return 1;
        }
    }
    let panel = &mut *p;
    let id = (wp.0 & 0xffff) as i32;
    let id = if msg == WM_COMMAND
        && (wp.0 >> 16) as u16 == BN_CLICKED as u16
        && id == layout::ORIGINAL_DRAFT
        && panel.beautify.enabled
    {
        panel.before = false;
        beautify::TOGGLE
    } else {
        id
    };
    let notify = ((wp.0 >> 16) & 0xffff) as u16;
    if msg == WM_CLOSE || (msg == WM_COMMAND && id == IDCANCEL.0) {
        window::close(hwnd);
        return 1;
    }
    let result = (|| -> Result<bool> {
        let mut atomic = false;
        if scroll::message(hwnd, panel, msg, wp, lp)? {
            return Ok(true);
        }
        match msg {
            WM_COMMAND if notify == BN_CLICKED as u16 && panel.zoom.event(id) => {
                panel.preview.zoom(panel.zoom.request());
                panel.settled_size_text = None;
                panel.custom_status = None;
                panel.pending_since = Some(std::time::Instant::now());
                atomic = true;
            }
            WM_INITDIALOG => layout::init_dialog(hwnd, panel)?,
            WM_COMMAND if id == remember::ID && notify == BN_CLICKED as u16 => {
                remember::event(panel, false);
                atomic = true;
            }
            WM_CONTEXTMENU
                if GetDlgItem(Some(hwnd), remember::ID).is_ok_and(|h| h.0 as usize == wp.0) =>
            {
                remember::event(panel, true);
                atomic = true;
            }
            WM_COMMAND
                if matches!(id, layout::PREVIEW_BEFORE | layout::PREVIEW_AFTER)
                    && notify == BN_CLICKED as u16 =>
            {
                panel.before = id == layout::PREVIEW_BEFORE;
                atomic = true;
            }
            WM_COMMAND if id == layout::WM_VIS_SWITCH && notify == BN_CLICKED as u16 => {
                panel.mark.enabled = !panel.mark.enabled;
                refresh_mark(hwnd, panel)?;
                atomic = true;
            }
            WM_COMMAND if id == layout::WM_INV_SWITCH && notify == BN_CLICKED as u16 => {
                panel.mark.invisible.enabled = !panel.mark.invisible.enabled;
                refresh_mark(hwnd, panel)?;
                atomic = true;
            }
            WM_COMMAND if id == layout::WM_CONFIG_BTN => {
                if watermark::open(hwnd, panel).is_ok() {
                    return Ok(true);
                }
                panel.custom_status = Some(crate::ui_text::text("watermark-open-failed").into());
            }
            WM_TIMER if wp.0 == watermark::POLL => {
                if !watermark::poll(hwnd, panel)? {
                    return Ok(true);
                }
                atomic = true;
            }
            WM_COMMAND if id == layout::OVERWRITE_ID && notify == BN_CLICKED as u16 => {
                status::sync_overwrite(hwnd, panel, true)?;
                panel.custom_status = None;
            }
            WM_COMMAND
                if id == layout::SPLIT_COMBO_ID
                    && matches!(
                        u32::from(notify),
                        CBN_SELCHANGE | CBN_EDITCHANGE | CBN_CLOSEUP
                    ) =>
            {
                status::sync_overwrite(hwnd, panel, false)?;
                panel.custom_status = None;
            }
            WM_COMMAND if panel.beautify.event(hwnd, id, notify) => {
                panel.beautify.request(&mut panel.preview)?;
                panel.custom_status = None;
                panel.settled_size_text = None;
                panel.pending_since = Some(std::time::Instant::now());
                atomic = notify != SLIDER_CHANGED;
            }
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
                atomic = true;
            }
            WM_COMMAND if id == layout::QUALITY_ID && notify == SLIDER_CHANGED => {
                if let Some(slider) = panel.slider.as_ref() {
                    let q = slider.value().clamp(1, 100) as u8;
                    panel.quality = q;
                    label(hwnd, layout::QUALITY_VALUE, &format!("{q}%"))?;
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
                    LAST_DIR.with_borrow_mut(|slot| *slot = Some(picked));
                }
            }
            WM_COMMAND
                if matches!(id, layout::DIR_EDIT_ID | layout::FILE_EDIT_ID)
                    && notify == EN_CHANGE as u16 =>
            {
                if panel.custom_status.take().is_some() {
                    let _ = update(hwnd, panel)?;
                }
                return Ok(true);
            }
            WM_TIMER if wp.0 == TIMER => {}
            WM_COMMAND if id == IDOK.0 => {
                if panel.watermark_editor.is_open()
                    || !windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(hwnd).as_bool()
                {
                    return Ok(true);
                }
                status::sync_overwrite(hwnd, panel, false)?;
                return destination::confirm(hwnd, panel);
            }
            _ => return Ok(false),
        }
        if msg != WM_TIMER {
            let heading = if panel.beautify.enabled {
                let ratio = beautify::RATIOS
                    .iter()
                    .find(|(r, _)| *r == panel.beautify.ratio)
                    .map_or("", |(_, s)| *s);
                format!("{} {}", crate::ui_text::text("export-output-framed"), ratio)
            } else {
                crate::ui_text::text("export-output-original").to_owned()
            };
            label(hwnd, layout::PREVIEW_HEADING, heading.trim_end())?;
            let text = crate::ui_text::text("export-quality-short");
            if panel.shown_quality_label != text {
                panel.shown_quality_label = text.into();
                label(hwnd, layout::QUALITY_LABEL_ID, text)?;
            }
        }
        let relaid_out = update(hwnd, panel)?;
        if atomic || relaid_out {
            modal_shell::present_atomic(hwnd);
        }
        Ok(true)
    })();
    match result {
        Ok(used) => used as isize,
        Err(e) => {
            #[cfg(test)]
            eprintln!("export dialog failed during message {msg:#x}: {e}");
            panel.fatal = Some(e);
            window::close(hwnd);
            1
        }
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "beautify_explicit_memory_tests.rs"]
mod explicit_memory_tests;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "export_save_dialog_tests.rs"]
mod tests;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "watermark_window_tests.rs"]
mod watermark_window_tests;

#[path = "export_panel_status.rs"]
mod status;
use status::{refresh_mark, sync_invisible_label, sync_layout, update};
