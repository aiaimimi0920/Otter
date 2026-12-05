//! Export pages from the exact lossless, flattened preview. Never accept an editor,
//! capture source or layer stack. Each page commits independently, in order.
use super::{read_field, Format};
use crate::{
    desktop::{export, image::Image, Apartment},
    image_smart_split::{Failure, Page},
    pixels::Pixels,
    ui_text::{format, text},
};
use std::{
    ops::Range,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};
use windows::{
    core::{Error, Result as WinResult, HSTRING},
    Win32::{Foundation::*, UI::WindowsAndMessaging::*},
};
const CONTROL: i32 = 321;
pub(super) unsafe fn initialize(hwnd: HWND) -> WinResult<()> {
    let Ok(combo) = GetDlgItem(Some(hwnd), CONTROL) else {
        return Ok(());
    };
    for item in [text("export-split-single"), "16:9", "A4"] {
        let value = HSTRING::from(item);
        if SendMessageW(
            combo,
            CB_ADDSTRING,
            None,
            Some(LPARAM(value.as_ptr() as isize)),
        )
        .0 < 0
        {
            return Err(Error::from(E_OUTOFMEMORY));
        }
    }
    SendMessageW(combo, CB_LIMITTEXT, Some(WPARAM(32)), None);
    SendMessageW(combo, CB_SETCURSEL, Some(WPARAM(0)), None);
    Ok(())
}

#[cfg(all(
    test,
    any(
        not(feature = "scoped-tests"),
        feature = "test-capture",
        feature = "test-canvas"
    )
))]
#[path = "export_split_entry_tests.rs"]
mod entry_tests;
pub(super) unsafe fn selection(hwnd: HWND, fmt: Format) -> Result<Option<Page>, &'static str> {
    if GetDlgItem(Some(hwnd), CONTROL).is_err() {
        return Ok(None);
    }
    let input = read_field(hwnd, CONTROL);
    let value = input.trim();
    if value == text("export-split-single") {
        return Ok(None);
    }
    if fmt != Format::Png {
        return Err(text("export-split-png"));
    }
    let page = match value {
        "16:9" => Page::Wide,
        "A4" => Page::A4,
        _ => Page::Pixels(
            value
                .parse::<u32>()
                .ok()
                .filter(|n| (1..=16384).contains(n))
                .ok_or_else(|| text("export-split-invalid"))?,
        ),
    };
    Ok(Some(page))
}
fn check(stopped: &impl Fn() -> bool) -> WinResult<()> {
    if stopped() {
        Err(Error::from(E_ABORT))
    } else {
        Ok(())
    }
}
fn extract(
    image: &Image,
    horizontal: bool,
    range: Range<u32>,
    stopped: impl Fn() -> bool,
    reserve: impl FnOnce(usize) -> Option<crate::byte_budget::Lease>,
) -> WinResult<Image> {
    check(&stopped)?;
    let (x, y, w, h) = if horizontal {
        (range.start, 0, range.len() as u32, image.height)
    } else {
        (0, range.start, image.width, range.len() as u32)
    };
    let count =
        crate::viewport::checked_image_bytes(w, h).ok_or_else(|| Error::from(E_INVALIDARG))?;
    let budget = || Error::from(E_OUTOFMEMORY);
    let mut lease = reserve(count).ok_or_else(budget)?;
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(count).map_err(|_| budget())?;
    if !lease.grow_to(bytes.capacity()) {
        return Err(budget());
    }
    for row in y..y + h {
        check(&stopped)?;
        let i = ((row * image.width + x) * 4) as usize;
        bytes.extend_from_slice(&image.pixels[i..i + w as usize * 4]);
    }
    check(&stopped)?;
    Ok(Image {
        width: w,
        height: h,
        pixels: Pixels::from_reserved(bytes, lease),
    })
}
pub(super) fn write_pages(
    base: &Path,
    bytes: Pixels,
    page: Page,
    stop: &AtomicBool,
) -> Result<(), String> {
    let before = |error: String| format("export-split-before", &[("error", error.into())]);
    let stopped = || stop.load(Ordering::Acquire);
    check(&stopped).map_err(|e| before(e.to_string()))?;
    let _apt = Apartment::new().map_err(|e| before(e.to_string()))?;
    let image = Image::from_encoded(&bytes).map_err(|e| before(e.to_string()))?;
    drop(bytes);
    let plan = page
        .plan_cancellable(image.width, image.height, &image.pixels, stopped)
        .map_err(|error| {
            before(match error {
                Failure::Cancelled => Error::from(E_ABORT).to_string(),
                Failure::Dimensions | Failure::TooManyParts => {
                    text("export-split-plan-invalid").into()
                }
            })
        })?;
    let stem = base
        .file_stem()
        .and_then(|n| n.to_str())
        .ok_or_else(|| before(text("export-path-invalid").into()))?;
    let part_path = |n: usize| -> PathBuf { base.with_file_name(format!("{stem}_part{n:02}.png")) };
    for (i, range) in plan.parts.into_iter().enumerate() {
        let path = part_path(i + 1);
        let save = || {
            let tile = extract(
                &image,
                plan.horizontal,
                range,
                stopped,
                crate::pixels::reserve,
            )
            .map_err(|e| e.to_string())?;
            let encoded = export::png_raw(&tile, stop).map_err(|e| e.to_string())?;
            crate::session_file_write::Staged::prepare_bytes(&path, encoded, stop)
                .and_then(|s| s.commit_new(stop))
                .map_err(|e| e.to_string())
        };
        if let Err(error) = save() {
            return Err(format(
                "export-split-part-failed",
                &[
                    ("count", i.to_string().into()),
                    (
                        "last",
                        if i == 0 {
                            text("export-split-none").to_owned()
                        } else {
                            part_path(i).display().to_string()
                        }
                        .into(),
                    ),
                    ("path", path.display().to_string().into()),
                    ("error", error.into()),
                ],
            ));
        }
    }
    Ok(())
}
