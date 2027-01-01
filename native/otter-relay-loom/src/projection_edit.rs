//! Host collaborative-edit facade combining local persistence from otter-session-store with network transport.
pub use otter_session_store::projection_edit::*;

#[cfg(windows)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    Transport(crate::live_relay_http::Error),
    Protocol(Error),
    Journal(journal::Error),
    Rejected { status: u16, code: Code },
}

#[cfg(all(test, windows))]
#[path = "projection_edit_joint_tests.rs"]
mod joint;
