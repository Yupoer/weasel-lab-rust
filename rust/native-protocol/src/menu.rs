use crate::update::UpdateState;

pub const RESIDENT_TRAY_CLASS: &str = "WeaselRust.ResidentTray";
pub const SHOW_TRAY_MENU: u32 = 0x8002; // WM_APP + 2
/// Each TIP's input indicator owns a message-only window of this class. Whoever runs a deploy
/// posts DEPLOY_STATUS to all of them, with one of the DEPLOY_* values as WPARAM.
pub const DEPLOY_STATUS_CLASS: &str = "WeaselRust.DeployStatus";
pub const DEPLOY_STATUS: u32 = 0x8003; // WM_APP + 3
pub const DEPLOY_RUNNING: usize = 1;
pub const DEPLOY_DONE: usize = 2;
pub const DEPLOY_FAILED: usize = 3;

pub const UPDATE_MENU_ID: u32 = 40016;

pub enum MenuEntry {
    Separator,
    Command {
        id: u32,
        text: &'static str,
        argument: &'static str,
    },
    DynamicUpdate {
        id: u32,
    },
}

pub enum ResolvedMenuEntry {
    Separator,
    Command {
        id: u32,
        text: String,
        argument: &'static str,
    },
}

// Right-click menu keeps only frequent daily actions (settings, redeploy, and dynamic update).
// Emergency service restart lives in Settings -> 維護; CLI --restart/--exit remain for scripts.
pub const MENU: [MenuEntry; 4] = {
    use MenuEntry::{Command, DynamicUpdate, Separator};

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
        DynamicUpdate { id: UPDATE_MENU_ID },
    ]
};

pub fn resolve_menu(state: Option<&UpdateState>) -> Vec<ResolvedMenuEntry> {
    MENU.iter()
        .map(|entry| match entry {
            MenuEntry::Separator => ResolvedMenuEntry::Separator,
            MenuEntry::Command { id, text, argument } => ResolvedMenuEntry::Command {
                id: *id,
                text: (*text).to_owned(),
                argument,
            },
            MenuEntry::DynamicUpdate { id } => {
                let (text, argument) = UpdateState::menu_item(state);
                ResolvedMenuEntry::Command {
                    id: *id,
                    text,
                    argument,
                }
            }
        })
        .collect()
}
