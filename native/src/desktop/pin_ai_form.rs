//! Native consent controls. Viewing or changing selections never posts images.
use super::*;
use ui::Item;
#[path = "pin_ai_interaction.rs"]
mod interaction;
const MODE: u16 = 140;
const PROMPT: u16 = 141;
const AVAILABLE: u16 = 142;
const ADD: u16 = 143;
const VIEW: u16 = 144;
const UP: u16 = 145;
const REMOVE: u16 = 146;
const NEW_PIN: u16 = 147;
const NOTICE: u16 = 148;
const CONFIG: u16 = 149;
const PICK: u16 = 151;

pub(super) fn layout() -> [Item; 12] {
    [
        Item::combo(MODE, [274, 33, 140, 99]),
        Item::label(150, [274, 52, 140, 11], tr("pin-ai-prompt")),
        Item::edit(PROMPT, [274, 64, 140, 17]),
        Item::combo(AVAILABLE, [274, 86, 140, 83]),
        Item::button(ADD, [274, 105, 66, 16], tr("pin-ai-add")),
        Item::button(PICK, [344, 105, 70, 16], tr("pin-ai-pick")),
        Item::combo(VIEW, [274, 126, 140, 98]),
        Item::button(UP, [274, 145, 66, 16], tr("pin-ai-up")),
        Item::button(REMOVE, [344, 145, 70, 16], tr("pin-ai-remove")),
        Item::check(NEW_PIN, [274, 167, 140, 15], tr("pin-ai-new")),
        Item::label(NOTICE, [10, 209, 157, 23], tr("pin-ai-risk")),
        Item::button(CONFIG, [169, 211, 64, 18], tr("pin-ai-settings")),
    ]
}

fn mode_name(kind: Kind) -> &'static str {
    tr(match kind {
        Kind::Edit => "pin-ai-edit",
        Kind::Mask => "pin-ai-mask",
        Kind::Reference => "pin-ai-reference",
        Kind::Extract => "pin-ai-extract",
        Kind::Layers => "pin-ai-layers",
        Kind::ExtractAndFill => "pin-ai-fill",
    })
}
fn fault(f: Fault) -> &'static str {
    tr(match f {
        Fault::Offline => "pin-ai-offline",
        Fault::Denied => "pin-ai-denied",
        Fault::Changed => "pin-egress-stale",
        Fault::Invalid => "pin-ai-invalid",
        Fault::Limit => "pin-ai-limit",
        Fault::Unknown => "pin-ai-unknown",
        Fault::Stopped => "pin-ai-stopped",
        Fault::Timeout => "pin-ai-timeout",
        Fault::Failed => "pin-ai-failed",
    })
}

impl Dialog<'_> {
    unsafe fn status(&self, hwnd: HWND, key: &str) {
        ui::value(hwnd, ui::STATUS, tr(key));
    }
    unsafe fn controls(&mut self, hwnd: HWND) {
        self.refresh_refs(hwnd);
        let idle = self.job.is_none()
            && self.target.is_some()
            && self.phase != Phase::Failed
            && !self.picker.active();
        let draft = idle && self.phase == Phase::Draft;
        let preview = idle && self.phase == Phase::Preview;
        let review = idle && matches!(self.phase, Phase::Review(_));
        let can_add = draft && !self.available.is_empty();
        for (id, enabled) in [
            (MODE, draft),
            (PROMPT, draft),
            (AVAILABLE, can_add),
            (ADD, can_add),
            (PICK, can_add),
            (VIEW, draft || preview),
            (UP, preview || review || (draft && self.view > 1)),
            (REMOVE, preview || (draft && self.view > 0)),
            (
                CONFIG,
                !self.picker.active() && !matches!(self.phase, Phase::Running | Phase::Preview),
            ),
            (NEW_PIN, preview && self.mode != Some(Kind::Extract)),
            (ui::ACCEPT, idle),
        ] {
            ui::enable(hwnd, id, enabled);
        }
        ui::value(
            hwnd,
            REMOVE,
            tr(if self.blink.is_some() {
                "pin-ai-stop-blink"
            } else if preview {
                "pin-ai-blink"
            } else {
                "pin-ai-remove"
            }),
        );
        ui::value(
            hwnd,
            UP,
            tr(if preview {
                "pin-ai-compare"
            } else if review {
                "pin-ai-back"
            } else {
                "pin-ai-up"
            }),
        );
        ui::value(
            hwnd,
            ui::ACCEPT,
            tr(match self.phase {
                Phase::Preview => "pin-ai-adopt",
                Phase::Review(i) if !self.reviewed.complete(self.private, i + 1) => {
                    "pin-ai-actual-open"
                }
                Phase::Review(i) if i + 1 == self.pictures.len() => "pin-ai-send",
                Phase::Review(_) => "pin-ai-next",
                _ => "pin-ai-review",
            }),
        );
        ui::redraw(hwnd);
    }
    fn names(&self) -> Vec<String> {
        let mut names = vec![format!("{} · {}", tr("pin-ai-main"), self.pins[0].label)];
        for (n, (i, _)) in self.selected.iter().enumerate().skip(1) {
            names.push(format!(
                "{} {} · {}",
                tr("pin-ai-ref"),
                n,
                self.pins[*i].label
            ));
        }
        names
    }
    unsafe fn set_view(&mut self, hwnd: HWND, view: usize) {
        self.view = view;
        if self.phase == Phase::Preview {
            let mut labels = vec![
                tr("pin-ai-before").to_owned(),
                tr("pin-ai-after").to_owned(),
            ];
            for n in 1..self.previews.len() {
                labels.push(format!("{} {}", tr("pin-ai-layer"), n));
            }
            ui::options(hwnd, VIEW, labels);
        } else {
            ui::options(hwnd, VIEW, self.names());
        }
        ui::select(hwnd, VIEW, view);
        self.controls(hwnd);
    }
    unsafe fn fail(&mut self, hwnd: HWND, issue: Fault) {
        self.cancel.cancel();
        self.picker.cancel();
        self.overlay.take();
        self.blink = None;
        self.recheck.take();
        self.job.take();
        self.phase = Phase::Failed;
        self.candidate.take();
        self.previews.clear();
        self.pictures.clear();
        self.mask.take();
        ui::options(hwnd, VIEW, std::iter::empty::<&str>());
        self.controls(hwnd);
        ui::value(hwnd, ui::STATUS, fault(issue));
    }
    unsafe fn begin_review(&mut self, hwnd: HWND) {
        let Some(mode) = ui::index(hwnd, MODE)
            .and_then(|i| i.checked_sub(1))
            .and_then(|i| self.modes.get(i))
            .copied()
        else {
            self.status(hwnd, "pin-ai-choose");
            return;
        };
        let refs = self.selected.len() - 1;
        if refs > 0 && !matches!(mode, Kind::Mask | Kind::Reference)
            || refs == 0 && mode == Kind::Reference
        {
            self.status(hwnd, "pin-ai-ref-required");
            return;
        }
        let mut buf = Zeroizing::new([0u16; 4098]);
        let n = GetDlgItemTextW(hwnd, PROMPT.into(), &mut *buf) as usize;
        let Some(prompt) = String::from_utf16(&buf[..n]).ok().filter(|s| {
            !s.trim().is_empty() && s.len() <= 4096 && !s.chars().any(char::is_control)
        }) else {
            self.status(hwnd, "pin-ai-text-limit");
            return;
        };
        if self.sensitive(&prompt) {
            self.status(hwnd, "pin-ai-sensitive");
            return;
        }
        self.prompt = Zeroizing::new(prompt);
        self.mode = Some(mode);
        self.reviewed.reset();
        self.review(hwnd, 0);
    }
    unsafe fn review(&mut self, hwnd: HWND, i: usize) {
        self.phase = Phase::Review(i);
        self.set_view(hwnd, i);
        self.status(
            hwnd,
            if i == 0 && self.mode == Some(Kind::Mask) {
                "pin-ai-review-mask"
            } else if !self.private {
                "pin-ai-review-visible"
            } else {
                "pin-ai-review-one"
            },
        );
    }
    unsafe fn accept(&mut self, hwnd: HWND) {
        match self.phase {
            Phase::Draft => self.begin_review(hwnd),
            Phase::Review(i) if !self.reviewed.complete(self.private, i + 1) => return,
            Phase::Review(i) if i + 1 < self.pictures.len() => self.review(hwnd, i + 1),
            Phase::Review(_) => match self.submit() {
                Ok(()) => {
                    self.controls(hwnd);
                    self.status(hwnd, "pin-ai-running");
                }
                Err(e) => self.fail(hwnd, e),
            },
            Phase::Preview => {
                if let Some(mut item) = self.candidate.take() {
                    item.new_pin |= ui::checked(hwnd, NEW_PIN);
                    *self.adopted = Some(item);
                    let _ = EndDialog(hwnd, IDCANCEL.0 as isize);
                }
            }
            _ => {}
        }
    }
    unsafe fn action(&mut self, hwnd: HWND, id: u16, code: u16) {
        if self.picker.active() {
            return;
        }
        if id == CONFIG && code == 0 && !matches!(self.phase, Phase::Running | Phase::Preview) {
            modal_message::show(
                Some(hwnd),
                tr("pin-ai-configure"),
                tr("pin-ai-title"),
                MB_OK,
            );
            return;
        }
        if self.job.is_some() || self.phase == Phase::Failed || self.target.is_none() {
            return;
        }
        if !self.current() || !overlay::protected(hwnd) {
            return self.fail(hwnd, Fault::Changed);
        }
        match (id, code, self.phase) {
            (ui::ACCEPT, 0, _) => self.accept(hwnd),
            (ADD, 0, Phase::Draft) => {
                let selected = ui::index(hwnd, AVAILABLE)
                    .and_then(|i| self.available.get(i))
                    .copied();
                self.choose(hwnd, selected);
            }
            (PICK, 0, Phase::Draft) if !self.available.is_empty() => {
                if self.picker.begin(hwnd) {
                    self.controls(hwnd);
                    self.status(hwnd, "pin-ai-picking");
                } else {
                    self.status(hwnd, "pin-ai-ref-invalid");
                }
            }
            (UP, 0, Phase::Review(_)) => {
                self.reviewed.reset();
                self.phase = Phase::Draft;
                self.mode = None;
                self.set_view(hwnd, 0);
                self.status(hwnd, "pin-ai-choose");
            }
            (UP, 0, Phase::Preview) => self.compare(hwnd, usize::from(self.view == 0), false),
            (REMOVE, 0, Phase::Preview) => self.compare(hwnd, 1, self.blink.is_none()),
            (UP, 0, Phase::Draft) if self.view > 1 => {
                self.selected.swap(self.view, self.view - 1);
                self.pictures.swap(self.view, self.view - 1);
                self.set_view(hwnd, self.view - 1);
            }
            (REMOVE, 0, Phase::Draft) if self.view > 0 => {
                self.selected.remove(self.view);
                self.pictures.remove(self.view);
                self.set_view(hwnd, self.view - 1);
            }
            (VIEW, c, Phase::Draft | Phase::Preview) if c == CBN_SELCHANGE as u16 => {
                let count = if self.phase == Phase::Preview {
                    self.previews.len() + 1
                } else {
                    self.pictures.len()
                };
                if let Some(i) = ui::index(hwnd, VIEW).filter(|i| *i < count) {
                    if self.phase == Phase::Preview {
                        self.compare(hwnd, i, false);
                    } else {
                        self.view = i;
                        self.controls(hwnd);
                    }
                }
            }
            _ => {}
        }
    }
}

impl ui::Panel for Dialog<'_> {
    unsafe fn init(&mut self, hwnd: HWND) {
        if !overlay::protected(hwnd) {
            return self.fail(hwnd, Fault::Denied);
        }
        ui::send(hwnd, PROMPT, 0x00c5, 4096, 0);
        self.controls(hwnd);
        self.status(hwnd, "pin-egress-preparing");
    }
    unsafe fn pre_accept(&self, hwnd: HWND) -> Result<bool> {
        let Phase::Review(i) = self.phase else {
            return Ok(true);
        };
        let current = || self.current() && overlay::protected(hwnd);
        if !current()
            || !self.reviewed.check(self.private, i, || {
                review::inspect(hwnd, &self.pictures[i].image, &self.names()[i], &current)
            })?
            || !current()
        {
            return Ok(false);
        }
        if i + 1 != self.pictures.len() {
            return Ok(true);
        }
        let Some(target) = self.target.as_ref() else {
            return Ok(false);
        };
        let Some(kind) = self.mode else {
            return Ok(false);
        };
        let body = message(
            "pin-ai-confirm",
            &[
                ("gateway", target.caps.gateway().into()),
                ("model", target.caps.model.as_str().into()),
                ("operation", mode_name(kind).into()),
                ("images", self.names().join("\n").into()),
                ("prompt", self.prompt.as_str().into()),
                (
                    "privacy",
                    tr(if self.private {
                        "pin-ai-private"
                    } else {
                        "pin-ai-standard"
                    })
                    .into(),
                ),
            ],
        );
        let confirmed = modal_message::show(
            Some(hwnd),
            body,
            tr("pin-ai-title"),
            MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
        ) == IDYES;
        if !confirmed {
            self.reviewed.declined(i);
        }
        Ok(confirmed)
    }
    unsafe fn accept_failed(&mut self, hwnd: HWND) {
        self.fail(hwnd, Fault::Changed);
    }
    unsafe fn command(&mut self, hwnd: HWND, id: u16, code: u16) {
        self.action(hwnd, id, code);
    }
    unsafe fn tick(&mut self, hwnd: HWND) {
        self.slot().reap();
        if self.phase == Phase::Failed {
            return;
        }
        if !self.current() || !overlay::protected(hwnd) {
            return self.fail(hwnd, Fault::Changed);
        }
        if self.phase == Phase::Draft {
            self.poll_picker(hwnd);
        } else if self.phase == Phase::Preview {
            return self.poll_overlay(hwnd);
        }
        if let Some(approve) = self
            .recheck
            .as_ref()
            .and_then(|pending| pending.try_recv().ok())
        {
            self.recheck.take();
            if self.phase != Phase::Running
                || self.sensitive(&self.prompt)
                || approve.send(()).is_err()
            {
                return self.fail(hwnd, Fault::Changed);
            }
        }
        let Some(outcome) = self.job.as_mut().and_then(Job::poll) else {
            return;
        };
        self.job = None;
        match outcome {
            Ok(Ok(Delivery(Ok(Change::Opened(target, main))))) => {
                self.modes = target
                    .caps
                    .operations
                    .iter()
                    .copied()
                    .filter(|m| *m != Kind::Mask || self.mask.is_some())
                    .collect();
                if self.modes.is_empty() {
                    return self.fail(hwnd, Fault::Denied);
                }
                ui::options(
                    hwnd,
                    MODE,
                    std::iter::once(tr("pin-ai-mode"))
                        .chain(self.modes.iter().copied().map(mode_name)),
                );
                self.target = Some(target);
                self.pictures.push(main);
                self.set_view(hwnd, 0);
                self.status(hwnd, "pin-ai-choose");
            }
            Ok(Ok(Delivery(Ok(Change::Reference(frame))))) => {
                self.pictures.push(frame);
                self.set_view(hwnd, self.pictures.len() - 1);
                self.status(hwnd, "pin-ai-choose");
            }
            Ok(Ok(Delivery(Ok(Change::Preview(candidate, previews))))) => {
                let Ok(surface) = overlay::Overlay::new(self.pins[0].hwnd, hwnd, previews.full)
                else {
                    return self.fail(hwnd, Fault::Failed);
                };
                self.overlay = Some(surface);
                self.phase = Phase::Preview;
                ui::set_checked(hwnd, NEW_PIN, candidate.new_pin);
                self.previews = previews.thumbnails;
                self.candidate = Some(candidate);
                self.set_view(hwnd, 1);
                self.preview_status(hwnd);
            }
            Ok(Ok(Delivery(Err(e)))) => self.fail(hwnd, e),
            _ => self.fail(hwnd, Fault::Failed),
        }
    }
    unsafe fn draw(&self, item: &DRAWITEMSTRUCT) {
        let preview = if self.phase == Phase::Preview && self.view != 0 {
            self.previews.get(self.view - 1)
        } else {
            self.pictures.get(self.view).map(|p| {
                if self.mode == Some(Kind::Mask) && self.phase != Phase::Preview {
                    p.selection.as_ref().unwrap_or(&p.preview)
                } else {
                    &p.preview
                }
            })
        };
        paint::thumbnail(item, preview);
    }
}
