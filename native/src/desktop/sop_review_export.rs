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
use windows::core::*;
use windows::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, ERROR_CANCELLED, E_FAIL, E_INVALIDARG, E_OUTOFMEMORY, HWND,
};
use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT,
};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FileSaveDialog, IFileSaveDialog, FOS_DONTADDTORECENT, FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR,
    FOS_OVERWRITEPROMPT, FOS_PATHMUSTEXIST, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::IsWindow;

#[path = "sop_export_canvas.rs"]
mod canvas;
#[path = "sop_export_files.rs"]
mod files;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "sop_export_tests.rs"]
mod tests;

pub(super) enum Destination {
    Png(PathBuf),
    Inline(PathBuf),
    Markdown(PathBuf),
    Html(PathBuf),
    Print,
}

/// UI only. A cancelled shell picker is distinct from an unavailable dialog or invalid path.
pub(super) unsafe fn choose(owner: HWND, action: ReviewAction) -> Result<Option<Destination>> {
    let label = crate::ui_text::text(action.label_key());
    Ok(match action {
        ReviewAction::ExportLongPng => pick_save_file(owner, label, "png")?.map(Destination::Png),
        ReviewAction::ExportInlinePng => {
            pick_save_file(owner, label, "png")?.map(Destination::Inline)
        }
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
    Preview(ReviewAction, Image),
}

// Both direct output and the expanded reader use this same full-resolution raster.
pub(super) fn compose_png(
    action: ReviewAction,
    doc: &SopDocument,
    dir: &Path,
    cancel: &AtomicBool,
) -> Result<Image> {
    check(cancel)?;
    if !(1..=MAX_SOP_STEPS).contains(&doc.steps.len()) {
        return Err(E_INVALIDARG.into());
    }
    let _apt = super::Apartment::new()?;
    unsafe {
        match action {
            ReviewAction::ExportInlinePng => canvas::inline(doc, dir, cancel),
            ReviewAction::ExportLongPng => canvas::compose(doc, dir, false, cancel),
            _ => Err(E_INVALIDARG.into()),
        }
    }
}

pub(super) fn save_png(path: &Path, image: &Image, cancel: &AtomicBool) -> Result<Prepared> {
    check(cancel)?;
    files::png(path, image, cancel).map(Prepared::File)
}

/// Decode, compose and flush on the worker; the UI owns final publication.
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
        Destination::Inline(path) => {
            let image = compose_png(ReviewAction::ExportInlinePng, doc, dir, cancel)?;
            return save_png(&path, &image, cancel);
        }
        Destination::Png(path) => {
            let image = compose_png(ReviewAction::ExportLongPng, doc, dir, cancel)?;
            return save_png(&path, &image, cancel);
        }
        Destination::Print => {
            let _apt = super::Apartment::new()?;
            let image = unsafe { canvas::compose(doc, dir, true, cancel)? };
            check(cancel)?;
            return Ok(Prepared::Print(image));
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
pub(super) fn load_step(temp_dir: &Path, step: &SopStep) -> Option<Image> {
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
    render_frame(temp_dir, step, number, target, cancel, None)
}

#[path = "sop_review_layers.rs"]
mod layers;
pub(super) use layers::{detected_masks, Pin};

pub(super) fn render_frame(
    temp_dir: &Path,
    step: &SopStep,
    number: usize,
    target: Option<(u32, u32)>,
    cancel: &AtomicBool,
    pin: Option<&mut Option<Pin>>,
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
        // Cover source samples before resampling; never blend clear edges into output.
        image.width = crop.width;
        image.height = crop.height;
        for area in layers::visible(step, crop) {
            check(cancel).ok()?;
            mask(&mut image, area).ok()?;
        }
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
    if step.marked {
        let (pt, control) = marker(step, crop, w, h)?;
        render_step_overlay(
            image.pixels.as_mut_unique()?,
            (w, h),
            if number == 0 {
                0
            } else {
                step.number(number - 1)
            },
            pt,
            control,
        );
    }
    image.width = w;
    image.height = h;
    if (w, h) == original {
        let masks: Vec<_> = layers::visible(step, crop).collect();
        if let Some(out) = pin {
            let base = image.clone();
            if !masks.is_empty() {
                let lease = pixels::reserve(image.pixels.len())?;
                image.pixels = Pixels::from_reserved(image.pixels.to_vec(), lease);
            }
            *out = Some(Pin {
                image: base,
                masks: masks.clone(),
            });
        }
        for area in masks {
            check(cancel).ok()?;
            mask(&mut image, area).ok()?;
        }
    }
    Some(image)
}

fn marker(step: &SopStep, crop: SopRect, w: u32, h: u32) -> Option<((u32, u32), Option<SopRect>)> {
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
    Some((pt, control))
}

pub(super) fn attach_masks(step: &mut SopStep, masks: Vec<SopRect>) {
    step.masks = masks;
    let mut title = step.title.clone();
    redact_text(&mut title);
    if title != step.title {
        step.original_title = Some(std::mem::replace(&mut step.title, title));
    }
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
