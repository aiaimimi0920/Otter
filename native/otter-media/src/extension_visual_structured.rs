//! Local-only structured OCR v1. Reserved attachments never supply a scene or command.
use super::{Snapshot, Stored, OCR, OCR_STRUCTURED};
use otter_core::structured_ocr_export::{latex, Format, Grid, MAX_CELLS};
use serde_json::Value;

pub const TABLE: &str = "neuro.official/ocr.tables.v1";
pub const FORMULA: &str = "neuro.official/ocr.formulas.v1";
pub const STRUCTURED_FORMULA: &str = "neuro.official/ocr-structured.formulas.v1";
pub const FORMULA_COMMAND: &str = "neuro.official/ocr-structured.recognize-formula-selection";
#[path = "extension_visual_formulas.rs"]
mod projection;
pub use projection::project_formulas;

pub fn reserved(id: &str) -> bool {
    matches!(id, TABLE | FORMULA | STRUCTURED_FORMULA)
}

/// Source-pixel coordinates; the caller supplies the size of the *actual*
/// submitted crop, never the dimensions advertised by the result itself.
#[derive(Clone, Debug, PartialEq)]
pub struct Formula {
    pub bounds: [f32; 4],
    pub latex: String,
    pub mathml: Option<String>,
    pub display: bool,
}

pub fn formulas(p: &Value, revision: u64, size: [u32; 2]) -> Option<Vec<Formula>> {
    current(p, revision, size)?;
    let values = p.get("formulas")?.as_array()?;
    if values.len() > 64 || size.into_iter().any(|n| n > 16_384) {
        return None;
    }
    let mut remaining = crate::unit_attachment::PAYLOAD_BYTES;
    values
        .iter()
        .map(|item| {
            let latex = item.get("latex")?.as_str()?;
            if latex.len() > 8192 * 4
                || latex.chars().count() > 8192
                || latex.trim().is_empty()
                || latex.contains('\0')
            {
                return None;
            }
            remaining = remaining.checked_sub(latex.len())?;
            let mathml = match item.get("mathml") {
                Some(value) => {
                    let s = value.as_str()?;
                    remaining = remaining.checked_sub(s.len())?;
                    if s.chars().count() > 65_536 || s.contains('\0') {
                        return None;
                    }
                    Some(s.to_owned())
                }
                None => None,
            };
            // Formula v1 uses integer pixel boxes, unlike legacy fractional tables.
            for key in ["left", "top", "width", "height"] {
                item.get("bounds")?.get(key)?.as_u64()?;
            }
            Some(Formula {
                bounds: bounds(item, size)?,
                latex: latex.to_owned(),
                mathml,
                display: item.get("display")?.as_bool()?,
            })
        })
        .collect()
}

fn declared(catalog: &Snapshot, item: &Stored) -> bool {
    let a = &item.attachment;
    item.is_visible()
        && a.schema() == "1"
        && match a.plugin() {
            OCR => {
                matches!(a.type_id(), TABLE | FORMULA)
                    && catalog
                        .visual_declarations("dataTypes")
                        .any(|d| d.plugin == OCR && d.id == a.type_id())
            }
            OCR_STRUCTURED => {
                matches!(a.type_id(), FORMULA | STRUCTURED_FORMULA)
                    && catalog
                        .declarations("dataTypes")
                        .any(|d| d.plugin == OCR_STRUCTURED && d.id == a.type_id())
            }
            _ => false,
        }
}
pub enum Block {
    Table(Grid),
    Formula(String),
    Plain(String),
}
impl Block {
    pub fn preview(&self) -> String {
        match self {
            Self::Formula(text) | Self::Plain(text) => text.clone(),
            Self::Table(g) => {
                let (rows, cols) = g.size();
                let mut lines = Vec::new();
                for r in 0..rows.min(8) {
                    let mut cells = Vec::new();
                    for c in 0..cols.min(8) {
                        let mut chars = g.at(r, c).unwrap().chars();
                        let mut s: String = chars
                            .by_ref()
                            .take(48)
                            .map(|v| if v.is_control() { ' ' } else { v })
                            .collect();
                        if chars.next().is_some() {
                            s.push('…');
                        }
                        cells.push(s);
                    }
                    if cols > 8 {
                        cells.push("…".into());
                    }
                    lines.push(cells.join(" │ "));
                }
                if rows > 8 {
                    lines.push("…".into());
                }
                lines.join("\r\n")
            }
        }
    }
    pub fn export(&self, format: Format) -> Option<String> {
        match self {
            Self::Table(g) => {
                let (r, c) = g.size();
                g.render(format, [0, 0, r, c])
            }
            Self::Formula(s) | Self::Plain(s) if format == Format::Text => Some(s.clone()),
            _ => None,
        }
    }
}
/// One block per attachment, not one implicit table inferred from OCR text.
pub fn read(catalog: &Snapshot, item: &Stored, revision: u64, size: [u32; 2]) -> Option<Block> {
    let a = &item.attachment;
    if !declared(catalog, item) {
        return None;
    }
    if a.type_id() != TABLE && a.payload()?.get("formulas").is_some() {
        let items = formulas(a.payload()?, revision, size)?;
        let text = items
            .iter()
            .map(|f| {
                let marker = if f.display { "$$" } else { "$" };
                format!("{marker}{}{marker}", f.latex)
            })
            .collect::<Vec<_>>()
            .join("\n");
        return (!text.is_empty()).then_some(Block::Formula(text));
    }
    parse(a.type_id(), a.payload()?, revision, size)
}
fn nat(v: &Value) -> Option<usize> {
    usize::try_from(v.as_u64()?).ok()
}
fn current(p: &Value, revision: u64, size: [u32; 2]) -> Option<()> {
    if p.get("sourceRevision")?.as_u64()? != revision
        || size.contains(&0)
        || p.get("sourceWidth")?.as_u64()? != u64::from(size[0])
        || p.get("sourceHeight")?.as_u64()? != u64::from(size[1])
    {
        return None;
    }
    Some(())
}
fn parse(id: &str, p: &Value, revision: u64, size: [u32; 2]) -> Option<Block> {
    current(p, revision, size)?;
    strict_block(id, p, size).or_else(|| {
        // Only after declaration, visibility and source checks: salvage text,
        // never infer coordinates or a spreadsheet from attachment order.
        if id != TABLE {
            return None;
        }
        let cells = p.get("cells")?.as_array()?;
        if cells.len() > MAX_CELLS {
            return None;
        }
        let mut out = String::new();
        for (i, cell) in cells.iter().enumerate() {
            let s = cell_text(cell)?;
            if !otter_core::structured_ocr_export::field(s)
                || out.len() + usize::from(i != 0) + s.len()
                    > otter_core::structured_ocr_export::MAX_TEXT
            {
                return None;
            }
            if i != 0 {
                out.push('\n');
            }
            out.push_str(s);
        }
        (!out.trim().is_empty()).then_some(Block::Plain(out))
    })
}
fn cell_text(cell: &Value) -> Option<&str> {
    match cell.get("text")? {
        Value::Null => Some(""),
        v => v.as_str(),
    }
}
fn bounds(p: &Value, size: [u32; 2]) -> Option<[f32; 4]> {
    let b = p.get("bounds")?;
    let mut rect = [0.; 4];
    for (axis, (offset, len, max)) in [("left", "width", size[0]), ("top", "height", size[1])]
        .into_iter()
        .enumerate()
    {
        let (n, length) = (b.get(offset)?.as_f64()?, b.get(len)?.as_f64()?);
        if !n.is_finite()
            || !length.is_finite()
            || n < 0.
            || length <= 0.
            || n + length <= n
            || n + length > f64::from(max)
            || (n as f32) + (length as f32) <= n as f32
        {
            return None;
        }
        rect[axis] = n as f32;
        rect[axis + 2] = length as f32;
    }
    Some(rect)
}
fn strict_block(id: &str, p: &Value, size: [u32; 2]) -> Option<Block> {
    bounds(p, size)?;
    match id {
        FORMULA | STRUCTURED_FORMULA => Some(Block::Formula(latex(
            p.get("latex")?.as_str()?,
            p.get("display")?.as_bool()?,
        )?)),
        TABLE => {
            let mut grid = Grid::new(nat(p.get("rows")?)?, nat(p.get("columns")?)?)?;
            let cells = p.get("cells")?.as_array()?;
            if cells.is_empty() || cells.len() > MAX_CELLS {
                return None;
            }
            for cell in cells {
                let span = |k| cell.get(k).map_or(Some(1), nat);
                grid.place(
                    nat(cell.get("row")?)?,
                    nat(cell.get("column")?)?,
                    span("rowSpan")?,
                    span("columnSpan")?,
                    cell_text(cell)?,
                )?;
            }
            Some(Block::Table(grid))
        }
        _ => None,
    }
}
#[cfg(test)]
#[path = "extension_visual_structured_tests.rs"]
mod tests;
