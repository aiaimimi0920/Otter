//! One volatile clock sample per export draft, shared by its preview and encoder.
use otter_core::watermark_text::Context;
use std::sync::OnceLock;
use windows::{
    core::{Error, Result},
    Win32::{
        Foundation::{E_INVALIDARG, SYSTEMTIME},
        System::{
            SystemInformation::GetSystemTimePreciseAsFileTime,
            Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime},
        },
    },
};

#[derive(Default)]
pub(in crate::desktop) struct Clock(OnceLock<Result<[String; 3]>>);

impl Clock {
    pub(super) fn context(&self, width: u32, height: u32) -> Result<Context<'_>> {
        let [date, time, timestamp] = self.0.get_or_init(sample).as_ref().map_err(Clone::clone)?;
        Ok(Context {
            date,
            time,
            timestamp,
            width,
            height,
        })
    }

    #[cfg(test)]
    pub(in crate::desktop) fn fixed(date: &str, time: &str, timestamp: &str) -> Self {
        Self(OnceLock::from(Ok([
            date.into(),
            time.into(),
            timestamp.into(),
        ])))
    }
}

fn sample() -> Result<[String; 3]> {
    // FILETIME is in 100 ns ticks since 1601-01-01 UTC. Convert this single
    // instant to both Unix milliseconds and local calendar fields, including DST.
    let file = unsafe { GetSystemTimePreciseAsFileTime() };
    let ticks = (u64::from(file.dwHighDateTime) << 32) | u64::from(file.dwLowDateTime);
    let millis = ticks
        .checked_sub(116_444_736_000_000_000)
        .ok_or_else(|| Error::from(E_INVALIDARG))?
        / 10_000;
    let (mut utc, mut local) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    unsafe {
        FileTimeToSystemTime(&file, &mut utc)?;
        SystemTimeToTzSpecificLocalTime(None, &utc, &mut local)?;
    }
    Ok([
        format!("{:04}-{:02}-{:02}", local.wYear, local.wMonth, local.wDay),
        format!(
            "{:02}:{:02}:{:02}",
            local.wHour, local.wMinute, local.wSecond
        ),
        millis.to_string(),
    ])
}
