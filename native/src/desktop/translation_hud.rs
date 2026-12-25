//! Translation presentation: only marks inside the pin; controls use its attached secondary strip.
use super::{canvas::Canvas, translation_inline_edit as edit, translation_layer as layer, State};
use crate::viewport::Viewport;
use neuro_mini_ui::{Icon, PropertyField, PropertyKind};
use std::{cell::RefCell, sync::Arc};
use windows::{
    core::{Interface, Result},
    Win32::{
        Foundation::HWND,
        Graphics::Direct2D::{Common::*, *},
        UI::WindowsAndMessaging::{IsWindowVisible, WM_WINDOWPOSCHANGED},
    },
};

const ACCENT: [u8; 3] = [0xD9, 0xFF, 0x38];
const EDITED_DOT: [u8; 3] = [0xD9, 0xFF, 0x38];

thread_local! {
    static HOVER_DASH: RefCell<Option<(usize, ID2D1StrokeStyle)>> = const { RefCell::new(None) };
}

unsafe fn hover_dash_style(target: &ID2D1RenderTarget) -> Result<ID2D1StrokeStyle> {
    let factory = target.GetFactory()?;
    let key = factory.as_raw() as usize;
    HOVER_DASH.with(|slot| {
        let mut guard = slot.borrow_mut();
        if let Some((cached_key, style)) = guard.as_ref() {
            if *cached_key == key {
                return Ok(style.clone());
            }
        }
        let style = factory.CreateStrokeStyle(
            &D2D1_STROKE_STYLE_PROPERTIES {
                dashStyle: D2D1_DASH_STYLE_DASH,
                ..Default::default()
            },
            None,
        )?;
        *guard = Some((key, style.clone()));
        Ok(style)
    })
}
pub(super) const MODE: u16 = 51;
pub(super) const PEEK: u16 = 52;

pub(super) struct Target {
    generation: Arc<()>,
    showing_original: bool,
}

impl PartialEq for Target {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.generation, &other.generation)
            && self.showing_original == other.showing_original
    }
}

fn strip_layer(c: &Canvas) -> Option<&layer::Layer> {
    c.translation
        .as_ref()
        .filter(|l| c.pin_move_ready() && !c.ruler.enabled && l.current(c, None))
}

impl Target {
    pub(super) fn capture(c: &Canvas) -> Option<Self> {
        let l = strip_layer(c)?;
        Some(Self {
            generation: l.render.0.identity.clone(),
            showing_original: l.toolbar_peek,
        })
    }
}

pub(super) fn fields(c: &Canvas) -> Vec<PropertyField> {
    let Some(l) = strip_layer(c) else {
        return Vec::new();
    };
    let action = |id, label, svg, active| PropertyField {
        id,
        label: crate::ui_text::text(label),
        icon: Some(Icon::svg(svg)),
        kind: PropertyKind::Action {
            value: "".into(),
            active,
            width: 28,
        },
    };
    let mode = match l.mode {
        super::translation_overrides::Mode::Inpaint => (
            "translate-mode-inpaint",
            include_str!("../../assets/edit-strip/PropertyMaskArea.svg"),
        ),
        super::translation_overrides::Mode::FrostedOverlay => (
            "translate-mode-frosted",
            include_str!("../../assets/edit-strip/BlurTool.svg"),
        ),
    };
    let peek = if l.toolbar_peek {
        (
            "translate-show-translation",
            include_str!("../../assets/edit-strip/Translate.svg"),
        )
    } else {
        (
            "translate-peek-original",
            include_str!("../../assets/edit-strip/Ocr.svg"),
        )
    };
    vec![
        action(MODE, mode.0, mode.1, false),
        action(PEEK, peek.0, peek.1, l.toolbar_peek),
    ]
}

pub(super) fn handles(id: u16) -> bool {
    matches!(id, MODE | PEEK)
}

pub(super) unsafe fn refresh(hwnd: HWND, state: &State) {
    if IsWindowVisible(state.tool_panel.get()).as_bool() {
        super::edit_properties::refresh(state);
        super::tool_panel::follow(hwnd, state, WM_WINDOWPOSCHANGED);
    }
}

pub(super) unsafe fn execute(hwnd: HWND, state: &State, id: u16) -> Result<()> {
    if !super::translation_gesture::allowed(state, true)
        || !super::extension_overlay::current(state)
    {
        return Ok(());
    }
    edit::finish(hwnd, state, true)?;
    match id {
        MODE => {
            if !state
                .extension_overlay
                .borrow_mut()
                .bake
                .cancel_mode_change()
            {
                layer::change(hwnd, state, |table, blocks| {
                    table.toggle_mode(&blocks.key);
                    true
                })?;
            }
        }
        PEEK => {
            if let Some(l) = state.canvas.borrow_mut().translation.as_mut() {
                l.toolbar_peek = !l.toolbar_peek;
            }
            layer::redraw(hwnd, state)?;
            refresh(hwnd, state);
        }
        _ => unreachable!("not a translation field"),
    }
    Ok(())
}

fn rect([left, top, right, bottom]: [f32; 4]) -> D2D_RECT_F {
    D2D_RECT_F {
        left,
        top,
        right,
        bottom,
    }
}

pub(super) unsafe fn draw(
    viewport: Viewport,
    l: &layer::Layer,
    interactive: bool,
    target: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
) -> Result<()> {
    if l.peek() || l.blocks.ocr_only {
        return Ok(());
    }
    use super::translation_layer_paint::rgba;
    let saved = brush.GetColor();
    if let Some(position) = l.editing.filter(|_| interactive) {
        brush.SetColor(&rgba(ACCENT, 1.));
        target.DrawRectangle(&rect(l.rect(viewport, position)), brush, 1.5, None);
    } else if let Some(position) = l.target.filter(|_| interactive) {
        let dash = hover_dash_style(target)?;
        brush.SetColor(&rgba(ACCENT, 0.92));
        target.DrawRectangle(&rect(l.rect(viewport, position)), brush, 1., &dash);
    }
    brush.SetColor(&rgba(EDITED_DOT, 1.));
    for (position, rendered) in l.render.0.blocks.iter().enumerate() {
        if rendered.text != l.blocks.items[position].machine {
            let r = rect(l.rect(viewport, position));
            target.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F {
                        x: r.right - 4.,
                        y: r.top + 4.,
                    },
                    radiusX: 2.,
                    radiusY: 2.,
                },
                brush,
            );
        }
    }
    brush.SetColor(&saved);
    Ok(())
}
