//! Test-support inspection and input-dispatch hooks for `SurfaceWindow` shared with `otter-native` integration tests.
use super::*;
use crate::surface_javascript::fixture;
use crate::surface_presentation::Presentation;
use windows::Win32::{
    Graphics::{
        Direct2D::{Common::*, *},
        Dxgi::Common::*,
        Imaging::*,
    },
    System::Com::*,
    UI::Input::KeyboardAndMouse::GetFocus,
};

fn render_presentation(frame: &Presentation) -> Vec<u8> {
    unsafe {
        let wic: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).unwrap();
        let bitmap = wic
            .CreateBitmap(
                200,
                80,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapCacheOnLoad,
            )
            .unwrap();
        let factory: ID2D1Factory =
            D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).unwrap();
        let target = factory
            .CreateWicBitmapRenderTarget(
                &bitmap,
                &D2D1_RENDER_TARGET_PROPERTIES {
                    dpiX: 96.,
                    dpiY: 96.,
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    ..Default::default()
                },
            )
            .unwrap();
        let brush = target
            .CreateSolidColorBrush(&D2D1_COLOR_F::default(), None)
            .unwrap();
        target.BeginDraw();
        target.Clear(Some(&D2D1_COLOR_F::default()));
        frame.draw(&target, &brush).unwrap();
        target.EndDraw(None, None).unwrap();
        let mut pixels = vec![0; 200 * 80 * 4];
        bitmap
            .CopyPixels(std::ptr::null(), 800, &mut pixels)
            .unwrap();
        pixels
    }
}

fn hover_point(window: &SurfaceWindow, id: &str) -> [i32; 2] {
    let host = window.state.host.borrow();
    let presentation = host.as_ref().unwrap().presentation();
    let g = presentation
        .geometry()
        .nodes()
        .iter()
        .find(|g| g.id() == id)
        .unwrap();
    let scale = window.viewport().unwrap().ratio() as f32;
    g.origin().map(|v| (v * scale).round() as i32 + 4)
}

impl SurfaceWindow {
    pub fn javascript_focus_request_for_test(&self, focus: bool) {
        let id = self
            .state
            .host
            .borrow()
            .as_ref()
            .unwrap()
            .presentation()
            .scene()
            .root()
            .children()[if focus { 2 } else { 3 }]
        .id()
        .to_owned();
        self.javascript_queue_click_for_test(&id);
    }

    pub fn javascript_first_button_for_test(&self) -> String {
        fn find(node: &crate::surface_scene::Node) -> Option<&str> {
            if node.kind() == crate::surface_scene::Kind::Button {
                Some(node.id())
            } else {
                node.children().iter().find_map(find)
            }
        }
        let host = self.state.host.borrow();
        find(host.as_ref().unwrap().presentation().scene().root())
            .expect("fixture button missing")
            .to_owned()
    }

    pub fn javascript_text_for_test(&self) -> String {
        let host = self.state.host.borrow();
        fixture::text(host.as_ref().unwrap().presentation().scene()).to_owned()
    }

    pub fn javascript_apartment_for_test() -> impl Drop {
        crate::Apartment::new().unwrap()
    }

    // Only for the local/authorized-HTTPS actual-child fixtures; do not broaden production HWND/click API visibility.
    pub fn javascript_paint_click_for_test(
        &self,
        button: &str,
        binding: &crate::surface_live_binding::Binding,
        revision: u64,
    ) -> String {
        self.set_pointer_enabled(true).unwrap();
        assert_eq!(self.javascript_text_for_test(), "原生🙂:42:0");
        self.javascript_queue_click_for_test(button);
        let candidate = self
            .take_click()
            .expect("real HWND pointer did not produce a candidate");
        let target = candidate.node_id.clone();
        assert!(self
            .click_events_for_candidate(candidate, binding, revision)
            .unwrap()
            .is_empty());
        target
    }

    /// Grant no permission or consume candidates; Application must schedule sync_input/listener/batch itself.
    pub fn javascript_queue_click_for_test(&self, button: &str) {
        assert!(self.pointer_enabled());
        unsafe {
            SendMessageW(self.hwnd, WM_PAINT, None, None);
        }
        assert!(self.take_error().is_none());
        let point = {
            let host = self.state.host.borrow();
            let presentation = host.as_ref().unwrap().presentation();
            let geometry = presentation
                .geometry()
                .nodes()
                .iter()
                .find(|node| node.id() == button)
                .unwrap();
            let dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(self.hwnd) } as f32 / 96.;
            std::array::from_fn::<_, 2, _>(|axis| {
                ((geometry.origin()[axis] + geometry.size()[axis] / 2.) * dpi).round() as i32
            })
        };
        assert_eq!(self.hit_test(point).unwrap().as_deref(), Some(button));
        let packed = (point[0] as u16 as u32) | ((point[1] as u16 as u32) << 16);
        unsafe {
            SendMessageW(
                self.hwnd,
                WM_LBUTTONDOWN,
                None,
                Some(LPARAM(packed as isize)),
            );
            SendMessageW(self.hwnd, WM_LBUTTONUP, None, Some(LPARAM(packed as isize)));
        }
        assert!(self.has_pending_click());
    }

    pub fn javascript_canvas_pixel_for_test(&self, x: usize, y: usize) -> [u8; 4] {
        let pixels = {
            let host = self.state.host.borrow();
            render_presentation(host.as_ref().unwrap().presentation())
        };
        pixels[(y * 200 + x) * 4..(y * 200 + x + 1) * 4]
            .try_into()
            .unwrap()
    }

    pub fn javascript_hover_message_for_test(&self, message: u32) {
        let id = self
            .state
            .host
            .borrow()
            .as_ref()
            .unwrap()
            .presentation()
            .scene()
            .root()
            .children()[1]
            .children()[0]
            .id()
            .to_owned();
        let pixels = hover_point(self, &id);
        if message == WM_MOUSEMOVE {
            self.state
                .run(|host| {
                    assert_eq!(
                        host.hover_target(pixels)?.as_deref(),
                        Some(id.as_str()),
                        "hover fixture must hit Canvas"
                    );
                    Ok(())
                })
                .unwrap();
        }
        assert_eq!(
            unsafe { GetForegroundWindow() },
            self.hwnd,
            "hover fixture lost foreground before send"
        );
        let packed = u32::from(pixels[0] as u16) | (u32::from(pixels[1] as u16) << 16);
        unsafe {
            SendMessageW(
                self.hwnd,
                message,
                Some(WPARAM(0)),
                Some(LPARAM(packed as isize)),
            );
        }
        assert!(self.take_error().is_none());
        assert!(
            self.has_pending_edit(),
            "hover message did not enter FIFO: js={}, local={}, submitting={}, foreground={:?}, target={:?}",
            self.state.javascript_keyboard.get(),
            self.state.local_edit.get(),
            self.pointer_enabled(),
            unsafe { GetForegroundWindow() },
            self.hwnd
        );
    }

    pub fn javascript_pointer_message_for_test(&self, message: u32, offset: i32) -> [i32; 2] {
        unsafe {
            assert_eq!(
                GetForegroundWindow(),
                self.hwnd,
                "pointer fixture lost foreground before send"
            );
            assert_eq!(GetFocus(), self.hwnd);
        }
        let point = {
            let host = self.state.host.borrow();
            let presentation = host.as_ref().unwrap().presentation();
            let canvas = presentation
                .scene()
                .root()
                .children()
                .iter()
                .find(|n| n.canvas_size().is_some())
                .unwrap();
            let geometry = presentation
                .geometry()
                .nodes()
                .iter()
                .find(|n| n.id() == canvas.id())
                .unwrap();
            let scale = self.viewport().unwrap().ratio() as f32;
            [
                (geometry.origin()[0] * scale).round() as i32 + 4 + offset,
                (geometry.origin()[1] * scale).round() as i32 + 4,
            ]
        };
        let packed = u32::from(point[0] as u16) | (u32::from(point[1] as u16) << 16);
        unsafe {
            SendMessageW(
                self.hwnd,
                message,
                Some(WPARAM(usize::from(message != WM_LBUTTONUP))),
                Some(LPARAM(packed as isize)),
            );
        }
        assert!(self.take_error().is_none());
        point
    }

    pub fn javascript_resize_report_for_test(&self) -> serde_json::Value {
        let host = self.state.host.borrow();
        serde_json::from_str(
            host.as_ref()
                .unwrap()
                .presentation()
                .scene()
                .root()
                .children()
                .last()
                .unwrap()
                .props()["text"]
                .as_str()
                .unwrap(),
        )
        .unwrap()
    }
}
