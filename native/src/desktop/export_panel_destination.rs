//! Resolve output names and confirm the exact flattened preview selected in the panel.
use super::*;
pub(super) fn unique_filename(dir: &Path, stem: &str, ext: &str) -> String {
    let base = format!("{stem}.{ext}");
    if dir.join(&base).symlink_metadata().is_err() {
        return base;
    }
    for n in 2..=999 {
        let candidate = format!("{stem}_{n}.{ext}");
        if dir.join(&candidate).symlink_metadata().is_err() {
            return candidate;
        }
    }
    base
}

pub(super) fn swap_extension(
    current_name: &str,
    new_ext: &str,
    dir: &Path,
    fallback_stem: &str,
) -> String {
    let trimmed = current_name.trim();
    if trimmed.is_empty() {
        return unique_filename(dir, fallback_stem, new_ext);
    }
    let stem = ["png", "jpg", "jpeg", "webp"]
        .into_iter()
        .find_map(|ext| {
            let suffix = format!(".{ext}");
            trimmed
                .get(..trimmed.len().checked_sub(suffix.len())?)
                .filter(|_| trimmed[trimmed.len() - suffix.len()..].eq_ignore_ascii_case(&suffix))
        })
        .unwrap_or(trimmed);
    let candidate = format!("{stem}.{new_ext}");
    if dir.join(&candidate).symlink_metadata().is_err() {
        candidate
    } else {
        unique_filename(dir, stem, new_ext)
    }
}

fn validate_target(
    dir_text: &str,
    file_text: &str,
    format: Format,
    split: bool,
) -> std::result::Result<PathBuf, &'static str> {
    let dir_str = dir_text.trim();
    let file_str = file_text.trim();
    if dir_str.is_empty()
        || file_str.is_empty()
        || dir_str.len() > PATH_LIMIT
        || file_str.len() > 240
    {
        return Err(crate::ui_text::text("export-path-invalid"));
    }
    if file_str.contains(['/', '\\', ':', '\0']) || file_str == "." || file_str == ".." {
        return Err(crate::ui_text::text("export-path-invalid"));
    }
    let dir = PathBuf::from(dir_str);
    if !dir.is_absolute() {
        return Err(crate::ui_text::text("export-path-invalid"));
    }
    if !dir.exists() && std::fs::create_dir_all(&dir).is_err() {
        return Err(crate::ui_text::text("export-path-invalid"));
    }
    if !dir.is_dir() {
        return Err(crate::ui_text::text("export-path-invalid"));
    }
    let has_dot = Path::new(file_str).extension().is_some();
    let final_name = if has_dot {
        file_str.to_owned()
    } else {
        format!("{file_str}.{}", format.ext())
    };
    let full = dir.join(final_name);
    if !format.accepts(&full) {
        return Err(crate::ui_text::text("export-extension-mismatch"));
    }
    if !split && full.symlink_metadata().is_ok() {
        return Err(crate::ui_text::text("app-workspace-destination-exists"));
    }
    Ok(full)
}

pub(super) unsafe fn confirm(hwnd: HWND, panel: &mut Panel) -> Result<bool> {
    if panel.preview.result.is_none() {
        panel.preview.settle();
    }
    let Some(Ok(bytes)) = panel.preview.result.as_ref() else {
        update(hwnd, panel)?;
        return Ok(true);
    };
    let bytes = bytes.clone();
    let dir_text = read_field(hwnd, layout::DIR_EDIT_ID);
    let file_text = read_field(hwnd, layout::FILE_EDIT_ID);
    let split = match split::selection(hwnd, panel.preview.desired) {
        Ok(s) => s,
        Err(msg) => {
            panel.custom_status = Some(msg.to_owned());
            update(hwnd, panel)?;
            return Ok(true);
        }
    };
    match validate_target(
        &dir_text,
        &file_text,
        panel.preview.desired,
        split.is_some(),
    ) {
        Ok(path) => {
            if let Some(parent) = path.parent() {
                LAST_DIR.with_borrow_mut(|slot| *slot = Some(parent.to_path_buf()));
            }
            panel.value = Some(Choice {
                mark: panel.mark.clone(),
                split,
                controls: panel.beautify,
                format: panel.preview.desired,
                bytes,
                path,
            });
            let _ = EndDialog(hwnd, 1);
        }
        Err(msg) => {
            panel.custom_status = Some(msg.to_owned());
            update(hwnd, panel)?;
        }
    }
    Ok(true)
}
