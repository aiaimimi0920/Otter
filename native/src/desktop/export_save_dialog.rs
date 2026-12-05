//! Streamlined dark-glass image export dialog: conditional quality slider,
//! collapsible beautify frame, dual visible + invisible watermark switches, and live preview.
use crate::desktop::{
    dialog_controls,
    export::codec::{Format, Source},
    modal_shell,
    modal_slider::{RangeSlider, SLIDER_CHANGED},
    session_asset_dialog,
};
use otter_core::invisible_watermark::Algorithm;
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
            Controls::DRAWITEMSTRUCT, Input::KeyboardAndMouse::EnableWindow, WindowsAndMessaging::*,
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
pub(super) mod watermark;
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
    long: bool,
    before: bool,
    mark: Mark,
    resolve: &'a dyn Fn() -> Option<String>,
    beautify: beautify::Controls,
    preview: worker::Preview,
    slider: Option<RangeSlider>,
    quality: u8,
    default_dir: PathBuf,
    stem: String,
    custom_status: Option<String>,
    settled_size_text: Option<String>,
    pending_since: Option<std::time::Instant>,
    applied_flags: Option<layout::LayoutFlags>,
    cards: [[i32; 4]; 5],
    footer_y: i32,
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
            lossy,
            beautify: self.beautify.enabled,
            custom_bg: self.beautify.is_custom_bg(),
            lsb_hint,
            long: self.long,
        }
    }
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
    let long = dimensions.0.max(dimensions.1) > crate::image_smart_split::THRESHOLD;
    let tpl = template::template(long);
    let app = std::cell::OnceCell::new();
    let resolve = || app.get_or_init(resolve).clone();
    let init_geom = layout::compute(layout::LayoutFlags {
        long,
        ..Default::default()
    });
    let mut panel = Panel {
        long,
        before: false,
        mark: preference.mark.clone(),
        resolve: &resolve,
        beautify: Default::default(),
        preview: worker::Preview::new(source),
        slider: None,
        quality: 85,
        default_dir: initial_dir,
        stem,
        custom_status: None,
        settled_size_text: None,
        pending_since: Some(std::time::Instant::now()),
        applied_flags: None,
        cards: init_geom.cards,
        footer_y: init_geom.footer_y,
        shown_format: None,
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
        tpl.as_ptr().cast(),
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

unsafe fn sync_invisible_label(hwnd: HWND, mark: &Mark) -> Result<()> {
    let base = crate::ui_text::text("export-invisible-wm");
    let text = format!("{base} · {}", mark.invisible.algorithm.code());
    label(hwnd, layout::WM_INV_SWITCH, &text)
}

unsafe fn sync_layout(hwnd: HWND, p: &mut Panel) -> Result<bool> {
    let flags = p.layout_flags();
    if p.applied_flags != Some(flags) {
        let geom = layout::apply_accordion(hwnd, flags, p.slider.as_ref(), &p.beautify)?;
        p.cards = geom.cards;
        p.footer_y = geom.footer_y;
        p.applied_flags = Some(flags);
        return Ok(true);
    }
    Ok(false)
}

unsafe fn update(hwnd: HWND, p: &mut Panel) -> Result<bool> {
    let relaid_out = sync_layout(hwnd, p)?;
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
    let prev_id = p.shown_format.map(layout::active_format_id);
    let next_id = layout::active_format_id(fmt);
    if prev_id != Some(next_id) {
        p.shown_format = Some(fmt);
        label(
            hwnd,
            layout::FORMAT_TAG,
            crate::ui_text::text(match fmt {
                Format::Jpeg(_) => "export-format-jpeg-hint",
                Format::WebpLossy(_) => "export-format-webp-hint",
                _ => "export-format-lossless-hint",
            }),
        )?;
        for id in prev_id.into_iter().chain(std::iter::once(next_id)) {
            if let Ok(btn) = GetDlgItem(Some(hwnd), id) {
                let _ = InvalidateRect(Some(btn), None, false);
            }
        }
    }
    if let Some(Ok(())) = &p.preview.result {
        p.settled_size_text = Some(crate::ui_text::text("export-preview-ready").into());
        p.pending_since = None;
        if let Some((w, h)) = p.preview.extent() {
            label(hwnd, layout::PREVIEW_EXTENT, &format!("{w} × {h}"))?;
        }
    }
    let msg = if let Some(err) = p.custom_status.as_ref() {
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
                    p.settled_size_text
                        .clone()
                        .unwrap_or_else(|| crate::ui_text::text("export-size-pending").into())
                } else {
                    crate::ui_text::text("export-size-pending").into()
                }
            }
        }
    };
    // Keep Export enabled across quick format/quality switches so IDOK never flashes disabled/enabled.
    let ok = p.beautify.valid_numbers(hwnd) && !matches!(p.preview.result, Some(Err(_)));
    if p.shown_ok_enabled != Some(ok) {
        p.shown_ok_enabled = Some(ok);
        if let Ok(btn) = GetDlgItem(Some(hwnd), IDOK.0) {
            let _ = EnableWindow(btn, ok);
            let _ = InvalidateRect(Some(btn), None, false);
        }
    }
    if p.shown_status_label != msg {
        p.shown_status_label = msg.clone();
        label(hwnd, layout::STATUS_LABEL_ID, &msg)?;
    }
    if active {
        if SetTimer(Some(hwnd), TIMER, 16, None) == 0 {
            return Err(windows::core::Error::from_win32());
        }
    } else {
        let _ = KillTimer(Some(hwnd), TIMER);
    }
    Ok(relaid_out)
}

unsafe fn refresh_mark(hwnd: HWND, panel: &mut Panel) -> Result<()> {
    sync_invisible_label(hwnd, &panel.mark)?;
    panel.preview.mark(&panel.mark, panel.resolve);
    panel.custom_status = None;
    panel.settled_size_text = None;
    panel.pending_since = Some(std::time::Instant::now());
    for ctl in [
        layout::WM_VIS_SWITCH,
        layout::WM_INV_SWITCH,
        layout::PREVIEW_ID,
    ] {
        if let Ok(w) = GetDlgItem(Some(hwnd), ctl) {
            let _ = InvalidateRect(Some(w), None, false);
        }
    }
    Ok(())
}

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    let p = GetWindowLongPtrW(hwnd, USER) as *mut Panel;
    let (cards_ref, fy): (&[[i32; 4]], Option<i32>) = if p.is_null() {
        (&[], Some(268))
    } else {
        (&(*p).cards, Some((*p).footer_y))
    };
    if msg == WM_ERASEBKGND && wp.0 != 0 {
        let dc = windows::Win32::Graphics::Gdi::HDC(wp.0 as *mut _);
        let divs = if p.is_null() {
            [[0, 0, 0]; 2]
        } else {
            layout::compute((*p).layout_flags()).dividers
        };
        modal_shell::paint_surface_with_dividers(hwnd, dc, cards_ref, &divs, fy);
        return 1;
    }
    if let Some(res) = modal_shell::handle_chrome(hwnd, msg, wp, lp, cards_ref, fy) {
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
    let panel = &mut *p;
    if msg == WM_DRAWITEM && lp.0 != 0 {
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
        if layout::draw_button(item, panel) {
            return 1;
        }
    }
    let id = (wp.0 & 0xffff) as i32;
    let notify = ((wp.0 >> 16) & 0xffff) as u16;
    if msg == WM_CLOSE || (msg == WM_COMMAND && id == IDCANCEL.0) {
        let _ = EndDialog(hwnd, 0);
        return 1;
    }
    let result = (|| -> Result<bool> {
        let mut atomic = false;
        match msg {
            WM_INITDIALOG => layout::init_dialog(hwnd, panel)?,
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
                if let Some(mark) =
                    watermark::choose(hwnd, &panel.mark, panel.preview.fork(), panel.resolve)?
                {
                    panel.mark = mark;
                    refresh_mark(hwnd, panel)?;
                }
                atomic = true;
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
                    let _ = update(hwnd, panel)?;
                }
                return Ok(true);
            }
            WM_TIMER if wp.0 == TIMER => {}
            WM_COMMAND if id == IDOK.0 => return destination::confirm(hwnd, panel),
            _ => return Ok(false),
        }
        if msg != WM_TIMER {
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
