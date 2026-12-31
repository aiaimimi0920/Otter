//! Authenticate pipe peers with their tokens, never with user-controlled names or JSON fields.
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use windows::core::{Error, Result, PWSTR};
use windows::Win32::Foundation::{LocalFree, E_ACCESSDENIED, E_INVALIDARG, HANDLE, HLOCAL};
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows::Win32::Security::*;
use windows::Win32::System::Pipes::*;
use windows::Win32::System::Threading::*;
pub(super) type Identity = (String, String, u32);

unsafe fn sid_string(sid: PSID) -> Result<String> {
    let mut ptr = PWSTR::null();
    ConvertSidToStringSidW(sid, &mut ptr)?;
    let result = ptr.to_string().map_err(|_| Error::from(E_INVALIDARG));
    let _ = LocalFree(Some(HLOCAL(ptr.0.cast())));
    result
}
unsafe fn info(token: HANDLE, kind: TOKEN_INFORMATION_CLASS) -> Result<Vec<usize>> {
    let mut len = 0;
    let _ = GetTokenInformation(token, kind, None, 0, &mut len);
    if !(4..=65536).contains(&len) {
        return Err(E_ACCESSDENIED.into());
    }
    let mut aligned = vec![0usize; (len as usize).div_ceil(size_of::<usize>())];
    GetTokenInformation(
        token,
        kind,
        Some(aligned.as_mut_ptr().cast()),
        len,
        &mut len,
    )?;
    Ok(aligned)
}
unsafe fn identity(token: HANDLE) -> Result<Identity> {
    let _token = OwnedHandle::from_raw_handle(token.0);
    let user = info(token, TokenUser)?;
    let level = info(token, TokenIntegrityLevel)?;
    let session = info(token, TokenSessionId)?;
    Ok((
        sid_string((*user.as_ptr().cast::<TOKEN_USER>()).User.Sid)?,
        sid_string((*level.as_ptr().cast::<TOKEN_MANDATORY_LABEL>()).Label.Sid)?,
        session[0] as u32,
    ))
}
unsafe fn process_identity(process: HANDLE) -> Result<Identity> {
    let mut token = HANDLE::default();
    OpenProcessToken(process, TOKEN_QUERY, &mut token)?;
    identity(token)
}
pub(super) fn current_identity() -> std::result::Result<Identity, String> {
    unsafe { process_identity(GetCurrentProcess()) }.map_err(|e| e.to_string())
}
fn matching(actual: &Identity, expected: &Identity) -> Result<()> {
    if actual != expected {
        return Err(E_ACCESSDENIED.into());
    }
    Ok(())
}
/// Impersonate only after reading the request; leave the impersonated context before any allocation or dispatch.
pub(super) unsafe fn verify_client(pipe: HANDLE, expected: &Identity) -> Result<()> {
    let mut session = 0;
    GetNamedPipeClientSessionId(pipe, &mut session)?;
    if session != expected.2 {
        return Err(E_ACCESSDENIED.into());
    }
    let mut token = HANDLE::default();
    ImpersonateNamedPipeClient(pipe)?;
    let opened = OpenThreadToken(GetCurrentThread(), TOKEN_QUERY, true, &mut token);
    if RevertToSelf().is_err() {
        std::process::abort();
    }
    opened?;
    matching(&identity(token)?, expected)
}
pub(crate) unsafe fn verify_server(pipe: HANDLE) -> Result<()> {
    let mut pid = 0;
    GetNamedPipeServerProcessId(pipe, &mut pid)?;
    let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)?;
    let _process = OwnedHandle::from_raw_handle(process.0);
    matching(
        &process_identity(process)?,
        &process_identity(GetCurrentProcess())?,
    )
}
#[cfg(test)]
#[test]
fn denies_different_session_integrity_or_user() {
    let id = current_identity().unwrap();
    for other in [
        (String::new(), id.1.clone(), id.2),
        (id.0.clone(), String::new(), id.2),
        (id.0.clone(), id.1.clone(), id.2 ^ 1),
    ] {
        assert!(matching(&other, &id).is_err());
    }
}
