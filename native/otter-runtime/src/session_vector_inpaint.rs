//! Sidecar deserialization for non-destructive `magic-eraser` and `ui-simplify` strokes.
use super::*;
use crate::{editor::inpaint::InpaintSpec, tool_profiles::inpaint::MagicEraserMode};
use otter_core::{
    magic_inpaint::InpaintEngine,
    translation_block_layout::PixelRect,
    ui_simplify::{Placeholder, PlaceholderKind, SimplifyPalette, SimplifyScope, MAX_PLACEHOLDERS},
};

fn pixel_rect(v: &Value) -> Result<PixelRect, Error> {
    let arr = v.as_array().ok_or(Error::Geometry)?;
    let [x, y, w, h] = arr.as_slice() else {
        return Err(Error::Geometry);
    };
    let u = |n: &Value| {
        n.as_u64()
            .and_then(|v| usize::try_from(v).ok())
            .ok_or(Error::Geometry)
    };
    let (width, height) = (u(w)?, u(h)?);
    if width == 0 || height == 0 {
        return Err(Error::Geometry);
    }
    Ok(PixelRect {
        x: u(x)?,
        y: u(y)?,
        width,
        height,
    })
}

fn rgb(v: &Value) -> Result<[u8; 3], Error> {
    let arr = v.as_array().filter(|a| a.len() == 3).ok_or(Error::Style)?;
    let c = |i: usize| {
        arr[i]
            .as_u64()
            .and_then(|n| u8::try_from(n).ok())
            .ok_or(Error::Style)
    };
    Ok([c(0)?, c(1)?, c(2)?])
}

pub(super) fn append(editor: &mut Editor, element: &Value, kind: &str) -> Result<(), Error> {
    let points_val = element["points"].as_array().ok_or(Error::Shape)?;
    if points_val.is_empty() || points_val.len() > 65_536 {
        return Err(Error::Budget);
    }
    let points = points_val
        .iter()
        .map(point)
        .collect::<Result<Vec<_>, _>>()?;
    let restored_style = style(&element["style"], None, false)?;
    editor.set_style(restored_style);

    let (tool, spec) = if kind == "magic-eraser" {
        let mode = element
            .get("magicMode")
            .and_then(Value::as_str)
            .and_then(MagicEraserMode::from_str_name)
            .unwrap_or_default();
        let engine = element
            .get("inpaintEngine")
            .and_then(Value::as_str)
            .and_then(InpaintEngine::from_str_name)
            .unwrap_or_default();
        let brush_size = element
            .get("brushWidth")
            .map(number)
            .transpose()?
            .unwrap_or(24.0)
            .clamp(14.0, 48.0);
        let rect = element.get("maskRect").map(pixel_rect).transpose()?;
        let mask_points = match element.get("maskPoints") {
            Some(Value::Array(arr)) if arr.len() <= 65_536 => arr
                .iter()
                .map(|p| {
                    let pair = p
                        .as_array()
                        .filter(|a| a.len() == 2)
                        .ok_or(Error::Geometry)?;
                    Ok([number(&pair[0])?, number(&pair[1])?])
                })
                .collect::<Result<Vec<_>, Error>>()?,
            Some(_) => return Err(Error::Budget),
            None => Vec::new(),
        };
        (
            Tool::MagicEraser,
            InpaintSpec::MagicEraser {
                mode,
                engine,
                brush_size,
                rect,
                points: mask_points,
            },
        )
    } else {
        let scope = element
            .get("simplifyScope")
            .and_then(Value::as_str)
            .and_then(SimplifyScope::from_str_name)
            .unwrap_or_default();
        let palette = element
            .get("simplifyPalette")
            .and_then(Value::as_str)
            .and_then(SimplifyPalette::from_str_name)
            .unwrap_or_default();
        let granularity = element
            .get("granularity")
            .and_then(Value::as_u64)
            .unwrap_or(2)
            .clamp(1, 3) as u8;
        let rect = pixel_rect(&element["maskRect"])?;
        let placeholders = match element.get("placeholders") {
            Some(Value::Array(arr)) if arr.len() <= MAX_PLACEHOLDERS => arr
                .iter()
                .map(|item| {
                    Ok(Placeholder {
                        rect: pixel_rect(&item["rect"])?,
                        kind: item
                            .get("kind")
                            .and_then(Value::as_str)
                            .and_then(PlaceholderKind::from_str_name)
                            .unwrap_or(PlaceholderKind::BodyBar),
                        container_bg: rgb(&item["bg"])?,
                        fill: rgb(&item["fill"])?,
                        radius: number(&item["radius"]).unwrap_or(4.0).clamp(0.0, 64.0),
                    })
                })
                .collect::<Result<Vec<_>, Error>>()?,
            Some(_) => return Err(Error::Budget),
            None => Vec::new(),
        };
        (
            Tool::Simplify,
            InpaintSpec::Simplify {
                scope,
                palette,
                granularity,
                rect,
                placeholders,
            },
        )
    };
    editor
        .append_restored_inpaint(tool, points, spec)
        .map_err(|e| match e {
            crate::editor::EditError::BudgetExceeded => Error::Budget,
            _ => Error::Geometry,
        })
}
