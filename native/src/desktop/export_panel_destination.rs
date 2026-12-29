//! Resolve output names and confirm the exact flattened preview selected in the panel.
use super::*;
#[path = "export_overwrite.rs"]
mod overwrite;
pub(super) use overwrite::Overwrite;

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
    let stem = match trimmed.rsplit_once('.') {
        Some((_, ext))
            if ext.eq_ignore_ascii_case(new_ext)
                || (new_ext == "jpg" && ext.eq_ignore_ascii_case("jpeg")) =>
        {
            return trimmed.to_owned()
        }
        Some((stem, ext))
            if ["png", "jpg", "jpeg", "webp"]
                .iter()
                .any(|s| ext.eq_ignore_ascii_case(s)) =>
        {
            stem
        }
        _ => trimmed,
    };
    // Only suggest a unique initial name. Changing folders or formats must not
    // silently redirect a user's chosen basename to a suffixed file.
    format!("{stem}.{new_ext}")
}

fn validate_target(
    dir_text: &str,
    file_text: &str,
    format: Format,
    split: bool,
    overwrite: bool,
) -> std::result::Result<(PathBuf, Option<Overwrite>), &'static str> {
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
    // An opt-in applies to this single output only, never to derived page names.
    if !split && overwrite {
        if file_str != file_text || dir_str != dir_text {
            return Err(crate::ui_text::text("export-path-invalid"));
        }
        let selected = Overwrite::capture(&full)?;
        return Ok((full, Some(selected)));
    }
    if (!dir.exists() && std::fs::create_dir_all(&dir).is_err()) || !dir.is_dir() {
        return Err(crate::ui_text::text("export-path-invalid"));
    }
    if !split {
        match full.symlink_metadata() {
            Ok(_) => return Err(crate::ui_text::text("export-overwrite-exists")),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err(crate::ui_text::text("export-path-invalid")),
        }
    }
    Ok((full, None))
}

pub(super) unsafe fn confirm(hwnd: HWND, panel: &mut Panel) -> Result<bool> {
    if !panel.beautify.valid_numbers(hwnd) || matches!(panel.preview.result, Some(Err(_))) {
        update(hwnd, panel)?;
        return Ok(true);
    }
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
        panel.overwrite,
    ) {
        Ok((path, replace)) => {
            if let Some(parent) = path.parent() {
                LAST_DIR.with_borrow_mut(|slot| *slot = Some(parent.to_path_buf()));
            }
            panel.value = Some(Choice {
                split,
                replace,
                format: panel.preview.desired,
                draft: panel.preview.draft(),
                path,
            });
            super::window::close(hwnd);
        }
        Err(msg) => {
            panel.custom_status = Some(msg.to_owned());
            update(hwnd, panel)?;
        }
    }
    Ok(true)
}
