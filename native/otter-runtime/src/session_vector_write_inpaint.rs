//! Sidecar serialization for non-destructive `magic-eraser` and `ui-simplify` strokes.
use super::*;
use crate::editor::inpaint::InpaintSpec;

pub(super) fn write_inpaint(object: &mut Fields, stroke: &Stroke) -> Result<(), Error> {
    let Some(layer) = stroke.inpaint.as_ref() else {
        return Err(Error::Shape);
    };
    match &layer.spec {
        InpaintSpec::MagicEraser {
            mode,
            engine,
            brush_size,
            rect,
            points,
        } => {
            otter_core::btree::put_json(object, "magicMode", mode.as_str().into());
            otter_core::btree::put_json(object, "inpaintEngine", engine.as_str().into());
            otter_core::btree::put_json(object, "brushWidth", finite(*brush_size)?);
            if let Some(r) = rect {
                otter_core::btree::put_json(
                    object,
                    "maskRect",
                    json!([r.x, r.y, r.width, r.height]),
                );
            }
            if !points.is_empty() {
                let pts: Vec<Value> = points.iter().map(|p| json!([p[0], p[1]])).collect();
                otter_core::btree::put_json(object, "maskPoints", Value::Array(pts));
            }
        }
        InpaintSpec::Simplify {
            scope,
            palette,
            granularity,
            rect,
            placeholders,
        } => {
            otter_core::btree::put_json(object, "simplifyScope", scope.as_str().into());
            otter_core::btree::put_json(object, "simplifyPalette", palette.as_str().into());
            otter_core::btree::put_json(object, "granularity", (*granularity).into());
            otter_core::btree::put_json(
                object,
                "maskRect",
                json!([rect.x, rect.y, rect.width, rect.height]),
            );
            let list: Vec<Value> = placeholders
                .iter()
                .map(|ph| {
                    json!({
                        "rect": [ph.rect.x, ph.rect.y, ph.rect.width, ph.rect.height],
                        "kind": ph.kind.as_str(),
                        "bg": ph.container_bg,
                        "fill": ph.fill,
                        "radius": ph.radius,
                    })
                })
                .collect();
            otter_core::btree::put_json(object, "placeholders", Value::Array(list));
        }
    }
    Ok(())
}
