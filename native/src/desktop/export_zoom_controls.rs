//! Per-modal density draft; changing it retires the preview cache rather than resizing flattened pixels.
use super::*;
use otter_core::export_zoom_policy::{ExportScaleMode, PinZoomSnapshot};
pub(super) const ORIGINAL: i32 = 360;
pub(super) const CURRENT: i32 = 361;
pub(super) const GRID: i32 = 362;
pub(super) const LABEL: i32 = 363;
pub(super) struct Controls {
    snapshot: Option<PinZoomSnapshot>,
    mode: ExportScaleMode,
    bake: bool,
}
impl Controls {
    pub fn new(snapshot: Option<PinZoomSnapshot>) -> Self {
        Self {
            snapshot: snapshot.filter(|s| s.is_scaled()),
            mode: Default::default(),
            bake: true,
        }
    }
    pub fn height(&self) -> i32 {
        if self.snapshot.is_none() {
            0
        } else if self.grid_visible() {
            58
        } else {
            40
        }
    }
    fn grid_visible(&self) -> bool {
        self.snapshot.is_some_and(|s| s.can_bake_grid(self.mode))
    }
    pub fn request(&self) -> Option<crate::desktop::export::zoom::Request> {
        (self.mode == ExportScaleMode::CurrentPinZoom).then(|| {
            crate::desktop::export::zoom::Request {
                snapshot: self.snapshot.unwrap(),
                bake_grid: self.bake && self.grid_visible(),
            }
        })
    }
    pub unsafe fn create(&self, hwnd: HWND) -> Result<()> {
        let Some(snapshot) = self.snapshot else {
            return Ok(());
        };
        let captions = [
            (LABEL, crate::ui_text::text("export-scale-label").to_owned()),
            (
                ORIGINAL,
                crate::ui_text::format(
                    "export-scale-original",
                    &[
                        ("w", snapshot.natural_size.0.into()),
                        ("h", snapshot.natural_size.1.into()),
                    ],
                ),
            ),
            (
                CURRENT,
                crate::ui_text::format(
                    "export-scale-current",
                    &[
                        ("pct", (snapshot.effective_zoom() * 100.0).round().into()),
                        ("w", snapshot.display_size.0.into()),
                        ("h", snapshot.display_size.1.into()),
                    ],
                ),
            ),
            (
                GRID,
                crate::ui_text::text("export-bake-pixel-grid").to_owned(),
            ),
        ];
        for (id, caption) in captions {
            let button = id != LABEL;
            let child = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                if button {
                    windows::core::w!("BUTTON")
                } else {
                    windows::core::w!("STATIC")
                },
                &HSTRING::from(caption),
                WS_CHILD
                    | if button {
                        WS_TABSTOP | WINDOW_STYLE(BS_OWNERDRAW as u32)
                    } else {
                        WINDOW_STYLE(0)
                    },
                0,
                0,
                1,
                1,
                Some(hwnd),
                Some(HMENU(id as usize as *mut _)),
                None,
                None,
            )?;
            let font = SendMessageW(hwnd, WM_GETFONT, None, None);
            SendMessageW(
                child,
                WM_SETFONT,
                Some(WPARAM(font.0 as usize)),
                Some(LPARAM(0)),
            );
        }
        Ok(())
    }
    pub unsafe fn place(&self, hwnd: HWND, lossy: bool) {
        if self.snapshot.is_none() {
            return;
        }
        let y = if lossy { 98 } else { 70 };
        layout::place_dlu(hwnd, LABEL, 16, y, 188, 10, true);
        layout::place_dlu(hwnd, ORIGINAL, 16, y + 11, 188, 13, true);
        layout::place_dlu(hwnd, CURRENT, 16, y + 25, 188, 13, true);
        layout::place_dlu(hwnd, GRID, 16, y + 40, 188, 15, self.grid_visible());
        if let Ok(button) = GetDlgItem(Some(hwnd), CURRENT) {
            let valid = self
                .snapshot
                .unwrap()
                .output(ExportScaleMode::CurrentPinZoom)
                .is_some();
            let _ = EnableWindow(button, valid);
        }
    }
    pub unsafe fn draw(&self, item: &DRAWITEMSTRUCT) -> bool {
        use crate::desktop::modal_shell::{self, controls::Style};
        let style = match item.CtlID as i32 {
            ORIGINAL => Style::Segment {
                active: self.mode == ExportScaleMode::Original1x1,
            },
            CURRENT => Style::Segment {
                active: self.mode == ExportScaleMode::CurrentPinZoom,
            },
            GRID => Style::InlineSwitch { on: self.bake },
            _ => return false,
        };
        modal_shell::controls::draw(item, style, modal_shell::BG_CARD);
        true
    }
    pub fn event(&mut self, id: i32) -> bool {
        let Some(snapshot) = self.snapshot else {
            return false;
        };
        match id {
            ORIGINAL => self.mode = ExportScaleMode::Original1x1,
            CURRENT if snapshot.output(ExportScaleMode::CurrentPinZoom).is_some() => {
                self.mode = ExportScaleMode::CurrentPinZoom
            }
            GRID if self.grid_visible() => self.bake = !self.bake,
            _ => return false,
        }
        true
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn export_current_pin_zoom_control_ids_do_not_alias_existing_beautify_buttons() {
        let ids: Vec<_> = beautify::Controls::button_ids().collect();
        for id in [ORIGINAL, CURRENT, GRID, LABEL] {
            assert!(!ids.contains(&id), "duplicate export control {id}");
        }
        assert_eq!([ORIGINAL, CURRENT, GRID], [360, 361, 362]);
    }
    #[test]
    fn export_current_pin_zoom_controls_default_original_and_hide_at_one_to_one() {
        let snapshot = PinZoomSnapshot {
            natural_size: (32, 32),
            display_size: (256, 256),
            pixel_view: otter_core::pin_pixel_view::PixelViewConfig {
                crisp_upscale: true,
                show_grid: true,
            },
        };
        let mut c = Controls::new(Some(snapshot));
        assert!(c.request().is_none());
        assert_eq!(c.height(), 40);
        assert!(c.event(CURRENT));
        assert!(c.request().unwrap().bake_grid);
        assert_eq!(c.height(), 58);
        assert!(c.event(GRID));
        assert!(!c.request().unwrap().bake_grid);
        assert!(c.event(ORIGINAL));
        assert!(c.request().is_none());
        let c = Controls::new(Some(PinZoomSnapshot {
            display_size: (33, 32),
            ..snapshot
        }));
        assert_eq!(c.height(), 0);
        assert!(c.request().is_none());
    }
}
