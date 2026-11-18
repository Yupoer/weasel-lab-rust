use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{HANDLE, LUID};
use windows_sys::Win32::Security::{
    GetSidSubAuthority, GetTokenInformation, TOKEN_INFORMATION_CLASS, TOKEN_MANDATORY_LABEL,
    TOKEN_QUERY, TOKEN_STATISTICS, TokenIntegrityLevel, TokenStatistics,
};
use windows_sys::Win32::System::Pipes::GetNamedPipeServerProcessId;
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
};

// The pipe name is public. Verify the peer before sending the application name or any keys.
pub(crate) fn authenticate(pipe: HANDLE) -> io::Result<()> {
    let mut pid = 0;
    if unsafe { GetNamedPipeServerProcessId(pipe, &mut pid) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return Err(io::Error::last_os_error());
    }
    let process = unsafe { OwnedHandle::from_raw_handle(process) };
    let server = token(process.as_raw_handle())?;
    let client = token(unsafe { GetCurrentProcess() })?;
    let server_session = logon_session(&server)?;
    let client_session = logon_session(&client)?;
    let mut label = [0usize; 24];
    information(&server, TokenIntegrityLevel, &mut label)?;
    // A mandatory label SID has the integrity level as its sole subauthority.
    let level = unsafe {
        *GetSidSubAuthority(
            (*label.as_ptr().cast::<TOKEN_MANDATORY_LABEL>()).Label.Sid,
            0,
        )
    };
    const MEDIUM_INTEGRITY: u32 = 0x2000;
    if server_session.LowPart != client_session.LowPart
        || server_session.HighPart != client_session.HighPart
        || level < MEDIUM_INTEGRITY
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "untrusted IME server",
        ));
    }
    Ok(())
}

fn token(process: HANDLE) -> io::Result<OwnedHandle> {
    let mut handle = null_mut();
    if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut handle) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

fn logon_session(token: &OwnedHandle) -> io::Result<LUID> {
    let mut statistics = TOKEN_STATISTICS::default();
    information(token, TokenStatistics, &mut statistics)?;
    Ok(statistics.AuthenticationId)
}

fn information<T>(
    token: &OwnedHandle,
    class: TOKEN_INFORMATION_CLASS,
    data: &mut T,
) -> io::Result<()> {
    let mut written = 0;
    if unsafe {
        GetTokenInformation(
            token.as_raw_handle(),
            class,
            std::ptr::from_mut(data).cast(),
            size_of::<T>() as u32,
            &mut written,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
