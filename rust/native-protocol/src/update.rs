use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

/// An in-progress update older than this is treated as stale/abandoned so the bar does not stick.
const IN_PROGRESS_FRESH_SECS: u64 = 15 * 60;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateState {
    pub phase: String,
    pub percent: i32,
    pub message: String,
    #[serde(default)]
    pub installed_commit: String,
    #[serde(default)]
    pub installed_short: String,
    #[serde(default)]
    pub remote_commit: String,
    #[serde(default)]
    pub remote_short: String,
    #[serde(default)]
    pub behind: u32,
    #[serde(default)]
    pub branch: String,
    #[serde(default)]
    pub updated_at: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsUpdateView {
    pub status_text: String,
    pub progress_percent: Option<u32>,
    pub button_text: &'static str,
    pub button_enabled: bool,
    pub button_action: &'static str,
}

impl UpdateState {
    pub fn state_path() -> Option<PathBuf> {
        let local = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join(r"AppData\Local"))
            })?;
        Some(local.join(r"WeaselRustLab\update-state.json"))
    }

    pub fn read_installed() -> Option<Self> {
        let path = Self::state_path()?;
        let raw = std::fs::read_to_string(path).ok()?;
        let trimmed = raw.trim_start_matches('\u{feff}');
        serde_json::from_str(trimmed).ok()
    }

    pub fn write_installed(&self) -> std::io::Result<()> {
        let path = Self::state_path()
            .ok_or_else(|| std::io::Error::other("LOCALAPPDATA unavailable"))?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        std::fs::write(path, json)
    }

    pub fn now_unix_secs() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    }

    pub fn is_in_progress_at(&self, now_secs: u64) -> bool {
        if !matches!(self.phase.as_str(), "checking" | "updating") {
            return false;
        }
        if !(0..100).contains(&self.percent) {
            return false;
        }
        self.updated_at == 0 || now_secs.saturating_sub(self.updated_at) <= IN_PROGRESS_FRESH_SECS
    }

    pub fn is_in_progress(&self) -> bool {
        self.is_in_progress_at(Self::now_unix_secs())
    }

    pub fn has_available_update(&self) -> bool {
        self.phase == "available" && self.behind > 0
    }

    pub fn branch_label(&self) -> &str {
        if self.branch.is_empty() {
            "main"
        } else {
            &self.branch
        }
    }

    pub fn menu_item_at(state: Option<&Self>, now_secs: u64) -> (String, &'static str) {
        if let Some(state) = state {
            if state.has_available_update() {
                return (
                    format!("更新到最新版本（落後 {} 個版本）(&U)", state.behind),
                    "--apply-update",
                );
            }
            if state.is_in_progress_at(now_secs) {
                let pct = state.percent.clamp(0, 99);
                return (format!("正在更新（{pct}%）(&U)"), "--settings");
            }
        }
        ("檢查更新 (&U)".to_owned(), "--check-update")
    }

    pub fn menu_item(state: Option<&Self>) -> (String, &'static str) {
        Self::menu_item_at(state, Self::now_unix_secs())
    }

    pub fn settings_view_at(
        state: Option<&Self>,
        fallback_commit: &str,
        now_secs: u64,
    ) -> SettingsUpdateView {
        let Some(state) = state else {
            return SettingsUpdateView {
                status_text: format!("目前版本 {fallback_commit}，登入時檢查並安裝新版本"),
                progress_percent: None,
                button_text: "檢查新版本",
                button_enabled: true,
                button_action: "--check-update",
            };
        };

        let branch = state.branch_label();
        let installed = if state.installed_short.is_empty() {
            fallback_commit
        } else {
            &state.installed_short
        };
        let remote = if state.remote_short.is_empty() {
            installed
        } else {
            &state.remote_short
        };

        if state.is_in_progress_at(now_secs) {
            let pct = state.percent.clamp(0, 99) as u32;
            let status_text = if state.message.starts_with(&format!("{pct}%")) {
                state.message.clone()
            } else {
                format!("{pct}% {}", state.message)
            };
            return SettingsUpdateView {
                status_text,
                progress_percent: Some(pct),
                button_text: "更新中…",
                button_enabled: false,
                button_action: "--check-update",
            };
        }

        if state.has_available_update() {
            return SettingsUpdateView {
                status_text: format!(
                    "目前 {installed}，落後 {branch} {} 個版本（最新 {remote}）",
                    state.behind
                ),
                progress_percent: None,
                button_text: "立即更新",
                button_enabled: true,
                button_action: "--apply-update",
            };
        }

        match state.phase.as_str() {
            "updated" => SettingsUpdateView {
                status_text: format!("已更新到最新版本（{remote}），落後 {branch} 0 個版本"),
                progress_percent: None,
                button_text: "檢查新版本",
                button_enabled: true,
                button_action: "--check-update",
            },
            "up_to_date" => SettingsUpdateView {
                status_text: format!("目前已是最新版（{installed}），落後 {branch} 0 個版本"),
                progress_percent: None,
                button_text: "檢查新版本",
                button_enabled: true,
                button_action: "--check-update",
            },
            "failed" => SettingsUpdateView {
                status_text: if state.message.is_empty() {
                    format!("更新失敗（目前 {installed}）")
                } else {
                    state.message.clone()
                },
                progress_percent: None,
                button_text: "檢查新版本",
                button_enabled: true,
                button_action: "--check-update",
            },
            _ => SettingsUpdateView {
                status_text: format!("目前版本 {installed}，登入時檢查並安裝新版本"),
                progress_percent: None,
                button_text: "檢查新版本",
                button_enabled: true,
                button_action: "--check-update",
            },
        }
    }

    pub fn settings_view(state: Option<&Self>, fallback_commit: &str) -> SettingsUpdateView {
        Self::settings_view_at(state, fallback_commit, Self::now_unix_secs())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(phase: &str, percent: i32, behind: u32, updated_at: u64) -> UpdateState {
        UpdateState {
            phase: phase.into(),
            percent,
            message: "建置中…".into(),
            installed_commit: "1111111aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into(),
            installed_short: "1111111".into(),
            remote_commit: "2222222bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb".into(),
            remote_short: "2222222".into(),
            behind,
            branch: "main".into(),
            updated_at,
        }
    }

    #[test]
    fn available_update_shows_version_behind_and_switches_menu_and_button() {
        let state = sample("available", 100, 3, 1000);
        let view = UpdateState::settings_view_at(Some(&state), "1111111", 1010);
        assert_eq!(view.progress_percent, None);
        assert!(view.status_text.contains("1111111"));
        assert!(view.status_text.contains("落後 main 3 個版本"));
        assert!(view.status_text.contains("2222222"));
        assert_eq!(view.button_text, "立即更新");
        assert_eq!(view.button_action, "--apply-update");

        let (label, arg) = UpdateState::menu_item_at(Some(&state), 1010);
        assert!(label.contains("更新到最新版本（落後 3 個版本）"));
        assert_eq!(arg, "--apply-update");
    }

    #[test]
    fn in_progress_shows_percentage_and_bar_then_hides_when_updated() {
        let running = sample("updating", 42, 2, 1000);
        let view = UpdateState::settings_view_at(Some(&running), "1111111", 1010);
        assert_eq!(view.progress_percent, Some(42));
        assert!(view.status_text.starts_with("42% "));
        assert!(!view.button_enabled);

        let done = sample("updated", 100, 0, 1050);
        let done_view = UpdateState::settings_view_at(Some(&done), "2222222", 1060);
        assert_eq!(done_view.progress_percent, None);
        assert!(done_view.status_text.contains("2222222"));
        assert!(done_view.button_enabled);
        let (label, arg) = UpdateState::menu_item_at(Some(&done), 1060);
        assert_eq!(label, "檢查更新 (&U)");
        assert_eq!(arg, "--check-update");
    }

    #[test]
    fn stale_in_progress_hides_progress_bar() {
        let stale = sample("updating", 35, 1, 1000);
        let view = UpdateState::settings_view_at(Some(&stale), "1111111", 1000 + 3600);
        assert_eq!(view.progress_percent, None);
        assert!(view.button_enabled);
    }
}
