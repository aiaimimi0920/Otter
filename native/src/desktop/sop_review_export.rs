//! Pure-offline atomic exporters, step rendering, sensitive auto-redaction, and Print/PDF
//! bridge for `Otter.Native.SopReviewWindow`.
use super::{image::Image, pin_palette_source::Source, pin_print_dialog, pin_print_work};
use otter_core::{
    pixels::{self, Pixels},
    sensitive_patterns,
    sop_document::{compute_focus_crop, render_step_overlay, SopDocument, SopStep},
    sop_export_long_image::{compose_streamed, SopExportError},
    sop_export_text::{export_markdown, export_single_html},
    wave3_prefs::StepCropMode,
};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};
use windows::{
    core::*,
    Win32::{
        Foundation::*,
        Storage::FileSystem::{MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH},
        System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER},
        UI::{
            Shell::{Common::COMDLG_FILTERSPEC, *},
            WindowsAndMessaging::IsWindow,
        },
    },
};

/// Load a step frame PNG from session temp directory into PBGRA pixels.
pub(super) fn load_step_bgra(temp_dir: &Path, step: &SopStep) -> Option<(u32, u32, Vec<u8>)> {
    let path = temp_dir.join(&step.frame_ref);
    let bytes = fs::read(path).ok()?;
    let img = crate::capture_history::originals::decode_png(&bytes).ok()?;
    if (img.width, img.height) != step.frame_size {
        return None;
    }
    Some((img.width, img.height, img.pixels.to_vec()))
}

/// Crop according to `step.crop_mode` and stamp the `#D9FF38` highlight box + serial badge `number`.
pub(super) fn render_step_image(
    temp_dir: &Path,
    step: &SopStep,
    number: usize,
) -> Option<(u32, u32, Vec<u8>)> {
    let (fw, fh, full) = load_step_bgra(temp_dir, step)?;
    let (mut buf, rw, rh, local_pt, local_box) = match step.crop_mode {
        StepCropMode::Full => (full, fw, fh, step.click_pt, step.control_box),
        StepCropMode::Focus => {
            let crop = compute_focus_crop((fw, fh), step.click_pt, step.control_box);
            let mut out = vec![0u8; (crop.width as usize) * (crop.height as usize) * 4];
            for y in 0..crop.height {
                let src = ((crop.y + y) * fw + crop.x) as usize * 4;
                let dst = (y * crop.width) as usize * 4;
                out[dst..dst + crop.width as usize * 4]
                    .copy_from_slice(&full[src..src + crop.width as usize * 4]);
            }
            let pt = (
                step.click_pt.0.saturating_sub(crop.x),
                step.click_pt.1.saturating_sub(crop.y),
            );
            let bx = step.control_box.map(|r| otter_core::sop_document::SopRect {
                x: r.x.saturating_sub(crop.x),
                y: r.y.saturating_sub(crop.y),
                width: r.width,
                height: r.height,
            });
            (out, crop.width, crop.height, pt, bx)
        }
    };
    render_step_overlay(&mut buf, (rw, rh), number, local_pt, local_box);
    Some((rw, rh, buf))
}

pub(super) fn redact_text(text: &mut String) {
    for span in sensitive_patterns::find_spans(text).into_iter().rev() {
        text.replace_range(span.start..span.end, "•••");
    }
}
/// Sanitize draft text even when visual OCR is unavailable. Only mark a successful visual review.
pub(super) fn auto_redact_step(temp_dir: &Path, step: &mut SopStep) -> bool {
    redact_text(&mut step.title);
    redact_text(&mut step.note);
    let Some((w, h, mut bgra)) = load_step_bgra(temp_dir, step) else {
        return false;
    };
    let prefer_zh = crate::ui_text::current_language()
        == crate::display_language::DisplayLanguage::SimplifiedChinese;
    let cancel = AtomicBool::new(false);
    let Ok(doc) = otter_media::native_ocr::recognize(w, h, &bgra, prefer_zh, &cancel) else {
        return false;
    };
    let mut masked = false;
    for line in &doc.lines {
        if sensitive_patterns::classify(&line.text).is_some() {
            let x0 = (line.left.max(0.0) as usize).min(w as usize);
            let y0 = (line.top.max(0.0) as usize).min(h as usize);
            let x1 = ((line.left + line.width).ceil().max(0.0) as usize).min(w as usize);
            let y1 = ((line.top + line.height).ceil().max(0.0) as usize).min(h as usize);
            for y in y0..y1 {
                for x in x0..x1 {
                    let i = (y * w as usize + x) * 4;
                    bgra[i..i + 4].copy_from_slice(&[0x11, 0x0C, 0x09, 0xFF]);
                }
            }
            masked = true;
        }
    }
    if masked {
        let dest = temp_dir.join(&step.frame_ref);
        if encode_png_bytes(w, h, &bgra)
            .and_then(|png| atomic_write(&dest, &png))
            .is_err()
        {
            return false;
        }
    }
    step.redacted = true;
    true
}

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

fn atomic_write(dest: &Path, bytes: &[u8]) -> Result<()> {
    let parent = dest.parent().ok_or(E_INVALIDARG)?;
    fs::create_dir_all(parent).map_err(|_| E_FAIL)?;
    let tmp = parent.join(format!(".otter-{:?}.tmp", unsafe {
        windows::Win32::System::Com::CoCreateGuid()?
    }));
    let mut f = fs::File::create_new(&tmp).map_err(|_| E_FAIL)?;
    let result = (|| {
        f.write_all(bytes).map_err(|_| E_FAIL)?;
        f.sync_all().map_err(|_| E_FAIL)?;
        drop(f);
        let src_w = HSTRING::from(tmp.as_os_str());
        let dst_w = HSTRING::from(dest.as_os_str());
        unsafe {
            MoveFileExW(
                &src_w,
                &dst_w,
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )?;
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

unsafe fn pick_save_file(
    owner: HWND,
    default_name: &str,
    label: &str,
    pattern: &str,
) -> Option<PathBuf> {
    let dlg: IFileSaveDialog =
        CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
    let label_w = HSTRING::from(label);
    let pat_w = HSTRING::from(pattern);
    let spec = [COMDLG_FILTERSPEC {
        pszName: PCWSTR(label_w.as_ptr()),
        pszSpec: PCWSTR(pat_w.as_ptr()),
    }];
    let _ = dlg.SetFileTypes(&spec);
    let _ = dlg.SetFileName(&HSTRING::from(default_name));
    dlg.Show(Some(owner)).ok()?;
    let item = dlg.GetResult().ok()?;
    let pw = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
    let path = PathBuf::from(pw.to_string().ok()?);
    CoTaskMemFree(Some(pw.0 as *const _));
    Some(path)
}

unsafe fn pick_folder(owner: HWND) -> Option<PathBuf> {
    let dlg: IFileOpenDialog =
        CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
    let opts = dlg.GetOptions().ok()?;
    dlg.SetOptions(opts | FOS_PICKFOLDERS).ok()?;
    dlg.Show(Some(owner)).ok()?;
    let item = dlg.GetResult().ok()?;
    let pw = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
    let path = PathBuf::from(pw.to_string().ok()?);
    CoTaskMemFree(Some(pw.0 as *const _));
    Some(path)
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

pub(super) unsafe fn long_image(doc: &SopDocument, dir: &Path) -> Result<Image> {
    use windows::Win32::Graphics::{
        Direct2D::{Common::*, *},
        DirectWrite::*,
        Imaging::*,
    };
    let sizes: Vec<_> = doc
        .steps
        .iter()
        .map(|s| match s.crop_mode {
            StepCropMode::Full => s.frame_size,
            StepCropMode::Focus => {
                let r = compute_focus_crop(s.frame_size, s.click_pt, s.control_box);
                (r.width, r.height)
            }
        })
        .collect();
    let width = otter_core::sop_export_long_image::plan_long_image(&sizes)
        .map_err(|_| E_INVALIDARG)?
        .width;
    let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
    let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
    let wic: IWICImagingFactory =
        CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
    // Measure each heading at the actual export width. Do not clip CJK notes to one line.
    let mut headings = Vec::new();
    let mut heights = Vec::new();
    for (idx, value) in std::iter::once(doc.title.clone())
        .chain(doc.steps.iter().map(|s| {
            if s.note.is_empty() {
                s.title.clone()
            } else {
                format!("{}\n{}", s.title, s.note)
            }
        }))
        .enumerate()
    {
        let x = if idx == 0 { 40 } else { 74 };
        let w = width - x - 40;
        let fmt = dw.CreateTextFormat(
            w!("Segoe UI"),
            None,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            if idx == 0 { 22. } else { 16. },
            w!("en-US"),
        )?;
        let layout = dw.CreateTextLayout(&HSTRING::from(value), &fmt, w as f32, 16384.)?;
        let mut metrics = DWRITE_TEXT_METRICS::default();
        layout.GetMetrics(&mut metrics)?;
        let h = (metrics.height.ceil() as u32).max(1);
        heights.push(h + 20);
        headings.push((x, w, h, layout));
    }
    let (width, height, pixels, _) = compose_streamed(
        &sizes,
        &heights,
        |i| {
            let (w, h, buf) =
                render_step_image(dir, &doc.steps[i], i + 1).ok_or(SopExportError::Geometry)?;
            if (w, h) != sizes[i] {
                return Err(SopExportError::Geometry);
            }
            Ok(buf)
        },
        |plan, canvas| {
            for (idx, (x, w, h, layout)) in headings.into_iter().enumerate() {
                let top = if idx == 0 {
                    24
                } else {
                    plan.cards[idx - 1].y + 10
                };
                let size = (w * h * 4) as usize;
                let _lease = pixels::reserve(size * 2).ok_or(SopExportError::Budget)?;
                // Rasterize only the caption strip, not a second copy of the long canvas.
                let result = (|| -> Result<()> {
                    let bmp = wic.CreateBitmap(
                        w,
                        h,
                        &GUID_WICPixelFormat32bppPBGRA,
                        WICBitmapCacheOnLoad,
                    )?;
                    let target = factory.CreateWicBitmapRenderTarget(
                        &bmp,
                        &D2D1_RENDER_TARGET_PROPERTIES {
                            dpiX: 96.,
                            dpiY: 96.,
                            ..Default::default()
                        },
                    )?;
                    let brush = target.CreateSolidColorBrush(
                        &D2D1_COLOR_F {
                            r: 0.97,
                            g: 0.97,
                            b: 0.94,
                            a: 1.,
                        },
                        None,
                    )?;
                    super::render_frame::draw(&target, || {
                        target.Clear(Some(&if idx == 0 {
                            D2D1_COLOR_F {
                                r: 9. / 255.,
                                g: 12. / 255.,
                                b: 17. / 255.,
                                a: 1.,
                            }
                        } else {
                            D2D1_COLOR_F {
                                r: 14. / 255.,
                                g: 18. / 255.,
                                b: 24. / 255.,
                                a: 1.,
                            }
                        }));
                        target.DrawTextLayout(
                            Default::default(),
                            &layout,
                            &brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        );
                        Ok(())
                    })?;
                    let mut strip = vec![0; size];
                    bmp.CopyPixels(std::ptr::null(), w * 4, &mut strip)?;
                    for (row, src) in strip.chunks_exact(w as usize * 4).enumerate() {
                        let start = ((top as usize + row) * width as usize + x as usize) * 4;
                        canvas[start..start + src.len()].copy_from_slice(src);
                    }
                    Ok(())
                })();
                result.map_err(|_| SopExportError::Geometry)?;
            }
            Ok(())
        },
    )
    .map_err(|_| E_FAIL)?;
    Ok(Image {
        width,
        height,
        pixels,
    })
}

pub(super) unsafe fn export_long_png(
    owner: HWND,
    doc: &SopDocument,
    temp_dir: &Path,
) -> Result<()> {
    let Some(dest) = pick_save_file(owner, "guide.png", "PNG", "*.png") else {
        return Ok(());
    };
    let img = long_image(doc, temp_dir)?;
    let bytes = crate::capture_history::originals::encode_png(&img).map_err(|_| E_FAIL)?;
    atomic_write(&dest, &bytes)
}
fn step_png(dir: &Path, s: &SopStep, n: usize) -> Result<Vec<u8>> {
    let (w, h, buf) = render_step_image(dir, s, n).ok_or(E_FAIL)?;
    encode_png_bytes(w, h, &buf)
}
pub(super) unsafe fn export_markdown_dir(
    owner: HWND,
    doc: &SopDocument,
    temp_dir: &Path,
) -> Result<()> {
    let Some(folder) = pick_folder(owner) else {
        return Ok(());
    };
    let assets = folder.join("assets");
    if doc.steps.is_empty() || folder.join("guide.md").exists() {
        return Err(E_FAIL.into());
    }
    // Never overwrite an existing guide or follow an existing assets junction.
    fs::create_dir(&assets).map_err(|_| E_FAIL)?;
    for (i, s) in doc.steps.iter().enumerate() {
        atomic_write(
            &assets.join(format!("step-{:02}.png", i + 1)),
            &step_png(temp_dir, s, i + 1)?,
        )?;
    }
    atomic_write(&folder.join("guide.md"), export_markdown(doc).as_bytes())
}
pub(super) unsafe fn export_html_file(
    owner: HWND,
    doc: &SopDocument,
    temp_dir: &Path,
) -> Result<()> {
    let Some(dest) = pick_save_file(owner, "guide.html", "HTML", "*.html") else {
        return Ok(());
    };
    if doc.steps.is_empty() {
        return Err(E_INVALIDARG.into());
    }
    let mut budget = 64usize << 20;
    let mut pngs = Vec::new();
    for (i, s) in doc.steps.iter().enumerate() {
        let png = step_png(temp_dir, s, i + 1)?;
        budget = budget.checked_sub(png.len()).ok_or(E_OUTOFMEMORY)?;
        pngs.push(png);
    }
    let refs: Vec<_> = pngs.iter().map(Vec::as_slice).collect();
    let html = export_single_html(doc, &refs);
    atomic_write(&dest, html.as_bytes())
}
pub(super) unsafe fn export_print_pdf(
    owner: HWND,
    doc: &SopDocument,
    temp_dir: &Path,
) -> Result<()> {
    let img = long_image(doc, temp_dir)?;
    let slot = pin_print_work::WorkerSlot::default();
    pin_print_dialog::open(owner, &slot, Source::from_frozen_image(img), &|| {
        IsWindow(Some(owner)).as_bool()
    })?;
    Ok(())
}
