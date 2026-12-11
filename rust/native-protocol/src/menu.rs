pub const RESIDENT_TRAY_CLASS: &str = "WeaselRust.ResidentTray";
pub const SHOW_TRAY_MENU: u32 = 0x8002; // WM_APP + 2
/// Each TIP's input indicator owns a message-only window of this class. Whoever runs a deploy
/// posts DEPLOY_STATUS to all of them, with one of the DEPLOY_* values as WPARAM.
pub const DEPLOY_STATUS_CLASS: &str = "WeaselRust.DeployStatus";
pub const DEPLOY_STATUS: u32 = 0x8003; // WM_APP + 3
pub const DEPLOY_RUNNING: usize = 1;
pub const DEPLOY_DONE: usize = 2;
pub const DEPLOY_FAILED: usize = 3;

pub enum MenuEntry {
    Separator,
    Command {
        id: u32,
        text: &'static str,
        argument: &'static str,
    },
}

// Labels, access keys, and IDs match IDR_MENU_POPUP_HANT. Folders, sync, the user dictionary, and
// updates live on the settings window's 維護 page.
pub const MENU: [MenuEntry; 5] = {
    use MenuEntry::{Command, Separator};

    [
        Command {
            id: 40008,
            text: "輸入法設定 (&S)",
            argument: "--settings",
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
