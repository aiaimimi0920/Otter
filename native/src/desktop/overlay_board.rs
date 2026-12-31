//! Shared real-time vector annotation model (`OverlayBoard`) backed directly by Pin's `Canvas`
//! (`Editor` + `ToolProfiles` + `Palette`) so Screen Whiteboard 2.0, Live Pin, and Region Recording 2.0
//! share 100% of Pin (`钉图`)'s tools, SVG icons, dropdown menus, and secondary property bar!
use crate::{
    desktop::{
        annotations::{self, magnifier::Pass, Preview},
        canvas::Canvas,
        edit_palette::Palette,
        effect_cache::Cache,
        overlay_board_callout::{InlineDraftSpec, TextGesture},
        tool_commands::{self, tool_for_command},
    },
    editor::{Editor, Stroke, Tool},
    laser_trail::Trail,
    stroke_style::{Color, StrokeStyle},
    viewport::{Point, Viewport},
};
use windows::{
    core::{IUnknown, Interface, Result},
    Win32::Graphics::Direct2D::*,
};

#[path = "overlay_board_input.rs"]
mod input;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
#[path = "overlay_board_tests.rs"]
mod tests;

pub(in crate::desktop) const ID_LASER: u16 = 0x6110;
pub(in crate::desktop) const ID_CLEAR: u16 = 0x6111;
pub(in crate::desktop) const ID_SAVE_PIN: u16 = 0x6112;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::desktop) enum OverlaySpecial {
    None,
    Laser,
    PassThrough,
}

#[derive(Clone, Debug, PartialEq)]
pub(in crate::desktop) enum BoardOutcome {
    Idle,
    Repaint,
    TogglePassThrough(bool),
    BeginInlineText(Box<InlineDraftSpec>),
    SavePin,
    Exit,
}

pub(in crate::desktop) struct OverlayBoard {
    pub canvas: Canvas,
    pub palette: Palette,
    pub trail: Trail,
    pub cache: Cache,
    cache_factory: Option<IUnknown>,
    pub special: OverlaySpecial,
    pub(super) drag_select: Option<(usize, Point, Point)>,
    pub(super) text_gesture: TextGesture,
    pub(super) inline_hidden: Option<usize>,
    pub(super) inline_callout_frame: Option<Stroke>,
    pub(super) prompt_active: bool,
    pub(super) erasing: bool,
    pub cursor_doc: Option<Point>,
}

impl OverlayBoard {
    pub fn new() -> Self {
        let mut canvas = Canvas::new(None).expect("D2D1 single-threaded factory");
        canvas.pinned = true;
        canvas.erase_annotations_only = true;
        canvas.selection_enabled = true;
        canvas.select_tool(Tool::Paintbrush);
        if let Some(style) = StrokeStyle::restored(4.0, Color(239, 68, 68)) {
            canvas.editor.set_style(style);
        }
        Self {
            canvas,
            palette: Palette::default(),
            trail: Trail::default(),
            cache: Cache::default(),
            cache_factory: None,
            special: OverlaySpecial::None,
            drag_select: None,
            text_gesture: TextGesture::None,
            inline_hidden: None,
            inline_callout_frame: None,
            prompt_active: false,
            erasing: false,
            cursor_doc: None,
        }
    }

    pub fn editor(&self) -> &Editor {
        &self.canvas.editor
    }

    pub fn pass_through(&self) -> bool {
        self.special == OverlaySpecial::PassThrough
    }

    /// Undo/redo history alone is neither visible ink nor a reason to enable Clear.
    pub(super) fn has_ink(&self) -> bool {
        !self.editor().elements().is_empty()
            || self.editor().draft().is_some()
            || !matches!(self.text_gesture, TextGesture::None)
            || self.trail.points().next().is_some()
    }

    pub(super) fn clear_transient(&mut self) {
        self.canvas.editor.cancel();
        self.canvas.path_drag = None;
        self.trail.lift();
        self.drag_select = None;
        self.text_gesture = TextGesture::None;
        self.erasing = false;
    }

    fn set_special(&mut self, next: OverlaySpecial) -> BoardOutcome {
        let prev_pass = self.pass_through();
        self.clear_transient();
        self.special = next;
        let now_pass = self.pass_through();
        if prev_pass != now_pass {
            BoardOutcome::TogglePassThrough(now_pass)
        } else {
            BoardOutcome::Repaint
        }
    }

    /// Execute a Pin tool/action command (`edit_strip` button ID or dropdown menu command).
    pub fn execute_command(&mut self, command: usize) -> BoardOutcome {
        let prev_pass = self.pass_through();
        match command {
            0x56 => return self.set_special(OverlaySpecial::PassThrough),
            c if c == ID_LASER as usize => return self.set_special(OverlaySpecial::Laser),
            0x1007 => {
                self.clear_transient();
                let _ = self.canvas.editor.undo();
                return BoardOutcome::Repaint;
            }
            0x1008 => {
                self.clear_transient();
                let _ = self.canvas.editor.redo();
                return BoardOutcome::Repaint;
            }
            c if c == ID_CLEAR as usize => {
                let has_ink = self.has_ink();
                self.clear_transient();
                if !has_ink {
                    return BoardOutcome::Idle;
                }
                self.canvas.editor.clear_board_annotations();
                self.canvas.selected = None;
                self.canvas.multi_selection = None;
                self.cache = Cache::default();
                self.cache_factory = None;
                self.trail.clear();
                return BoardOutcome::Repaint;
            }
            c if c == ID_SAVE_PIN as usize => return BoardOutcome::SavePin,
            0x53 | 0x6101 => {
                self.clear_transient();
                self.special = OverlaySpecial::None;
                self.canvas.select_tool(Tool::Select);
                self.canvas.selection_enabled = true;
            }
            tool_commands::SOLID_REDACT => {
                self.clear_transient();
                self.special = OverlaySpecial::None;
                self.canvas.select_solid_redact();
            }
            tool_commands::CALLOUT => {
                self.clear_transient();
                self.special = OverlaySpecial::None;
                self.canvas.select_callout();
            }
            c => {
                if let Some(tool) = tool_for_command(c) {
                    if !matches!(tool, Tool::Blur | Tool::Magnifier) {
                        self.clear_transient();
                        self.special = OverlaySpecial::None;
                        self.canvas.select_tool(tool);
                        if tool == Tool::Mosaic && !self.canvas.tool_profiles.solid_redact {
                            self.canvas.select_solid_redact();
                        }
                    }
                }
            }
        }
        let now_pass = self.pass_through();
        if prev_pass != now_pass {
            BoardOutcome::TogglePassThrough(now_pass)
        } else {
            BoardOutcome::Repaint
        }
    }

    pub fn on_key(&mut self, vk: usize, ctrl: bool) -> BoardOutcome {
        if ctrl && vk == usize::from(b'Z') {
            return if self.canvas.editor.undo() {
                BoardOutcome::Repaint
            } else {
                BoardOutcome::Idle
            };
        }
        if ctrl && vk == usize::from(b'Y') {
            return if self.canvas.editor.redo() {
                BoardOutcome::Repaint
            } else {
                BoardOutcome::Idle
            };
        }
        match vk {
            27 => {
                if self.cancel_text_gesture() {
                    BoardOutcome::Repaint
                } else {
                    BoardOutcome::Exit
                }
            }
            9 | 0x56 => {
                if self.pass_through() {
                    self.set_special(OverlaySpecial::None)
                } else {
                    self.set_special(OverlaySpecial::PassThrough)
                }
            }
            46 | 8 => {
                self.canvas.path_drag = None;
                if let Some(idx) = self.canvas.selected_index() {
                    self.canvas.selected = None;
                    if self.canvas.editor.remove(idx) {
                        return BoardOutcome::Repaint;
                    }
                }
                BoardOutcome::Idle
            }
            k if k == usize::from(b'1') => self.set_special(OverlaySpecial::Laser),
            k if matches!(
                k as u8,
                b'S' | b'R' | b'E' | b'T' | b'P' | b'L' | b'K' | b'B' | b'J' | b'X' | b'N' | b'W'
            ) =>
            {
                self.execute_command(k)
            }
            _ => BoardOutcome::Idle,
        }
    }

    pub unsafe fn draw_annotations(
        &mut self,
        target: &ID2D1RenderTarget,
        brush: &ID2D1SolidColorBrush,
        viewport: Viewport,
        now_ms: u64,
    ) -> Result<()> {
        self.canvas.viewport = viewport;
        // Each `Surface` / `Composition` owns a private `ID2D1Factory1`; reset target-bound D2D caches
        // whenever the render target's factory changes so `EndDraw` never fails with `D2DERR_WRONG_FACTORY`.
        let factory_unk: IUnknown = target.GetFactory()?.cast()?;
        if self.cache_factory.as_ref() != Some(&factory_unk) {
            self.cache = Cache::default();
            self.cache_factory = Some(factory_unk);
        }
        let offset = self.drag_select.map(|(idx, _, d)| (idx, d));
        let replacement = self
            .canvas
            .path_drag
            .as_ref()
            .map(|d| (d.index, &d.preview));
        let suppress_tiny_spot = self.canvas.editor.draft().is_some_and(|s| {
            s.tool.spotlight()
                && (s.points.len() < 2
                    || (s.points[1].x - s.points[0].x).abs() < 8.0
                    || (s.points[1].y - s.points[0].y).abs() < 8.0)
        });
        annotations::draw_layers(
            target,
            brush,
            &self.canvas.editor,
            viewport,
            Preview {
                offset,
                draft: !suppress_tiny_spot,
                replacement,
                hidden: self.inline_hidden,
                ..Default::default()
            },
            &mut self.cache,
            Pass::Plain,
        )?;
        self.draw_text_and_callout_previews(target, brush, viewport);
        crate::desktop::overlay_board_paint::draw_laser_and_cursor(
            self, target, brush, viewport, now_ms,
        );
        Ok(())
    }
}
