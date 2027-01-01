//! Kill only our child at a pipe barrier on either side of publication. A fresh
//! observer gets no recovery manifest or path to delete: last-close owns cleanup.
use crate::export_image_autosave::archive_file::{self, Staged};
use crate::record_entry::codec::{self, Format};
use std::fs::File;
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Seek},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::mpsc,
    time::Duration,
};
use windows::Win32::System::Com::CoCreateGuid;
const CASE: &str = "record_entry::publish_exit_tests::killed_at_link_boundary_preserves_live_stage_and_old_output_on_restart";
const KEY: &str = "OTTER_F11_LINK_FIXTURE";
const ROLE: &str = "OTTER_F11_LINK_ROLE";
const FOREIGN: &str = ".otter-archive-unowned.tmp";
const NEW: &[u8] = b"synthetic completed movie";

fn checked_dir(id: &str) -> PathBuf {
    let guid = id.strip_prefix("record-publish-").unwrap();
    assert_eq!(guid.len(), 36);
    assert!(guid.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-'));
    Path::new(env!("CARGO_MANIFEST_DIR")).join(id)
}
fn leases(path: &Path) -> Vec<File> {
    crate::install_file_leases::directories(path, |_, _| Ok(())).unwrap()
}
fn prepared(directory: &File) -> Staged {
    let mut stage = Staged::recording_file(directory).unwrap();
    stage.file_mut().write_all(NEW).unwrap();
    stage.file_mut().sync_all().unwrap();
    stage.set_recording_extension(Format::Gif.extension());
    stage
}
fn child(path: &Path, role: &str) {
    let dirs = leases(path);
    if let Some(edge) = role.strip_prefix("observe-") {
        let linked = edge == "after";
        assert_eq!(fs::read(path.join("Recording.gif")).unwrap(), b"old output");
        assert_eq!(fs::read(path.join(FOREIGN)).unwrap(), b"not a lease");
        let output = path.join("Recording_2.gif");
        if linked {
            assert_eq!(fs::read(output).unwrap(), NEW);
        } else {
            assert_eq!(
                fs::read(output).unwrap_err().kind(),
                io::ErrorKind::NotFound
            );
        }
        // Fixture inventory only: the one legitimate active stage is still
        // exclusive. No product recovery code enumerates this directory.
        let entries: Vec<_> = fs::read_dir(path).unwrap().map(Result::unwrap).collect();
        assert_eq!(entries.len(), 3 + usize::from(linked));
        let active = entries
            .iter()
            .find(|e| e.file_name() != FOREIGN && e.path().extension().is_some_and(|x| x == "tmp"))
            .unwrap();
        assert_eq!(
            File::open(active.path()).unwrap_err().raw_os_error(),
            Some(32)
        );
        return;
    }
    let stage = prepared(dirs.last().unwrap());
    match role {
        "before" => (),
        "after" => stage
            .link_recording_with(&AtomicBool::new(false), |name| {
                stage.publish_name(name, true)
            })
            .unwrap(),
        _ => panic!("unknown test role"),
    }
    println!("OTTER_LINK_READY");
    io::stdout().flush().unwrap();
    let _ = io::stdin().read(&mut [0u8; 1]);
    panic!("parent did not terminate child at barrier");
}

use crate::record_entry::codec::Choice;
use otter_runtime::record_session::Recording;
fn movie(dir: &Path, stop: &AtomicBool) -> Recording {
    use otter_runtime::record_session::Session;
    Session::start(dir, [64, 64], 30, 400, 65536, 0, stop)
        .unwrap()
        .tick(0, || Ok([10, 11, 12, 255].repeat(4096).into()))
        .unwrap()
        .tick(100, || Ok([20, 21, 22, 255].repeat(4096).into()))
        .unwrap()
        .finish(200)
        .unwrap()
}
fn assert_only_fixture(dir: &Path, old: &Path) {
    assert_eq!(fs::read(old).unwrap(), b"old recording");
    assert_eq!(fs::read(dir.join(FOREIGN)).unwrap(), b"foreign marker");
    assert_eq!(
        fs::read_dir(dir).unwrap().count(),
        2,
        "leaked output or stage"
    );
}
fn formats(formats: &[Format], mut run: impl FnMut(&Path, &File, Format, &Path, &AtomicBool)) {
    let id = format!("record-publish-{:?}", unsafe { CoCreateGuid().unwrap() });
    let dir = checked_dir(&id);
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let _root = crate::install_file_leases::shared_directories(root).unwrap();
    fs::create_dir(&dir).unwrap();
    assert_eq!(
        dir.canonicalize().unwrap().parent(),
        Some(root.canonicalize().unwrap().as_path())
    );
    let pins = leases(&dir);
    let directory = pins.last().unwrap();
    let foreign = dir.join(FOREIGN);
    fs::write(&foreign, b"foreign marker").unwrap();
    let stop = AtomicBool::new(false);
    for &format in formats {
        let suffix = format.extension();
        let first = format!("Recording.{suffix}");
        let old = dir.join(&first);
        fs::write(&old, b"old recording").unwrap();
        run(&dir, directory, format, &old, &stop);
        assert_only_fixture(&dir, &old);
        fs::remove_file(old).unwrap();
    }
    fs::remove_file(foreign).unwrap();
    drop(pins);
    fs::remove_dir(dir).unwrap();
}

fn each_format(run: impl FnMut(&Path, &File, Format, &Path, &AtomicBool)) {
    formats(&[Format::Gif, Format::Webp, Format::Mp4], run);
}

#[test]
fn direct_mp4_retains_the_same_sealed_bytes_after_flush_and_link_failures() {
    formats(&[Format::Mp4], |dir, directory, _, old, stop| {
        use otter_runtime::record_session::Session;
        let mut source = Session::direct_mp4(dir, [64, 64], 4 << 20, 0, stop)
            .unwrap()
            .tick(0, || Ok([10, 11, 12, 255].repeat(4096).into()))
            .unwrap()
            .tick(100, || Ok([20, 21, 22, 255].repeat(4096).into()))
            .unwrap()
            .finish(200)
            .unwrap();
        let mut expected = Vec::new();
        source.read_to_end(&mut expected).unwrap();
        assert_eq!(&expected[4..8], b"ftyp");
        // A flush error comes after the source has already been read to EOF.
        let failed = Staged::prepare_movie(
            directory,
            Format::Mp4.extension(),
            stop,
            |_| Err(io::Error::from_raw_os_error(29)),
            |out| codec::copy_direct_mp4(&mut source, out, stop),
        );
        assert_eq!(failed.err().unwrap().raw_os_error(), Some(29));
        assert_eq!(source.stream_position().unwrap(), expected.len() as u64);
        let stage = archive_file::prepare_direct_mp4(directory, &mut source, stop).unwrap();
        assert_eq!(
            stage.file().metadata().unwrap().len(),
            expected.len() as u64
        );
        let err = stage
            .commit_recording_with(stop, |s, name| {
                if name == Path::new("Recording.mp4") {
                    s.publish_name(name, true)
                } else {
                    Err(io::Error::from_raw_os_error(112))
                }
            })
            .unwrap_err();
        assert_eq!(err.raw_os_error(), Some(112));
        assert!(!dir.join("Recording_2.mp4").exists());

        let saved = archive_file::prepare_direct_mp4(directory, &mut source, stop)
            .unwrap()
            .commit_recording_named("Recording", stop)
            .unwrap();
        assert_eq!(saved, Path::new("Recording_2.mp4"));
        assert_eq!(fs::read(dir.join(&saved)).unwrap(), expected);
        assert_eq!(fs::read(old).unwrap(), b"old recording");
        fs::remove_file(dir.join(saved)).unwrap();
        drop(source);
    });
}

#[test]
fn failed_final_link_after_collision_retires_encoded_stage_and_preserves_old_files() {
    each_format(|dir, directory, format, old, stop| {
        let suffix = format.extension();
        let stage = archive_file::prepare_recording(
            directory,
            movie(dir, stop),
            Choice::full(format),
            stop,
        )
        .unwrap();
        assert!(stage.file().metadata().unwrap().len() > 0);
        let mut calls = 0;
        let err = stage
            .commit_recording_with(stop, |s, name| {
                calls += 1;
                if calls == 1 {
                    assert_eq!(Some(name.as_os_str()), old.file_name());
                    // The first no-overwrite collision is a real native link attempt.
                    return s.publish_name(name, true);
                }
                assert_eq!(name, Path::new(&format!("Recording_2.{suffix}")));
                Err(io::Error::from_raw_os_error(112)) // injected ERROR_DISK_FULL, not a disk fill
            })
            .unwrap_err();
        assert_eq!((calls, err.raw_os_error()), (2, Some(112)), "{format:?}");
    });
}
#[test]
fn post_encode_sync_error_prevents_commit_and_only_retires_own_stage() {
    each_format(|dir, directory, format, old, stop| {
        let mut synced = false;
        let mut committed = false;
        let choice = Choice::full(format);
        let result = archive_file::prepare_recording_with_sync(
            directory,
            movie(dir, stop),
            choice,
            stop,
            |file| {
                assert!(file.metadata()?.len() > 0, "{format:?}: no encoded bytes");
                synced = true;
                Err(io::Error::from_raw_os_error(29)) // ERROR_WRITE_FAULT at flush only
            },
        )
        .and_then(|stage| {
            committed = true;
            stage.commit_recording()
        });
        assert!(synced && !committed, "{format:?}");
        assert_eq!(result.unwrap_err().raw_os_error(), Some(29));
        assert_only_fixture(dir, old);

        // Same target and encoder; production File::sync_all and real no-replace link.
        let stage =
            archive_file::prepare_recording(directory, movie(dir, stop), choice, stop).unwrap();
        let len = stage.file().metadata().unwrap().len();
        stage.commit_recording().unwrap();
        let output = dir.join(format!("Recording_2.{}", format.extension()));
        assert!(len > 0 && fs::metadata(&output).unwrap().len() == len);
        fs::remove_file(output).unwrap();
    });
}
#[test]
fn post_encode_cancel_during_sync_prevents_commit_and_only_retires_own_stage() {
    each_format(|dir, directory, format, old, stop| {
        let cancel = AtomicBool::new(false);
        let mut committed = false;
        let err = archive_file::prepare_recording_with_sync(
            directory,
            movie(dir, stop),
            Choice::full(format),
            &cancel,
            |file| {
                assert!(file.metadata()?.len() > 0, "{format:?}: no encoded bytes");
                cancel.store(true, std::sync::atomic::Ordering::Release);
                Ok(())
            },
        )
        .and_then(|stage| {
            committed = true;
            stage.commit_recording()
        })
        .unwrap_err();
        assert!(
            !committed && err.kind() == io::ErrorKind::Interrupted,
            "{format:?}"
        );
        assert_only_fixture(dir, old);
    });
}

#[test]
fn cancelled_recording_commit_retires_stage_before_first_link_and_between_collisions() {
    each_format(|dir, directory, format, old, _| {
        for before_first_link in [true, false] {
            let mut stage = prepared(directory);
            stage.set_recording_extension(format.extension());
            let cancel = AtomicBool::new(before_first_link);
            let mut calls = 0;
            let error = stage
                .commit_recording_with(&cancel, |stage, name| {
                    calls += 1;
                    assert_eq!(Some(name.as_os_str()), old.file_name());
                    let result = stage.publish_name(name, true);
                    assert_eq!(
                        result.as_ref().unwrap_err().kind(),
                        io::ErrorKind::AlreadyExists
                    );
                    cancel.store(true, Ordering::Release);
                    result
                })
                .unwrap_err();
            assert_eq!(calls, usize::from(!before_first_link), "{format:?}");
            assert_eq!(error.kind(), io::ErrorKind::Interrupted);
            assert_only_fixture(dir, old);
        }
    });
}

#[test]
fn successful_recording_link_wins_over_late_cancellation() {
    each_format(|dir, directory, format, old, _| {
        let mut stage = prepared(directory);
        stage.set_recording_extension(format.extension());
        let cancel = AtomicBool::new(false);
        let mut calls = 0;
        stage
            .commit_recording_with(&cancel, |stage, name| {
                calls += 1;
                let result = stage.publish_name(name, true);
                if result.is_ok() {
                    cancel.store(true, Ordering::Release);
                }
                result
            })
            .unwrap();
        assert_eq!(calls, 2, "{format:?}");
        assert!(cancel.load(Ordering::Acquire));
        let output = dir.join(format!("Recording_2.{}", format.extension()));
        assert_eq!(fs::read(&output).unwrap(), NEW);
        assert_eq!(fs::read(old).unwrap(), b"old recording");
        assert_eq!(fs::read_dir(dir).unwrap().count(), 3);
        fs::remove_file(output).unwrap();
    });
}

fn command(id: &str, role: &str) -> Command {
    let mut cmd = Command::new(std::env::current_exe().unwrap());
    cmd.args(["--exact", CASE, "--nocapture"])
        .env(KEY, id)
        .env(ROLE, role);
    cmd
}
struct Victim(Child);
impl Drop for Victim {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
#[test]
fn killed_at_link_boundary_preserves_live_stage_and_old_output_on_restart() {
    if let Ok(id) = std::env::var(KEY) {
        return child(&checked_dir(&id), &std::env::var(ROLE).unwrap());
    }
    for edge in ["before", "after"] {
        let id = format!("record-publish-{:?}", unsafe { CoCreateGuid() }.unwrap());
        let path = checked_dir(&id);
        fs::create_dir(&path).unwrap();
        let dirs = leases(&path);
        fs::write(path.join("Recording.gif"), b"old output").unwrap();
        fs::write(path.join(FOREIGN), b"not a lease").unwrap();
        let mut active = prepared(dirs.last().unwrap());
        let mut victim = Victim(
            command(&id, edge)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap(),
        );
        let pipe = victim.0.stdout.take().unwrap();
        let (ready, wait) = mpsc::channel();
        let reader = std::thread::spawn(move || {
            for line in BufReader::new(pipe).lines().map_while(Result::ok) {
                if line.ends_with("OTTER_LINK_READY") {
                    let _ = ready.send(());
                    return;
                }
            }
        });
        wait.recv_timeout(Duration::from_secs(10)).unwrap();
        victim.0.kill().unwrap();
        assert!(!victim.0.wait().unwrap().success());
        reader.join().unwrap();
        let result = command(&id, &format!("observe-{edge}")).output().unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        active.file_mut().write_all(b"still live").unwrap();
        drop(active);
        drop(dirs);
        if edge == "after" {
            fs::remove_file(path.join("Recording_2.gif")).unwrap();
        }
        fs::remove_file(path.join("Recording.gif")).unwrap();
        fs::remove_file(path.join(FOREIGN)).unwrap();
        fs::remove_dir(path).unwrap();
    }
}
