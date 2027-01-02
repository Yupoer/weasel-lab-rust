use serde::{Deserialize, Serialize};
use std::io;
use std::ops::Range;

pub mod menu;
pub mod update;

pub const MAX_MESSAGE: usize = 64 * 1024;
pub const TIP_CLSID: u128 = 0x60d6a742_de98_458d_979a_dceff2207b8d;
pub const TIP_PROFILE: u128 = 0x588ffc69_1e4c_4e11_9142_82c6594d1051;
pub const LANGID: u16 = 0x0404;
pub const PROFILE_NAME: &str = "小狼毫 Rust";

#[derive(Debug, Serialize, Deserialize)]
pub enum Request {
    Open {
        application: String,
    },
    Key {
        keysym: i32,
        modifiers: i32,
    },
    Select {
        index: usize,
    },
    Page {
        backward: bool,
    },
    Disarm,
    Clear,
    Control {
        user_directory: String,
        action: ControlAction,
    },
}

#[derive(Debug, Serialize, Deserialize)]
pub enum Reply {
    Input(Frame),
    Control(ControlResult),
    Error(String),
}

#[derive(Debug, Serialize, Deserialize)]
pub enum ControlAction {
    Ready,
    Redeploy,
    DeployAppearance,
    DeploySchemaList,
    PublishSchemaBuild { stage_id: u64 },
    Sync,
    Stop,
    Dictionary(DictionaryAction),
}

#[derive(Debug, Serialize, Deserialize)]
pub enum DictionaryAction {
    List,
    Backup { dictionary: String },
    Restore { path: String },
    Export { dictionary: String, path: String },
    Import { dictionary: String, path: String },
}

#[derive(Debug, Serialize, Deserialize)]
pub enum ControlResult {
    Done,
    Ready { pid: u32 },
    Stopping { pid: u32 },
    DictionaryNames(Vec<String>),
    File(String),
    Entries(u32),
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Frame {
    pub handled: bool,
    pub ascii_mode: bool,
    pub commit: Option<String>,
    pub composition: Option<Composition>,
    pub menu: Option<Menu>,
    #[serde(default)]
    pub colors: PanelColors,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Composition {
    pub preedit: String,
    // Byte offset in UTF-8, verified once as the reply crosses the pipe.
    pub caret: usize,
    #[serde(default)]
    pub selection: Range<usize>,
    #[serde(default)]
    pub inline: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Candidate {
    #[serde(default)]
    pub label: String,
    pub text: String,
    pub comment: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Menu {
    pub number: usize,
    pub highlight: usize,
    pub is_last: bool,
    pub candidates: Vec<Candidate>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PanelColors {
    pub background: u32,
    pub border: u32,
    pub preedit: u32,
    pub selected_preedit: u32,
    pub preedit_highlight: u32,
    pub candidate: u32,
    pub label: u32,
    pub comment: u32,
    pub selected_candidate: u32,
    pub selected_label: u32,
    pub selected_comment: u32,
    pub candidate_highlight: u32,
}

impl Default for PanelColors {
    fn default() -> Self {
        Self {
            background: 0xdedede,
            border: 0xdedede,
            preedit: 0,
            selected_preedit: 0x230dc3,
            preedit_highlight: 0xffffff,
            candidate: 0,
            label: 0,
            comment: 0,
            selected_candidate: 0xffffff,
            selected_label: 0xffffff,
            selected_comment: 0xffffff,
            candidate_highlight: 0x230dc3,
        }
    }
}

pub fn encode(message: &impl Serialize) -> io::Result<Vec<u8>> {
    let bytes = serde_json::to_vec(message).map_err(io::Error::other)?;
    if bytes.len() > MAX_MESSAGE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "named pipe message too large",
        ));
    }
    Ok(bytes)
}

pub fn decode_request(bytes: &[u8]) -> io::Result<Request> {
    serde_json::from_slice(bytes).map_err(io::Error::other)
}

pub fn decode_reply(bytes: &[u8]) -> io::Result<Reply> {
    let message = serde_json::from_slice(bytes).map_err(io::Error::other)?;
    if let Reply::Input(frame) = &message {
        if let Some(composition) = &frame.composition
            && (composition.selection.start > composition.selection.end
                || [
                    composition.caret,
                    composition.selection.start,
                    composition.selection.end,
                ]
                .into_iter()
                .any(|offset| !composition.preedit.is_char_boundary(offset)))
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid UTF-8 composition offsets",
            ));
        }
        if let Some(menu) = &frame.menu
            && menu.highlight >= menu.candidates.len()
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid candidate selection",
            ));
        }
    }
    Ok(message)
}

#[cfg(windows)]
pub fn pipe_name() -> io::Result<Vec<u16>> {
    use windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId;
    use windows_sys::Win32::System::WindowsProgramming::GetUserNameW;

    let mut user = [0u16; 257];
    let mut units = user.len() as u32;
    let mut session = 0;
    if unsafe { GetUserNameW(user.as_mut_ptr(), &mut units) } == 0
        || unsafe { ProcessIdToSessionId(std::process::id(), &mut session) } == 0
    {
        return Err(io::Error::last_os_error());
    }
    let user = String::from_utf16_lossy(&user[..units as usize - 1]).to_lowercase();
    // Tests run their own server next to the signed-in user's and select it with a suffix.
    let suffix = std::env::var("WEASEL_RUST_PIPE_SUFFIX")
        .map(|suffix| format!(".{suffix}"))
        .unwrap_or_default();
    Ok(format!(r"\\.\pipe\WeaselRust.v1.{session}.{user}{suffix}")
        .encode_utf16()
        .chain([0])
        .collect())
}

/// Builds the session-local mutex name shared by the server and TIP clients for a given pipe.
pub fn instance_mutex_name(pipe_name: &[u16], role: &str) -> Vec<u16> {
    let raw = String::from_utf16_lossy(pipe_name.strip_suffix(&[0]).unwrap_or(pipe_name));
    let suffix = raw
        .strip_prefix(r"\\.\pipe\")
        .unwrap_or(&raw)
        .replace('\\', "_");
    format!(r"Local\{suffix}.{role}")
        .encode_utf16()
        .chain([0])
        .collect()
}

#[cfg(test)]
mod tests {
    use super::instance_mutex_name;

    #[test]
    fn instance_mutex_name_strips_pipe_prefix_and_nul() {
        let pipe: Vec<u16> = r"\\.\pipe\WeaselRust.v1.1.user"
            .encode_utf16()
            .chain([0])
            .collect();
        let mutex = instance_mutex_name(&pipe, "Instance");
        assert_eq!(mutex.last(), Some(&0));
        assert_eq!(
            String::from_utf16_lossy(&mutex[..mutex.len() - 1]),
            r"Local\WeaselRust.v1.1.user.Instance"
        );
    }
}
