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
                    r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M3 8V4h4m10 0h4v4M3 16v4h4m10 0h4v-4"/><rect x="7" y="8" width="10" height="8" rx="1.5" fill="currentColor" stroke="none"/></svg>"#
                }
                SimplifyScope::InvertFocus => {
                    r#"<svg viewBox="0 0 24 24" fill="currentColor"><rect x="2" y="3" width="20" height="4" rx="1.5"/><rect x="2" y="17" width="20" height="4" rx="1.5"/><rect x="2" y="9" width="4" height="6" rx="1"/><rect x="18" y="9" width="4" height="6" rx="1"/></svg>"#
                }
            };
            let gran_svg = match prof.granularity {
                1 => {
                    r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-linecap="round" stroke-width="2.6"><path d="M4 6h6m5 0h5M4 12h10m5 0h1M4 18h4m5 0h3"/></svg>"#
                }
                3 => {
                    r#"<svg viewBox="0 0 24 24" fill="currentColor"><rect x="3" y="5" width="18" height="14" rx="3"/></svg>"#
                }
                _ => {
                    r#"<svg viewBox="0 0 24 24" fill="currentColor"><rect x="3" y="5" width="18" height="5" rx="2"/><rect x="3" y="14" width="13" height="5" rx="2"/></svg>"#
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
                    r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><circle cx="12" cy="12" r="8.5"/><path d="M12 3.5a8.5 8.5 0 0 1 0 17Z" fill="currentColor" stroke="none"/></svg>"#,
                    prof.palette == SimplifyPalette::Auto,
                ),
                action(
                    SIMPLIFY_PALETTE_LIGHT,
                    "simplify-palette-light",
                    r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><circle cx="12" cy="12" r="4.5"/><path d="M12 2v2m0 16v2M2 12h2m16 0h2M5 5l1.5 1.5m11 11L19 19M5 19l1.5-1.5m11-11L19 5"/></svg>"#,
                    prof.palette == SimplifyPalette::Light,
                ),
                action(
                    SIMPLIFY_PALETTE_DARK,
                    "simplify-palette-dark",
                    r#"<svg viewBox="0 0 24 24" fill="currentColor"><path d="M10 2.5a9.5 9.5 0 1 0 11.5 11.6A8.5 8.5 0 0 1 10 2.5Z"/></svg>"#,
                    prof.palette == SimplifyPalette::Dark,
                ),
                action(
                    SIMPLIFY_PALETTE_ACCENT,
                    "simplify-palette-accent",
                    r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linejoin="round" stroke-linecap="round"><path d="M12 2.5C10 6 5 10 5 14a7 7 0 0 0 14 0c0-4-5-8-7-11.5ZM9 14a3 3 0 0 0 3 3"/></svg>"#,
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

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
pub(super) fn check_simplify_icons(c: &mut Canvas) {
    c.select_tool(Tool::Simplify);
    let mut unique = Vec::new();
    for id in [
        SIMPLIFY_SCOPE,
        SIMPLIFY_PALETTE_LIGHT,
        SIMPLIFY_PALETTE_DARK,
        SIMPLIFY_PALETTE_ACCENT,
        SIMPLIFY_PALETTE_AUTO,
        SIMPLIFY_GRANULARITY,
        SIMPLIFY_GRANULARITY,
        SIMPLIFY_SCOPE,
    ] {
        assert!(apply(c, id, None));
        let fields = super::fields::fields(c);
        assert_eq!(fields.len(), 6);
        for f in &fields {
            let icon = f.icon.as_ref().unwrap();
            icon.validate()
                .unwrap_or_else(|e| panic!("{}: {e}", f.label));
            if !unique.contains(icon) {
                unique.push(icon.clone());
            }
        }
        if id != SIMPLIFY_GRANULARITY && id != SIMPLIFY_SCOPE {
            let active: Vec<_> = fields
                .iter()
                .filter(|f| {
                    f.id != SIMPLIFY_SCOPE && matches!(f.kind, Kind::Action { active: true, .. })
                })
                .map(|f| f.id)
                .collect();
            assert_eq!(active, [id]);
        }
    }
    assert_eq!(unique.len(), 9); // two scopes, four palettes, three granularities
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
