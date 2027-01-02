//! Opt-in full tracing (`tip-trace.on`) plus always-on fault logging (`tip-errors.log`).
//!
//! Full tracing logs every activation and key event when `%LOCALAPPDATA%\WeaselRustLab\logs\tip-trace.on`
//! exists before the host starts.
//!
//! Always-on fault logging records only unexpected failures and bypasses (timeouts, pipe errors,
//! non-editable contexts, missing targets, unhandled Chinese keys, edit failures) without logging
//! typed text, rate-limited per category and rotated at 1 MiB.

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use windows_sys::Win32::Foundation::SYSTEMTIME;
use windows_sys::Win32::System::Diagnostics::Debug::OutputDebugStringW;
use windows_sys::Win32::System::SystemInformation::{GetLocalTime, GetTickCount64};
use windows_sys::Win32::System::Threading::{GetCurrentProcessId, GetCurrentThreadId};

#[cfg(not(test))]
const MAX_FAULT_LOG_BYTES: u64 = 1024 * 1024;
const FAULT_COOLDOWN_MS: u64 = 2_000;

static LOG: OnceLock<Option<Option<Mutex<File>>>> = OnceLock::new();
static PROCESS_TAG: OnceLock<String> = OnceLock::new();
static FAULT_THROTTLE: OnceLock<Mutex<HashMap<&'static str, FaultState>>> = OnceLock::new();

#[derive(Clone, Copy)]
struct FaultState {
    last_tick: u64,
    suppressed: u64,
}

fn process_tag() -> &'static str {
    PROCESS_TAG.get_or_init(|| {
        let name = std::env::current_exe()
            .ok()
            .and_then(|exe| exe.file_stem().map(|s| s.to_string_lossy().replace(' ', "_")))
            .unwrap_or_else(|| "unknown".into());
        format!("{name}:{}", unsafe { GetCurrentProcessId() })
    })
}

pub(crate) fn local_timestamp() -> String {
    let mut now = SYSTEMTIME {
        wYear: 0,
        wMonth: 0,
        wDayOfWeek: 0,
        wDay: 0,
        wHour: 0,
        wMinute: 0,
        wSecond: 0,
        wMilliseconds: 0,
    };
    unsafe { GetLocalTime(&mut now) };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}",
        now.wYear, now.wMonth, now.wDay, now.wHour, now.wMinute, now.wSecond, now.wMilliseconds
    )
}

fn check_throttle(
    states: &mut HashMap<&'static str, FaultState>,
    category: &'static str,
    now_tick: u64,
    cooldown_ms: u64,
) -> Option<u64> {
    match states.get_mut(category) {
        Some(state) if now_tick.saturating_sub(state.last_tick) < cooldown_ms => {
            state.suppressed = state.suppressed.saturating_add(1);
            None
        }
        Some(state) => {
            let suppressed = state.suppressed;
            state.last_tick = now_tick;
            state.suppressed = 0;
            Some(suppressed)
        }
        None => {
            states.insert(
                category,
                FaultState {
                    last_tick: now_tick,
                    suppressed: 0,
                },
            );
            Some(0)
        }
    }
}

fn append_rotating_line(path: &Path, max_bytes: u64, line: &str) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    if fs::metadata(path).is_ok_and(|meta| meta.len() >= max_bytes) {
        let backup = path.with_file_name("tip-errors.old.log");
        let _ = fs::remove_file(&backup);
        let _ = fs::rename(path, &backup);
    }
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    let mut record = String::with_capacity(line.len() + 1);
    record.push_str(line);
    record.push('\n');
    file.write_all(record.as_bytes())
}

#[cfg(not(test))]
fn write_fault_file(line: &str) {
    let profile = std::env::var_os("USERPROFILE").map(PathBuf::from);
    let local = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .or_else(|| profile.as_ref().map(|profile| profile.join(r"AppData\Local")));
    let primary = local.map(|dir| dir.join(r"WeaselRustLab\logs\tip-errors.log"));
    if let Some(path) = primary
        && append_rotating_line(&path, MAX_FAULT_LOG_BYTES, line).is_ok()
    {
        return;
    }
    if let Some(fallback) = profile.map(|dir| dir.join(r"AppData\LocalLow\WeaselRustLab\logs\tip-errors.log")) {
        let _ = append_rotating_line(&fallback, MAX_FAULT_LOG_BYTES, line);
    }
}

#[cfg(test)]
fn write_fault_file(_line: &str) {}

#[cfg(test)]
pub(crate) fn fault_count_for_test(category: &'static str) -> usize {
    let Some(map) = FAULT_THROTTLE.get() else {
        return 0;
    };
    let Ok(states) = map.lock() else {
        return 0;
    };
    states
        .get(category)
        .map_or(0, |state| 1 + state.suppressed as usize)
}

#[cfg(test)]
pub(crate) fn reset_faults_for_test() {
    if let Some(map) = FAULT_THROTTLE.get()
        && let Ok(mut states) = map.lock()
    {
        states.clear();
    }
}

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

pub fn fault(category: &'static str, message: std::fmt::Arguments) {
    if enabled() {
        write(format_args!("[fault:{category}] {message}"));
    }
    let now_tick = unsafe { GetTickCount64() };
    let suppressed = {
        let map = FAULT_THROTTLE.get_or_init(|| Mutex::new(HashMap::new()));
        let Ok(mut states) = map.lock() else {
            return;
        };
        let Some(suppressed) = check_throttle(&mut states, category, now_tick, FAULT_COOLDOWN_MS)
        else {
            return;
        };
        suppressed
    };
    let line = if suppressed > 0 {
        format!(
            "[{}] tick={now_tick} {} t{} v={} [{category}] {message} (suppressed {suppressed} similar)",
            local_timestamp(),
            process_tag(),
            unsafe { GetCurrentThreadId() },
            env!("WEASEL_BUILD_COMMIT"),
        )
    } else {
        format!(
            "[{}] tick={now_tick} {} t{} v={} [{category}] {message}",
            local_timestamp(),
            process_tag(),
            unsafe { GetCurrentThreadId() },
            env!("WEASEL_BUILD_COMMIT"),
        )
    };
    write_fault_file(&line);
    let debug: Vec<u16> = format!("weasel-rust-fault {line}\n")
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

#[macro_export]
macro_rules! fault {
    ($category:expr, $($arg:tt)*) => {
        $crate::trace::fault($category, format_args!($($arg)*));
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn throttle_suppresses_repeats_within_cooldown_and_reports_count() {
        let mut states = HashMap::new();
        assert_eq!(check_throttle(&mut states, "pipe-open", 1_000, 2_000), Some(0));
        assert_eq!(check_throttle(&mut states, "pipe-open", 1_500, 2_000), None);
        assert_eq!(check_throttle(&mut states, "pipe-open", 2_999, 2_000), None);
        assert_eq!(check_throttle(&mut states, "other", 2_000, 2_000), Some(0));
        assert_eq!(check_throttle(&mut states, "pipe-open", 3_000, 2_000), Some(2));
        assert_eq!(check_throttle(&mut states, "pipe-open", 5_000, 2_000), Some(0));
    }

    #[test]
    fn rotating_log_rolls_over_at_limit() {
        let dir = std::env::temp_dir().join(format!(
            "weasel-fault-log-test-{}",
            unsafe { GetCurrentProcessId() }
        ));
        let _ = fs::remove_dir_all(&dir);
        let log = dir.join("tip-errors.log");
        let backup = dir.join("tip-errors.old.log");

        append_rotating_line(&log, 32, "first line long enough to exceed 32 bytes").unwrap();
        assert!(log.is_file());
        assert!(!backup.exists());

        append_rotating_line(&log, 32, "second line").unwrap();
        assert!(backup.is_file());
        assert!(fs::read_to_string(&backup).unwrap().contains("first line"));
        assert_eq!(fs::read_to_string(&log).unwrap().trim(), "second line");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn timestamp_has_expected_format() {
        let ts = local_timestamp();
        assert_eq!(ts.len(), 23);
        assert_eq!(&ts[4..5], "-");
        assert_eq!(&ts[7..8], "-");
        assert_eq!(&ts[10..11], " ");
        assert_eq!(&ts[13..14], ":");
        assert_eq!(&ts[16..17], ":");
        assert_eq!(&ts[19..20], ".");
    }
}
