use crate::data::{Config, installed_root};
use crate::pipe::Pipe;
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io;
use std::os::windows::{
    ffi::OsStrExt,
    io::{AsRawHandle, FromRawHandle, OwnedHandle},
    process::CommandExt,
};
use std::path::Path;
use std::process::{Command, Stdio};
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};
use weasel_native_protocol::{
    ControlAction, ControlResult, MAX_MESSAGE, Reply, Request, decode_reply, encode,
    instance_mutex_name, pipe_name,
};
use windows_sys::Win32::Foundation::{
    ERROR_INVALID_PARAMETER, ERROR_PIPE_BUSY, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::System::Threading::{
    CREATE_NO_WINDOW, CreateMutexW, OpenProcess, PROCESS_SYNCHRONIZE, ReleaseMutex,
    WaitForSingleObject,
};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

pub(crate) const RESTART_AND_SERVE: &str = "--restart-and-serve";
pub(crate) const START_INSTALLED: &str = "--start-installed";

pub(crate) fn call(config: &Config, action: ControlAction) -> io::Result<ControlResult> {
    let user_directory = config
        .user
        .to_str()
        .ok_or_else(|| io::Error::other("invalid data directory"))?
        .to_owned();
    let request = encode(&Request::Control {
        user_directory,
        action,
    })?;
    let pipe = Pipe::open_control(&pipe_name()?)?;
    pipe.write(&request)?;
    let mut answer = vec![0; MAX_MESSAGE];
    let bytes = pipe.read(&mut answer)?;
    match decode_reply(&answer[..bytes])? {
        Reply::Control(result) => Ok(result),
        Reply::Error(message) => Err(io::Error::other(message)),
        Reply::Input(_) => Err(unexpected_response()),
    }
}

/// Runs a deploy with its progress on the input indicator instead of notifications. A failure
/// still gets its notification from the caller, which reports every failed command with its reason.
pub(crate) fn deploying(work: impl FnOnce() -> io::Result<()>) -> io::Result<()> {
    use weasel_native_protocol::menu::{DEPLOY_DONE, DEPLOY_FAILED, DEPLOY_RUNNING};
    crate::tray::deploy_status(DEPLOY_RUNNING);
    let result = work();
    crate::tray::deploy_status(if result.is_ok() { DEPLOY_DONE } else { DEPLOY_FAILED });
    result
}

pub(crate) fn redeploy(config: &Config, action: ControlAction) -> io::Result<()> {
    if !matches!(call(config, action)?, ControlResult::Done) {
        return Err(unexpected_response());
    }
    Ok(())
}

pub(crate) fn sync(config: &Config) -> io::Result<()> {
    if !matches!(call(config, ControlAction::Sync)?, ControlResult::Done) {
        return Err(unexpected_response());
    }
    Ok(())
}

pub(crate) fn stop(config: &Config) -> io::Result<()> {
    let pid = match call(config, ControlAction::Stop) {
        Ok(ControlResult::Stopping { pid }) => pid,
        Ok(_) => return Err(unexpected_response()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    let process = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
    if process.is_null() {
        let error = io::Error::last_os_error();
        return if error.raw_os_error() == Some(ERROR_INVALID_PARAMETER as i32) {
            Ok(()) // The server exited between replying and opening its process handle.
        } else {
            Err(error)
        };
    }
    let process = unsafe { OwnedHandle::from_raw_handle(process) };
    match unsafe { WaitForSingleObject(process.as_raw_handle(), 10000) } {
        WAIT_OBJECT_0 => Ok(()),
        WAIT_TIMEOUT => Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "the Rust server is still stopping",
        )),
        _ => Err(io::Error::last_os_error()),
    }
}

struct LaunchGuard(OwnedHandle);

impl LaunchGuard {
    fn acquire(pipe: &[u16], timeout_ms: u32) -> io::Result<Option<Self>> {
        let launch_name = instance_mutex_name(pipe, "Launch");
        let mutex = unsafe { CreateMutexW(null(), 0, launch_name.as_ptr()) };
        if mutex.is_null() {
            return Err(io::Error::last_os_error());
        }
        let mutex = unsafe { OwnedHandle::from_raw_handle(mutex) };
        let wait = unsafe { WaitForSingleObject(mutex.as_raw_handle(), timeout_ms) };
        // WAIT_OBJECT_0 (0) or WAIT_ABANDONED (0x80) both grant ownership of the mutex.
        if wait == WAIT_OBJECT_0 || wait == 0x80 {
            Ok(Some(Self(mutex)))
        } else {
            Ok(None)
        }
    }
}

impl Drop for LaunchGuard {
    fn drop(&mut self) {
        unsafe { ReleaseMutex(self.0.as_raw_handle()) };
    }
}

pub(crate) fn restart(config: &Config, log_dir: &Path) -> io::Result<()> {
    let pipe = pipe_name()?;
    let _guard = LaunchGuard::acquire(&pipe, 15000)?.ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::TimedOut,
            "another server launch or restart is already in progress",
        )
    })?;
    stop(config)?;
    fs::create_dir_all(log_dir)?;
    let program = std::env::current_exe()?;
    let root = config.user.parent().expect("validated Rust runtime root");
    let mut child = Command::new(program)
        .arg("--rime-dll")
        .arg(&config.dll)
        .arg("--data-root")
        .arg(root)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(File::create(log_dir.join("server.stdout"))?)
        .stderr(File::create(log_dir.join("server.stderr"))?)
        .spawn()?;
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(status) = child.try_wait()? {
            return Err(io::Error::other(format!(
                "the Rust server exited with {status}; see {}",
                log_dir.display()
            )));
        }
        match call(config, ControlAction::Ready) {
            Ok(ControlResult::Ready { pid }) if pid == child.id() => return Ok(()),
            Ok(_) => return Err(unexpected_response()),
            Err(error)
                if error.kind() == io::ErrorKind::NotFound
                    || error.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) =>
            {
                ()
            }
            Err(error) => return Err(error),
        }
        if Instant::now() >= deadline {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "the Rust server has not started",
            ));
        }
        // Only the pipe's creation is polled. Once connected, Ready waits for the engine.
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Starts the installed server if no instance is currently starting or running in this session.
/// Serialized with a session-local launch mutex so simultaneous TIP triggers never double-spawn
/// or truncate an active server's log files.
pub(crate) fn ensure_running(config: &Config, log_dir: &Path) -> io::Result<()> {
    let pipe = pipe_name()?;
    if crate::server::instance_exists(&pipe) {
        return Ok(());
    }
    let Some(_guard) = LaunchGuard::acquire(&pipe, 5000)? else {
        return Ok(());
    };
    if crate::server::instance_exists(&pipe) {
        return Ok(());
    }
    fs::create_dir_all(log_dir)?;
    let program = std::env::current_exe()?;
    let root = config.user.parent().expect("validated Rust runtime root");
    let mut child = Command::new(program)
        .arg("--rime-dll")
        .arg(&config.dll)
        .arg("--data-root")
        .arg(root)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(File::create(log_dir.join("server.stdout"))?)
        .stderr(File::create(log_dir.join("server.stderr"))?)
        .spawn()?;
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        if crate::server::instance_exists(&pipe) || child.try_wait()?.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}

pub(crate) fn open(target: &OsStr) -> io::Result<()> {
    let target = wide(target);
    let result = unsafe {
        ShellExecuteW(
            null_mut(),
            null(),
            target.as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        )
    };
    if result as isize <= 32 {
        return Err(io::Error::other(format!(
            "Windows could not open this location ({})",
            result as isize
        )));
    }
    Ok(())
}

pub(crate) fn logs(config: &Config, installed: bool) -> io::Result<std::path::PathBuf> {
    if installed {
        installed_logs()
    } else {
        Ok(config
            .user
            .parent()
            .expect("validated Rust runtime root")
            .join("logs"))
    }
}

pub(crate) fn installed_logs() -> io::Result<std::path::PathBuf> {
    Ok(installed_root()?.with_file_name("logs"))
}

/// Present while sign-in auto-update is turned off; installer\auto_update.py reads the same path.
pub(crate) fn auto_update_disabled_marker() -> io::Result<std::path::PathBuf> {
    Ok(installed_root()?.with_file_name("auto-update-disabled"))
}

/// "percent<TAB>message" written by installer\auto_update.py (and the check button); percent -1 is a failure.
pub(crate) fn update_status_path() -> io::Result<std::path::PathBuf> {
    Ok(installed_root()?.with_file_name("update-status"))
}

/// Runs installer\release_update.py from the program folder with the Python installed beside it.
pub(crate) fn release_update(action: &str) -> io::Result<std::process::Child> {
    use std::os::windows::process::CommandExt;
    let program = std::env::current_exe()?;
    std::process::Command::new(program.with_file_name("python").join("python.exe"))
        .arg("-B")
        .arg(program.with_file_name("release_update.py"))
        .arg(action)
        .creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW)
        .spawn()
}

pub(crate) fn info(text: &str) {
    crate::tray::notify(text, false);
}

fn unexpected_response() -> io::Error {
    io::Error::other("unexpected response from the Rust server")
}

pub(crate) fn show_error(error: &io::Error) {
    crate::tray::notify(&format!("無法完成操作：{error}"), true);
}

fn wide(value: &OsStr) -> Vec<u16> {
    value.encode_wide().chain([0]).collect()
}
