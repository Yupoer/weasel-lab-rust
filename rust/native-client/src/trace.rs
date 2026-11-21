//! Opt-in diagnostics for hosts that cannot be debugged directly, such as games under anti-cheat.
//! Create `%LOCALAPPDATA%\WeaselRustLab\logs\tip-trace.on` and restart the host to enable it.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use windows_sys::Win32::System::SystemInformation::GetTickCount64;
use windows_sys::Win32::System::Threading::{GetCurrentProcessId, GetCurrentThreadId};

static LOG: OnceLock<Option<Mutex<File>>> = OnceLock::new();

fn open() -> Option<Mutex<File>> {
    let logs = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join(r"WeaselRustLab\logs");
    if !logs.join("tip-trace.on").is_file() {
        return None;
    }
    let exe = std::env::current_exe().ok()?;
    let name = exe.file_stem()?.to_string_lossy().replace(' ', "_");
    let file = format!("tip-{name}-{}.log", unsafe { GetCurrentProcessId() });
    let open = |directory: PathBuf| {
        std::fs::create_dir_all(&directory).ok()?;
        OpenOptions::new().create(true).append(true).open(directory.join(&file)).ok()
    };
    // A low-integrity or restricted host cannot write to LocalAppData but can write to LocalLow.
    open(logs)
        .or_else(|| {
            let profile = PathBuf::from(std::env::var_os("USERPROFILE")?);
            open(profile.join(r"AppData\LocalLow\WeaselRustLab\logs"))
        })
        .map(Mutex::new)
}

pub fn enabled() -> bool {
    LOG.get_or_init(open).is_some()
}

pub fn write(message: std::fmt::Arguments) {
    if let Some(file) = LOG.get_or_init(open)
        && let Ok(mut file) = file.lock()
    {
        let _ = writeln!(
            file,
            "{} t{} {message}",
            unsafe { GetTickCount64() },
            unsafe { GetCurrentThreadId() }
        );
    }
}

#[macro_export]
macro_rules! trace {
    ($($arg:tt)*) => {
        if $crate::trace::enabled() {
            $crate::trace::write(format_args!($($arg)*));
        }
    };
}
