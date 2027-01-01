//! While idle, block on commands, revocation, child termination, or the permit's
//! next deadline. Renewal is serialized with child operations, off the UI.
use super::*;
use crate::live_relay_http::art_prepare::renewal::LEAD;
use std::os::windows::io::AsRawHandle;
use std::time::Duration;
use windows::Win32::{
    Foundation::{HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT},
    System::Threading::WaitForMultipleObjects,
};
fn refresh(
    local: &mut Local,
    current: &Binding,
    online: bool,
    mailbox: &Mailbox,
) -> Result<(), Error> {
    let minimum = mailbox.observed_wall();
    local
        .refresh(
            current,
            online,
            &crate::blur::cancel_check(&crate::blur::NEVER_CANCEL),
        )
        .map_err(Error::Local)?;
    let observed = local
        .permit
        .lock()
        .map_err(|_| Error::Stopped)?
        .observed_wall();
    if observed < minimum {
        return Err(Error::Stopped);
    }
    mailbox.observe(observed);
    Ok(())
}
fn remaining(deadline: (u64, Instant)) -> Result<Duration, Error> {
    let time = super::super::now().map_err(Error::Local)?;
    let value = deadline
        .1
        .saturating_duration_since(Instant::now())
        .min(Duration::from_millis(deadline.0.saturating_sub(time)));
    if value.is_zero() {
        return Err(Error::Stopped);
    }
    Ok(value)
}

fn wake_after(
    local: &mut Local,
    current: &Binding,
    online: bool,
    mailbox: &Mailbox,
    lease: &Lease,
    deadline: &Deadline,
    renewal: &mut Option<Renewal>,
) -> Result<Duration, Error> {
    refresh(local, current, online, mailbox)?;
    let expiry = deadline.value(lease)?;
    let mut budget = remaining(expiry)?;
    if let Some(renewal) = renewal.as_mut().filter(|r| r.eligible(expiry.0, lease)) {
        if budget > LEAD {
            return Ok(budget - LEAD);
        }
        renewal
            .renew(&local.permit, lease, expiry)
            .map_err(Error::Mount)?;
        refresh(local, current, online, mailbox)?;
        let expiry = deadline.value(lease)?;
        budget = remaining(expiry)?;
        if renewal.eligible(expiry.0, lease) && budget > LEAD {
            return Ok(budget - LEAD);
        }
    }
    Ok(budget)
}

#[inline(never)]
pub(super) fn run(
    mount: Box<dyn FnOnce() -> Result<(Local, Frame), Error> + Send>,
    current: &Binding,
    lease: &Lease,
    deadline: &Deadline,
    online: bool,
    mut renewal: Option<Renewal>,
    mailbox: &Mailbox,
) -> Result<(), Error> {
    let revoked = lease.execution_notification().map_err(io_error)?;
    let (mut local, frame) = mount()?;
    refresh(&mut local, current, online, mailbox)?;
    mailbox
        .publish(Reply { sequence: 1, frame })
        .map_err(io_error)?;
    loop {
        let remaining = wake_after(
            &mut local,
            current,
            online,
            mailbox,
            lease,
            deadline,
            &mut renewal,
        )?;
        let child = local
            .session
            .as_ref()
            .and_then(|session| session.child())
            .ok_or(Error::Stopped)?;
        // Revocation/child termination precedes commands; when ready together, execute no queued operations.
        let handles = [
            HANDLE(revoked.handle().as_raw_handle()),
            HANDLE(child.handle().as_raw_handle()),
            HANDLE(mailbox.command_handle().as_raw_handle()),
        ];
        let timeout = remaining
            .as_nanos()
            .div_ceil(1_000_000)
            .min(u128::from(u32::MAX - 1)) as u32;
        let result = unsafe { WaitForMultipleObjects(&handles, false, timeout) };
        if result == WAIT_TIMEOUT {
            continue;
        }
        if result.0 != WAIT_OBJECT_0.0 + 2 {
            return Err(Error::Stopped);
        }
        let Some((sequence, operation)) = mailbox.take_command().map_err(io_error)? else {
            continue;
        };
        wake_after(
            &mut local,
            current,
            online,
            mailbox,
            lease,
            deadline,
            &mut renewal,
        )?;
        let never = crate::blur::cancel_check(&crate::blur::NEVER_CANCEL);
        let frame = match operation {
            #[cfg(any(test, feature = "test-support"))]
            Operation::Click(target) => local.click(current, online, &target, &never),
            Operation::Suspend => local.suspend(current, online, &never),
            #[cfg(any(test, feature = "test-support"))]
            Operation::Resume => local.resume(current, online, &never),
            Operation::Viewport(viewport) => {
                local.scheduled(current, online, viewport, None, &never)
            }
            Operation::SelectView(view_id, viewport) => {
                local.select_view(current, online, &view_id, viewport, &never)
            }
            Operation::Animation(viewport) => {
                local.scheduled(current, online, viewport, Some(true), &never)
            }
            Operation::Timer(viewport) => {
                local.scheduled(current, online, viewport, Some(false), &never)
            }
            Operation::Input(input, viewport) => local.input(
                current,
                online,
                super::super::Interaction::Input(input),
                viewport,
                &never,
            ),
            Operation::ClickAt(target, viewport) => local.input(
                current,
                online,
                super::super::Interaction::Click(target),
                viewport,
                &never,
            ),
            Operation::LiveTrigger(ticket, viewport) => {
                local.live_trigger(current, online, ticket, viewport)
            }
        }
        .map_err(Error::Local)?;
        refresh(&mut local, current, online, mailbox)?;
        mailbox
            .publish(Reply { sequence, frame })
            .map_err(io_error)?;
    }
}
