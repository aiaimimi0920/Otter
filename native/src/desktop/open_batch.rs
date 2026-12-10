//! One worker sequentially prepares bounded batches; publish only after complete success, with no partially visible window batch.
use super::*;

pub(super) fn load_inputs(
    input: Input,
    pinned: bool,
    cancel: &AtomicBool,
) -> std::result::Result<Option<Vec<PreparedDocument>>, String> {
    let input = match input {
        Input::PreferAnimation(paths, fallback) => {
            if pinned {
                for path in paths {
                    if cancel.load(Ordering::Acquire) {
                        return Ok(None);
                    }
                    let Some(file) = local_clipboard_file(&path) else {
                        continue;
                    };
                    if let Ok(Some(animation)) =
                        super::decode::animation_from_file(file, &|| cancel.load(Ordering::Acquire))
                    {
                        return super::decode::decoded(animation, || {
                            cancel.load(Ordering::Acquire)
                        })
                        .map(|pin| Some(vec![pin]))
                        .map_err(|error| error.to_string());
                    }
                }
            }
            *fallback
        }
        input => input,
    };
    let inputs = match input {
        Input::History(batch) => return batch.prepare(cancel),
        Input::Files(paths) => {
            if paths.is_empty() || paths.len() > MAX_BATCH {
                return Err("Image import batch exceeds limit".into());
            }
            paths.into_iter().map(Input::File).collect::<Vec<_>>()
        }
        input => vec![input],
    };
    let mut prepared = Vec::new();
    prepared
        .try_reserve_exact(inputs.len())
        .map_err(|_| "Cannot allocate import batch")?;
    for input in inputs {
        let Some(document) = load_input(input, pinned, cancel)? else {
            return Ok(None);
        };
        prepared.push(document);
    }
    if cancel.load(Ordering::Acquire) {
        Ok(None)
    } else {
        Ok(Some(prepared))
    }
}

fn local_clipboard_file(path: &std::path::Path) -> Option<std::fs::File> {
    use otter_media::install_file_leases::{binary, shared_directories};
    use std::path::Component;
    let Component::Normal(name) = path.components().next_back()? else {
        return None;
    };
    if name
        .to_str()?
        .chars()
        .any(|c| c.is_control() || "<>:\"|?*".contains(c))
    {
        return None;
    }
    // Implicit clipboard probing must not follow remote paths, reparse points or device names.
    let parent = path.parent()?;
    let _ancestors = shared_directories(parent).ok()?;
    binary(path).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn image_path() -> PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .join("native/assets/branding/32x32.png")
    }
    #[test]
    fn batch_decodes_all_in_order_and_requires_bounded_nonempty_input() {
        let other = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../third_party/resvg-0.48.1/examples/ferris.png");
        let paths = vec![image_path(), other];
        let documents = load_inputs(Input::Files(paths), true, &AtomicBool::new(false))
            .unwrap()
            .unwrap();
        assert_eq!(
            documents
                .iter()
                .map(|document| (document.image.width, document.image.height))
                .collect::<Vec<_>>(),
            [(32, 32), (1200, 800)]
        );
        for paths in [Vec::new(), vec![image_path(); MAX_BATCH + 1]] {
            assert_eq!(
                load_inputs(Input::Files(paths), true, &AtomicBool::new(false))
                    .err()
                    .as_deref(),
                Some("Image import batch exceeds limit")
            );
        }
    }
    #[test]
    fn precancelled_or_bad_second_file_returns_no_partial_batch() {
        let paths = vec![image_path(), image_path()];
        assert!(
            load_inputs(Input::Files(paths), true, &AtomicBool::new(true))
                .unwrap()
                .is_none()
        );
        let invalid = image_path().with_file_name("otter-missing-batch-fixture.png");
        assert!(load_inputs(
            Input::Files(vec![image_path(), invalid]),
            true,
            &AtomicBool::new(false)
        )
        .is_err());
    }
}
