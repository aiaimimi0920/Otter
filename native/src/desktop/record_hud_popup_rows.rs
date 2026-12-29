//! The same DIP layout drives pointer hits, keyboard order and paint.
use super::*;
use otter_core::record_webcam_pip::{PipShape, PipSize};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Choice,
    Segment,
    Switch,
    Dropdown,
}

pub(super) struct Item {
    pub(super) rc: RECT,
    pub(super) action: Action,
    pub(super) enabled: bool,
    pub(super) selected: bool,
    pub(super) title: &'static str,
    pub(super) text: String,
    pub(super) kind: Kind,
}

struct Rows {
    hwnd: HWND,
    width: i32,
    step: i32,
    items: Vec<Item>,
}

impl Rows {
    fn row(&self, row: i32) -> RECT {
        let px = |d| modal_shell::px(self.hwnd, d);
        RECT {
            left: px(6),
            top: px(self.step * row + 4),
            right: px(self.width - 6),
            bottom: px(self.step * (row + 1) - 4),
        }
    }

    fn single(
        &mut self,
        row: i32,
        kind: Kind,
        text: String,
        action: Action,
        selected: bool,
        enabled: bool,
    ) {
        self.items.push(Item {
            rc: self.row(row),
            kind,
            action,
            selected,
            enabled,
            title: "",
            text,
        });
    }

    fn group(&mut self, row: i32, title: &'static str, parts: &[(&str, Action, bool, bool)]) {
        let mut rc = self.row(row);
        if !title.is_empty() {
            rc.left = modal_shell::px(self.hwnd, 88);
        }
        let span = rc.right - rc.left;
        let edge = |i| rc.left + span * i / parts.len() as i32;
        for (index, &(text, action, selected, enabled)) in parts.iter().enumerate() {
            let i = index as i32;
            self.items.push(Item {
                rc: RECT {
                    left: edge(i),
                    right: edge(i + 1),
                    ..rc
                },
                action,
                selected,
                enabled,
                title: if i == 0 { title } else { "" },
                text: text.to_owned(),
                kind: Kind::Segment,
            });
        }
    }

    fn webcam(&mut self, s: &Hud) {
        use ui_text::text as t;
        use Action::Webcam;
        if let Some((offset, devices, total)) = s.ui.camera.list(s) {
            for (row, (index, label, selected)) in devices.into_iter().enumerate() {
                self.single(
                    row as i32,
                    Kind::Choice,
                    label,
                    Webcam(Camera::Select(index)),
                    selected,
                    true,
                );
            }
            self.group(
                4,
                "",
                &[
                    ("‹", Webcam(Camera::Page(false)), false, offset > 0),
                    (t("common-cancel"), Webcam(Camera::Back), false, true),
                    ("›", Webcam(Camera::Page(true)), false, offset + 4 < total),
                ],
            );
            return;
        }
        let style = s.flags.pip_style.lock().map(|st| *st).unwrap_or_default();
        self.single(
            0,
            Kind::Switch,
            t("record-hud-webcam").to_owned(),
            Webcam(Camera::Toggle),
            s.flags.webcam_frame.is_active(),
            true,
        );
        self.group(
            1,
            t("record-hud-shape"),
            &[
                (
                    t("record-webcam-circle"),
                    Webcam(Camera::Shape(PipShape::Circle)),
                    style.shape == PipShape::Circle,
                    true,
                ),
                (
                    t("record-webcam-squircle"),
                    Webcam(Camera::Shape(PipShape::Squircle)),
                    style.shape == PipShape::Squircle,
                    true,
                ),
            ],
        );
        self.group(
            2,
            t("record-hud-pip-size"),
            &[
                (
                    t("record-webcam-size-s"),
                    Webcam(Camera::Size(PipSize::Small)),
                    style.size == PipSize::Small,
                    true,
                ),
                (
                    t("record-webcam-size-m"),
                    Webcam(Camera::Size(PipSize::Medium)),
                    style.size == PipSize::Medium,
                    true,
                ),
                (
                    t("record-webcam-size-l"),
                    Webcam(Camera::Size(PipSize::Large)),
                    style.size == PipSize::Large,
                    true,
                ),
            ],
        );
        self.single(
            3,
            Kind::Switch,
            t("record-webcam-mirror").to_owned(),
            Webcam(Camera::Mirror),
            style.mirror,
            true,
        );
        let mut rc = self.row(4);
        rc.left = modal_shell::px(self.hwnd, 88);
        self.items.push(Item {
            rc,
            action: Webcam(Camera::List),
            enabled: true,
            selected: false,
            title: t("record-hud-device"),
            text: s.ui.camera.label(s),
            kind: Kind::Dropdown,
        });
    }
}

pub(super) fn build(hwnd: HWND, s: &Hud, panel: Panel) -> Vec<Item> {
    use ui_text::text as t;
    use Action::Command;
    let (width, step, _) = panel.geometry();
    let mut rows = Rows {
        hwnd,
        width,
        step,
        items: Vec::with_capacity(8),
    };
    let direct = s.flags.direct_mp4.load(Ordering::Acquire);
    match panel {
        Panel::Dimensions => {
            let preset =
                s.ui.frame_overlay
                    .borrow()
                    .as_ref()
                    .map_or(FramePreset::Free, frame::FrameOverlay::preset);
            for (i, (label, p)) in [
                ("record-preset-free", FramePreset::Free),
                ("record-preset-1080p", FramePreset::FullHd1080),
                ("record-preset-720p", FramePreset::Hd720),
                ("record-preset-16-9", FramePreset::Ratio16x9),
                ("record-preset-1-1", FramePreset::Ratio1x1),
            ]
            .into_iter()
            .enumerate()
            {
                rows.single(
                    i as i32,
                    Kind::Choice,
                    t(label).to_owned(),
                    Action::Preset(p),
                    p == preset,
                    true,
                );
            }
        }
        Panel::Output => {
            rows.group(
                0,
                t("record-hud-mode"),
                &[
                    (t("record-mode-trim"), Command(ID_MODE_TRIM), !direct, true),
                    (
                        t("record-mode-direct"),
                        Command(ID_MODE_DIRECT),
                        direct,
                        controls::supports_direct(s),
                    ),
                ],
            );
            rows.group(
                1,
                t("record-hud-fps"),
                &[
                    ("15 fps", Command(ID_FPS_15), s.fps.get() == 15, true),
                    ("30 fps", Command(ID_FPS_30), s.fps.get() == 30, true),
                    ("60 fps", Command(ID_FPS_60), s.fps.get() == 60, true),
                ],
            );
        }
        Panel::More => {
            rows.single(
                0,
                Kind::Switch,
                t("record-auto-zoom").to_owned(),
                Command(ID_AUTO_ZOOM),
                !direct && s.flags.auto_zoom_enabled.load(Ordering::Acquire),
                true,
            );
            rows.single(
                1,
                Kind::Switch,
                t("record-countdown-3s").to_owned(),
                Command(ID_DELAY_3S),
                s.ui.countdown_enabled.get(),
                true,
            );
            let enabled = s.window.is_none();
            rows.group(
                2,
                t("record-hud-scope"),
                &[
                    (
                        t("record-hud-region"),
                        Command(ID_REGION),
                        !s.fullscreen(),
                        enabled,
                    ),
                    (
                        t("record-fullscreen"),
                        Command(ID_FULLSCREEN),
                        s.fullscreen(),
                        enabled,
                    ),
                ],
            );
        }
        Panel::Webcam => rows.webcam(s),
    }
    rows.items
}
