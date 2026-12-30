//! Complete 5-domain Otter shortcut catalog. Category names align with Loom's
//! `otterShortcutCatalog.ts` (`全局捕获`, `贴图操作`, `截图标注`, `贴图编辑`, `Art 快捷`).
use crate::{shortcut_policy::Policy, ui_text::text};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::desktop::preferences_dialog) enum Category {
    #[default]
    All,
    Capture,
    Sticker,
    Annotate,
    Edit,
    Art,
}

impl Category {
    pub(in crate::desktop::preferences_dialog) const ALL: [Self; 6] = [
        Self::All,
        Self::Capture,
        Self::Sticker,
        Self::Annotate,
        Self::Edit,
        Self::Art,
    ];

    pub(super) fn sections(self) -> &'static [Category] {
        match self {
            Self::All => &[
                Self::Capture,
                Self::Sticker,
                Self::Annotate,
                Self::Edit,
                Self::Art,
            ],
            Self::Capture => &[Self::Capture],
            Self::Sticker => &[Self::Sticker],
            Self::Annotate => &[Self::Annotate],
            Self::Edit => &[Self::Edit],
            Self::Art => &[Self::Art],
        }
    }

    pub(super) fn section_title_key(self) -> &'static str {
        match self {
            Self::All | Self::Capture => "preferences-shortcut-sec-capture",
            Self::Sticker => "preferences-shortcut-sec-sticker",
            Self::Annotate => "preferences-shortcut-sec-annotate",
            Self::Edit => "preferences-shortcut-sec-edit",
            Self::Art => "preferences-shortcut-sec-art",
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum BindingKind {
    Global(&'static str),
    Tool(&'static str),
    Pin(&'static str),
    Fixed(&'static [&'static str]),
}

#[derive(Clone, Copy)]
pub(in crate::desktop::preferences_dialog) struct Entry {
    pub(in crate::desktop::preferences_dialog) category: Category,
    pub(super) label_key: &'static str,
    pub(super) kind: BindingKind,
}

impl Entry {
    pub(in crate::desktop::preferences_dialog) fn policy_action(
        self,
    ) -> Option<(&'static str, bool)> {
        match self.kind {
            BindingKind::Global(id) => Some((id, true)),
            BindingKind::Tool(id) | BindingKind::Pin(id) => Some((id, false)),
            BindingKind::Fixed(_) => None,
        }
    }

    pub(in crate::desktop::preferences_dialog) fn editable(self) -> bool {
        self.policy_action().is_some()
    }

    /// Resolve localized keycap sequences (outer = `or` alternatives, inner = `+` chord parts).
    pub(super) fn keycaps(self, policy: &Policy) -> Vec<Vec<String>> {
        match self.kind {
            BindingKind::Global(id) | BindingKind::Tool(id) | BindingKind::Pin(id) => {
                match policy.chord(id) {
                    Some(chord) => vec![chord.label().split('+').map(display_token).collect()],
                    None => Vec::new(),
                }
            }
            BindingKind::Fixed(alts) => alts
                .iter()
                .map(|alt| alt.split('+').map(display_token).collect())
                .collect(),
        }
    }
}

fn display_token(token: &str) -> String {
    match token.trim() {
        "Escape" => "Esc".into(),
        "Click" => text("preferences-shortcut-gesture-click").into(),
        "Drag" => text("preferences-shortcut-gesture-drag").into(),
        "Wheel" => text("preferences-shortcut-gesture-wheel").into(),
        other => other.into(),
    }
}

pub(in crate::desktop::preferences_dialog) const CATALOG: &[Entry] = &[
    // 1. Global capture (16)
    Entry {
        category: Category::Capture,
        label_key: "shortcut-action-capture-region",
        kind: BindingKind::Global("capture.region"),
    },
    Entry {
        category: Category::Capture,
        label_key: "shortcut-action-capture-freeze",
        kind: BindingKind::Global("capture.freeze"),
    },
    Entry {
        category: Category::Capture,
        label_key: "shortcut-action-capture-live",
        kind: BindingKind::Global("capture.live"),
    },
    Entry {
        category: Category::Capture,
        label_key: "shortcut-action-capture-scroll",
        kind: BindingKind::Global("capture.scroll"),
    },
    Entry {
        category: Category::Capture,
        label_key: "shortcut-action-capture-ocr",
        kind: BindingKind::Global("capture.ocr"),
    },
    Entry {
        category: Category::Capture,
        label_key: "shortcut-action-capture-quick-save",
        kind: BindingKind::Global("capture.quick-save"),
    },
    Entry {
        category: Category::Capture,
        label_key: "shortcut-action-capture-quick-access",
        kind: BindingKind::Global("capture.quick-access"),
    },
    Entry {
        category: Category::Capture,
        label_key: "shortcut-action-capture-tutorial",
        kind: BindingKind::Global("capture.tutorial"),
    },
    Entry {
        category: Category::Capture,
        label_key: "shortcut-action-capture-record",
        kind: BindingKind::Global("capture.record"),
    },
    Entry {
        category: Category::Capture,
        label_key: "shortcut-action-canvas-whiteboard",
        kind: BindingKind::Global("canvas.whiteboard"),
    },
    Entry {
        category: Category::Capture,
        label_key: "shortcut-action-capture-delay",
        kind: BindingKind::Global("capture.delay"),
    },
    Entry {
        category: Category::Capture,
        label_key: "shortcut-action-capture-screen",
        kind: BindingKind::Global("capture.screen"),
    },
    Entry {
        category: Category::Capture,
        label_key: "shortcut-action-capture-window",
        kind: BindingKind::Global("capture.window"),
    },
    Entry {
        category: Category::Capture,
        label_key: "shortcut-action-capture-last",
        kind: BindingKind::Global("capture.last"),
    },
    Entry {
        category: Category::Capture,
        label_key: "shortcut-action-open-image",
        kind: BindingKind::Fixed(&["Ctrl+O"]),
    },
    Entry {
        category: Category::Capture,
        label_key: "shortcut-action-clean-view",
        kind: BindingKind::Fixed(&["Ctrl+Shift+4"]),
    },
    Entry {
        category: Category::Capture,
        label_key: "shortcut-action-pin-restore-input",
        kind: BindingKind::Global("pin.restore-input"),
    },
    Entry {
        category: Category::Capture,
        label_key: "shortcut-action-shortcuts-toggle",
        kind: BindingKind::Global("shortcuts.toggle"),
    },
    Entry {
        category: Category::Capture,
        label_key: "shortcut-action-force-close",
        kind: BindingKind::Fixed(&["Esc × 3"]),
    },
    // 2. Pin operations (14)
    Entry {
        category: Category::Sticker,
        label_key: "shortcut-action-pin-group-new",
        kind: BindingKind::Pin("pin.group-new"),
    },
    Entry {
        category: Category::Sticker,
        label_key: "shortcut-action-pin-export-vault",
        kind: BindingKind::Pin("pin.export-vault"),
    },
    Entry {
        category: Category::Sticker,
        label_key: "shortcut-action-pin-copy-mcp",
        kind: BindingKind::Pin("pin.copy-mcp"),
    },
    Entry {
        category: Category::Sticker,
        label_key: "shortcut-action-group-switch-next",
        kind: BindingKind::Global("group.switch-next"),
    },
    Entry {
        category: Category::Sticker,
        label_key: "shortcut-action-group-show-all",
        kind: BindingKind::Global("group.show-all"),
    },
    Entry {
        category: Category::Sticker,
        label_key: "shortcut-action-save",
        kind: BindingKind::Fixed(&["Ctrl+S"]),
    },
    Entry {
        category: Category::Sticker,
        label_key: "shortcut-action-copy",
        kind: BindingKind::Fixed(&["Ctrl+C"]),
    },
    Entry {
        category: Category::Sticker,
        label_key: "shortcut-action-paste",
        kind: BindingKind::Fixed(&["Ctrl+V"]),
    },
    Entry {
        category: Category::Sticker,
        label_key: "shortcut-action-cancel-delete",
        kind: BindingKind::Fixed(&["Escape", "Delete", "Backspace"]),
    },
    Entry {
        category: Category::Sticker,
        label_key: "shortcut-action-resize",
        kind: BindingKind::Fixed(&["Ctrl+Wheel"]),
    },
    Entry {
        category: Category::Sticker,
        label_key: "shortcut-action-opacity",
        kind: BindingKind::Fixed(&["Alt+Wheel"]),
    },
    Entry {
        category: Category::Sticker,
        label_key: "shortcut-action-drag-align",
        kind: BindingKind::Fixed(&["Alt+Drag"]),
    },
    Entry {
        category: Category::Sticker,
        label_key: "shortcut-action-drag-out",
        kind: BindingKind::Fixed(&["Shift+Drag"]),
    },
    Entry {
        category: Category::Sticker,
        label_key: "shortcut-action-drag-cascade",
        kind: BindingKind::Fixed(&["Ctrl+Drag"]),
    },
    // 3. Capture annotation tools (19)
    Entry {
        category: Category::Annotate,
        label_key: "shortcut-action-tool-select",
        kind: BindingKind::Tool("tool.select"),
    },
    Entry {
        category: Category::Annotate,
        label_key: "shortcut-action-tool-pan",
        kind: BindingKind::Tool("tool.pan"),
    },
    Entry {
        category: Category::Annotate,
        label_key: "shortcut-action-tool-brush",
        kind: BindingKind::Tool("tool.brush"),
    },
    Entry {
        category: Category::Annotate,
        label_key: "shortcut-action-tool-paintbrush",
        kind: BindingKind::Tool("tool.paintbrush"),
    },
    Entry {
        category: Category::Annotate,
        label_key: "shortcut-action-tool-line",
        kind: BindingKind::Tool("tool.line"),
    },
    Entry {
        category: Category::Annotate,
        label_key: "shortcut-action-tool-bezier",
        kind: BindingKind::Tool("tool.bezier"),
    },
    Entry {
        category: Category::Annotate,
        label_key: "shortcut-action-tool-rectangle",
        kind: BindingKind::Tool("tool.rectangle"),
    },
    Entry {
        category: Category::Annotate,
        label_key: "shortcut-action-tool-ellipse",
        kind: BindingKind::Tool("tool.ellipse"),
    },
    Entry {
        category: Category::Annotate,
        label_key: "shortcut-action-tool-triangle",
        kind: BindingKind::Tool("tool.triangle"),
    },
    Entry {
        category: Category::Annotate,
        label_key: "shortcut-action-tool-polygon",
        kind: BindingKind::Tool("tool.polygon"),
    },
    Entry {
        category: Category::Annotate,
        label_key: "shortcut-action-tool-text",
        kind: BindingKind::Tool("tool.text"),
    },
    Entry {
        category: Category::Annotate,
        label_key: "shortcut-action-tool-serial",
        kind: BindingKind::Tool("tool.serial"),
    },
    Entry {
        category: Category::Annotate,
        label_key: "shortcut-action-tool-mosaic",
        kind: BindingKind::Tool("tool.mosaic"),
    },
    Entry {
        category: Category::Annotate,
        label_key: "shortcut-action-tool-blur",
        kind: BindingKind::Tool("tool.blur"),
    },
    Entry {
        category: Category::Annotate,
        label_key: "shortcut-action-tool-eraser",
        kind: BindingKind::Tool("tool.eraser"),
    },
    Entry {
        category: Category::Annotate,
        label_key: "shortcut-action-tool-magnifier",
        kind: BindingKind::Tool("tool.magnifier"),
    },
    Entry {
        category: Category::Annotate,
        label_key: "shortcut-action-tool-spot-rect",
        kind: BindingKind::Tool("tool.spot.rect"),
    },
    Entry {
        category: Category::Annotate,
        label_key: "shortcut-action-tool-spot-round",
        kind: BindingKind::Tool("tool.spot.round"),
    },
    Entry {
        category: Category::Annotate,
        label_key: "shortcut-action-tool-spot-ellipse",
        kind: BindingKind::Tool("tool.spot.ellipse"),
    },
    // 4. Pin editing & transform (13)
    Entry {
        category: Category::Edit,
        label_key: "shortcut-action-toggle-toolbar",
        kind: BindingKind::Fixed(&["Ctrl+E"]),
    },
    Entry {
        category: Category::Edit,
        label_key: "shortcut-action-undo",
        kind: BindingKind::Fixed(&["Ctrl+Z"]),
    },
    Entry {
        category: Category::Edit,
        label_key: "shortcut-action-redo",
        kind: BindingKind::Fixed(&["Ctrl+Y"]),
    },
    Entry {
        category: Category::Edit,
        label_key: "shortcut-action-transform-select",
        kind: BindingKind::Fixed(&["Q"]),
    },
    Entry {
        category: Category::Edit,
        label_key: "shortcut-action-transform-move",
        kind: BindingKind::Fixed(&["W"]),
    },
    Entry {
        category: Category::Edit,
        label_key: "shortcut-action-transform-rotate",
        kind: BindingKind::Fixed(&["E"]),
    },
    Entry {
        category: Category::Edit,
        label_key: "shortcut-action-transform-scale",
        kind: BindingKind::Fixed(&["R"]),
    },
    Entry {
        category: Category::Edit,
        label_key: "shortcut-action-multi-select",
        kind: BindingKind::Fixed(&["Shift+Click"]),
    },
    Entry {
        category: Category::Edit,
        label_key: "shortcut-action-group-annotations",
        kind: BindingKind::Fixed(&["Ctrl+G", "Ctrl+Shift+G"]),
    },
    Entry {
        category: Category::Edit,
        label_key: "shortcut-action-quick-move",
        kind: BindingKind::Fixed(&["Alt+Drag"]),
    },
    Entry {
        category: Category::Edit,
        label_key: "shortcut-action-quick-rotate",
        kind: BindingKind::Fixed(&["Ctrl+Drag"]),
    },
    Entry {
        category: Category::Edit,
        label_key: "shortcut-action-center-scale",
        kind: BindingKind::Fixed(&["Ctrl+Alt+Wheel"]),
    },
    Entry {
        category: Category::Edit,
        label_key: "shortcut-action-own-scale",
        kind: BindingKind::Fixed(&["Ctrl+Alt+Shift+Wheel"]),
    },
    // 5. Art shortcuts (2)
    Entry {
        category: Category::Art,
        label_key: "shortcut-action-art-menu",
        kind: BindingKind::Fixed(&["Shift+1"]),
    },
    Entry {
        category: Category::Art,
        label_key: "shortcut-action-art-params",
        kind: BindingKind::Fixed(&["Tab"]),
    },
];

pub(super) fn action_label<'a>(action: &'a str) -> &'a str {
    CATALOG
        .iter()
        .find(|e| e.policy_action().is_some_and(|(id, _)| id == action))
        .map_or(action, |e| text(e.label_key))
}
