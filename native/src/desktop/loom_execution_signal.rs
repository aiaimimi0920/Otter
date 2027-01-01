//! Background-task completion fence re-exported from otter-relay-loom.
pub(crate) use otter_relay_loom::loom_execution_signal::{reap_deadline, CompletionSignal, Notify};
