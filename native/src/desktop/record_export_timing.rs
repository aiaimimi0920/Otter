//! Display tenths without rounding the actual source or trim boundaries.
use super::*;
use otter_core::record_timecode::parse_timecode_or_ms;

#[derive(Default)]
pub(super) struct TrimFields {
    exact: [Cell<Option<u32>>; 2],
    writing: Cell<bool>,
}

impl TrimFields {
    fn field(&self, id: u16) -> &Cell<Option<u32>> {
        &self.exact[usize::from(id == 34)]
    }

    pub(super) unsafe fn value(&self, h: HWND, id: u16) -> Option<u32> {
        self.field(id).get().or_else(|| {
            let raw = read_item_string(h, i32::from(id));
            (raw.len() < 24)
                .then(|| parse_timecode_or_ms(&raw))
                .flatten()
        })
    }

    pub(super) unsafe fn set(&self, h: HWND, id: u16, ms: u32) -> Result<()> {
        // SetDlgItemTextW synchronously sends EN_CHANGE. Do not let the displayed
        // tenths trim an extra frame or temporarily clip an existing segment.
        self.writing.set(true);
        let result = SetDlgItemTextW(h, i32::from(id), &HSTRING::from(format_timecode(ms)));
        self.writing.set(false);
        result?;
        self.field(id).set(Some(ms));
        Ok(())
    }

    pub(super) fn edited(&self, id: u16) -> bool {
        if self.writing.get() {
            return false;
        }
        self.field(id).set(None);
        true
    }

    pub(super) unsafe fn normalize(&self, h: HWND, id: u16) {
        if self.field(id).get().is_none() {
            if let Some(ms) = self.value(h, id) {
                let _ = self.set(h, id, ms);
            }
        }
    }
}

/// Estimate from the source bitrate, edited duration and scaled pixel area.
pub(super) fn estimate(bytes: u64, duration: u32, output: u32, scale: ScalePreset) -> String {
    let pct = u128::from(scale.percent());
    let bytes = (u128::from(bytes) * u128::from(output) * pct * pct)
        .div_ceil(u128::from(duration.max(1)) * 10_000);
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024. * 1024.))
    } else {
        format!("{} KB", bytes.div_ceil(1024))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn studio_estimate_uses_edited_duration_scale_and_readable_units() {
        assert_eq!(
            estimate(18_432_901, 142_350, 142_350, ScalePreset::Original),
            "17.6 MB"
        );
        assert_eq!(
            estimate(1_048_576, 1_000, 500, ScalePreset::Scale50),
            "128 KB"
        );
        assert_eq!(estimate(1, 300, 150, ScalePreset::Original), "1 KB");
    }
}
