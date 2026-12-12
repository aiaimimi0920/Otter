//! Project the active layer and draft controls into one typed request.
use super::*;
use controls::{enable, send, value};
use windows::Win32::UI::Controls::EM_SETLIMITTEXT;

unsafe fn field(h: HWND, id: u16) -> Option<String> {
    let mut buffer = [0; 257];
    let n = GetDlgItemTextW(h, id.into(), &mut buffer) as usize;
    (n < buffer.len() - 1)
        .then(|| String::from_utf16(&buffer[..n]).ok())
        .flatten()
}

pub(super) unsafe fn redraw(h: HWND, id: u16) {
    if let Ok(ctl) = GetDlgItem(Some(h), id.into()) {
        let _ = InvalidateRect(Some(ctl), None, false);
    }
}

pub(super) unsafe fn tip(h: HWND, key: &'static str) {
    value(h, STATUS, text(key));
}

impl Dialog<'_> {
    pub(super) unsafe fn init(&self, h: HWND) {
        if let Some(p) = self.panel.origin {
            let _ = SetWindowPos(
                h,
                None,
                p.x,
                p.y,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        for (id, max) in [(NAME, 128), (COLOR, 6), (RADIUS, 3), (OPACITY, 3)] {
            send(h, id, EM_SETLIMITTEXT, max, 0);
        }
        value(h, NAME, &self.active.name);
        value(h, COLOR, &format!("{:06X}", self.panel.rgb));
        value(h, RADIUS, &self.panel.radius.to_string());
        value(
            h,
            OPACITY,
            &((u32::from(self.active.opacity) * 100 + 127) / 255).to_string(),
        );
        enable(h, UNDO, self.can_undo);
        enable(h, REDO, self.can_redo);
        for id in [VISIBLE, RENAME, FADE, OPACITY, NAME, ROTATE, SHRINK, GROW] {
            enable(h, id, !self.active.locked);
        }
        let position = self
            .stack
            .layers
            .iter()
            .position(|l| l.id == self.stack.selected);
        let unlocked = !self.active.locked;
        if let Some(index) = position {
            let can_lower = unlocked && index != 0 && !self.stack.layers[index - 1].locked;
            enable(
                h,
                RAISE,
                unlocked && self.stack.layers.get(index + 1).is_some_and(|l| !l.locked),
            );
            enable(h, LOWER, can_lower);
            enable(
                h,
                MERGE,
                can_lower && self.active.visible && self.stack.layers[index - 1].visible,
            );
        }
        enable(h, DELETE, unlocked && self.stack.layers.len() > 1);
        self.update_selection(h);
        self.page(h);
    }

    pub(super) unsafe fn update_selection(&self, h: HWND) {
        enable(h, COPY, self.panel.selection.is_some());
        enable(h, CLEAR, self.panel.selection.is_some());
        redraw(h, PREVIEW);
    }

    unsafe fn page(&self, h: HWND) {
        enable(h, PREVIOUS, self.first > 0);
        enable(h, NEXT, self.first + ROWS < self.stack.layers.len());
        redraw(h, LIST);
    }

    pub(super) unsafe fn brush_settings(&mut self, h: HWND) -> bool {
        let Some(radius) = field(h, RADIUS)
            .and_then(|s| s.parse().ok())
            .filter(|r| (1..=128).contains(r))
        else {
            tip(h, "pin-layers-invalid-brush");
            return false;
        };
        if self.panel.tool == BRUSH {
            let Some(rgb) = field(h, COLOR)
                .filter(|s| s.len() == 6 && s.bytes().all(|c| c.is_ascii_hexdigit()))
                .and_then(|s| u32::from_str_radix(&s, 16).ok())
            else {
                tip(h, "pin-layers-invalid-brush");
                return false;
            };
            self.panel.rgb = rgb;
        }
        self.panel.radius = radius;
        true
    }

    pub(super) unsafe fn command(&mut self, h: HWND, id: u16) -> Option<Action> {
        let edit = match id {
            MOVE..=MASK => {
                let prev = std::mem::replace(&mut self.panel.tool, id);
                redraw(h, prev);
                redraw(h, id);
                tip(
                    h,
                    if id == MOVE {
                        "pin-layers-tip"
                    } else {
                        "pin-layers-tool-tip"
                    },
                );
                return None;
            }
            PREVIOUS | NEXT => {
                if id == PREVIOUS {
                    self.first = self.first.saturating_sub(ROWS);
                } else if self.first + ROWS < self.stack.layers.len() {
                    self.first += ROWS;
                }
                self.page(h);
                return None;
            }
            CLEAR => {
                self.panel.selection = None;
                self.ink.get_mut().invalidate_base();
                self.update_selection(h);
                tip(h, "pin-layers-tip");
                return None;
            }
            COPY | AI => {
                let Some(selection) = &self.panel.selection else {
                    return (id == AI).then_some(Action::Ai(None));
                };
                if id == COPY {
                    if let Selection::Box {
                        x,
                        y,
                        width,
                        height,
                    } = *selection
                    {
                        return Some(Action::Edit(Edit::CopyRect {
                            x,
                            y,
                            width,
                            height,
                        }));
                    }
                }
                // The optional preview bitmap must not compete with the document mask.
                self.ink.get_mut().invalidate_base();
                let Some(mask) = selection.rasterize(self.stack.size) else {
                    tip(h, "pin-layers-invalid-selection");
                    return None;
                };
                return Some(if id == AI {
                    Action::Ai(Some(mask))
                } else {
                    Action::Edit(Edit::CopyMask(mask))
                });
            }
            UNDO => return self.can_undo.then_some(Action::Undo),
            REDO => return self.can_redo.then_some(Action::Redo),
            IMPORT => return Some(Action::Import),
            PASTE => return Some(Action::Paste),
            NEW => Edit::Blank,
            VISIBLE => Edit::ToggleVisible,
            LOCK => Edit::ToggleLock,
            RAISE => Edit::Raise,
            LOWER => Edit::Lower,
            DUPLICATE => Edit::Duplicate,
            DELETE => Edit::Delete,
            MERGE => Edit::MergeDown,
            ROTATE => Edit::Rotate90,
            GROW => Edit::Scale(125),
            SHRINK => Edit::Scale(80),
            RENAME => {
                let Some(name) = field(h, NAME)
                    .filter(|s| !s.trim().is_empty() && !s.contains(char::is_control))
                else {
                    tip(h, "pin-layers-invalid-name");
                    return None;
                };
                Edit::Rename(name.trim().to_owned())
            }
            FADE => {
                let Some(percent) = field(h, OPACITY)
                    .and_then(|s| s.parse::<u32>().ok())
                    .filter(|&p| p <= 100)
                else {
                    tip(h, "pin-layers-invalid-opacity");
                    return None;
                };
                Edit::Opacity(((percent * 255 + 50) / 100) as u8)
            }
            _ => return None,
        };
        Some(Action::Edit(edit))
    }
}
