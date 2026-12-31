//! Keep the desktop review paths while core owns text classification and source-pixel masks.
pub(super) use otter_core::sensitive_patterns::{
    classify,
    ocr::{scan, Candidate},
};
