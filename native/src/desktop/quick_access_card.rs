//! Non-activating topmost capture-excluded layered HWND for one Quick Access card.
use super::quick_access_paint::{paint_card, CardSpec};
use crate::software_dib::Bitmap;
use otter_core::quick_access_model::WorkArea;
use std::{path::PathBuf, sync::Once};
use windows::{
    core::{w, Error, Result, PCWSTR},
    Win32::{
        Foundation::*,
        Graphics::{
            Direct2D::{Common::*, *},
            DirectWrite::*,
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            Gdi::{GdiFlush, AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION},
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Controls::WM_MOUSELEAVE,
            Input::KeyboardAndMouse::{GetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT},
            Shell::{DefSubclassProc, SetWindowSubclass},
            WindowsAndMessaging::*,
        },
    },
};

const CLASS_NAME: PCWSTR = w!("Otter.Native.QuickAccessCard");
const NON_RUDE: PCWSTR = w!("NonRudeHWND");
static REGISTER: Once = Once::new();

pub(super) struct CardWindow {
    pub hwnd: HWND,
    pub item_id: u64,
    surface: Option<Surface>,
    receipt: Option<CardNotice>,
}

#[path = "quick_access_notice.rs"]
mod notice;
use notice::CardNotice;
pub(super) use notice::Receipt;

struct Surface {
    target: ID2D1DCRenderTarget,
    factory: ID2D1Factory,
    dw: IDWriteFactory,
    bitmap: Bitmap,
    size: SIZE,
}

impl Surface {
    unsafe fn allocate(size: SIZE) -> Result<Self> {
        let bitmap = Bitmap::new(D2D_SIZE_U {
            width: size.cx.max(1) as u32,
            height: size.cy.max(1) as u32,
        })?;
        let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let target = factory.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        })?;
        target.BindDC(
            bitmap.dc(),
            &RECT {
                right: size.cx.max(1),
                bottom: size.cy.max(1),
                ..Default::default()
            },
        )?;
        Ok(Self {
            target,
            factory,
            dw,
            bitmap,
            size,
        })
    }
}

unsafe fn register_class() {
    REGISTER.call_once(|| {
        let inst = GetModuleHandleW(None).unwrap_or_default();
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            hInstance: inst.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: CLASS_NAME,
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);
    });
}

impl CardWindow {
    pub(super) unsafe fn create(item_id: u64) -> Result<Self> {
        register_class();
        let inst = GetModuleHandleW(None)?;
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            CLASS_NAME,
            w!(""),
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            Some(inst.into()),
            None,
        )?;
        let mut affinity = 0u32;
        let ok = SetPropW(hwnd, NON_RUDE, Some(HANDLE(1usize as *mut _)))
            .and_then(|()| SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE))
            .and_then(|()| GetWindowDisplayAffinity(hwnd, &mut affinity));
        if ok.is_err() || affinity != WDA_EXCLUDEFROMCAPTURE.0 {
            let _ = DestroyWindow(hwnd);
            return Err(Error::new(
                E_FAIL,
                "Quick Access card capture exclusion unavailable",
            ));
        }
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, item_id as isize);
        Ok(Self {
            hwnd,
            item_id,
            surface: None,
            receipt: None,
        })
    }

    pub(super) fn rebind(&mut self, item_id: u64) {
        if self.item_id == item_id {
            return;
        }
        self.receipt = None;
        self.item_id = item_id;
        unsafe {
            SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, item_id as isize);
        }
    }

    pub(super) fn notice_window(&self) -> Option<HWND> {
        Some(self.receipt.as_ref()?.window.0)
    }

    // Layered windows do not participate in WM_PRINT. Only the synthetic private
    // desktop fixtures request a composite of the two actual DIBs.
    #[cfg(test)]
    pub(super) fn print_notice(&self, name: &str) {
        let Some(dir) = std::env::var_os("OTTER_TEST_EXPORT_LAYOUT_DIR") else {
            return;
        };
        let card = &self.surface.as_ref().unwrap().bitmap;
        let notice = self.receipt.as_ref().unwrap();
        let mut rect = RECT::default();
        let mut badge = RECT::default();
        unsafe {
            GetWindowRect(self.hwnd, &mut rect).unwrap();
            GetWindowRect(notice.window.0, &mut badge).unwrap();
        }
        let mut pixels = card.pixels();
        let width = card.size.width as usize;
        for (y, row) in notice
            .bitmap
            .pixels()
            .chunks_exact(notice.bitmap.size.width as usize)
            .enumerate()
        {
            let start =
                (y + (badge.top - rect.top) as usize) * width + (badge.left - rect.left) as usize;
            for (dst, src) in pixels[start..].iter_mut().zip(row) {
                for i in 0..3 {
                    dst[i] = src[i]
                        .saturating_add((u16::from(dst[i]) * u16::from(255 - src[3]) / 255) as u8);
                }
            }
        }
        let file =
            std::fs::File::create_new(std::path::Path::new(&dir).join(format!("{name}.png")))
                .unwrap();
        let mut png = png::Encoder::new(file, card.size.width, card.size.height);
        png.set_color(png::ColorType::Rgb);
        let rgb: Vec<_> = pixels
            .into_iter()
            .flat_map(|[b, g, r, _]| [r, g, b])
            .collect();
        png.write_header().unwrap().write_image_data(&rgb).unwrap();
    }

    pub(super) fn saved_path(&self, hwnd: HWND) -> Option<PathBuf> {
        let notice = self.receipt.as_ref()?;
        match notice.receipt.as_ref() {
            Receipt::Saved(path) if notice.window.0 == hwnd => Some(path.clone()),
            _ => None,
        }
    }

    pub(super) unsafe fn present(
        &mut self,
        rect: WorkArea,
        dpi: u32,
        spec: &CardSpec,
        alpha: u8,
        receipt: Option<std::rc::Rc<Receipt>>,
    ) -> Result<()> {
        let size = SIZE {
            cx: rect.width().max(1),
            cy: rect.height().max(1),
        };
        if !self
            .surface
            .as_ref()
            .is_some_and(|s| s.size.cx == size.cx && s.size.cy == size.cy)
        {
            self.surface = Some(Surface::allocate(size)?);
        }
        let s = self.surface.as_mut().expect("card surface");
        paint_card(&s.target, &s.factory, &s.dw, size, dpi, spec)?;
        GdiFlush().ok()?;
        let pos = POINT {
            x: rect.left,
            y: rect.top,
        };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: alpha,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        UpdateLayeredWindow(
            self.hwnd,
            None,
            Some(&pos),
            Some(&size),
            Some(s.bitmap.dc()),
            Some(&POINT::default()),
            COLORREF(0),
            Some(&blend),
            ULW_ALPHA,
        )?;
        if !IsWindowVisible(self.hwnd).as_bool() {
            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
        }
        if let Err(error) =
            CardNotice::sync(&mut self.receipt, self.hwnd, rect, dpi, &s.dw, receipt)
        {
            self.receipt = None;
            eprintln!("native-qa-notice: {error}");
        }
        Ok(())
    }

    pub(super) unsafe fn hide(&mut self) {
        self.receipt = None;
        if IsWindowVisible(self.hwnd).as_bool() {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }

    pub(super) unsafe fn destroy(&mut self) {
        self.receipt = None;
        self.surface = None;
        if !self.hwnd.is_invalid() && IsWindow(Some(self.hwnd)).as_bool() {
            let _ = DestroyWindow(self.hwnd);
        }
        self.hwnd = HWND::default();
    }
}

fn lparam_pt(lp: LPARAM) -> POINT {
    POINT {
        x: lp.0 as i16 as i32,
        y: (lp.0 >> 16) as i16 as i32,
    }
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let item_id = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as u64;
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_HOTKEY => {
            let mut pt = POINT::default();
            let over = GetCursorPos(&mut pt)
                .map(|()| WindowFromPoint(pt))
                .unwrap_or_default();
            super::quick_access_dock::on_card_hotkey(hwnd, item_id, wp, lp, over);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_MOUSEMOVE => {
            let tracked = TrackMouseEvent(&mut TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            });
            if tracked.is_ok() {
                super::quick_access_dock::on_card_move(hwnd, item_id, lparam_pt(lp));
            } else {
                super::quick_access_dock::on_card_leave(item_id);
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            super::quick_access_dock::on_card_leave(item_id);
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            super::quick_access_dock::on_card_down(hwnd, item_id, lparam_pt(lp));
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            super::quick_access_dock::on_card_up(hwnd, item_id, lparam_pt(lp), wp);
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            super::quick_access_dock::on_card_context_menu(hwnd, item_id, lparam_pt(lp));
            LRESULT(0)
        }
        WM_CAPTURECHANGED | WM_CANCELMODE => {
            super::quick_access_dock::on_card_cancel_press();
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = (wp.0 >> 16) as i16 as i32;
            super::quick_access_dock::on_stack_wheel(delta);
            LRESULT(0)
        }
        WM_NCDESTROY => {
            let _ = RemovePropW(hwnd, NON_RUDE);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}
