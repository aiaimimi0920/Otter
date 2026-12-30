//! DPI-matched selection labels, mode tags and drawing resources.
use super::*;
struct Font(HFONT);
impl Drop for Font {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(self.0.into());
        }
    }
}
struct DcState(HDC, i32);
impl Drop for DcState {
    fn drop(&mut self) {
        unsafe {
            let _ = RestoreDC(self.0, self.1);
        }
    }
}

std::thread_local! {
    static CACHED_FONT: std::cell::RefCell<Option<(u32, Font)>> = const { std::cell::RefCell::new(None) };
    static CACHED_TINT: std::cell::RefCell<Option<crate::software_dib::Bitmap>> = const { std::cell::RefCell::new(None) };
}

pub(in crate::desktop::capture_region) fn clear_cached_resources() {
    CACHED_FONT.with(|slot| {
        slot.borrow_mut().take();
    });
    CACHED_TINT.with(|slot| {
        slot.borrow_mut().take();
    });
}

#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn label_text(rect: RECT) -> String {
    label_text_with(rect, None)
}
fn label_text_with(rect: RECT, suffix: Option<&str>) -> String {
    format!(
        "{} x {}  {}",
        rect.right - rect.left,
        rect.bottom - rect.top,
        suffix.unwrap_or_else(|| crate::ui_text::text("capture-size-more"))
    )
}
unsafe fn select_label_font(dc: HDC, dpi: u32) -> Result<DcState> {
    let scale = |value: i32| (value * dpi as i32 + 48) / 96;
    // Reuse the DPI-matched UI HFONT and 1x1 tint DIB across WM_PAINT frames during a capture session
    // instead of creating and destroying GDI fonts/DIBs/DCs on every 240Hz mouse move; `clear_cached_resources()`
    // releases both handles deterministically when the capture modal exits.
    let font_handle = CACHED_FONT.with(|slot| -> Result<HFONT> {
        let mut guard = slot.borrow_mut();
        if let Some((cached_dpi, font)) = guard.as_ref() {
            if *cached_dpi == dpi {
                return Ok(font.0);
            }
        }
        let created = Font(CreateFontW(
            -scale(11),
            0,
            0,
            0,
            600,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            ANTIALIASED_QUALITY,
            (VARIABLE_PITCH.0 | FF_SWISS.0) as u32,
            w!("Microsoft YaHei UI"),
        ));
        if created.0.is_invalid() {
            return Err(Error::from_win32());
        }
        let handle = created.0;
        *guard = Some((dpi, created));
        Ok(handle)
    })?;
    let saved = SaveDC(dc);
    if saved == 0 {
        return Err(Error::from_win32());
    }
    let guard = DcState(dc, saved); // Restore the DC before releasing fonts.
    if SelectObject(dc, font_handle.into()).is_invalid() {
        return Err(Error::from_win32());
    }
    Ok(guard)
}

pub(in crate::desktop::capture_region) unsafe fn instruction(
    dc: HDC,
    display: RECT,
    dirty: &RECT,
    dpi: u32,
    value: &str,
) -> Result<()> {
    let _saved = select_label_font(dc, dpi)?;
    let scale = |value: i32| (value * dpi as i32 + 48) / 96;
    let pad = scale(12).min((display.right - display.left) / 3);
    let mut text: Vec<u16> = value.encode_utf16().collect();
    let mut size = RECT {
        right: display.right - display.left - 2 * pad,
        ..Default::default()
    };
    let flags = DT_WORDBREAK | DT_NOPREFIX;
    if DrawTextW(dc, &mut text, &mut size, DT_CALCRECT | flags) == 0 {
        return Err(Error::from_win32());
    }
    let width = (size.right + 2 * pad).min(display.right - display.left);
    let left = display.left + (display.right - display.left - width) / 2;
    let height = size.bottom + scale(12);
    let top = (display.top + scale(16))
        .min(display.bottom - height)
        .max(display.top);
    let mut panel = RECT {
        left,
        top,
        right: left + width,
        bottom: (top + height).min(display.bottom),
    };
    if !IntersectRect(&mut RECT::default(), &panel, dirty).as_bool() {
        return Ok(());
    }
    fill(dc, &panel, PANEL)?;
    SetBkMode(dc, TRANSPARENT);
    SetTextColor(dc, SIGNAL);
    panel.left += pad;
    panel.right -= pad;
    panel.top += scale(6);
    if DrawTextW(dc, &mut text, &mut panel, DT_CENTER | flags) == 0 {
        return Err(Error::from_win32());
    }
    Ok(())
}

pub(super) unsafe fn label(
    dc: HDC,
    rect: RECT,
    dpi: u32,
    opaque: bool,
    client: RECT,
    release_hint: Option<&'static str>,
    badge_suffix: Option<&str>,
) -> Result<()> {
    let _saved = select_label_font(dc, dpi)?;
    let scale = |value: i32| (value * dpi as i32 + 48) / 96;
    let mut text: Vec<u16> = label_text_with(rect, badge_suffix).encode_utf16().collect();
    let mut measured = RECT::default();
    if DrawTextW(
        dc,
        &mut text,
        &mut measured,
        DT_CALCRECT | DT_SINGLELINE | DT_NOPREFIX,
    ) == 0
    {
        return Err(Error::from_win32());
    }
    let mut hint = Vec::new();
    let mut size = RECT::default();
    let width = measured.right + scale(18);
    let mut total = width;
    let mut top = rect.top - scale(28);
    if let Some(key) = release_hint {
        hint.extend(crate::ui_text::text(key).encode_utf16());
        if DrawTextW(
            dc,
            &mut hint,
            &mut size,
            DT_CALCRECT | DT_SINGLELINE | DT_NOPREFIX,
        ) == 0
        {
            return Err(Error::from_win32());
        }
        total += size.right + scale(22);
    }
    let left = rect.left.min(client.right - total).max(client.left);
    if top < client.top {
        top = (rect.bottom + scale(2))
            .min(client.bottom - scale(30))
            .max(client.top);
    }
    let panel = RECT {
        left,
        top,
        right: left + width,
        bottom: top + scale(26),
    };
    // Blend a scaled one-pixel color block into only the label background; do not alter the frozen image or recapture the desktop.
    let tint_dc = if !opaque {
        Some(CACHED_TINT.with(|slot| -> Result<HDC> {
            let mut guard = slot.borrow_mut();
            if guard.is_none() {
                *guard = Some(crate::software_dib::Bitmap::new(
                    windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U {
                        width: 1,
                        height: 1,
                    },
                )?);
            }
            Ok(guard.as_ref().unwrap().dc())
        })?)
    } else {
        None
    };
    if let Some(tint_dc) = tint_dc {
        blend(dc, tint_dc, panel, PANEL, 245)?;
    } else {
        fill(dc, &panel, PANEL)?;
    }
    let line = scale(1);
    let inner = RECT {
        left: panel.left + line,
        top: panel.top + line,
        right: panel.right - line,
        bottom: panel.bottom - line,
    };
    for edge in edges(inner, line) {
        if let Some(tint_dc) = tint_dc {
            blend(dc, tint_dc, edge, SIGNAL, 97)?;
        } else {
            fill(dc, &edge, SIGNAL)?;
        }
    }
    SetBkMode(dc, TRANSPARENT);
    SetTextColor(dc, SIGNAL);
    let mut content = RECT {
        left: panel.left + scale(9),
        top: panel.top + scale(5),
        right: panel.right - scale(9),
        bottom: panel.bottom - scale(5),
    };
    if DrawTextW(
        dc,
        &mut text,
        &mut content,
        DT_LEFT | DT_SINGLELINE | DT_NOPREFIX,
    ) == 0
    {
        return Err(Error::from_win32());
    }
    if release_hint.is_some() {
        let left = panel.right + scale(4);
        let r = RECT {
            left,
            right: left + size.right + scale(18),
            ..panel
        };
        fill(dc, &r, PANEL)?;
        let mut text = RECT {
            left: left + scale(9),
            ..r
        };
        DrawTextW(
            dc,
            &mut hint,
            &mut text,
            DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
        );
    }
    Ok(())
}
unsafe fn blend(dc: HDC, source: HDC, rect: RECT, color: COLORREF, alpha: u8) -> Result<()> {
    fill(
        source,
        &RECT {
            left: 0,
            top: 0,
            right: 1,
            bottom: 1,
        },
        color,
    )?;
    AlphaBlend(
        dc,
        rect.left,
        rect.top,
        rect.right - rect.left,
        rect.bottom - rect.top,
        source,
        0,
        0,
        1,
        1,
        BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: alpha,
            AlphaFormat: 0,
        },
    )
    .ok()
}
