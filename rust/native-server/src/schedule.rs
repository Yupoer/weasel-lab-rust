//! The daily update run of an installation that updates itself from published releases.
//! It lives in the signed-in user's server, so changing the hour needs no administrator permission.

use std::fs;
use std::io;
use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use windows_sys::Win32::System::SystemInformation::GetLocalTime;

use crate::control;
use crate::data::installed_root;

pub(crate) const DEFAULT_HOUR: u16 = 12;

fn user_file(name: &str) -> io::Result<PathBuf> {
    Ok(installed_root()?.with_file_name(name))
}

/// The hour of day the user picked on the settings page.
pub(crate) fn hour() -> u16 {
    user_file("update-hour")
        .and_then(fs::read_to_string)
        .ok()
        .and_then(|text| text.trim().parse().ok())
        .filter(|hour| *hour < 24)
        .unwrap_or(DEFAULT_HOUR)
}

pub(crate) fn set_hour(hour: u16) -> io::Result<()> {
    fs::write(user_file("update-hour")?, hour.to_string())
}

/// Once a day, at the picked hour or as soon after it as the computer is on.
fn due(hour_now: u16, picked: u16, today: &str, last_run: &str) -> bool {
    hour_now >= picked && last_run != today
}

/// Runs one update script action and reports whether it succeeded.
fn run(action: &str) -> bool {
    control::release_update(action)
        .and_then(|mut child| child.wait())
        .is_ok_and(|status| status.success())
}

pub(crate) fn start() -> io::Result<()> {
    thread::Builder::new()
        .name("update-schedule".into())
        .spawn(|| {
            let mut first = true;
            loop {
                // Sign-in is busy, and the network may not be up yet.
                thread::sleep(Duration::from_secs(60));
                let mut now = unsafe { std::mem::zeroed() };
                unsafe { GetLocalTime(&mut now) };
                let today = format!("{:04}-{:02}-{:02}", now.wYear, now.wMonth, now.wDay);
                let Ok(stamp) = user_file("update-last-run") else {
                    continue;
                };
                let last_run = fs::read_to_string(&stamp).unwrap_or_default();
                if due(now.wHour, hour(), &today, last_run.trim()) {
                    if run("auto") {
                        let _ = fs::write(&stamp, &today);
                    } else {
                        thread::sleep(Duration::from_secs(30 * 60));
                    }
                } else if first {
                    // So the menu and the settings page know of a new release right after sign-in.
                    run("check");
                }
                first = false;
            }
        })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::due;

    #[test]
    fn runs_once_a_day_from_the_picked_hour() {
        assert!(!due(11, 12, "2026-12-29", "2026-12-28"));
        assert!(due(12, 12, "2026-12-29", "2026-12-28"));
        // The computer was off at noon.
        assert!(due(20, 12, "2026-12-29", ""));
        assert!(!due(13, 12, "2026-12-29", "2026-12-29"));
    }
}
