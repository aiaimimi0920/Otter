//! Core recording controls, HUD window, export studio dialog, codecs, and worker pipeline.
use crate::win_prelude::gdi::*;
use crate::win_prelude::windowsandmessaging::*;
use crate::{capture_job::CaptureJob, file_dialog, foundation::*, ui_text};
use otter_runtime::{
    capture_target::Target,
    capture_wgc::recording as window_capture,
    live_window_target::Target as WindowTarget,
    record_session::{
        audio::{AudioSources, LiveMix, Source},
        Recording, Session,
    },
};
use std::{
    io,
    sync::{
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
use windows::core::{w, Error, Result, HSTRING};

#[path = "record_appearance.rs"]
pub mod appearance;
#[path = "record_burnin_hook.rs"]
mod burnin_hook;
#[path = "record_export_codec.rs"]
pub mod codec;
#[path = "record_hint_consent.rs"]
mod consent;
#[path = "record_direct_toast.rs"]
pub mod direct_toast;
#[path = "record_export_dialog.rs"]
pub mod export_dialog;
#[cfg(test)]
#[path = "record_export_ux_tests.rs"]
mod export_ux_tests;
#[cfg(test)]
#[path = "record_follow_webcam_tests.rs"]
mod follow_webcam_tests;
#[path = "presentation_input_hud.rs"]
pub mod hints;
#[path = "record_hud_window.rs"]
pub mod hud;
#[path = "record_preview.rs"]
pub mod preview;
#[cfg(test)]
#[path = "record_publish_exit_tests.rs"]
mod publish_exit_tests;
#[path = "record_worker.rs"]
mod recording_worker;
#[path = "record_export_render.rs"]
mod render;
#[path = "record_source_lifetime.rs"]
pub mod source_lifetime;
#[cfg(test)]
#[path = "record_ux_tests.rs"]
mod ux_tests;
#[path = "record_webcam_playback.rs"]
mod webcam_playback;

use recording_worker::worker;

pub const COMMAND: usize = 0x230b;
const HUD_REFRESH_MS: u32 = 100;

#[derive(Default)]
pub struct Controls {
    pub direct_mp4: AtomicBool,
    pub auto_zoom_enabled: AtomicBool,
    pub smooth_cursor: AtomicBool,
    pub(in crate::record_entry) burn: consent::Consent,
    pub(in crate::record_entry) proof: hints::Proof,
    pub(in crate::record_entry) edges: Mutex<Vec<(u64, Edge)>>,
    pub(in crate::record_entry) audio: Mutex<Source>,
    pub(in crate::record_entry) audio_sources: Mutex<AudioSources>,
    pub(in crate::record_entry) live_mix: LiveMix,
    pub(in crate::record_entry) burnin: Arc<burnin_hook::BurninBus>,
    pub(in crate::record_entry) dpi_scale_x100: AtomicU32,
    pub pause: source_lifetime::Phase,
    pub finish: AtomicBool,
    pub(in crate::record_entry) elapsed: AtomicU64,
    pub(in crate::record_entry) staged: AtomicU64,
    pub(in crate::record_entry) follow_enabled: AtomicBool,
    pub(in crate::record_entry) follow_locked: AtomicBool,
    pub(in crate::record_entry) live_origin: AtomicU64,
    pub(in crate::record_entry) webcam_frame:
        Arc<otter_media::record_webcam_convert::LatestWebcamFrame>,
    pub(in crate::record_entry) pip_style: Mutex<otter_core::record_webcam_pip::PipStyle>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Edge {
    Pause,
    Resume,
    Stop,
}

impl Controls {
    pub(crate) fn effective_audio_sources(&self) -> AudioSources {
        if let Ok(src) = self.audio_sources.lock() {
            if src.any() {
                return *src;
            }
        }
        self.audio
            .lock()
            .map(|s| AudioSources::from_source(*s))
            .unwrap_or_default()
    }

    pub(crate) fn dpi_scale(&self) -> f32 {
        let v = self.dpi_scale_x100.load(Ordering::Acquire);
        if v == 0 {
            1.0
        } else {
            (v as f32 / 100.0).clamp(0.5, 4.0)
        }
    }

    pub(crate) fn edge(&self, edge: Edge) -> Result<()> {
        if self.effective_audio_sources().any() {
            let mut q = self
                .edges
                .lock()
                .map_err(|_| fail("record control unavailable"))?;
            if q.len() >= 32 {
                return Err(fail("record control queue full"));
            }
            q.push((
                otter_runtime::record_session::audio::now().map_err(fail)?,
                edge,
            ));
        }
        Ok(())
    }
}

pub fn fail(e: impl ToString) -> Error {
    Error::new(E_FAIL, e.to_string())
}
