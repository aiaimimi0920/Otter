//! One vector recipe for local overlays and explicit output snapshots; it never reads pixels.
use super::collection::List;
use crate::{
    editor::{Editor, Tool},
    stroke_style::{Color, StrokeStyle},
    text_annotation::TextAnnotation,
    viewport::{Point, Viewport},
};
use otter_core::pixel_rulers::{Kind, Mark};
use windows::{
    core::{Error, Result},
    Win32::{Foundation::E_FAIL, Graphics::Direct2D::*},
};

fn fail(e: impl std::fmt::Debug) -> Error {
    Error::new(E_FAIL, format!("Ruler geometry: {e:?}"))
}
fn point(p: [f64; 2]) -> Point {
    Point {
        x: p[0] as f32,
        y: p[1] as f32,
    }
}
fn line(editor: &mut Editor, a: [f64; 2], b: [f64; 2], width: f32, color: Color) -> Result<()> {
    editor.set_style(StrokeStyle::new(width, color).ok_or_else(|| fail("style"))?);
    if !editor.begin(Tool::Line, point(a)).map_err(fail)? {
        return Err(fail("begin"));
    }
    editor.extend(point(b)).map_err(fail)?;
    editor.commit(); // A draft's coincident endpoint is deliberately not a committed line.
    Ok(())
}

struct Label {
    text: TextAnnotation,
    measured: Point,
    origin: [f64; 2],
    size: [f64; 2],
    padding: [f64; 2],
}

fn label(m: &Mark, unit: f32) -> Result<Option<Label>> {
    let padding = [f64::from(unit) * 4., f64::from(unit) * 3.];
    if m.bounds[2] <= padding[0] * 2. || m.bounds[3] <= padding[1] * 2. {
        return Ok(None);
    }
    let caption = if !m.valid() {
        String::from("—")
    } else if m.kind == Kind::Angle {
        crate::ui_text::format(
            "pin-ruler-angle-reading",
            &[("angle", format!("{:.1}", m.degrees()).into())],
        )
    } else {
        let size = m.size();
        crate::ui_text::format(
            "pin-ruler-line-reading",
            &[
                ("width", size[0].into()),
                ("height", size[1].into()),
                (
                    "distance",
                    format!(
                        "{:.1}",
                        otter_core::pixel_rulers::distance(m.points[0], m.points[1])
                    )
                    .into(),
                ),
                ("angle", format!("{:.1}", m.degrees()).into()),
            ],
        )
    };
    let text =
        TextAnnotation::new(&caption, "Segoe UI", m.em, false).ok_or_else(|| fail("text"))?;
    let measured = unsafe { crate::desktop::annotation_text::measure(&text) }?;
    let size = [
        f64::from(measured.x) + padding[0] * 2.,
        f64::from(measured.y) + padding[1] * 2.,
    ];
    // Keep the ruler geometry when the measured label cannot fit this crop.
    Ok(
        (size[0] <= m.bounds[2] && size[1] <= m.bounds[3]).then(|| Label {
            text,
            measured,
            origin: m.label_origin_for(size),
            size,
            padding,
        }),
    )
}

pub(super) fn hit_label(m: &Mark, p: [f64; 2]) -> bool {
    // Only the context-click path measures here; hover and paint caching are unchanged.
    if !(0..2).all(|i| (m.bounds[i]..m.bounds[i] + m.bounds[i + 2]).contains(&p[i])) {
        return false;
    }
    label(m, (m.em / 12.).clamp(1., 64.)).is_ok_and(|label| {
        label.is_some_and(|l| {
            (0..2).all(|i| (l.origin[i]..=l.origin[i] + l.size[i]).contains(&p[i]))
        })
    })
}

pub(super) fn append(
    editor: &mut Editor,
    marks: impl Iterator<Item = impl std::borrow::Borrow<Mark>>,
) -> Result<()> {
    let saved = editor.style();
    for m in marks {
        let m = m.borrow();
        let unit = (m.em / 12.).clamp(1., 64.);
        for (width, color) in [(3. * unit, Color(0, 0, 0)), (unit, Color(255, 255, 255))] {
            for i in 1..m.count() {
                line(editor, m.points[0], m.points[i], width, color)?;
            }
            for p in &m.points[..m.count()] {
                let arm = f64::from(unit) * 4.;
                line(editor, [p[0] - arm, p[1]], [p[0] + arm, p[1]], width, color)?;
                line(editor, [p[0], p[1] - arm], [p[0], p[1] + arm], width, color)?;
            }
        }
        let Some(Label {
            text,
            measured,
            origin: p,
            size,
            padding: [pad_x, pad_y],
        }) = label(m, unit)?
        else {
            continue;
        };
        let bg_style = StrokeStyle::new(unit, Color(235, 238, 244))
            .unwrap()
            .with_fill(Some(Color(9, 12, 17)))
            .with_paint_alpha(crate::stroke_style::PaintAlpha::new(0.22, 0.90).unwrap())
            .with_corner_radius_value(5.0 * unit)
            .unwrap();
        editor.set_style(bg_style);
        if !editor.begin(Tool::Rectangle, point(p)).map_err(fail)? {
            return Err(fail("label"));
        }
        editor
            .extend(point([p[0] + size[0], p[1] + size[1]]))
            .map_err(fail)?;
        editor.commit();
        editor
            .insert_text_with_style(
                point([p[0] + pad_x, p[1] + pad_y]),
                measured,
                text,
                StrokeStyle::new(unit, Color(247, 248, 239)).unwrap(),
            )
            .map_err(fail)?;
    }
    editor.set_style(saved);
    Ok(())
}
pub(super) unsafe fn paint(
    list: &List,
    target: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    viewport: Viewport,
) -> Result<()> {
    let language = crate::ui_text::current_language();
    let mut cache = list.cache.borrow_mut();
    if !cache
        .as_ref()
        .is_some_and(|(r, l, _)| *r == list.overlay_revision && *l == language)
    {
        let mut editor = Editor::default();
        append(&mut editor, list.items())?;
        *cache = Some((list.overlay_revision, language, editor));
    }
    super::super::annotations::draw_committed(
        target,
        brush,
        &cache.as_ref().unwrap().2,
        viewport,
        &mut list.effects.borrow_mut(),
    )
}
