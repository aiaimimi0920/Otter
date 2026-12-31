//! Keep the existing public host API; installation remains a host-internal operation.
pub(crate) use otter_updater::app_updater::{
    check_latest, download_and_stage_update, DownloadBytes, DownloadProgress, Staged,
};
pub use otter_updater::app_updater::{
    is_allowed_release_url, is_newer, parse_expected_sha256, parse_latest_release, parse_semver,
    verify_sha256, CheckOutcome, ReleaseInfo,
};
