//! Pure-offline atomic exporters, step rendering, sensitive auto-redaction, and Print/PDF
//! bridge for `Otter.Native.SopReviewWindow`.
use super::{
    image::Image, pin_palette_source::Source, pin_print_dialog, pin_print_work,
    session_asset_dialog, sop_review_icons::ReviewAction,
};
use otter_core::{
    pixels::{self, Pixels},
    sensitive_patterns,
    sop_document::{
        compute_focus_crop, focus_control, render_step_overlay, SopDocument, SopRect, SopStep,
        MAX_SOP_STEPS,
    },
    wave3_prefs::StepCropMode,
};
use std::{
    fs,
    io::Read,
    os::windows::{
        ffi::OsStringExt,
        fs::{MetadataExt, OpenOptionsExt},
    },
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};
use windows::{
    core::*,
    Win32::{
        Foundation::*,
        Storage::FileSystem::{FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT},
        System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER},
        UI::{
            Shell::{Common::COMDLG_FILTERSPEC, *},
            WindowsAndMessaging::IsWindow,
        },
    },
};

#[path = "sop_export_canvas.rs"]
mod canvas;
#[path = "sop_export_files.rs"]
mod files;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "sop_export_tests.rs"]
mod tests;

pub(super) enum Destination {
    Png(PathBuf),
    Markdown(PathBuf),
    Html(PathBuf),
    Print,
}

/// UI only. A cancelled shell picker is distinct from an unavailable dialog or invalid path.
pub(super) unsafe fn choose(owner: HWND, action: ReviewAction) -> Result<Option<Destination>> {
    let label = crate::ui_text::text(action.label_key());
    Ok(match action {
        ReviewAction::ExportLongPng => pick_save_file(owner, label, "png")?.map(Destination::Png),
        ReviewAction::ExportMarkdown => {
            session_asset_dialog::choose_path(owner, label)?.map(Destination::Markdown)
        }
        ReviewAction::ExportHtml => pick_save_file(owner, label, "html")?.map(Destination::Html),
        ReviewAction::ExportPrint => Some(Destination::Print),
        _ => return Err(E_INVALIDARG.into()),
    })
}

fn check(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Acquire) {
        return Err(HRESULT::from_win32(ERROR_CANCELLED.0).into());
    }
    Ok(())
}

pub(super) enum Prepared {
    File(files::Pending),
    Print(Image),
}

/// Decode, compose and flush on the worker, but leave final publication to the policy owner.
pub(super) fn generate(
    dest: Destination,
    doc: &SopDocument,
    dir: &Path,
    cancel: &AtomicBool,
) -> Result<Prepared> {
    check(cancel)?;
    if !(1..=MAX_SOP_STEPS).contains(&doc.steps.len()) {
        return Err(E_INVALIDARG.into());
    }
    let file = match dest {
        Destination::Markdown(folder) => files::markdown(&folder, doc, dir, cancel)?,
        Destination::Html(path) => files::html(&path, doc, dir, cancel)?,
        Destination::Print | Destination::Png(_) => {
            let _apt = super::Apartment::new()?;
            let image =
                unsafe { canvas::compose(doc, dir, matches!(dest, Destination::Print), cancel)? };
            check(cancel)?;
            let Destination::Png(path) = dest else {
                return Ok(Prepared::Print(image));
            };
            files::png(&path, &image, cancel)?
        }
    };
    Ok(Prepared::File(file))
}

/// Keep the existing modal print preview and printer acceptance on the UI thread.
pub(super) unsafe fn print(owner: HWND, image: Image, authorized: impl Fn() -> bool) -> Result<()> {
    let slot = pin_print_work::WorkerSlot::default();
    pin_print_dialog::open(owner, &slot, Source::from_frozen_image(image), &|| {
        IsWindow(Some(owner)).as_bool() && authorized()
    })
}

/// Treat capture references as leaf names, not arbitrary paths. Check the actual open handle
/// and the IHDR dimensions before allocating or decoding an externally replaced temp file.
fn load_step(temp_dir: &Path, step: &SopStep) -> Option<Image> {
    let name = Path::new(&step.frame_ref);
    let (w, h) = step.frame_size;
    if name.file_name()? != std::ffi::OsStr::new(&step.frame_ref)
        || step.frame_ref.contains(':')
        || !name.extension()?.eq_ignore_ascii_case("png")
        || w.max(h) > 8192
        || otter_core::viewport::checked_image_bytes(w, h)? > 48 << 20
    {
        return None;
    }
    let mut file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(temp_dir.join(name))
        .ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file()
        || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0
        || !(24..=64 << 20).contains(&meta.len())
    {
        return None;
    }
    let len = meta.len() as usize;
    let _lease = pixels::reserve(len)?;
    let mut bytes = vec![0; len];
    file.read_exact(&mut bytes).ok()?;
    if bytes[16..20] != w.to_be_bytes() || bytes[20..24] != h.to_be_bytes() {
        return None;
    }
    let img = crate::capture_history::originals::decode_png(&bytes).ok()?;
    ((img.width, img.height) == step.frame_size).then_some(img)
}

pub(in crate::desktop) fn viewport(step: &SopStep) -> SopRect {
    match step.crop_mode {
        StepCropMode::Full => SopRect {
            x: 0,
            y: 0,
            width: step.frame_size.0,
            height: step.frame_size.1,
        },
        StepCropMode::Focus => compute_focus_crop(step.frame_size, step.click_pt, step.control_box),
    }
}

/// Scale the screenshot first; draw a readable marker in the final output coordinate system.
pub(in crate::desktop) fn render(
    temp_dir: &Path,
    step: &SopStep,
    number: usize,
    target: Option<(u32, u32)>,
    cancel: &AtomicBool,
) -> Option<Image> {
    check(cancel).ok()?;
    let mut image = load_step(temp_dir, step)?;
    let crop = viewport(step);
    let original = (crop.width, crop.height);
    if original != step.frame_size {
        let len = otter_core::viewport::checked_image_bytes(crop.width, crop.height)?;
        let lease = pixels::reserve(len)?;
        let mut out = vec![0; len];
        for (y, row) in out.chunks_exact_mut(crop.width as usize * 4).enumerate() {
            let src = ((crop.y + y as u32) * image.width + crop.x) as usize * 4;
            row.copy_from_slice(&image.pixels[src..src + row.len()]);
        }
        image.pixels = Pixels::from_reserved(out, lease);
    }
    let (w, h) = target.unwrap_or(original);
    if (w, h) != original {
        image.pixels = otter_core::raster_flip::resized_axes_atomic(
            &image.pixels,
            original,
            (w, h),
            false,
            false,
            cancel,
        )
        .ok()?;
    }
    let x = |v: u32| {
        v.checked_sub(crop.x)
            .filter(|&v| v < crop.width)
            .map(|v| v * w / crop.width)
    };
    let y = |v: u32| {
        v.checked_sub(crop.y)
            .filter(|&v| v < crop.height)
            .map(|v| v * h / crop.height)
    };
    let pt = (x(step.click_pt.0)?, y(step.click_pt.1)?);
    let control = focus_control(step.frame_size, step.click_pt, step.control_box).and_then(|r| {
        let (left, top) = (x(r.x)?, y(r.y)?);
        Some(SopRect {
            x: left,
            y: top,
            width: x(r.right() - 1)? + 1 - left,
            height: y(r.bottom() - 1)? + 1 - top,
        })
    });
    render_step_overlay(image.pixels.as_mut_unique()?, (w, h), number, pt, control);
    Some(Image {
        width: w,
        height: h,
        pixels: image.pixels,
    })
}

pub(super) fn redact_text(text: &mut String) {
    for span in sensitive_patterns::find_spans(text).into_iter().rev() {
        text.replace_range(span.start..span.end, "•••");
    }
}
fn mask(image: &mut Image, area: SopRect) -> Result<()> {
    if area.width == 0
        || area.height == 0
        || area.right() > image.width
        || area.bottom() > image.height
    {
        return Err(E_INVALIDARG.into());
    }
    use otter_core::{
        solid_redact::{overwrite, Mask},
        viewport::Point,
    };
    let p = |x: u32, y: u32| Point {
        x: x as f32,
        y: y as f32,
    };
    overwrite(
        image.pixels.as_mut_unique().ok_or(E_FAIL)?,
        (image.width, image.height),
        Mask::Quad([
            p(area.x, area.y),
            p(area.right(), area.y),
            p(area.right(), area.bottom()),
            p(area.x, area.bottom()),
        ]),
        [9, 12, 17],
    )
    .map_err(|_| E_INVALIDARG.into())
}

/// The caller translates the pointer selection into full-frame coordinates, not crop coordinates.
pub(in crate::desktop) fn redact_area(
    dir: &Path,
    step: &mut SopStep,
    rect: SopRect,
    cancel: &AtomicBool,
) -> Result<()> {
    check(cancel)?;
    let mut image = load_step(dir, step).ok_or(E_FAIL)?;
    mask(&mut image, rect)?;
    files::png(&dir.join(&step.frame_ref), &image, cancel)?.commit(cancel)?;
    step.redacted = true;
    Ok(())
}

/// Report true only for actual changes. On cancellation or OCR/write failure the draft stays intact.
pub(super) fn auto_redact_step(
    temp_dir: &Path,
    step: &mut SopStep,
    cancel: &AtomicBool,
) -> Result<bool> {
    check(cancel)?;
    let image = load_step(temp_dir, step).ok_or(E_FAIL)?;
    let (w, h) = step.frame_size;
    let prefer_zh = crate::ui_text::current_language()
        == crate::display_language::DisplayLanguage::SimplifiedChinese;
    let result = otter_media::native_ocr::recognize(w, h, &image.pixels, prefer_zh, cancel);
    check(cancel)?;
    let doc = result.map_err(|_| E_FAIL)?;
    apply_ocr(temp_dir, step, image, &doc, cancel)
}

fn apply_ocr(
    temp_dir: &Path,
    step: &mut SopStep,
    mut image: Image,
    doc: &otter_core::native_ocr_text::OcrDocument,
    cancel: &AtomicBool,
) -> Result<bool> {
    let (w, h) = step.frame_size;
    // Native OCR may return recognized text without a usable source-space rectangle. Never
    // claim a safe result for a sensitive line that cannot be covered on the source image.
    if (doc.source_width, doc.source_height) != (w, h)
        || (doc.full_text.lines().count() != doc.lines.len()
            && !sensitive_patterns::find_spans(&doc.full_text).is_empty())
    {
        return Err(E_FAIL.into());
    }
    let mut masked = false;
    for line in &doc.lines {
        check(cancel)?;
        if !sensitive_patterns::find_spans(&line.text).is_empty() {
            let x0 = line.left as u32;
            let y0 = line.top as u32;
            let x1 = ((line.left + line.width).ceil() as u32).min(w);
            let y1 = ((line.top + line.height).ceil() as u32).min(h);
            if x0 >= x1 || y0 >= y1 {
                return Err(E_FAIL.into());
            }
            let (x, y) = (x0.saturating_sub(2), y0.saturating_sub(2));
            mask(
                &mut image,
                SopRect {
                    x,
                    y,
                    width: (x1 + 2).min(w) - x,
                    height: (y1 + 2).min(h) - y,
                },
            )?;
            masked = true;
        }
    }
    let mut title = step.title.clone();
    let mut note = step.note.clone();
    redact_text(&mut title);
    redact_text(&mut note);
    let changed = masked || title != step.title || note != step.note;
    check(cancel)?;
    if masked {
        let dest = temp_dir.join(&step.frame_ref);
        files::png(&dest, &image, cancel)?.commit(cancel)?;
    }
    step.title = title;
    step.note = note;
    step.redacted |= changed;
    Ok(changed)
}

#[cfg(test)]
pub(super) fn encode_png_bytes(w: u32, h: u32, bgra: &[u8]) -> Result<Vec<u8>> {
    let lease = pixels::reserve(bgra.len()).ok_or(E_OUTOFMEMORY)?;
    let img = Image {
        width: w,
        height: h,
        pixels: Pixels::from_reserved(bgra.to_vec(), lease),
    };
    let encoded = crate::capture_history::originals::encode_png(&img).map_err(|_| E_FAIL)?;
    Ok(encoded.to_vec())
}

unsafe fn pick_save_file(owner: HWND, label: &str, ext: &str) -> Result<Option<PathBuf>> {
    let dlg: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)?;
    dlg.SetOptions(
        dlg.GetOptions()?
            | FOS_FORCEFILESYSTEM
            | FOS_PATHMUSTEXIST
            | FOS_NOCHANGEDIR
            | FOS_DONTADDTORECENT
            | FOS_OVERWRITEPROMPT,
    )?;
    let label = HSTRING::from(label);
    let pattern = HSTRING::from(format!("*.{ext}"));
    dlg.SetTitle(&label)?;
    dlg.SetFileTypes(&[COMDLG_FILTERSPEC {
        pszName: PCWSTR(label.as_ptr()),
        pszSpec: PCWSTR(pattern.as_ptr()),
    }])?;
    dlg.SetDefaultExtension(&HSTRING::from(ext))?;
    dlg.SetFileName(&HSTRING::from(format!("guide.{ext}")))?;
    if let Err(e) = dlg.Show(Some(owner)) {
        if e.code() == HRESULT::from_win32(ERROR_CANCELLED.0) {
            return Ok(None);
        }
        return Err(e);
    }
    let name = dlg.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
    if name.0.is_null() {
        return Err(E_INVALIDARG.into());
    }
    let path = PathBuf::from(std::ffi::OsString::from_wide(name.as_wide()));
    CoTaskMemFree(Some(name.0.cast()));
    if !path.is_absolute()
        || !path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case(ext))
        || path
            .file_name()
            .is_none_or(|s| s.to_string_lossy().contains(':'))
    {
        return Err(E_INVALIDARG.into());
    }
    Ok(Some(path))
}

#[cfg(test)]
pub(super) unsafe fn long_image(doc: &SopDocument, dir: &Path) -> Result<Image> {
    canvas::compose(doc, dir, false, &AtomicBool::new(false))
}

pub(super) unsafe fn warn(owner: HWND, key: &str) {
    use windows::Win32::UI::WindowsAndMessaging::{MB_ICONWARNING, MB_OK};
    if IsWindow(Some(owner)).as_bool() {
        super::modal_message::show(
            Some(owner),
            crate::ui_text::text(key),
            crate::ui_text::text("sop-review-title"),
            MB_OK | MB_ICONWARNING,
        );
    }
}
