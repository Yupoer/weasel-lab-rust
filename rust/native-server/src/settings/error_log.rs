use std::fs::{self, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

const MAX_DISPLAY_LINES: usize = 500;
const MAX_DISPLAY_BYTES: usize = 128 * 1024;

pub(crate) struct ErrorLogSnapshot {
    pub(crate) summary: String,
    pub(crate) body: String,
    pub(crate) has_entries: bool,
}

#[derive(Clone, Copy)]
struct Source<'a> {
    label: &'a str,
    prefix: &'a str,
    path: &'a Path,
}

struct Entry {
    sort_key: String,
    source_order: usize,
    line_index: usize,
    text: String,
}

/// Resolves the active log directory plus optional LocalLow fallback for installed sessions.
pub(crate) fn log_locations(config_user: &Path) -> (PathBuf, Option<PathBuf>) {
    let installed_root = crate::data::installed_root().ok();
    let is_installed = installed_root.as_ref().is_some_and(|root| {
        config_user
            .parent()
            .is_some_and(|parent| parent.as_os_str().eq_ignore_ascii_case(root.as_os_str()))
    });
    let primary = if is_installed {
        crate::control::installed_logs().unwrap_or_else(|_| {
            config_user
                .parent()
                .map_or_else(|| PathBuf::from("logs"), |root| root.join("logs"))
        })
    } else {
        config_user
            .parent()
            .map_or_else(|| PathBuf::from("logs"), |root| root.join("logs"))
    };
    let local_low = is_installed
        .then(|| std::env::var_os("USERPROFILE"))
        .flatten()
        .map(|profile| PathBuf::from(profile).join(r"AppData\LocalLow\WeaselRustLab\logs"));
    (primary, local_low)
}

pub(crate) fn load(primary_dir: &Path, local_low_dir: Option<&Path>) -> ErrorLogSnapshot {
    let primary_tip = primary_dir.join("tip-errors.log");
    let server_err = primary_dir.join("server.stderr");
    let local_low_tip = local_low_dir.map(|dir| dir.join("tip-errors.log"));

    let mut sources = vec![
        Source {
            label: "tip-errors.log",
            prefix: "",
            path: &primary_tip,
        },
        Source {
            label: "server.stderr",
            prefix: "[server] ",
            path: &server_err,
        },
    ];
    if let Some(ref path) = local_low_tip {
        sources.push(Source {
            label: "LocalLow/tip-errors.log",
            prefix: "[LocalLow] ",
            path,
        });
    }

    let mut entries = Vec::new();
    let mut active_sources = Vec::new();
    for (source_order, source) in sources.iter().enumerate() {
        let Ok(bytes) = fs::read(source.path) else {
            continue;
        };
        if bytes.is_empty() {
            continue;
        }
        let content = String::from_utf8_lossy(&bytes);
        let mut count = 0usize;
        let mut last_ts = String::new();
        for (line_index, raw) in content.lines().enumerate() {
            let trimmed = raw.trim_end_matches('\r');
            if trimmed.trim().is_empty() {
                continue;
            }
            if let Some(ts) = leading_timestamp(trimmed) {
                last_ts = ts.to_owned();
            }
            let text = if source.prefix.is_empty() {
                trimmed.to_owned()
            } else {
                format!("{}{trimmed}", source.prefix)
            };
            entries.push(Entry {
                sort_key: last_ts.clone(),
                source_order,
                line_index,
                text,
            });
            count += 1;
        }
        if count > 0 {
            active_sources.push(source.label);
        }
    }

    if entries.is_empty() {
        return ErrorLogSnapshot {
            summary: "目前沒有錯誤記錄。".to_owned(),
            body: "（目前沒有錯誤記錄）".to_owned(),
            has_entries: false,
        };
    }

    entries.sort_by(|a, b| {
        a.sort_key
            .cmp(&b.sort_key)
            .then_with(|| a.source_order.cmp(&b.source_order))
            .then_with(|| a.line_index.cmp(&b.line_index))
    });

    let total = entries.len();
    let start = total.saturating_sub(MAX_DISPLAY_LINES);
    let mut selected = &entries[start..];

    // Also enforce byte cap from the newest end so the Win32 Edit control stays responsive.
    let mut bytes_used = 0usize;
    let mut keep_from = selected.len();
    for (index, entry) in selected.iter().enumerate().rev() {
        let addition = entry.text.len() + 2;
        if keep_from < selected.len() && bytes_used + addition > MAX_DISPLAY_BYTES {
            break;
        }
        bytes_used += addition;
        keep_from = index;
    }
    selected = &selected[keep_from..];

    let shown = selected.len();
    let sources_text = active_sources.join("、");
    let summary = if shown < total {
        format!("顯示最近 {shown}／{total} 筆錯誤記錄（{sources_text}）")
    } else {
        format!("共 {total} 筆錯誤記錄（{sources_text}）")
    };

    let mut body = String::with_capacity(bytes_used);
    for (index, entry) in selected.iter().enumerate() {
        if index > 0 {
            body.push_str("\r\n");
        }
        body.push_str(&entry.text);
    }

    ErrorLogSnapshot {
        summary,
        body,
        has_entries: true,
    }
}

/// Clears TIP error logs and truncates `server.stderr` (which may stay open by the server).
pub(crate) fn clear(primary_dir: &Path, local_low_dir: Option<&Path>) -> io::Result<()> {
    let mut first_error = None;
    for path in [
        primary_dir.join("tip-errors.log"),
        primary_dir.join("tip-errors.old.log"),
    ] {
        if let Err(error) = clear_file(&path, false)
            && first_error.is_none()
        {
            first_error = Some(error);
        }
    }
    if let Err(error) = clear_file(&primary_dir.join("server.stderr"), true)
        && first_error.is_none()
    {
        first_error = Some(error);
    }
    if let Some(dir) = local_low_dir {
        for path in [dir.join("tip-errors.log"), dir.join("tip-errors.old.log")] {
            if let Err(error) = clear_file(&path, false)
                && first_error.is_none()
            {
                first_error = Some(error);
            }
        }
    }
    match first_error {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

fn clear_file(path: &Path, truncate_only: bool) -> io::Result<()> {
    if !path.exists() {
        return Ok(());
    }
    if !truncate_only && fs::remove_file(path).is_ok() {
        return Ok(());
    }
    OpenOptions::new().write(true).truncate(true).open(path)?;
    Ok(())
}

/// Extracts `YYYY-MM-DD HH:MM:SS.mmm` from a line starting with `[YYYY-MM-DD HH:MM:SS.mmm]`.
fn leading_timestamp(line: &str) -> Option<&str> {
    let rest = line.strip_prefix('[')?;
    let (ts, _) = rest.split_once(']')?;
    let b = ts.as_bytes();
    if b.len() == 23
        && b[4] == b'-'
        && b[7] == b'-'
        && b[10] == b' '
        && b[13] == b':'
        && b[16] == b':'
        && b[19] == b'.'
    {
        Some(ts)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "weasel-error-log-{tag}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn empty_logs_report_clean_state() {
        let dir = temp_dir("empty");
        let snapshot = load(&dir, None);
        assert!(!snapshot.has_entries);
        assert_eq!(snapshot.summary, "目前沒有錯誤記錄。");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn merges_tip_and_server_logs_chronologically_and_clears() {
        let primary = temp_dir("merge-primary");
        let low = temp_dir("merge-low");
        fs::write(
            primary.join("tip-errors.log"),
            "[2026-12-28 01:00:02.000] tip second\n[2026-12-28 01:00:05.000] tip third\n",
        )
        .unwrap();
        fs::write(
            primary.join("server.stderr"),
            "[2026-12-28 01:00:03.500] server middle\n",
        )
        .unwrap();
        fs::write(
            low.join("tip-errors.log"),
            "[2026-12-28 01:00:01.000] low first\n",
        )
        .unwrap();

        let snapshot = load(&primary, Some(&low));
        assert!(snapshot.has_entries);
        let lines: Vec<_> = snapshot.body.split("\r\n").collect();
        assert_eq!(
            lines,
            vec![
                "[LocalLow] [2026-12-28 01:00:01.000] low first",
                "[2026-12-28 01:00:02.000] tip second",
                "[server] [2026-12-28 01:00:03.500] server middle",
                "[2026-12-28 01:00:05.000] tip third",
            ]
        );
        assert!(snapshot.summary.contains("共 4 筆"));

        clear(&primary, Some(&low)).unwrap();
        let after = load(&primary, Some(&low));
        assert!(!after.has_entries);

        let _ = fs::remove_dir_all(&primary);
        let _ = fs::remove_dir_all(&low);
    }
}
