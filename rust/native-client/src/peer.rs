use std::ffi::OsString;
use std::io;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{HANDLE, LUID};
use windows_sys::Win32::Security::{
    EqualSid, GetSidSubAuthority, GetTokenInformation, TOKEN_INFORMATION_CLASS,
    TOKEN_MANDATORY_LABEL, TOKEN_QUERY, TOKEN_STATISTICS, TOKEN_USER, TokenIntegrityLevel,
    TokenStatistics, TokenUser,
};
use windows_sys::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
    GetModuleFileNameW, GetModuleHandleExW,
};
use windows_sys::Win32::System::Pipes::GetNamedPipeServerProcessId;
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};

const MEDIUM_INTEGRITY: u32 = 0x2000;

/// Returns the installed `weasel-native-server.exe` path only when running inside a normal
/// Medium-integrity host process from an installed TIP (`...\x64|x86\weasel_rust_tip.dll`).
/// Never launches from Low/AppContainer (would fail server auth) or High/Elevated (would start
/// an elevated server that Medium-integrity apps cannot control), nor during suffixed tests.
pub(crate) fn installed_server_exe_if_medium_integrity() -> Option<PathBuf> {
    if std::env::var_os("WEASEL_RUST_PIPE_SUFFIX").is_some() {
        return None;
    }
    let client = token(unsafe { GetCurrentProcess() }).ok()?;
    let mut label = [0usize; 24];
    information(&client, TokenIntegrityLevel, &mut label).ok()?;
    let level = unsafe {
        *GetSidSubAuthority(
            (*label.as_ptr().cast::<TOKEN_MANDATORY_LABEL>()).Label.Sid,
            0,
        )
    };
    if level != MEDIUM_INTEGRITY {
        return None;
    }
    let tip = own_module()?;
    let arch = tip.parent()?;
    if !matches!(
        arch.file_name().and_then(|name| name.to_str()),
        Some("x64" | "x86")
    ) {
        return None;
    }
    let server = arch.parent()?.join("weasel-native-server.exe");
    server.is_file().then_some(server)
}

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
    let same_session = server_session.LowPart == client_session.LowPart
        && server_session.HighPart == client_session.HighPart;
    // An elevated app runs in its own logon session. It may still use the user's server when that
    // server is this installation's own program, whose folder only an administrator can change.
    let same_user = same_user(&server, &client)?;
    let installed = if same_session {
        true
    } else {
        installed_server(process.as_raw_handle())
    };
    let trusted = same_session || (same_user && installed);
    if !trusted || level < MEDIUM_INTEGRITY {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!(
                "untrusted IME server (pid={pid}, same_session={same_session}, same_user={same_user}, installed={installed}, integrity={level:#x})"
            ),
        ));
    }
    Ok(())
}

fn same_user(server: &OwnedHandle, client: &OwnedHandle) -> io::Result<bool> {
    let mut server_user = [0usize; 12];
    let mut client_user = [0usize; 12];
    information(server, TokenUser, &mut server_user)?;
    information(client, TokenUser, &mut client_user)?;
    let sid = |user: &[usize; 12]| unsafe { (*user.as_ptr().cast::<TOKEN_USER>()).User.Sid };
    Ok(unsafe { EqualSid(sid(&server_user), sid(&client_user)) } != 0)
}

/// True when the server image sits in the folder above this TIP's `x64` or `x86` folder.
/// An update moves the running image into `rollback-*` beside it, which still counts.
fn installed_server(process: HANDLE) -> bool {
    let (Some(server), Some(tip)) = (image(process), own_module()) else {
        return false;
    };
    let Some(mut folder) = server.parent() else {
        return false;
    };
    if folder
        .file_name()
        .is_some_and(|name| name.to_string_lossy().starts_with("rollback-"))
    {
        folder = folder.parent().unwrap_or(folder);
    }
    tip.parent()
        .and_then(Path::parent)
        .is_some_and(|root| root.as_os_str().eq_ignore_ascii_case(folder.as_os_str()))
}

fn image(process: HANDLE) -> Option<PathBuf> {
    let mut path = [0u16; 32768];
    let mut length = path.len() as u32;
    (unsafe { QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut length) } != 0)
        .then(|| OsString::from_wide(&path[..length as usize]).into())
}

fn own_module() -> Option<PathBuf> {
    let mut module = null_mut();
    if unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            installed_server as *const u16,
            &mut module,
        )
    } == 0
    {
        return None;
    }
    let mut path = [0u16; 32768];
    let length = unsafe { GetModuleFileNameW(module, path.as_mut_ptr(), path.len() as u32) };
    (length > 0).then(|| OsString::from_wide(&path[..length as usize]).into())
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
