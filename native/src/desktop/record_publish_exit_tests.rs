//! Kill only our child at a pipe barrier on either side of publication. A fresh
//! observer gets no recovery manifest or path to delete: last-close owns cleanup.
use super::*;
use crate::desktop::record_entry::codec::Format;
use std::{
    fs,
    io::{BufRead, BufReader, Read},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::mpsc,
    time::Duration,
};
const CASE: &str = "desktop::export_image_autosave::archive_file::recording_exit::killed_at_link_boundary_preserves_live_stage_and_old_output_on_restart";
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
    stage.file.write_all(NEW).unwrap();
    stage.file.sync_all().unwrap();
    stage.recording = Some(Format::Gif);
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
        "after" => stage.link_recording().unwrap(),
        _ => panic!("unknown test role"),
    }
    println!("OTTER_LINK_READY");
    io::stdout().flush().unwrap();
    let _ = io::stdin().read(&mut [0u8; 1]);
    panic!("parent did not terminate child at barrier");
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
        active.file.write_all(b"still live").unwrap();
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
