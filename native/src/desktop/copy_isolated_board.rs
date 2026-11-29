//! Thread-local synthetic clipboard owner and format-aware consumer.
use super::*;
pub(super) struct Board {
    pub(super) sequence: u32,
    root: PathBuf,
    pub(super) busy: bool,
    writes: usize,
    attempts: usize,
    png: Vec<u8>,
    dib: Vec<u8>,
    files: Vec<PathBuf>,
}
thread_local! {pub(super) static BOARD:RefCell<Option<Board>>=const {RefCell::new(None)};}
pub(in super::super) unsafe fn start_private(h: HWND, s: &State) -> bool {
    let args = BOARD.with_borrow(|b| {
        b.as_ref().map(|b| {
            (
                b.sequence,
                file_plan::Plan {
                    root: b.root.clone(),
                    stem: "synthetic".into(),
                    policy: s.cache_policy.get(),
                },
            )
        })
    });
    let Some((sequence, plan)) = args else {
        return false;
    };
    start_guarded_at(h, s, Some(plan), Some(sequence), None);
    true
}
pub(in super::super) unsafe fn poll_private(h: HWND, s: &State) -> bool {
    let Some(sequence) = BOARD.with_borrow(|b| b.as_ref().map(|b| b.sequence)) else {
        return false;
    };
    publication::poll(
        h,
        s,
        || sequence,
        |_, p, expected| {
            BOARD.with_borrow_mut(|slot| {
                let b = slot.as_mut().unwrap();
                b.attempts += 1;
                if b.busy {
                    return Ok(Attempt::Busy(windows::core::Error::from(E_ACCESSDENIED)));
                }
                if Some(b.sequence) != expected {
                    return Ok(Attempt::Finished(None));
                }
                (b.png, b.dib, b.files) =
                    desktop::clipboard::isolated_formats(&p.ready.payload, &p.paths)?;
                b.sequence += 1;
                b.writes += 1;
                Ok(Attempt::Finished(Some(b.sequence)))
            })
        },
    );
    true
}
pub(super) fn expect_board(writes: usize, color: [u8; 4], mask: bool) {
    BOARD.with_borrow(|b| {
        let b = b.as_ref().unwrap();
        assert_eq!(b.writes, writes);
        let image = desktop::export::decode_png(b.png.clone());
        let pixel = |x: usize, y: usize| 4 * (y * image.width as usize + x);
        for (idx, expected) in [
            (pixel(2, 2), color),
            (pixel(16, 16), if mask { [64, 64, 64, 255] } else { color }),
        ] {
            assert_eq!(image.pixels[idx..idx + 4], expected);
            assert_eq!(b.dib[124 + idx..128 + idx], expected);
        }
        assert_eq!(b.files.len(), 1);
        assert_eq!(std::fs::read(&b.files[0]).unwrap(), b.png);
        assert!(desktop::paste_input::file::encode(&b.files).is_ok());
    });
}
pub(super) unsafe fn initialize() -> PathBuf {
    let root = crate::test_temp_root().join(format!(
        "copy-board-{}",
        windows::Win32::System::Com::CoCreateGuid()
            .unwrap()
            .to_u128()
    ));
    std::fs::create_dir(&root).unwrap();
    BOARD.with_borrow_mut(|slot| {
        *slot = Some(Board {
            sequence: 100,
            root: root.clone(),
            busy: false,
            writes: 0,
            attempts: 0,
            png: vec![],
            dib: vec![],
            files: vec![],
        })
    });
    root
}
pub(super) fn mark(start: Instant, event: &str, seq: u32) {
    BOARD.with_borrow(|b| {
        assert_eq!(b.as_ref().unwrap().sequence, seq, "{event}");
        eprintln!(
            "synthetic-board {event} seq={seq} t_us={}",
            start.elapsed().as_micros()
        );
    });
}
