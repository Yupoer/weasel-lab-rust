//! Opt-in diagnostics for hosts that cannot be debugged directly, such as games under anti-cheat.
//! Create `%LOCALAPPDATA%\WeaselRustLab\logs\tip-trace.on` and restart the host to enable it.
//! Each line also goes to OutputDebugString, which reaches a debug-output listener from hosts that
//! cannot write files.

use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use windows_sys::Win32::System::Diagnostics::Debug::OutputDebugStringW;
use windows_sys::Win32::System::SystemInformation::GetTickCount64;
use windows_sys::Win32::System::Threading::{GetCurrentProcessId, GetCurrentThreadId};

static LOG: OnceLock<Option<Option<Mutex<File>>>> = OnceLock::new();

/// `None` when tracing is off, `Some(None)` when only debug output is available.
fn open() -> Option<Option<Mutex<File>>> {
    let profile = std::env::var_os("USERPROFILE").map(PathBuf::from);
    let local = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .or_else(|| profile.as_ref().map(|profile| profile.join(r"AppData\Local")))?;
    let logs = local.join(r"WeaselRustLab\logs");
    match std::fs::metadata(logs.join("tip-trace.on")) {
        Ok(_) => {}
        Err(error) if error.kind() == ErrorKind::NotFound => return None,
        // A restricted host may be denied the marker itself; it can still emit debug output.
        Err(_) => return Some(None),
    }
    let exe = std::env::current_exe().ok();
    let name = exe
        .as_ref()
        .and_then(|exe| exe.file_stem())
        .map_or_else(|| "unknown".into(), |stem| stem.to_string_lossy().replace(' ', "_"));
    let file = format!("tip-{name}-{}.log", unsafe { GetCurrentProcessId() });
    let open = |directory: PathBuf| {
        std::fs::create_dir_all(&directory).ok()?;
        OpenOptions::new().create(true).append(true).open(directory.join(&file)).ok()
    };
    // A low-integrity host cannot write to LocalAppData but can write to LocalLow.
    Some(
        open(logs)
            .or_else(|| open(profile?.join(r"AppData\LocalLow\WeaselRustLab\logs")))
            .map(Mutex::new),
    )
}

pub fn enabled() -> bool {
    LOG.get_or_init(open).is_some()
}

pub fn write(message: std::fmt::Arguments) {
    let Some(file) = LOG.get_or_init(open) else {
        return;
    };
    let line = format!(
        "{} t{} {message}",
        unsafe { GetTickCount64() },
        unsafe { GetCurrentThreadId() }
    );
    if let Some(file) = file
        && let Ok(mut file) = file.lock()
    {
        let _ = writeln!(file, "{line}");
    }
    let debug: Vec<u16> = format!("weasel-rust-trace {line}\n")
        .encode_utf16()
        .chain([0])
        .collect();
    unsafe { OutputDebugStringW(debug.as_ptr()) };
}

#[macro_export]
macro_rules! trace {
    ($($arg:tt)*) => {
        if $crate::trace::enabled() {
            $crate::trace::write(format_args!($($arg)*));
        }
    };
}
