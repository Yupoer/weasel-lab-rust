use std::ffi::OsString;
use std::ffi::c_void;
use std::io;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::ptr;

use weasel_native_protocol::MAX_MESSAGE;
use windows_sys::Win32::Foundation::{
    ERROR_INSUFFICIENT_BUFFER, ERROR_MORE_DATA, ERROR_NO_DATA, ERROR_PIPE_BUSY,
    ERROR_PIPE_CONNECTED, GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE, LUID,
    LocalFree,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::{
    GetSidSubAuthority, GetTokenInformation, SECURITY_ATTRIBUTES, TOKEN_GROUPS,
    TOKEN_MANDATORY_LABEL, TOKEN_QUERY, TOKEN_STATISTICS, TokenIntegrityLevel, TokenLogonSid,
    TokenStatistics,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, FlushFileBuffers, OPEN_EXISTING,
    PIPE_ACCESS_DUPLEX, ReadFile, SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT, WriteFile,
};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeClientProcessId, GetNamedPipeServerProcessId,
    PIPE_READMODE_MESSAGE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_MESSAGE, PIPE_UNLIMITED_INSTANCES,
    PIPE_WAIT, SetNamedPipeHandleState, WaitNamedPipeW,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};

pub(crate) struct Pipe(OwnedHandle);

impl Pipe {
    pub fn open_control(name: &[u16]) -> io::Result<Self> {
        let connect = || unsafe {
            CreateFileW(
                name.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                0,
                ptr::null(),
                OPEN_EXISTING,
                SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                ptr::null_mut(),
            )
        };
        let mut raw = connect();
        if raw == INVALID_HANDLE_VALUE
            && io::Error::last_os_error().raw_os_error() == Some(ERROR_PIPE_BUSY as i32)
        {
            if unsafe { WaitNamedPipeW(name.as_ptr(), 2000) } == 0 {
                return Err(io::Error::last_os_error());
            }
            raw = connect();
        }
        if raw == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        let pipe = Self(unsafe { OwnedHandle::from_raw_handle(raw) });
        let mut pid = 0;
        if unsafe { GetNamedPipeServerProcessId(raw, &mut pid) } == 0 || !same_program(pid) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "untrusted Rust settings server",
            ));
        }
        if unsafe { SetNamedPipeHandleState(raw, &PIPE_READMODE_MESSAGE, ptr::null(), ptr::null()) }
            == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(pipe)
    }

    pub fn first(name: &[u16]) -> io::Result<Self> {
        let descriptor = logon_security_descriptor()?;
        let security = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor.0,
            bInheritHandle: 0,
        };
        Self::create(name, FILE_FLAG_FIRST_PIPE_INSTANCE, &security)
    }

    /// The first instance must remain open until the next one is created.
    pub fn next(&self, name: &[u16]) -> io::Result<Self> {
        // New instances of an existing pipe are subject to its existing DACL.
        Self::create(name, 0, ptr::null())
    }

    fn create(name: &[u16], flags: u32, security: *const SECURITY_ATTRIBUTES) -> io::Result<Self> {
        let raw = unsafe {
            CreateNamedPipeW(
                name.as_ptr(),
                PIPE_ACCESS_DUPLEX | flags,
                PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_UNLIMITED_INSTANCES,
                MAX_MESSAGE as u32,
                MAX_MESSAGE as u32,
                0,
                security,
            )
        };
        if raw == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(unsafe { OwnedHandle::from_raw_handle(raw) }))
    }

    /// Returns false if a peer connected and already closed before the accept call.
    pub fn connect(&self) -> io::Result<bool> {
        if unsafe { ConnectNamedPipe(self.raw(), ptr::null_mut()) } != 0 {
            return Ok(true);
        }
        let error = io::Error::last_os_error();
        match error.raw_os_error().map(|code| code as u32) {
            Some(ERROR_PIPE_CONNECTED) => Ok(true),
            Some(ERROR_NO_DATA) => Ok(false),
            _ => Err(error),
        }
    }

    pub fn read(&self, buffer: &mut [u8]) -> io::Result<usize> {
        let mut read = 0;
        if unsafe {
            ReadFile(
                self.raw(),
                buffer.as_mut_ptr(),
                buffer.len() as u32,
                &mut read,
                ptr::null_mut(),
            )
        } == 0
        {
            let error = io::Error::last_os_error();
            return if error.raw_os_error() == Some(ERROR_MORE_DATA as i32) {
                Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "named pipe message too large",
                ))
            } else {
                Err(error)
            };
        }
        Ok(read as usize)
    }

    pub fn write(&self, message: &[u8]) -> io::Result<()> {
        let mut written = 0;
        if unsafe {
            WriteFile(
                self.raw(),
                message.as_ptr(),
                message.len() as u32,
                &mut written,
                ptr::null_mut(),
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        if written as usize != message.len() {
            return Err(io::Error::new(
                io::ErrorKind::WriteZero,
                "incomplete named pipe message",
            ));
        }
        Ok(())
    }

    pub fn flush(&self) -> io::Result<()> {
        if unsafe { FlushFileBuffers(self.raw()) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    // The typing pipe accepts sandboxed apps; only the installed settings
    // process may put the engine into maintenance.
    pub fn is_settings_client(&self) -> bool {
        let mut pid = 0;
        (unsafe { GetNamedPipeClientProcessId(self.raw(), &mut pid) } != 0) && same_program(pid)
    }

    /// Identifies the connected process for the opt-in connection trace.
    pub fn describe_client(&self) -> String {
        let mut pid = 0;
        if unsafe { GetNamedPipeClientProcessId(self.raw(), &mut pid) } == 0 {
            return format!("unknown client: {}", io::Error::last_os_error());
        }
        let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if process.is_null() {
            return format!("pid={pid} not inspectable: {}", io::Error::last_os_error());
        }
        let process = unsafe { OwnedHandle::from_raw_handle(process) };
        let image = image_path(&process).map_or_else(|| "?".into(), |path| path.to_string_lossy().into_owned());
        let token = match query_token(process.as_raw_handle()) {
            Ok(token) => token,
            Err(error) => return format!("pid={pid} image={image} token unreadable: {error}"),
        };
        let same_logon = match (
            authentication_id(&token),
            query_token(unsafe { GetCurrentProcess() }).ok().as_ref().and_then(authentication_id),
        ) {
            (Some(peer), Some(own)) => peer.LowPart == own.LowPart && peer.HighPart == own.HighPart,
            _ => false,
        };
        let integrity = integrity_level(&token).map_or_else(|| "?".into(), |level| format!("{level:#x}"));
        format!("pid={pid} image={image} same_logon={same_logon} integrity={integrity}")
    }

    fn raw(&self) -> HANDLE {
        self.0.as_raw_handle()
    }
}

/// The program image a path stands for. update-rust-machine.ps1 moves a running image into
/// `<program>\rollback-YYYYMMDD-HHMMSS`, so a server started before an update and a client
/// started after it are still the same installation.
fn installed_image(path: &Path) -> PathBuf {
    let rollback = path
        .parent()
        .and_then(Path::file_name)
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_prefix("rollback-"))
        .is_some_and(|stamp| {
            stamp.len() == 15
                && stamp
                    .bytes()
                    .enumerate()
                    .all(|(i, b)| if i == 8 { b == b'-' } else { b.is_ascii_digit() })
        });
    match (rollback, path.parent().and_then(Path::parent), path.file_name()) {
        (true, Some(program), Some(name)) => program.join(name),
        _ => path.to_owned(),
    }
}

fn same_program(pid: u32) -> bool {
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return false;
    }
    let process = unsafe { OwnedHandle::from_raw_handle(process) };
    let Some(client_path) = image_path(&process) else {
        return false;
    };
    let Ok(server_path) = std::env::current_exe() else {
        return false;
    };
    if !installed_image(&server_path)
        .as_os_str()
        .eq_ignore_ascii_case(installed_image(Path::new(&client_path)).as_os_str())
    {
        return false;
    }
    let Ok(token) = query_token(process.as_raw_handle()) else {
        return false;
    };
    let Ok(current) = query_token(unsafe { GetCurrentProcess() }) else {
        return false;
    };
    let (Some(peer_logon), Some(own_logon)) =
        (authentication_id(&token), authentication_id(&current))
    else {
        return false;
    };
    if peer_logon.LowPart != own_logon.LowPart || peer_logon.HighPart != own_logon.HighPart {
        return false;
    }
    integrity_level(&token).is_some_and(|integrity| integrity >= 0x2000)
}

fn image_path(process: &OwnedHandle) -> Option<OsString> {
    let mut path = [0u16; 32768];
    let mut length = path.len() as u32;
    (unsafe { QueryFullProcessImageNameW(process.as_raw_handle(), 0, path.as_mut_ptr(), &mut length) }
        != 0)
        .then(|| OsString::from_wide(&path[..length as usize]))
}

fn integrity_level(token: &OwnedHandle) -> Option<u32> {
    let mut label = [0usize; 24];
    let mut size = 0;
    if unsafe {
        GetTokenInformation(
            token.as_raw_handle(),
            TokenIntegrityLevel,
            label.as_mut_ptr().cast(),
            size_of_val(&label) as u32,
            &mut size,
        )
    } == 0
    {
        return None;
    }
    // A mandatory label SID has the integrity level as its sole subauthority.
    Some(unsafe {
        *GetSidSubAuthority(
            (*label.as_ptr().cast::<TOKEN_MANDATORY_LABEL>()).Label.Sid,
            0,
        )
    })
}

fn authentication_id(token: &OwnedHandle) -> Option<LUID> {
    let mut stats = TOKEN_STATISTICS::default();
    let mut size = 0;
    if unsafe {
        GetTokenInformation(
            token.as_raw_handle(),
            TokenStatistics,
            ptr::from_mut(&mut stats).cast(),
            size_of::<TOKEN_STATISTICS>() as u32,
            &mut size,
        )
    } == 0
    {
        return None;
    }
    Some(stats.AuthenticationId)
}

fn query_token(process: HANDLE) -> io::Result<OwnedHandle> {
    let mut token = ptr::null_mut();
    if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { OwnedHandle::from_raw_handle(token) })
}

fn logon_security_descriptor() -> io::Result<LocalAllocation> {
    let token = query_token(unsafe { GetCurrentProcess() })?;
    let mut size = 0;
    unsafe {
        GetTokenInformation(
            token.as_raw_handle(),
            TokenLogonSid,
            ptr::null_mut(),
            0,
            &mut size,
        )
    };
    let error = io::Error::last_os_error();
    if error.raw_os_error() != Some(ERROR_INSUFFICIENT_BUFFER as i32) {
        return Err(error);
    }
    let mut token_info = vec![0usize; (size as usize).div_ceil(size_of::<usize>())];
    if unsafe {
        GetTokenInformation(
            token.as_raw_handle(),
            TokenLogonSid,
            token_info.as_mut_ptr().cast(),
            size,
            &mut size,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    let groups = unsafe { &*token_info.as_ptr().cast::<TOKEN_GROUPS>() };
    if groups.GroupCount != 1 {
        return Err(io::Error::other(
            "current process does not have a Windows logon SID",
        ));
    }
    let mut sid = ptr::null_mut();
    if unsafe { ConvertSidToStringSidW(groups.Groups[0].Sid, &mut sid) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let sid = LocalAllocation(sid.cast());

    // Grant access to processes from this logon, not other sessions of the same account.
    let mut sddl: Vec<u16> = "D:P(A;;GA;;;".encode_utf16().collect();
    let mut end = sid.0.cast::<u16>();
    unsafe {
        while *end != 0 {
            sddl.push(*end);
            end = end.add(1);
        }
    }
    sddl.extend([u16::from(b')'), 0]);
    let mut descriptor = ptr::null_mut();
    if unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            ptr::null_mut(),
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(LocalAllocation(descriptor))
}

struct LocalAllocation(*mut c_void);

impl Drop for LocalAllocation {
    fn drop(&mut self) {
        unsafe { LocalFree(self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::installed_image;
    use std::path::Path;

    #[test]
    fn an_image_moved_by_an_update_is_its_program_image() {
        let installed = Path::new(r"C:\Program Files\WeaselRustLab\weasel-native-server.exe");
        let moved = Path::new(
            r"C:\Program Files\WeaselRustLab\rollback-20261120-152734\weasel-native-server.exe",
        );
        assert_eq!(installed_image(moved), installed);
        assert_eq!(installed_image(installed), installed);
        for other in [
            r"C:\Program Files\WeaselRustLab\rollback-latest\weasel-native-server.exe",
            r"C:\Program Files\WeaselRustLab\backup-20261120-152734\weasel-native-server.exe",
        ] {
            assert_eq!(installed_image(Path::new(other)), Path::new(other));
        }
    }
}