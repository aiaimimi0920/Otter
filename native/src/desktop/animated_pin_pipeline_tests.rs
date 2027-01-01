//! Production open-worker and recording-pin routing on a private desktop and owned fixture files.
use super::*;
use desktop::{open_job, pin_anim_player as player};
use std::{
    path::PathBuf,
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

struct FileFixture(PathBuf);
impl FileFixture {
    fn new() -> Self {
        let root = crate::temp_root::test_temp_root()
            .join(format!("otter-anim-pipeline-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        Self(root)
    }

    fn write(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }
}
impl Drop for FileFixture {
    fn drop(&mut self) {
        std::fs::remove_dir_all(crate::temp_root::fixture_directory(&self.0)).unwrap();
    }
}

fn gif() -> Vec<u8> {
    let mut bytes = b"GIF89a\x02\x00\x01\x00\x81\x00\x00".to_vec();
    bytes.extend([0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0, 255]);
    for index in [1u16, 2, 3, 1] {
        bytes.extend([0x21, 0xf9, 4, 5, 10, 0, 0, 0]);
        bytes.extend([0x2c, 0, 0, 0, 0, 2, 0, 1, 0, 0]);
        let codes = 4 | (index << 3) | (index << 6) | (5 << 9);
        bytes.extend([2, 2, codes as u8, (codes >> 8) as u8, 0]);
    }
    bytes.push(0x3b);
    bytes
}

#[test]
fn animated_pin_recording_action_opens_gif_through_sta_worker_and_keeps_static_fallback() {
    desktop::workspace_window_fixture::with_private_desktop(|| unsafe {
        let _apartment = Apartment::new().unwrap();
        let files = FileFixture::new();
        let fixture = Fixture::new(true);
        let bytes = gif();
        let path = files.write("recording.gif", &bytes);
        desktop::pin_anim_extract::open_recording(fixture.owner.0, path).unwrap();
        open_job::finish(fixture.owner.0, &fixture.state, true);
        let mut prepared = fixture.state.new_pin.take().unwrap();
        assert_eq!(prepared.len(), 1);
        let sequence = prepared.remove(0).animation.unwrap();
        assert_eq!(sequence.len(), 4);
        assert!(sequence.original().is_disk_backed());
        let mut copied = Vec::new();
        sequence
            .original()
            .write_to(&mut copied, &|| false)
            .unwrap();
        assert_eq!(copied, bytes);
        assert_eq!(
            &*sequence.frame(1).unwrap().pixels,
            &[0, 255, 0, 255].repeat(2)
        );
        let fallback = || {
            open_job::Input::Image(desktop::image::Image {
                width: 1,
                height: 1,
                pixels: vec![9, 8, 7, 255].into(),
            })
        };
        for path in [
            files.0.join("missing.gif"),
            files.write("corrupt.png", b"\x89PNG\r\n\x1a\nbroken"),
        ] {
            open_job::start_destination(
                fixture.owner.0,
                &fixture.state,
                open_job::Input::PreferAnimation(vec![path], Box::new(fallback())),
                true,
            )
            .unwrap();
            open_job::finish(fixture.owner.0, &fixture.state, true);
            let prepared = fixture.state.new_pin.take().unwrap();
            assert_eq!(prepared.len(), 1);
            assert!(prepared[0].animation.is_none());
            assert_eq!(&*prepared[0].image.pixels, &[9, 8, 7, 255]);
        }
    });
}

#[test]
fn animated_pin_file_open_streams_above_encoded_memory_limit() {
    use otter_media::anim_sequence::ENCODED_LIMIT;
    use sha2::{Digest, Sha256};
    use std::fs::File;

    let files = FileFixture::new();
    let path = files.0.join("large.png");
    let mut encoder = png::Encoder::new(File::create(&path).unwrap(), 1, 1);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_animated(2, 0).unwrap();
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&[1, 2, 3, 255]).unwrap();
    writer.write_image_data(&[4, 5, 6, 255]).unwrap();
    // A valid private ancillary chunk exercises the real file size gate
    // without conflating encoded length with the separate raster limit.
    let padding = vec![0; 1 << 20];
    for _ in 0..256 {
        writer
            .write_chunk(png::chunk::ChunkType(*b"otTr"), &padding)
            .unwrap();
    }
    writer.finish().unwrap();
    let size = path.metadata().unwrap().len();
    assert!(size > ENCODED_LIMIT as u64);

    let mut original = None;
    desktop::workspace_window_fixture::with_private_desktop(|| unsafe {
        let _apartment = Apartment::new().unwrap();
        let fixture = Fixture::new(true);
        desktop::pin_anim_extract::open_recording(fixture.owner.0, path.clone()).unwrap();
        open_job::finish(fixture.owner.0, &fixture.state, true);
        let prepared = fixture.state.new_pin.take().unwrap();
        let sequence = prepared[0].animation.as_ref().unwrap();
        assert!(sequence.original().is_disk_backed());
        assert_eq!(sequence.original().len(), size);
        assert_eq!(&*sequence.frame(1).unwrap().pixels, &[6, 5, 4, 255]);
        original = Some(sequence.original());
    });
    let stop = AtomicBool::new(false);
    let cache = crate::clipboard_cache::stage_animation(
        &files.0,
        "original",
        original.unwrap(),
        &stop,
        crate::cache_policy::Policy {
            temp_cache_max_bytes: 512 << 20,
            ..Default::default()
        },
    )
    .unwrap();
    let copy = cache.commit(&stop).unwrap();
    let hash = |path| {
        let mut digest = Sha256::new();
        std::io::copy(&mut File::open(path).unwrap(), &mut digest).unwrap();
        <[u8; 32]>::from(digest.finalize())
    };
    assert_eq!(copy.metadata().unwrap().len(), size);
    assert_eq!(hash(&copy), hash(&path));
}

#[test]
fn animated_pin_real_large_open_worker_replay_and_visibility_edges_release_timers() {
    desktop::workspace_window_fixture::with_private_desktop(|| unsafe {
        let _apartment = Apartment::new().unwrap();
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, 512, 512);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_animated(52, 0).unwrap();
        let mut writer = encoder.write_header().unwrap();
        for i in 0..52 {
            writer
                .write_image_data(&[i, 1, 2, 255].repeat(512 * 512))
                .unwrap();
        }
        writer.finish().unwrap();
        let source = Fixture::new(true);
        open_job::start_destination(
            source.owner.0,
            &source.state,
            open_job::Input::Encoded(bytes.into_boxed_slice().into_vec().into()),
            true,
        )
        .unwrap();
        open_job::finish(source.owner.0, &source.state, true);
        let document = source.state.new_pin.take().unwrap().remove(0);
        assert_eq!(
            document.animation.as_ref().unwrap().checkpoint_plan(),
            Some((16, 16, 3))
        );
        let pin = Fixture::with_state(State::from_prepared(document).unwrap());
        let h = pin.owner.0;
        let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
        player::update(h, &pin.state, Some(false), None);
        player::seek(h, &pin.state, 35, false);
        let deadline = Instant::now() + Duration::from_secs(10);
        while pin.state.anim_pin.borrow().as_ref().unwrap().control.index != 35 {
            assert!(Instant::now() < deadline, "production replay completion");
            let id = pin
                .state
                .anim_pin
                .borrow()
                .as_ref()
                .unwrap()
                .worker
                .as_ref()
                .unwrap()
                .id;
            SendMessageW(h, player::COMPLETE, Some(WPARAM(id)), None);
            std::thread::yield_now();
        }
        assert_eq!(
            &pin.state.canvas.borrow().image.as_ref().unwrap().pixels[..4],
            &[2, 1, 35, 255]
        );
        player::update(h, &pin.state, Some(true), None);
        assert!(pin.state.anim_pin.borrow().as_ref().unwrap().timer_armed());
        {
            let _canvas = pin.state.canvas.borrow_mut();
            // The edge must stop synchronously, even while the geometry owner holds Canvas.
            player::dispatch(h, &pin.state, WM_SHOWWINDOW, WPARAM(0));
            assert!(!pin.state.anim_pin.borrow().as_ref().unwrap().timer_armed());
        }
        player::reconcile(h, &pin.state);
        assert!(pin.state.anim_pin.borrow().as_ref().unwrap().timer_armed());
        {
            let _canvas = pin.state.canvas.borrow_mut();
            player::dispatch(h, &pin.state, WM_SIZE, WPARAM(SIZE_MINIMIZED as usize));
            assert!(!pin.state.anim_pin.borrow().as_ref().unwrap().timer_armed());
        }
        pin.state.canvas.borrow_mut().crop_mode = true;
        player::reconcile(h, &pin.state);
        let anim = pin.state.anim_pin.borrow();
        assert!(!anim.as_ref().unwrap().control.playing);
        assert!(!anim.as_ref().unwrap().timer_armed());
        assert_eq!(
            pin.state.canvas.borrow().editor.history_state(),
            (false, false)
        );
    });
}
