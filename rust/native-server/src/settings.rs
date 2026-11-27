mod preview;

use std::{io, ptr};

use weasel_native_protocol::PanelColors;
use weasel_rime_engine::settings::{Settings, SettingsDeployment};
use windows_sys::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::InvalidateRect;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::{
    BST_CHECKED, BST_UNCHECKED, CheckDlgButton, DRAWITEMSTRUCT, ICC_LISTVIEW_CLASSES,
    INITCOMMONCONTROLSEX, InitCommonControlsEx, IsDlgButtonChecked, LVCF_TEXT, LVCF_WIDTH,
    LVCOLUMNW, LVIF_TEXT, LVIS_SELECTED, LVIS_STATEIMAGEMASK, LVITEMW, LVM_GETITEMSTATE,
    LVM_INSERTCOLUMNW, LVM_INSERTITEMW, LVM_SETCOLUMNWIDTH, LVM_SETEXTENDEDLISTVIEWSTYLE,
    LVM_SETITEMSTATE, LVN_ITEMCHANGED, LVS_EX_CHECKBOXES, LVS_EX_FULLROWSELECT, NMHDR, NMLISTVIEW,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BN_CLICKED, DLGPROC, DialogBoxParamW, EndDialog, GWLP_USERDATA, GetClientRect, GetDlgItem,
    GetWindowLongPtrW, IDCANCEL, IDOK, LB_ADDSTRING, LB_GETCURSEL, LB_SETCURSEL, LBN_SELCHANGE,
    MB_ICONINFORMATION, MB_ICONWARNING, MB_OK, MessageBoxW, SendDlgItemMessageW, SendMessageW,
    SetDlgItemTextW, SetWindowLongPtrW, WM_CLOSE, WM_COMMAND, WM_DRAWITEM, WM_GETMINMAXINFO,
    WM_INITDIALOG, WM_NOTIFY, WM_SIZE,
};
use windows_sys::core::w;

use crate::data::Config;
use crate::layout::{
    Edge::{End, Half, Start},
    Layout, Rule,
};

const SWITCHER: usize = 129;
const APPEARANCE: usize = 130;
const SCHEMAS: i32 = 1000;
const SCHEMA_DESCRIPTION: i32 = 1001;
const GET_SCHEMATA: i32 = 1002;
const HOTKEYS: i32 = 1003;
const COLOR_SCHEME: i32 = 1004;
const SELECT_FONT: i32 = 1005;
const PREVIEW: i32 = 1006;
const HOTKEY_HELP: i32 = 4100;
const INLINE_PREEDIT: i32 = 4103;
const PREVIEW_HINT: i32 = 4104;
const CHECKED_IMAGE: u32 = 2 << 12;

pub(crate) fn run(
    config: &Config,
    redeploy: impl FnOnce(SettingsDeployment) -> io::Result<()>,
) -> io::Result<()> {
    let settings = unsafe { Settings::open(&config.dll, &config.shared, &config.user) }?;
    let controls = INITCOMMONCONTROLSEX {
        dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
        dwICC: ICC_LISTVIEW_CLASSES,
    };
    if unsafe { InitCommonControlsEx(&controls) } == 0 {
        return Err(io::Error::other(
            "could not initialize Windows list controls",
        ));
    }

    let mut switcher = Switcher {
        settings: &settings,
        layout: None,
        selection: None,
        error: None,
    };
    modal(SWITCHER, Some(switcher_proc), &mut switcher)?;
    if let Some(error) = switcher.error {
        return Err(error);
    }
    let Some(schemas) = switcher.selection else {
        return Ok(());
    };

    let mut style = Appearance {
        settings: &settings,
        layout: None,
        colors: PanelColors::default(),
        selection: None,
        inline_selection: None,
        inline_touched: false,
        error: None,
    };
    modal(APPEARANCE, Some(appearance_proc), &mut style)?;
    if let Some(error) = style.error {
        return Err(error);
    }
    settings.apply(&schemas, style.selection, style.inline_selection, redeploy)
}

fn modal<T>(resource: usize, procedure: DLGPROC, state: &mut T) -> io::Result<()> {
    // DialogBox owns the UI until it returns; the caller's state remains live on the stack.
    let result = unsafe {
        DialogBoxParamW(
            GetModuleHandleW(ptr::null()),
            resource as *const u16,
            ptr::null_mut(),
            procedure,
            (state as *mut T) as LPARAM,
        )
    };
    if result == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

struct Switcher<'a> {
    settings: &'a Settings,
    layout: Option<Layout>,
    selection: Option<Vec<bool>>,
    error: Option<io::Error>,
}

unsafe extern "system" fn switcher_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> isize {
    match message {
        WM_INITDIALOG => {
            let state = unsafe { &mut *(lparam as *mut Switcher<'_>) };
            unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, lparam) };
            let rules = [
                Rule::new(SCHEMAS, [Start, Half], [Start, End]),
                Rule::new(SCHEMA_DESCRIPTION, [Half, End], [Start, End]),
                Rule::new(HOTKEY_HELP, [Start, End], [End, End]),
                Rule::new(HOTKEYS, [Start, Half], [End, End]),
                Rule::new(GET_SCHEMATA, [Start, Start], [End, End]),
                Rule::new(IDOK, [Half, Half], [End, End]),
            ];
            if let Err(error) = Layout::capture(hwnd, &rules).and_then(|layout| {
                state.layout = Some(layout);
                populate_switcher(hwnd, state.settings)
            }) {
                state.error = Some(error);
                unsafe { EndDialog(hwnd, IDCANCEL as isize) };
            }
        }
        WM_SIZE | WM_GETMINMAXINFO => {
            let state =
                unsafe { (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Switcher<'_>).as_ref() };
            let Some(layout) = state.and_then(|state| state.layout.as_ref()) else {
                return 0;
            };
            if !unsafe { layout.handle(hwnd, message, lparam) } {
                return 0;
            }
            if message == WM_SIZE {
                let list = unsafe { GetDlgItem(hwnd, SCHEMAS) };
                if let Ok(width) = schema_column_width(list) {
                    unsafe { SendMessageW(list, LVM_SETCOLUMNWIDTH, 0, width as LPARAM) };
                }
            }
        }
        WM_NOTIFY if wparam == SCHEMAS as WPARAM => {
            let header = unsafe { &*(lparam as *const NMHDR) };
            if header.code == LVN_ITEMCHANGED {
                let event = unsafe { &*(lparam as *const NMLISTVIEW) };
                if event.uOldState & LVIS_SELECTED == 0 && event.uNewState & LVIS_SELECTED != 0 {
                    let state = unsafe {
                        &*(GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Switcher<'_>)
                    };
                    if let Some(schema) = state.settings.schemas.get(event.iItem as usize) {
                        let details = wide(&schema.details);
                        unsafe { SetDlgItemTextW(hwnd, SCHEMA_DESCRIPTION, details.as_ptr()) };
                    }
                }
            }
            return 0;
        }
        WM_CLOSE => {
            unsafe { EndDialog(hwnd, IDCANCEL as isize) };
        }
        WM_COMMAND => match (wparam & 0xffff) as i32 {
            IDCANCEL => {
                unsafe { EndDialog(hwnd, IDCANCEL as isize) };
            }
            GET_SCHEMATA => {
                unsafe {
                    MessageBoxW(
                        hwnd,
                        w!("下載輸入方案須使用另行驗證的專用工具。可繼續使用現有的輸入方案。"),
                        w!("【小狼毫】"),
                        MB_OK | MB_ICONINFORMATION,
                    )
                };
            }
            IDOK => {
                let state =
                    unsafe { &mut *(GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Switcher<'_>) };
                let list = unsafe { GetDlgItem(hwnd, SCHEMAS) };
                let selected: Vec<_> = (0..state.settings.schemas.len())
                    .map(|index| unsafe {
                        SendMessageW(list, LVM_GETITEMSTATE, index, LVIS_STATEIMAGEMASK as LPARAM)
                            == CHECKED_IMAGE as isize
                    })
                    .collect();
                if !selected.is_empty() && !selected.iter().any(|&on| on) {
                    unsafe {
                        MessageBoxW(
                            hwnd,
                            w!("請至少選擇一個輸入方案。"),
                            w!("小狼毫 Rust"),
                            MB_OK | MB_ICONWARNING,
                        )
                    };
                } else {
                    state.selection = Some(selected);
                    unsafe { EndDialog(hwnd, IDOK as isize) };
                }
            }
            _ => return 0,
        },
        _ => return 0,
    }
    1
}

fn schema_column_width(list: HWND) -> io::Result<i32> {
    let mut area = RECT::default();
    if unsafe { GetClientRect(list, &mut area) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(area.right - area.left - 20)
}

fn populate_switcher(hwnd: HWND, settings: &Settings) -> io::Result<()> {
    let list = unsafe { GetDlgItem(hwnd, SCHEMAS) };
    let flags = LVS_EX_CHECKBOXES | LVS_EX_FULLROWSELECT;
    let mut heading = wide("方案名稱");
    let column = LVCOLUMNW {
        mask: LVCF_WIDTH | LVCF_TEXT,
        cx: schema_column_width(list)?,
        pszText: heading.as_mut_ptr(),
        ..Default::default()
    };
    unsafe {
        SendMessageW(
            list,
            LVM_SETEXTENDEDLISTVIEWSTYLE,
            flags as usize,
            flags as LPARAM,
        );
    }
    if unsafe {
        SendMessageW(
            list,
            LVM_INSERTCOLUMNW,
            0,
            (&column as *const LVCOLUMNW) as LPARAM,
        )
    } < 0
    {
        return Err(io::Error::other("could not create the schema list"));
    }
    for (index, schema) in settings.schemas.iter().enumerate() {
        let mut name = wide(&schema.choice.name);
        let item = LVITEMW {
            mask: LVIF_TEXT,
            iItem: i32::try_from(index).map_err(io::Error::other)?,
            pszText: name.as_mut_ptr(),
            state: CHECKED_IMAGE,
            stateMask: LVIS_STATEIMAGEMASK,
            ..Default::default()
        };
        let item_data = (&item as *const LVITEMW) as LPARAM;
        if unsafe { SendMessageW(list, LVM_INSERTITEMW, 0, item_data) } < 0
            || (schema.enabled
                && unsafe { SendMessageW(list, LVM_SETITEMSTATE, index, item_data) } == 0)
        {
            return Err(io::Error::other("could not add a schema to the list"));
        }
    }
    let hotkeys = wide(&settings.hotkeys);
    unsafe {
        SetDlgItemTextW(hwnd, HOTKEYS, hotkeys.as_ptr());
        EnableWindow(GetDlgItem(hwnd, HOTKEYS), 0);
    }
    Ok(())
}

struct Appearance<'a> {
    settings: &'a Settings,
    layout: Option<Layout>,
    colors: PanelColors,
    selection: Option<usize>,
    inline_selection: Option<bool>,
    inline_touched: bool,
    error: Option<io::Error>,
}

impl Appearance<'_> {
    fn populate(&mut self, hwnd: HWND) -> io::Result<()> {
        let checked = if self.settings.inline_preedit {
            BST_CHECKED
        } else {
            BST_UNCHECKED
        };
        unsafe {
            EnableWindow(GetDlgItem(hwnd, SELECT_FONT), 0);
            CheckDlgButton(hwnd, INLINE_PREEDIT, checked);
        }
        for scheme in &self.settings.schemes {
            let name = wide(&scheme.name);
            if unsafe {
                SendDlgItemMessageW(hwnd, COLOR_SCHEME, LB_ADDSTRING, 0, name.as_ptr() as LPARAM)
            } < 0
            {
                return Err(io::Error::other("could not add a color scheme"));
            }
        }
        if let Some(index) =
            self.settings.schemes.iter().position(|scheme| {
                Some(scheme.id.as_str()) == self.settings.color_scheme.as_deref()
            })
        {
            unsafe { SendDlgItemMessageW(hwnd, COLOR_SCHEME, LB_SETCURSEL, index, 0) };
        }
        self.update_palette(hwnd);
        Ok(())
    }

    fn current(&self, hwnd: HWND) -> Option<usize> {
        let selected = unsafe { SendDlgItemMessageW(hwnd, COLOR_SCHEME, LB_GETCURSEL, 0, 0) };
        usize::try_from(selected)
            .ok()
            .filter(|&index| index < self.settings.schemes.len())
    }

    fn update_palette(&mut self, hwnd: HWND) {
        self.colors =
            self.settings
                .frontend_config()
                .map_or_else(PanelColors::default, |mut config| {
                    if let Some(index) = self.current(hwnd) {
                        crate::frontend::palette_for(&mut config, &self.settings.schemes[index].id)
                    } else {
                        crate::frontend::palette(&mut config)
                    }
                });
        self.redraw_preview(hwnd);
    }

    fn redraw_preview(&self, hwnd: HWND) {
        let hint = if unsafe { IsDlgButtonChecked(hwnd, INLINE_PREEDIT) } == BST_CHECKED {
            w!("預覽：未確認組字在輸入框")
        } else {
            w!("預覽：未確認組字在候選視窗上方")
        };
        unsafe {
            SetDlgItemTextW(hwnd, PREVIEW_HINT, hint);
            InvalidateRect(GetDlgItem(hwnd, PREVIEW), ptr::null(), 0);
        }
    }
}

unsafe extern "system" fn appearance_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> isize {
    match message {
        WM_INITDIALOG => {
            unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, lparam) };
            let state = unsafe { &mut *(lparam as *mut Appearance<'_>) };
            let rules = [
                Rule::new(COLOR_SCHEME, [Start, Half], [Start, End]),
                Rule::new(PREVIEW, [Half, End], [Start, End]),
                Rule::new(PREVIEW_HINT, [Half, End], [Start, Start]),
                Rule::new(SELECT_FONT, [Start, Start], [End, End]),
                Rule::new(IDOK, [Half, Half], [End, End]),
                Rule::new(INLINE_PREEDIT, [End, End], [End, End]),
            ];
            if let Err(error) = Layout::capture(hwnd, &rules).and_then(|layout| {
                state.layout = Some(layout);
                state.populate(hwnd)
            }) {
                state.error = Some(error);
                unsafe { EndDialog(hwnd, IDCANCEL as isize) };
            }
        }
        WM_SIZE | WM_GETMINMAXINFO => {
            let state = unsafe {
                (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Appearance<'_>).as_ref()
            };
            return isize::from(
                state
                    .and_then(|state| state.layout.as_ref())
                    .is_some_and(|layout| unsafe { layout.handle(hwnd, message, lparam) }),
            );
        }
        WM_CLOSE => {
            unsafe { EndDialog(hwnd, IDCANCEL as isize) };
        }
        WM_DRAWITEM if wparam == PREVIEW as WPARAM => {
            let state = unsafe {
                (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Appearance<'_>).as_ref()
            };
            let Some(state) = state else {
                return 0;
            };
            let item = unsafe { &*(lparam as *const DRAWITEMSTRUCT) };
            let inline = unsafe { IsDlgButtonChecked(hwnd, INLINE_PREEDIT) } == BST_CHECKED;
            preview::draw(item, state.colors, inline);
        }
        WM_COMMAND => match (wparam & 0xffff) as i32 {
            IDCANCEL => {
                unsafe { EndDialog(hwnd, IDCANCEL as isize) };
            }
            IDOK => {
                let state = unsafe {
                    &mut *(GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Appearance<'_>)
                };
                state.selection = state.current(hwnd);
                if state.inline_touched {
                    state.inline_selection =
                        Some(unsafe { IsDlgButtonChecked(hwnd, INLINE_PREEDIT) } == BST_CHECKED);
                }
                unsafe { EndDialog(hwnd, IDOK as isize) };
            }
            INLINE_PREEDIT if (wparam >> 16) as u32 == BN_CLICKED => {
                let state = unsafe {
                    &mut *(GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Appearance<'_>)
                };
                state.inline_touched = true;
                state.redraw_preview(hwnd);
            }
            COLOR_SCHEME if (wparam >> 16) as u32 == LBN_SELCHANGE => {
                let state = unsafe {
                    &mut *(GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Appearance<'_>)
                };
                state.update_palette(hwnd);
            }
            _ => return 0,
        },
        _ => return 0,
    }
    1
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}
