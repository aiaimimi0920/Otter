//! Parent-side isolated Shader API: separate trusted bundles from Art data and never load ANGLE in the parent.
use crate::shader_angle::{self as angle, Backend, Frame, Identity, Request};
use std::{
    io,
    path::{Component, Path, PathBuf, Prefix},
    sync::Arc,
};
#[cfg(any(test, feature = "test-support"))]
use std::{
    sync::LazyLock,
    time::{Duration, Instant},
};
#[cfg(any(test, feature = "test-support"))]
#[path = "shader_process_client.rs"]
mod client;
#[path = "shader_process_request.rs"]
mod owned;
pub use owned::{OwnedInvocation, OwnedTexture};
#[cfg(any(test, feature = "test-support"))]
pub const CHILD_LIMIT: usize = 256 * 1024 * 1024;
#[cfg(any(test, feature = "test-support"))]
pub const TIMEOUT: Duration = Duration::from_secs(15);
// Run only one Shader child at a time; do not expand the image pool's existing two-child / 256 MiB limits.
#[cfg(any(test, feature = "test-support"))]
pub static CAPACITY: LazyLock<Arc<crate::byte_budget::Budget>> =
    LazyLock::new(|| crate::byte_budget::Budget::new(CHILD_LIMIT));
pub struct TrustedBundle {
    pub directory: PathBuf,
    #[cfg(any(test, feature = "test-support"))]
    pub identity: Identity,
    // The explicit candidate owner's path/ACL/file leases must cover every background invocation.
    _files: Vec<std::fs::File>,
}
impl TrustedBundle {
    /// The caller must provide identity from a trusted release manifest and a local directory with trusted ACLs, never from Art.
    /// This constructor checks only location/manifest shape; the restricted child verifies actual file digests and write locks before loading.
    pub fn new(directory: &Path, identity: Identity) -> io::Result<Self> {
        let directory = directory.canonicalize()?;
        if !matches!(directory.components().next(), Some(Component::Prefix(prefix))
            if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
            || !directory.is_dir()
            || [identity.egl, identity.gles]
                .iter()
                .any(|item| item.bytes == 0 || item.bytes > 32 * 1024 * 1024)
        {
            return Err(crate::shader_worker_wire::invalid());
        }
        Ok(Self {
            directory,
            #[cfg(any(test, feature = "test-support"))]
            identity,
            _files: Vec::new(),
        })
    }
    pub fn with_files(mut self, files: Vec<std::fs::File>) -> Self {
        self._files = files;
        self
    }
}
pub struct Invocation<'a> {
    pub bundle: &'a TrustedBundle,
    pub backend: Backend,
    pub width: u32,
    pub height: u32,
    pub request: Request<'a>,
}
#[derive(Debug)]
pub enum Failure {
    Transport(io::Error),
    Backend(angle::Error),
}
impl From<io::Error> for Failure {
    fn from(error: io::Error) -> Self {
        Self::Transport(error)
    }
}
#[cfg(not(any(test, feature = "test-support")))]
pub fn render(_invocation: Invocation<'_>, _stopped: &impl Fn() -> bool) -> Result<Frame, Failure> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "Legacy ANGLE rendering is retired",
    )
    .into())
}
#[cfg(any(test, feature = "test-support"))]
pub fn render(invocation: Invocation<'_>, stopped: &impl Fn() -> bool) -> Result<Frame, Failure> {
    if !crate::in_libtest_harness() {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Legacy ANGLE rendering is retired",
        )
        .into());
    }
    client::run(
        invocation,
        Instant::now() + TIMEOUT,
        stopped,
        |endpoint, deadline| {
            let suffix = if crate::in_libtest_harness() {
                " --exact surface_worker_entries::shader_worker_entry --ignored --nocapture"
            } else {
                " --native-shader-worker"
            };
            crate::bounded_worker_process::start(
                endpoint,
                deadline,
                stopped,
                crate::bounded_worker_process::Policy {
                    suffix,
                    maximum: CHILD_LIMIT,
                    pool: &CAPACITY,
                    environment: crate::bounded_worker_process::Environment::SystemRoot,
                },
            )
        },
    )
}
#[cfg(test)]
#[path = "shader_process_runtime_tests.rs"]
mod runtime_tests;
#[cfg(any(test, feature = "test-support"))]
#[path = "shader_process_tests.rs"]
mod tests;
