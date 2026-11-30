//! Local-only structured OCR v1. Reserved attachments never supply a scene or command.
use super::{Snapshot, Stored, OCR};
use otter_core::structured_ocr_export::{latex, Format, Grid, MAX_CELLS};
use serde_json::Value;

pub const TABLE: &str = "neuro.official/ocr.tables.v1";
pub const FORMULA: &str = "neuro.official/ocr.formulas.v1";
pub fn reserved(id: &str) -> bool {
    matches!(id, TABLE | FORMULA)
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
    if !item.is_visible()
        || a.plugin() != OCR
        || a.schema() != "1"
        || !reserved(a.type_id())
        || !catalog
            .visual_declarations("dataTypes")
            .any(|d| d.plugin == OCR && d.id == a.type_id())
    {
        return None;
    }
    parse(a.type_id(), a.payload()?, revision, size)
}
fn nat(v: &Value) -> Option<usize> {
    usize::try_from(v.as_u64()?).ok()
}
fn parse(id: &str, p: &Value, revision: u64, size: [u32; 2]) -> Option<Block> {
    if p.get("sourceRevision")?.as_u64()? != revision
        || size.contains(&0)
        || p.get("sourceWidth")?.as_u64()? != u64::from(size[0])
        || p.get("sourceHeight")?.as_u64()? != u64::from(size[1])
    {
        return None;
    }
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
fn strict_block(id: &str, p: &Value, size: [u32; 2]) -> Option<Block> {
    let b = p.get("bounds")?;
    for (offset, len, max) in [("left", "width", size[0]), ("top", "height", size[1])] {
        let (n, length) = (b.get(offset)?.as_f64()?, b.get(len)?.as_f64()?);
        if !n.is_finite()
            || !length.is_finite()
            || n < 0.
            || length <= 0.
            || n + length <= n
            || n + length > f64::from(max)
        {
            return None;
        }
    }
    match id {
        FORMULA => Some(Block::Formula(latex(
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
