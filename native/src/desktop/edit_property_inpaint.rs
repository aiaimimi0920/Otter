//! Secondary edit-strip property projections & value commits for Magic Eraser & 4-stage UI Simplify.
use super::*;
use crate::{editor::Tool, tool_profiles::inpaint::MagicEraserMode};
use neuro_mini_ui::{Icon, PropertyField as Field, PropertyKind as Kind};
use otter_core::{
    magic_inpaint::InpaintEngine,
    ui_simplify::{SimplifyPalette, SimplifyScope},
};

pub(in crate::desktop) const MAGIC_MODE: u16 = 70;
pub(in crate::desktop) const MAGIC_ENGINE: u16 = 71;
pub(in crate::desktop) const MAGIC_REFILL: u16 = 78;
pub(in crate::desktop) const SIMPLIFY_SCOPE: u16 = 72;
pub(in crate::desktop) const SIMPLIFY_PALETTE_AUTO: u16 = 73;
pub(in crate::desktop) const SIMPLIFY_GRANULARITY: u16 = 74;
pub(in crate::desktop) const SIMPLIFY_PALETTE_LIGHT: u16 = 75;
pub(in crate::desktop) const SIMPLIFY_PALETTE_DARK: u16 = 76;
pub(in crate::desktop) const SIMPLIFY_PALETTE_ACCENT: u16 = 77;

fn action(id: u16, label: &'static str, svg: &'static str, active: bool) -> Field {
    Field {
        id,
        label: crate::ui_text::text(label),
        icon: Some(Icon::svg(svg)),
        kind: Kind::Action {
            value: String::new(),
            active,
            width: 28,
        },
    }
}

fn number(id: u16, label: &'static str, value: f32, min: i32, max: i32) -> Field {
    Field {
        id,
        label: crate::ui_text::text(label),
        icon: Some(Icon::svg(include_str!(
            "../../assets/edit-strip/MagicDiameter.svg"
        ))),
        kind: Kind::Number {
            value: value.round() as i32,
            min,
            max,
            suffix: "px".into(),
        },
    }
}

pub(super) fn fields_for(c: &Canvas, tool: Tool) -> Vec<Field> {
    match tool {
        Tool::MagicEraser => {
            let prof = c.tool_profiles.magic_eraser;
            let brush = prof.mode == MagicEraserMode::Brush;
            let (mode, icon) = match prof.mode {
                MagicEraserMode::Rect => (
                    "magic-mode-rect",
                    include_str!("../../assets/edit-strip/MagicRect.svg"),
                ),
                MagicEraserMode::Brush => (
                    "magic-mode-brush",
                    include_str!("../../assets/edit-strip/MagicBrush.svg"),
                ),
            };
            let (engine, engine_icon) = match prof.engine {
                InpaintEngine::Auto => (
                    "magic-engine-auto",
                    include_str!("../../assets/edit-strip/MagicAuto.svg"),
                ),
                InpaintEngine::UiGradient => (
                    "magic-engine-ui",
                    include_str!("../../assets/edit-strip/MagicPanel.svg"),
                ),
                InpaintEngine::TeleaFmm => (
                    "magic-engine-fmm",
                    include_str!("../../assets/edit-strip/MagicTexture.svg"),
                ),
            };
            let (refill, refill_icon) = if prof.auto_refill {
                (
                    "magic-refill-on",
                    include_str!("../../assets/edit-strip/MagicRefillOn.svg"),
                )
            } else {
                (
                    "magic-refill-off",
                    include_str!("../../assets/edit-strip/MagicRefillOff.svg"),
                )
            };
            let mut fields = vec![
                action(MAGIC_MODE, mode, icon, brush),
                action(
                    MAGIC_ENGINE,
                    engine,
                    engine_icon,
                    prof.engine != InpaintEngine::Auto,
                ),
                action(MAGIC_REFILL, refill, refill_icon, prof.auto_refill),
            ];
            if brush {
                fields.push(number(WIDTH, "edit-brush-size", prof.brush_size, 14, 48));
            }
            fields
        }
        Tool::Simplify => {
            let prof = c.tool_profiles.simplify;
            let scope_label = match prof.scope {
                SimplifyScope::Region => "simplify-scope-region",
                SimplifyScope::InvertFocus => "simplify-scope-invert",
            };
            let scope_svg = match prof.scope {
                SimplifyScope::Region => {
                    r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8"><rect x="4" y="5" width="16" height="14" rx="2"/><rect x="8" y="9" width="8" height="2" rx="1" fill="currentColor" stroke="none"/><rect x="8" y="13" width="5" height="2" rx="1" fill="currentColor" stroke="none"/></svg>"#
                }
                SimplifyScope::InvertFocus => {
                    r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-dasharray="2.5 2"><rect x="3" y="4" width="18" height="16" rx="2"/><rect x="8" y="8.5" width="8" height="7" rx="1" stroke-dasharray="none"/></svg>"#
                }
            };
            let gran_svg = match prof.granularity {
                1 => {
                    r#"<svg viewBox="0 0 24 24" fill="currentColor"><rect x="4" y="6" width="16" height="2.2" rx="1"/><rect x="4" y="10.9" width="16" height="2.2" rx="1"/><rect x="4" y="15.8" width="10" height="2.2" rx="1"/></svg>"#
                }
                3 => {
                    r#"<svg viewBox="0 0 24 24" fill="currentColor"><rect x="4" y="6" width="16" height="12" rx="2.5"/></svg>"#
                }
                _ => {
                    r#"<svg viewBox="0 0 24 24" fill="currentColor"><rect x="4" y="6" width="16" height="4.5" rx="1.5"/><rect x="4" y="13.5" width="12" height="4.5" rx="1.5"/></svg>"#
                }
            };
            vec![
                action(
                    SIMPLIFY_SCOPE,
                    scope_label,
                    scope_svg,
                    prof.scope == SimplifyScope::InvertFocus,
                ),
                action(
                    SIMPLIFY_PALETTE_AUTO,
                    "simplify-palette-auto",
                    r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8"><circle cx="12" cy="12" r="7"/><path d="M12 5a7 7 0 0 1 0 14z" fill="currentColor" stroke="none"/></svg>"#,
                    prof.palette == SimplifyPalette::Auto,
                ),
                action(
                    SIMPLIFY_PALETTE_LIGHT,
                    "simplify-palette-light",
                    r##"<svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="7" fill="#d4d9e2" stroke="#64748b" stroke-width="1.2"/></svg>"##,
                    prof.palette == SimplifyPalette::Light,
                ),
                action(
                    SIMPLIFY_PALETTE_DARK,
                    "simplify-palette-dark",
                    r##"<svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="7" fill="#3a4352" stroke="#94a3b8" stroke-width="1.2"/></svg>"##,
                    prof.palette == SimplifyPalette::Dark,
                ),
                action(
                    SIMPLIFY_PALETTE_ACCENT,
                    "simplify-palette-accent",
                    r##"<svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="7" fill="#c7e655" stroke="#5f7024" stroke-width="1.2"/></svg>"##,
                    prof.palette == SimplifyPalette::Accent,
                ),
                action(
                    SIMPLIFY_GRANULARITY,
                    "simplify-granularity",
                    gran_svg,
                    false,
                ),
            ]
        }
        _ => Vec::new(),
    }
}

pub(in crate::desktop) fn handles(id: u16) -> bool {
    matches!(
        id,
        MAGIC_MODE
            | MAGIC_ENGINE
            | MAGIC_REFILL
            | SIMPLIFY_SCOPE
            | SIMPLIFY_PALETTE_AUTO
            | SIMPLIFY_PALETTE_LIGHT
            | SIMPLIFY_PALETTE_DARK
            | SIMPLIFY_PALETTE_ACCENT
            | SIMPLIFY_GRANULARITY
    )
}

pub(super) fn apply(c: &mut Canvas, id: u16, raw: Option<&str>) -> bool {
    match id {
        WIDTH if c.tool == Tool::MagicEraser => {
            if let Some(v) = raw.and_then(|s| s.parse::<i32>().ok()) {
                c.tool_profiles.magic_eraser.set_brush_size(v as f32);
            }
            true
        }
        MAGIC_REFILL if c.tool == Tool::MagicEraser => {
            let profile = &mut c.tool_profiles.magic_eraser;
            profile.auto_refill = !profile.auto_refill;
            true
        }
        MAGIC_MODE if c.tool == Tool::MagicEraser => {
            c.tool_profiles.magic_eraser.mode = c.tool_profiles.magic_eraser.mode.toggle();
            true
        }
        MAGIC_ENGINE if c.tool == Tool::MagicEraser => {
            c.tool_profiles.magic_eraser.engine = c.tool_profiles.magic_eraser.engine.next();
            true
        }
        SIMPLIFY_SCOPE if c.tool == Tool::Simplify => {
            c.tool_profiles.simplify.scope = c.tool_profiles.simplify.scope.toggle();
            true
        }
        SIMPLIFY_PALETTE_AUTO if c.tool == Tool::Simplify => {
            c.tool_profiles.simplify.palette = SimplifyPalette::Auto;
            true
        }
        SIMPLIFY_PALETTE_LIGHT if c.tool == Tool::Simplify => {
            c.tool_profiles.simplify.palette = SimplifyPalette::Light;
            true
        }
        SIMPLIFY_PALETTE_DARK if c.tool == Tool::Simplify => {
            c.tool_profiles.simplify.palette = SimplifyPalette::Dark;
            true
        }
        SIMPLIFY_PALETTE_ACCENT if c.tool == Tool::Simplify => {
            c.tool_profiles.simplify.palette = SimplifyPalette::Accent;
            true
        }
        SIMPLIFY_GRANULARITY if c.tool == Tool::Simplify => {
            c.tool_profiles.simplify.cycle_granularity();
            true
        }
        _ => false,
    }
}
