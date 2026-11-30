//! Untrusted recognition text is data, never spreadsheet expressions or markup.
pub const MAX_CELLS: usize = 10_000;
pub const MAX_FIELD: usize = 4096;
pub const MAX_TEXT: usize = 256 * 1024;
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Format {
    Csv,
    Tsv,
    Markdown,
    Text,
}
pub struct Grid {
    rows: usize,
    cols: usize,
    slots: Vec<Option<String>>,
    bytes: usize,
}
pub fn field(s: &str) -> bool {
    s.len() <= MAX_FIELD
        && !s.chars().any(|c| {
            (c.is_control() && !matches!(c, '\r' | '\n' | '\t'))
                || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
        })
}
impl Grid {
    pub fn new(rows: usize, cols: usize) -> Option<Self> {
        let n = rows.checked_mul(cols)?;
        (1..=MAX_CELLS).contains(&n).then(|| Self {
            rows,
            cols,
            slots: vec![None; n],
            bytes: 0,
        })
    }
    pub fn size(&self) -> (usize, usize) {
        (self.rows, self.cols)
    }
    /// A merged span owns every covered coordinate; only its anchor carries text.
    pub fn place(
        &mut self,
        row: usize,
        col: usize,
        rs: usize,
        cs: usize,
        text: &str,
    ) -> Option<()> {
        let (end, right) = (row.checked_add(rs)?, col.checked_add(cs)?);
        if rs == 0
            || cs == 0
            || end > self.rows
            || right > self.cols
            || !field(text)
            || self.bytes + text.len() > MAX_TEXT
        {
            return None;
        }
        for r in row..end {
            if self.slots[r * self.cols + col..r * self.cols + right]
                .iter()
                .any(Option::is_some)
            {
                return None;
            }
        }
        for r in row..end {
            for c in col..right {
                self.slots[r * self.cols + c] = Some(String::new());
            }
        }
        self.slots[row * self.cols + col] = Some(text.into());
        self.bytes += text.len();
        Some(())
    }
    pub fn at(&self, row: usize, col: usize) -> Option<&str> {
        if row >= self.rows || col >= self.cols {
            return None;
        }
        Some(self.slots[row * self.cols + col].as_deref().unwrap_or(""))
    }
    /// Half-open rectangular selection in source row/column order.
    pub fn render(&self, fmt: Format, [top, left, bottom, right]: [usize; 4]) -> Option<String> {
        if top >= bottom || left >= right || bottom > self.rows || right > self.cols {
            return None;
        }
        let mut out = String::new();
        for row in top..bottom {
            if row != top {
                out.push_str(if fmt == Format::Csv { "\r\n" } else { "\n" });
            }
            if fmt == Format::Markdown {
                out.push('|');
            }
            for col in left..right {
                let s = self.at(row, col)?;
                if col > left && fmt != Format::Markdown {
                    out.push(if fmt == Format::Csv { ',' } else { '\t' });
                }
                match fmt {
                    Format::Csv => {
                        out.push('"');
                        if guarded(s) {
                            out.push('\'');
                        }
                        out.push_str(&s.replace('"', "\"\""));
                        out.push('"');
                    }
                    Format::Tsv | Format::Text => {
                        if guarded(s) {
                            out.push('\'');
                        }
                        for c in s.chars() {
                            match c {
                                '\\' => out.push_str("\\\\"),
                                '\t' => out.push_str("\\t"),
                                '\n' => out.push_str("\\n"),
                                '\r' => out.push_str("\\r"),
                                _ => out.push(c),
                            }
                        }
                    }
                    Format::Markdown => {
                        for c in s.chars() {
                            match c {
                                '&' => out.push_str("&amp;"),
                                '<' => out.push_str("&lt;"),
                                '>' => out.push_str("&gt;"),
                                '\n' => out.push_str("<br>"),
                                '\r' => out.push_str("&#13;"),
                                '\t' => out.push_str("&#9;"),
                                c if c.is_ascii_punctuation() => {
                                    out.push('\\');
                                    out.push(c)
                                }
                                _ => out.push(c),
                            }
                        }
                        out.push('|');
                    }
                }
            }
            if fmt == Format::Markdown && row == top {
                out.push_str("\n|");
                for _ in left..right {
                    out.push_str("---|");
                }
            }
        }
        Some(out)
    }
}
fn guarded(s: &str) -> bool {
    s.starts_with(['\t', '\r', '\n'])
        || s.trim_start_matches(|c: char| {
            c.is_whitespace()
                || matches!(
                    c,
                    '\u{feff}' | '\u{200b}' | '\u{200c}' | '\u{200d}' | '\u{2060}'
                )
        })
        .starts_with(['=', '+', '-', '@', '＝', '＋', '－', '＠', '\u{2212}'])
}
pub fn latex(source: &str, display: bool) -> Option<String> {
    if !field(source) || source.trim().is_empty() {
        return None;
    }
    let d = if display { "$$" } else { "$" };
    Some(format!("{d}{source}{d}"))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_row_major_formats_keep_merge_blanks_and_inert_cells() {
        let mut g = Grid::new(2, 3).unwrap();
        g.place(1, 2, 1, 1, " =1+1").unwrap();
        g.place(0, 1, 1, 2, "中|文").unwrap();
        g.place(1, 0, 1, 1, "a,\"b\"\nc").unwrap();
        assert!(g.place(0, 2, 1, 1, "bad").is_none());
        assert!(g.place(usize::MAX, 0, 2, 1, "bad").is_none());
        let rect = [0, 0, 2, 3];
        assert_eq!(
            g.render(Format::Csv, rect).unwrap(),
            "\"\",\"中|文\",\"\"\r\n\"a,\"\"b\"\"\nc\",\"\",\"' =1+1\""
        );
        assert_eq!(
            g.render(Format::Tsv, rect).unwrap(),
            "\t中|文\t\na,\"b\"\\nc\t\t' =1+1"
        );
        assert_eq!(
            g.render(Format::Markdown, [0, 1, 2, 3]).unwrap(),
            "|中\\|文||\n|---|---|\n|| \\=1\\+1|"
        );
        assert!(g.render(Format::Text, [2, 0, 1, 1]).is_none());
        for s in [
            "=1",
            "+2",
            "-3",
            "@A",
            "\tword",
            "\rword",
            "\nword",
            "　＝1",
            "\u{feff} =1",
            "\u{200c}=1",
            "\u{2060}+2",
            " \u{2212}1",
        ] {
            assert!(guarded(s));
        }
        assert_eq!(latex("x^2", false).as_deref(), Some("$x^2$"));
        assert_eq!(latex("x^2", true).as_deref(), Some("$$x^2$$"));
    }
}
