//! Keep the combo's row-to-pin mapping stable across selection changes and
//! route both an explicit click and a combo choice through the same gate.
use super::*;
const BLINK: Duration = Duration::from_millis(650);

impl Dialog<'_> {
    pub(super) unsafe fn refresh_refs(&mut self, hwnd: HWND) -> bool {
        let allowed = self.phase == Phase::Draft
            && self.target.as_ref().is_some_and(|t| {
                t.caps.operations.contains(&Kind::Reference)
                    && self.selected.len() <= t.caps.max_refs()
            });
        let indices = self.pins.iter().enumerate().skip(1).filter_map(|(i, pin)| {
            (allowed
                && !self.selected.iter().any(|(index, _)| *index == i)
                && !pin.state.file_dialog.get()
                && pin.available(self.private))
            .then_some(i)
        });
        if indices.clone().eq(self.available.iter().copied()) {
            return false;
        }
        let previous = ui::index(hwnd, AVAILABLE)
            .and_then(|row| self.available.get(row))
            .copied();
        self.available = indices.collect();
        ui::options(
            hwnd,
            AVAILABLE,
            self.available.iter().map(|&i| self.pins[i].label.as_str()),
        );
        if let Some(row) = self.available.iter().position(|&i| Some(i) == previous) {
            ui::select(hwnd, AVAILABLE, row);
        }
        true
    }

    pub(super) unsafe fn choose(&mut self, hwnd: HWND, index: Option<usize>) {
        let chosen = index
            .filter(|i| self.available.contains(i))
            .is_some_and(|i| self.add(i).is_ok());
        self.controls(hwnd);
        self.status(
            hwnd,
            if chosen {
                "pin-egress-preparing"
            } else {
                "pin-ai-ref-invalid"
            },
        );
    }

    pub(super) unsafe fn poll_picker(&mut self, hwnd: HWND) {
        if let Some(result) = self.picker.take() {
            if self.job.is_none() {
                if let Some(hit) = result {
                    let index = self.pins.iter().position(|pin| pin.hwnd == hit);
                    return self.choose(hwnd, index);
                }
                self.status(hwnd, "pin-ai-choose");
            }
            self.controls(hwnd);
        } else if self.refresh_refs(hwnd) {
            self.controls(hwnd);
        }
    }

    pub(super) unsafe fn preview_status(&self, hwnd: HWND) {
        let key = if self.view > 1 {
            "pin-ai-layer-only"
        } else if matches!(self.mode, Some(Kind::Layers | Kind::ExtractAndFill)) {
            "pin-ai-generated"
        } else {
            "pin-ai-ready"
        };
        self.status(hwnd, key);
    }

    pub(super) unsafe fn compare(&mut self, hwnd: HWND, index: usize, blink: bool) {
        self.blink = blink.then(Instant::now);
        self.view = index;
        ui::select(hwnd, VIEW, self.view);
        self.controls(hwnd);
        self.preview_status(hwnd);
        self.poll_overlay(hwnd);
    }

    pub(super) unsafe fn poll_overlay(&mut self, hwnd: HWND) {
        if self.blink.is_some_and(|start| start.elapsed() >= BLINK) {
            self.blink = Some(Instant::now());
            self.view = usize::from(self.view == 0);
            ui::select(hwnd, VIEW, self.view);
            ui::redraw(hwnd);
        }
        let Some(surface) = self.overlay.as_mut() else {
            return self.fail(hwnd, Fault::Failed);
        };
        if let Err(_error) = surface.present(hwnd, self.view == 1) {
            #[cfg(test)]
            eprintln!("native-pin-ai: comparison presentation error: {_error:?}");
            self.fail(hwnd, Fault::Failed);
        }
    }
}
