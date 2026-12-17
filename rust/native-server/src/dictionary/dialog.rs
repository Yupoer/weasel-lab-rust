use super::{StagedFile, invalid, split_snapshots};
use crate::layout::{
    Edge::{End, Half, Start},
    Layout, Rule,
};
use crate::{control, data};
use std::cell::OnceCell;
use std::{fs, io};
use std::path::Path;
use weasel_native_protocol::{ControlAction, ControlResult, DictionaryAction};
use windows_sys::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::Dialogs::{
    CommDlgExtendedError, GetOpenFileNameW, GetSaveFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST,
    OFN_HIDEREADONLY, OFN_NOCHANGEDIR, OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BN_CLICKED, DialogBoxParamW, EndDialog, GWLP_USERDATA, GetDlgItem, GetWindowLongPtrW, IDCANCEL,
    LB_ADDSTRING, LB_GETCOUNT, LB_GETCURSEL, LB_GETTEXT, LB_GETTEXTLEN, LB_RESETCONTENT, LBN_SELCHANGE,
    MB_ICONERROR, MB_ICONINFORMATION, MB_OK, MessageBoxW, SendDlgItemMessageW, SetWindowLongPtrW,
    WM_CLOSE, WM_COMMAND, WM_GETMINMAXINFO, WM_INITDIALOG, WM_SIZE,
};
use windows_sys::w;

const DICTIONARY_DIALOG: usize = 132;
const DICTIONARY_LIST: i32 = 1007;
const BACKUP: i32 = 1008;
const RESTORE: i32 = 1009;
const EXPORT: i32 = 1010;
const IMPORT: i32 = 1011;
const SNAPSHOT_NOTE: i32 = 4101;
const TSV_NOTE: i32 = 4102;
const SNAPSHOT_TITLE: i32 = 4103;
const TSV_TITLE: i32 = 4104;

const RESIZE: &[Rule] = &[
    Rule::new(SNAPSHOT_TITLE, [Start, End], [Start, Start]),
    Rule::new(SNAPSHOT_NOTE, [Start, End], [Start, Start]),
    Rule::new(TSV_TITLE, [Start, End], [Start, Start]),
    Rule::new(TSV_NOTE, [Start, End], [Start, Start]),
    Rule::new(DICTIONARY_LIST, [Start, Half], [Start, End]),
    Rule::new(EXPORT, [Half, Half], [Start, Start]),
    Rule::new(IMPORT, [Half, Half], [Start, Start]),
];

pub(crate) fn show(config: &data::Config) -> io::Result<()> {
    let state = DialogState {
        config,
        names: list(config)?,
        layout: OnceCell::new(),
    };
    let module = unsafe { GetModuleHandleW(std::ptr::null()) };
    if module.is_null() {
        return Err(io::Error::last_os_error());
    }
    let result = unsafe {
        DialogBoxParamW(
            module,
            DICTIONARY_DIALOG as *const u16,
            std::ptr::null_mut(),
            Some(dialog_proc),
            &state as *const DialogState<'_> as LPARAM,
        )
    };
    if result == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

struct DialogState<'a> {
    config: &'a data::Config,
    names: Vec<String>,
    layout: OnceCell<Layout>,
}

unsafe extern "system" fn dialog_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> isize {
    match message {
        WM_INITDIALOG => {
            unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, lparam) };
            let state = unsafe { &*(lparam as *const DialogState<'_>) };
            let ready = Layout::capture(hwnd, RESIZE).and_then(|layout| {
                state.layout.get_or_init(|| layout);
                populate(hwnd, &state.names)
            });
            if let Err(error) = ready {
                alert(hwnd, &error.to_string(), MB_ICONERROR);
                unsafe { EndDialog(hwnd, IDCANCEL as isize) };
            }
        }
        WM_GETMINMAXINFO | WM_SIZE => {
            let state = unsafe {
                (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const DialogState<'_>).as_ref()
            };
            return state
                .and_then(|state| state.layout.get())
                .is_some_and(|layout| unsafe { layout.handle(hwnd, message, lparam) })
                as isize;
        }
        WM_CLOSE => {
            unsafe { EndDialog(hwnd, IDCANCEL as isize) };
        }
        WM_COMMAND => {
            let id = (wparam & 0xffff) as i32;
            let event = (wparam >> 16) as u32;
            match (id, event) {
                (IDCANCEL, _) => {
                    unsafe { EndDialog(hwnd, IDCANCEL as isize) };
                }
                (DICTIONARY_LIST, LBN_SELCHANGE) => update_buttons(hwnd),
                (BACKUP | RESTORE | EXPORT | IMPORT, BN_CLICKED) => {
                    let state = unsafe {
                        &*(GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const DialogState<'_>)
                    };
                    if let Err(error) = handle_action(hwnd, state.config, id) {
                        alert(hwnd, &error.to_string(), MB_ICONERROR);
                    }
                }
                _ => return 0,
            }
        }
        _ => return 0,
    }
    1
}

fn list(config: &data::Config) -> io::Result<Vec<String>> {
    match control::call(config, ControlAction::Dictionary(DictionaryAction::List))? {
        ControlResult::DictionaryNames(names) => Ok(names),
        _ => Err(io::Error::other("未收到使用者詞庫清單")),
    }
}

fn populate(hwnd: HWND, names: &[String]) -> io::Result<()> {
    unsafe { SendDlgItemMessageW(hwnd, DICTIONARY_LIST, LB_RESETCONTENT, 0, 0) };
    for name in names {
        let text = wide(name);
        if unsafe {
            SendDlgItemMessageW(
                hwnd,
                DICTIONARY_LIST,
                LB_ADDSTRING,
                0,
                text.as_ptr() as LPARAM,
            )
        } < 0
        {
            return Err(io::Error::other("無法顯示使用者詞庫清單"));
        }
    }
    update_buttons(hwnd);
    Ok(())
}

fn update_buttons(hwnd: HWND) {
    let count = unsafe { SendDlgItemMessageW(hwnd, DICTIONARY_LIST, LB_GETCOUNT, 0, 0) };
    unsafe { EnableWindow(GetDlgItem(hwnd, BACKUP), i32::from(count > 0)) };
    let selected = unsafe { SendDlgItemMessageW(hwnd, DICTIONARY_LIST, LB_GETCURSEL, 0, 0) } >= 0;
    for id in [EXPORT, IMPORT] {
        unsafe { EnableWindow(GetDlgItem(hwnd, id), i32::from(selected)) };
    }
}

fn selection(hwnd: HWND) -> io::Result<String> {
    let missing = || invalid("請先在左側選擇使用者詞庫");
    let index = unsafe { SendDlgItemMessageW(hwnd, DICTIONARY_LIST, LB_GETCURSEL, 0, 0) };
    let index = usize::try_from(index).map_err(|_| missing())?;
    let size = unsafe { SendDlgItemMessageW(hwnd, DICTIONARY_LIST, LB_GETTEXTLEN, index, 0) };
    let size = usize::try_from(size).map_err(|_| missing())?;
    let mut label = vec![0; size + 1];
    let copied = unsafe {
        SendDlgItemMessageW(
            hwnd,
            DICTIONARY_LIST,
            LB_GETTEXT,
            index,
            label.as_mut_ptr() as LPARAM,
        )
    };
    let copied = usize::try_from(copied).map_err(|_| missing())?;
    String::from_utf16(&label[..copied]).map_err(io::Error::other)
}

fn handle_action(hwnd: HWND, config: &data::Config, id: i32) -> io::Result<()> {
    let call = |action| control::call(config, ControlAction::Dictionary(action));
    match id {
        BACKUP => {
            let names = list(config)?;
            let Some(path) = choose_file(hwnd, id, "小狼毫詞庫.txt")? else {
                return Ok(());
            };
            // The file is every dictionary's librime snapshot, one after another.
            let mut bundle = String::new();
            for dictionary in &names {
                let ControlResult::File(snapshot) = call(DictionaryAction::Backup {
                    dictionary: dictionary.clone(),
                })?
                else {
                    return Err(io::Error::other("未收到已匯出的快照路徑"));
                };
                let text = fs::read_to_string(snapshot)?;
                bundle.push_str(text.strip_prefix('\u{feff}').unwrap_or(&text));
                if !bundle.ends_with('\n') {
                    bundle.push_str("\r\n");
                }
            }
            fs::write(&path, bundle)?;
            alert(
                hwnd,
                &format!(
                    "已把 {} 個詞庫（{}）匯出成一個檔案：\n{path}\n\n到另一台電腦按「匯入詞庫檔」選這個檔案即可。",
                    names.len(),
                    names.join("、")
                ),
                MB_ICONINFORMATION,
            );
            reveal(Path::new(&path))?;
        }
        RESTORE => {
            let Some(path) = choose_file(hwnd, id, "")? else {
                return Ok(());
            };
            let text = fs::read_to_string(&path)?;
            let snapshots = split_snapshots(text.strip_prefix('\u{feff}').unwrap_or(&text));
            if snapshots.is_empty() {
                return Err(invalid(
                    "這個檔案不是詞庫檔。請選「匯出全部詞庫」產生的檔案或 .userdb.txt 詞庫快照；文字碼表請用下方的「匯入文字碼表」。",
                ));
            }
            for snapshot in &snapshots {
                let stage = StagedFile::new(&config.user, "import.userdb.txt")?;
                fs::write(&stage.0, snapshot)?;
                let path = stage
                    .0
                    .to_str()
                    .ok_or_else(|| invalid("無法使用詞庫暫存路徑"))?
                    .to_owned();
                if !matches!(
                    call(DictionaryAction::Restore { path })?,
                    ControlResult::Done
                ) {
                    return Err(io::Error::other("未確認詞庫匯入結果"));
                }
            }
            alert(
                hwnd,
                &format!(
                    "已匯入 {} 個詞庫。匯入是合併，原有的詞沒有被刪除。",
                    snapshots.len()
                ),
                MB_ICONINFORMATION,
            );
            populate(hwnd, &list(config)?)?;
        }
        EXPORT | IMPORT => {
            let dictionary = selection(hwnd)?;
            let suggested = format!("{dictionary}_export.txt");
            let Some(path) = choose_file(hwnd, id, &suggested)? else {
                return Ok(());
            };
            if id == EXPORT {
                let ControlResult::Entries(count) = call(DictionaryAction::Export {
                    dictionary,
                    path: path.clone(),
                })?
                else {
                    return Err(io::Error::other("未收到匯出的詞條數量"));
                };
                alert(
                    hwnd,
                    &format!("已匯出 {count} 筆詞條。"),
                    MB_ICONINFORMATION,
                );
                reveal(Path::new(&path))?;
            } else {
                let ControlResult::Entries(count) =
                    call(DictionaryAction::Import { dictionary, path })?
                else {
                    return Err(io::Error::other("未收到匯入的詞條數量"));
                };
                alert(
                    hwnd,
                    &format!("已匯入 {count} 筆詞條。"),
                    MB_ICONINFORMATION,
                );
            }
        }
        _ => unreachable!(),
    }
    Ok(())
}

fn choose_file(hwnd: HWND, id: i32, suggested: &str) -> io::Result<Option<String>> {
    let (title, filter, extension) = match id {
        BACKUP => (
            w!("匯出全部詞庫"),
            w!("小狼毫詞庫檔 (*.txt)\0*.txt\0"),
            w!("txt"),
        ),
        EXPORT => (
            w!("匯出文字碼表"),
            w!("文字碼表 (*.txt;*.tsv)\0*.txt;*.tsv\0"),
            w!("txt"),
        ),
        IMPORT => (
            w!("匯入文字碼表"),
            w!("文字碼表 (*.txt;*.tsv)\0*.txt;*.tsv\0"),
            w!("txt"),
        ),
        RESTORE => (
            w!("匯入詞庫檔"),
            w!("小狼毫詞庫檔 (*.txt)\0*.txt\0"),
            std::ptr::null(),
        ),
        _ => unreachable!(),
    };
    let mut path = vec![0u16; 32_768];
    let filename = wide(suggested);
    path[..filename.len()].copy_from_slice(&filename);
    let mut info = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: hwnd,
        lpstrFile: path.as_mut_ptr(),
        nMaxFile: path.len() as u32,
        lpstrFilter: filter,
        nFilterIndex: 1,
        lpstrTitle: title,
        lpstrDefExt: extension,
        Flags: OFN_EXPLORER
            | OFN_NOCHANGEDIR
            | OFN_HIDEREADONLY
            | OFN_PATHMUSTEXIST
            | if matches!(id, BACKUP | EXPORT) {
                OFN_OVERWRITEPROMPT
            } else {
                OFN_FILEMUSTEXIST
            },
        ..Default::default()
    };
    let selected = unsafe {
        if matches!(id, BACKUP | EXPORT) {
            GetSaveFileNameW(&mut info)
        } else {
            GetOpenFileNameW(&mut info)
        }
    };
    if selected == 0 {
        let error = unsafe { CommDlgExtendedError() };
        return match error {
            0 => Ok(None),
            _ => Err(io::Error::other(format!(
                "無法開啟檔案對話框（{error:#x}）"
            ))),
        };
    }
    let length = path
        .iter()
        .position(|&ch| ch == 0)
        .expect("Windows returns a terminated path");
    String::from_utf16(&path[..length])
        .map(Some)
        .map_err(io::Error::other)
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain([0]).collect()
}

fn alert(hwnd: HWND, message: &str, icon: u32) {
    let text = wide(message);
    unsafe { MessageBoxW(hwnd, text.as_ptr(), w!("小狼毫 Rust"), MB_OK | icon) };
}

fn reveal(file: &Path) -> io::Result<()> {
    control::open(
        file.parent()
            .ok_or_else(|| invalid("找不到詞庫檔案所在的資料夾"))?
            .as_os_str(),
    )
}
