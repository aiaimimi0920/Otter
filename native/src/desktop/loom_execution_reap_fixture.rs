//! Test-only notification-tail gates and real thread-exit waits; each blocking wait is at most five seconds.
use super::{Tasks, Work};
pub(crate) use otter_relay_loom::loom_execution_signal::reap_fixture::{wait_finished, Gate, WAIT};

impl Tasks {
    pub(crate) fn test_wait_finished(&self, index: usize) {
        match &self.entries[index].job {
            Work::Remote(job) => job.test_wait_finished(),
            Work::Shader(job) => job.test_wait_finished(),
        }
    }
    pub(crate) fn test_reap_deadline(&self) -> Option<std::time::Instant> {
        self.deadline()
    }
}
