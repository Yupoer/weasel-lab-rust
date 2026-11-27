use std::path::PathBuf;

pub const RESIDENT_TRAY_CLASS: &str = "WeaselRust.ResidentTray";
pub const SHOW_TRAY_MENU: u32 = 0x8002; // WM_APP + 2
pub const TOGGLE_AUTO_UPDATE: &str = "--toggle-auto-update";

pub enum MenuEntry {
    Separator,
    Command {
        id: u32,
        text: &'static str,
        argument: &'static str,
    },
    /// A command shown with a check mark while `checked` returns true.
    Check {
        id: u32,
        text: &'static str,
        argument: &'static str,
        checked: fn() -> bool,
    },
}

impl MenuEntry {
    /// The id, label, argument, and check state of a selectable entry.
    pub fn item(&self) -> Option<(u32, &'static str, &'static str, bool)> {
        match *self {
            Self::Separator => None,
            Self::Command { id, text, argument } => Some((id, text, argument, false)),
            Self::Check {
                id,
                text,
                argument,
                checked,
            } => Some((id, text, argument, checked())),
        }
    }
}

/// The per-user marker that turns sign-in auto-update off. auto-update.ps1 reads the same path.
pub fn auto_update_disabled_marker() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join(r"WeaselRustLab\auto-update-disabled"))
}

pub fn auto_update_enabled() -> bool {
    auto_update_disabled_marker().is_some_and(|marker| !marker.exists())
}

// Access keys and the IDs of the original entries match IDR_MENU_POPUP_HANT.
pub const MENU: [MenuEntry; 14] = {
    use MenuEntry::{Check, Command, Separator};

    [
        Command {
            id: 40008,
            text: "輸入法設定 (&S)",
            argument: "--settings",
        },
        Command {
            id: 40010,
            text: "使用者詞庫管理 (&D)",
            argument: "--dictionary",
        },
        Command {
            id: 40012,
            text: "使用者資料同步 (&N)",
            argument: "--sync",
        },
        Separator,
        Command {
            id: 40007,
            text: "使用者資料夾 (&C)",
            argument: "--open-user-data",
        },
        Command {
            id: 40006,
            text: "程式資料夾 (&P)",
            argument: "--open-program",
        },
        Command {
            id: 40016,
            text: "Log 資料夾 (&L)",
            argument: "--open-logs",
        },
        Separator,
        Check {
            id: 40017,
            text: "自動更新 (&A)",
            argument: TOGGLE_AUTO_UPDATE,
            checked: auto_update_enabled,
        },
        Command {
            id: 40003,
            text: "檢查新版本 (&U)",
            argument: "--check-update",
        },
        Command {
            id: 40002,
            text: "重新部署 (&R)",
            argument: "--redeploy",
        },
        Separator,
        Command {
            id: 40015,
            text: "重新啟動輸入法服務 (&E)",
            argument: "--restart",
        },
        Command {
            id: 40001,
            text: "結束輸入法服務 (&Q)",
            argument: "--exit",
        },
    ]
};
