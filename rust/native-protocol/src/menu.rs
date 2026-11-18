pub const RESIDENT_TRAY_CLASS: &str = "WeaselRust.ResidentTray";
pub const SHOW_TRAY_MENU: u32 = 0x8002; // WM_APP + 2

pub enum MenuEntry {
    Separator,
    Command {
        id: u32,
        text: &'static str,
        argument: &'static str,
    },
}

// Labels, access keys, and IDs match IDR_MENU_POPUP_HANT.
pub const MENU: [MenuEntry; 16] = {
    use MenuEntry::{Command, Separator};

    [
        Command {
            id: 40008,
            text: "輸入法設定 (&S)",
            argument: "--settings",
        },
        Command {
            id: 40010,
            text: "用戶詞典管理 (&D)",
            argument: "--dictionary",
        },
        Command {
            id: 40012,
            text: "用戶資料同步 (&N)",
            argument: "--sync",
        },
        Separator,
        Command {
            id: 40007,
            text: "用戶文件夾 (&C)",
            argument: "--open-user-data",
        },
        Command {
            id: 40006,
            text: "程序文件夾 (&P)",
            argument: "--open-program",
        },
        Command {
            id: 40016,
            text: "日誌文件夾 (&L)",
            argument: "--open-logs",
        },
        Separator,
        Command {
            id: 40009,
            text: "幫助文檔 (&H)",
            argument: "--help-page",
        },
        Command {
            id: 40004,
            text: "參加討論 (&J)",
            argument: "--discuss",
        },
        Separator,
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
            text: "重啓算法服務 (&E)",
            argument: "--restart",
        },
        Command {
            id: 40001,
            text: "退出算法服務 (&Q)",
            argument: "--exit",
        },
    ]
};
