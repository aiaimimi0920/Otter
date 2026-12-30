//! Compact card-bound feedback. The notice follows the card, never the desktop or the cursor.
use super::*;
use crate::desktop::{quick_access_dock as dock, quick_access_paint::color, Window};
use crate::desktop::{silent_capture_job::Ticket, silent_capture_toast::text_layout};
use otter_core::quick_access_model::scale_dip;
use std::rc::Rc;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};

#[derive(Debug)]
pub(in crate::desktop) enum Receipt {
    Copied,
    Saved(PathBuf),
    VaultSaved(Option<&'static str>),
    QrCopied,
    TextCopied,
    // Only local, bounded reason keys. Never paint a clipboard payload, path or raw OS error.
    Failed(&'static str),
    Saving(Ticket),
    Recognizing(Ticket),
    OcrCopied(usize),
    OcrWarning(&'static str),
    ReviewRequired,
}

impl Receipt {
    pub(in crate::desktop) fn pending(&self) -> bool {
        self.progress_ticket().is_some()
    }

    pub(in crate::desktop) fn progress_ticket(&self) -> Option<Ticket> {
        match self {
            Self::Saving(ticket) | Self::Recognizing(ticket) => Some(*ticket),
            _ => None,
        }
    }

    fn labels(&self) -> (String, String) {
        use crate::ui_text::{format1, text};
        let (title, detail) = match self {
            Self::Copied => ("pin-text-copied", "qa-notice-image-copied"),
            Self::VaultSaved(reason) => {
                ("integration-saved", reason.unwrap_or("toast-vault-copied"))
            }
            Self::QrCopied => ("qa-toast-qr-copied", "qa-notice-qr-copied"),
            Self::TextCopied => ("pin-text-copied", "qa-notice-text-copied"),
            Self::Failed(reason) => (*reason, "qa-notice-retry"),
            Self::Saved(path) => {
                return (
                    text("integration-saved").into(),
                    path.file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or(text("qa-notice-saved"))
                        .into(),
                )
            }
            Self::Saving(_) => ("qa-notice-saving", "qa-tip-save"),
            Self::Recognizing(_) => ("qa-notice-recognizing", "toast-ocr-loading"),
            Self::OcrCopied(n) => {
                return (
                    format1("qa-notice-ocr-done", "count", n.to_string()),
                    text("qa-tip-ocr").into(),
                )
            }
            Self::OcrWarning(key) => (
                match *key {
                    "toast-ocr-no-lang-pack" => "qa-notice-no-pack",
                    "toast-ocr-empty" => "qa-notice-empty",
                    "toast-ocr-offline" => "qa-notice-offline",
                    "toast-ocr-clipboard-changed" | "toast-ocr-copy-failed" => {
                        "qa-notice-ocr-not-copied"
                    }
                    _ => "qa-notice-ocr-failed",
                },
                *key,
            ),
            Self::ReviewRequired => ("qa-notice-review", "qa-toast-review-required"),
        };
        (text(title).into(), text(detail).into())
    }
}

pub(super) struct CardNotice {
    #[cfg(test)]
    pub(super) bitmap: Bitmap,
    pub(super) window: Window,
    pub(super) receipt: Rc<Receipt>,
    dpi: u32,
    theme: neuro_mini_ui::theme::Graphite,
    size: SIZE,
    position: POINT,
}

impl CardNotice {
    pub(super) unsafe fn sync(
        current: &mut Option<Self>,
        owner: HWND,
        rect: WorkArea,
        dpi: u32,
        dw: &IDWriteFactory,
        next: Option<Rc<Receipt>>,
    ) -> Result<()> {
        let Some(receipt) = next else {
            *current = None;
            return Ok(());
        };
        let at = |width| POINT {
            x: rect.right - scale_dip(8, dpi) - width,
            y: rect.top + scale_dip(8, dpi),
        };
        let theme = crate::desktop::strip_theme::current();
        let reuse = current
            .as_ref()
            .is_some_and(|n| n.dpi == dpi && Rc::ptr_eq(&n.receipt, &receipt));
        if let Some(n) = current.as_mut().filter(|n| reuse && n.theme == theme) {
            let pos = at(n.size.cx);
            if n.position != pos {
                SetWindowPos(
                    n.window.0,
                    None,
                    pos.x,
                    pos.y,
                    0,
                    0,
                    SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOSIZE,
                )?;
                n.position = pos;
            }
            return Ok(());
        }
        let (title, detail) = receipt.labels();
        let action = matches!(*receipt, Receipt::Saved(_))
            .then(|| crate::ui_text::text("toast-action-locate"));
        let label = windows::core::HSTRING::from(match action {
            Some(locate) => format!("{title} · {locate} — {detail}"),
            None => format!("{title} — {detail}"),
        });
        // Keep the action HWND and any pointer capture across palette-only changes.
        let window = if reuse {
            current.take().expect("matching receipt").window
        } else {
            *current = None;
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                w!("STATIC"),
                &label,
                WS_POPUP | WINDOW_STYLE(0x0100),
                0,
                0,
                1,
                1,
                Some(owner),
                None,
                None,
                None,
            )?;
            let window = Window(hwnd);
            SetWindowSubclass(hwnd, Some(notice_proc), 1, usize::from(action.is_some())).ok()?;
            SetPropW(hwnd, NON_RUDE, Some(HANDLE(1usize as *mut _)))?;
            SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE)?;
            let mut affinity = 0;
            GetWindowDisplayAffinity(hwnd, &mut affinity)?;
            if affinity != WDA_EXCLUDEFROMCAPTURE.0 {
                return Err(Error::from(E_ACCESSDENIED));
            }
            window
        };
        let hwnd = window.0;
        // Measure the same glyph runs we paint, including mixed digits, CJK and ellipses.
        let s = dpi as f32 / 96.;
        let height = scale_dip(32, dpi);
        let limit = (rect.width() - scale_dip(66, dpi)).max(1);
        let measure = |caption: &str, width| {
            text_layout(dw, caption, 12. * s, 600, (width, height as f32), false)
        };
        let link = action.map(|a| measure(a, 80. * s)).transpose()?;
        let extra = link.as_ref().map_or(0., |(_, w)| w + 17. * s);
        let (text, width) = measure(&title, limit as f32 - 40. * s - extra)?;
        let size = SIZE {
            cx: ((width + extra + 42. * s).ceil() as i32).min(limit),
            cy: height,
        };
        let position = at(size.cx);
        let surface = Surface::allocate(size)?;
        paint(&surface, dpi, &receipt, &text, link)?;
        GdiFlush().ok()?;
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        UpdateLayeredWindow(
            hwnd,
            None,
            Some(&position),
            Some(&size),
            Some(surface.bitmap.dc()),
            Some(&POINT::default()),
            COLORREF(0),
            Some(&blend),
            ULW_ALPHA,
        )?;
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        *current = Some(Self {
            #[cfg(test)]
            bitmap: surface.bitmap,
            window,
            receipt,
            dpi,
            size,
            theme,
            position,
        });
        Ok(())
    }
}

unsafe fn paint(
    surface: &Surface,
    dpi: u32,
    receipt: &Receipt,
    title: &IDWriteTextLayout,
    link: Option<(IDWriteTextLayout, f32)>,
) -> Result<()> {
    let s = dpi as f32 / 96.;
    let rt = &surface.target;
    let (w, h) = (surface.size.cx as f32, surface.size.cy as f32);
    use neuro_mini_ui::theme::Feedback;
    let theme = crate::desktop::strip_theme::current();
    let c = theme.colors();
    let tint = match receipt {
        Receipt::Saving(_) | Receipt::Recognizing(_) => Feedback::Info.ink(theme),
        Receipt::OcrWarning(_) | Receipt::ReviewRequired | Receipt::VaultSaved(Some(_)) => c.accent,
        Receipt::Failed(_) => Feedback::Danger.ink(theme),
        _ => Feedback::Success.ink(theme),
    };
    let brush = |rgb| rt.CreateSolidColorBrush(&color(rgb, 1.), None);
    let (bg, edge, ink, signal) = (
        brush(c.panel)?,
        brush(c.edge)?,
        brush(c.text)?,
        brush(tint)?,
    );
    let pt = |x: f32, y: f32| D2D_POINT_2F { x: x * s, y: y * s };
    let line = |x, y, u, v| rt.DrawLine(pt(x, y), pt(u, v), &signal, 1.6 * s, None);
    let face = D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F {
            left: 0.5,
            top: 0.5,
            right: w - 0.5,
            bottom: h - 0.5,
        },
        radiusX: 7. * s,
        radiusY: 7. * s,
    };
    rt.BeginDraw();
    rt.Clear(Some(&D2D1_COLOR_F::default()));
    rt.FillRoundedRectangle(&face, &bg);
    rt.DrawRoundedRectangle(&face, &edge, 1., None);
    rt.DrawLine(pt(1.5, 8.), pt(1.5, 24.), &signal, 2. * s, None);
    rt.DrawEllipse(
        &D2D1_ELLIPSE {
            point: pt(17., 16.),
            radiusX: 7. * s,
            radiusY: 7. * s,
        },
        &signal,
        1.4 * s,
        None,
    );
    if receipt.pending() {
        line(17., 11.5, 17., 16.);
        line(16.5, 15.6, 20.5, 18.);
    } else if matches!(
        receipt,
        Receipt::Copied
            | Receipt::Saved(_)
            | Receipt::VaultSaved(None)
            | Receipt::QrCopied
            | Receipt::TextCopied
            | Receipt::OcrCopied(_)
    ) {
        line(13.4, 16., 16.4, 19.);
        line(15.5, 19., 21., 13.);
    } else {
        line(17., 11.8, 17., 17.);
        line(17., 18.5, 17., 20.1);
    }
    rt.DrawTextLayout(pt(31., 0.), title, &ink, D2D1_DRAW_TEXT_OPTIONS_CLIP);
    if let Some((action, width)) = link {
        let x = (w - width) / s - 11.;
        rt.DrawLine(pt(x - 8., 9.), pt(x - 8., 23.), &edge, s, None);
        ink.SetColor(&color(c.accent, 1.));
        rt.DrawTextLayout(pt(x, 0.), &action, &ink, D2D1_DRAW_TEXT_OPTIONS_CLIP);
    }
    rt.EndDraw(None, None).map_err(Error::from)
}

unsafe extern "system" fn notice_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    clickable: usize,
) -> LRESULT {
    match msg {
        WM_SETCURSOR if clickable != 0 => {
            if let Ok(cursor) = LoadCursorW(None, IDC_HAND) {
                let _ = SetCursor(Some(cursor));
                return LRESULT(1);
            }
            return DefSubclassProc(hwnd, msg, wp, lp);
        }
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_LBUTTONDOWN => {
            let _ = SetCapture(hwnd);
            return LRESULT(0);
        }
        WM_LBUTTONUP if GetCapture() == hwnd => {
            let _ = ReleaseCapture();
            let mut rc = RECT::default();
            if GetClientRect(hwnd, &mut rc).is_err()
                || !crate::desktop::quick_access_input::contains(rc, lparam_pt(lp))
            {
                return LRESULT(0);
            }
        }
        WM_KEYDOWN if matches!(wp.0, 13 | 32) => {}
        WM_NCDESTROY => {
            let _ = windows::Win32::UI::Shell::RemoveWindowSubclass(hwnd, Some(notice_proc), 1);
            let _ = RemovePropW(hwnd, NON_RUDE);
            return DefSubclassProc(hwnd, msg, wp, lp);
        }
        _ => return DefSubclassProc(hwnd, msg, wp, lp),
    }
    let file = dock::saved_path(hwnd);
    let dismissed = dock::dismiss_notice(hwnd);
    if let (Some(id), Some(path)) = (dismissed, file) {
        if let Err(error) = crate::desktop::silent_quick_save::reveal_saved_file(&path) {
            eprintln!("native-qa-locate: {error}");
            dock::finish_card(id, Receipt::Failed("qa-notice-locate"));
        }
    }
    LRESULT(0)
}
