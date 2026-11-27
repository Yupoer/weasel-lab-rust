mod preview;

use std::os::windows::process::CommandExt;
use std::{io, ptr};

use weasel_native_protocol::PanelColors;
use weasel_rime_engine::settings::{Settings, SettingsDeployment};
use windows_sys::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{InvalidateRect, MapWindowPoints};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
use windows_sys::Win32::UI::Controls::{
    BST_CHECKED, BST_UNCHECKED, CheckDlgButton, DRAWITEMSTRUCT, EnableThemeDialogTexture,
    ICC_LISTVIEW_CLASSES, ICC_TAB_CLASSES, INITCOMMONCONTROLSEX, InitCommonControlsEx,
    IsDlgButtonChecked, LVCF_TEXT, LVCF_WIDTH, LVCOLUMNW, LVIF_TEXT, LVIS_SELECTED,
    LVIS_STATEIMAGEMASK, LVITEMW, LVM_GETITEMSTATE, LVM_INSERTCOLUMNW, LVM_INSERTITEMW,
    LVM_SETCOLUMNWIDTH, LVM_SETEXTENDEDLISTVIEWSTYLE, LVM_SETITEMSTATE, LVN_ITEMCHANGED,
    LVS_EX_CHECKBOXES, LVS_EX_FULLROWSELECT, NMHDR, NMLISTVIEW, TCIF_TEXT, TCITEMW,
    TCM_ADJUSTRECT, TCM_GETCURSEL, TCM_INSERTITEMW, TCM_SETCURSEL, TCN_SELCHANGE,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BN_CLICKED, CreateDialogParamW, DLGPROC, DialogBoxParamW, EndDialog, GWLP_USERDATA,
    GetClientRect, GetDlgItem, GetWindowLongPtrW, GetWindowRect, HWND_TOP, IDCANCEL, IDOK,
    LB_ADDSTRING, LB_GETCURSEL, LB_SETCURSEL, LBN_SELCHANGE, MB_ICONWARNING, MB_OK, MessageBoxW,
    SW_HIDE, SW_SHOW, SWP_NOACTIVATE, SendDlgItemMessageW, SendMessageW, SetDlgItemTextW,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, WM_CLOSE, WM_COMMAND, WM_DRAWITEM,
    WM_GETMINMAXINFO, WM_INITDIALOG, WM_NOTIFY, WM_SIZE,
};
use windows_sys::core::w;

use crate::data::Config;
use crate::layout::{
    Edge::{End, Half, Start},
    Layout, Rule,
};

const HOST: usize = 200;
const SWITCHER: usize = 129;
const APPEARANCE: usize = 130;
const MAINTENANCE: usize = 201;
const TABS: i32 = 2000;
const SCHEMAS: i32 = 1000;
const SCHEMA_DESCRIPTION: i32 = 1001;
const HOTKEYS: i32 = 1003;
const COLOR_SCHEME: i32 = 1004;
const PREVIEW: i32 = 1006;
const HOTKEY_HELP: i32 = 4100;
const INLINE_PREEDIT: i32 = 4103;
const PREVIEW_HINT: i32 = 4104;
const AUTO_UPDATE: i32 = 2106;
const CHECKED_IMAGE: u32 = 2 << 12;
const ETDT_ENABLETAB: u32 = 6; // ETDT_ENABLE | ETDT_USETABTEXTURE
const TAB_NAMES: [&str; 3] = ["輸入方案", "外觀", "維護"];

/// Maintenance buttons run the same commands as the tray did, each in its own process.
const MAINTENANCE_ACTIONS: [(i32, &str); 7] = [
    (2101, "--open-user-data"),
    (2102, "--open-program"),
    (2103, "--open-logs"),
    (2104, "--sync"),
    (2105, "--dictionary"),
    (2107, "--check-update"),
    (2108, "--redeploy"),
];

pub(crate) fn run(
    config: &Config,
    redeploy: impl FnOnce(SettingsDeployment) -> io::Result<()>,
) -> io::Result<()> {
    let settings = unsafe { Settings::open(&config.dll, &config.shared, &config.user) }?;
    let controls = INITCOMMONCONTROLSEX {
        dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
        dwICC: ICC_LISTVIEW_CLASSES | ICC_TAB_CLASSES,
    };
    if unsafe { InitCommonControlsEx(&controls) } == 0 {
        return Err(io::Error::other(
            "could not initialize Windows list controls",
        ));
    }

    let mut host = Host {
        switcher: Switcher {
            settings: &settings,
            layout: None,
            selection: None,
            error: None,
        },
        appearance: Appearance {
            settings: &settings,
            layout: None,
            colors: PanelColors::default(),
            selection: None,
            inline_selection: None,
            inline_touched: false,
            error: None,
        },
        pages: [ptr::null_mut(); 3],
        layout: None,
        auto_update: None,
        error: None,
    };
    let result = unsafe {
        DialogBoxParamW(
            GetModuleHandleW(ptr::null()),
            HOST as *const u16,
            ptr::null_mut(),
            Some(host_proc),
            (&mut host as *mut Host<'_>) as LPARAM,
        )
    };
    if result == -1 {
        return Err(io::Error::last_os_error());
    }
    if let Some(error) = host.error {
        return Err(error);
    }
    if let Some(enabled) = host.auto_update {
        set_auto_update(enabled)?;
    }
    let Some(schemas) = host.switcher.selection else {
        return Ok(());
    };
    settings.apply(
        &schemas,
        host.appearance.selection,
        host.appearance.inline_selection,
        redeploy,
    )
}

fn set_auto_update(enabled: bool) -> io::Result<()> {
    let marker = crate::control::auto_update_disabled_marker()?;
    match (enabled, marker.exists()) {
        (true, true) => std::fs::remove_file(marker),
        (false, false) => std::fs::write(marker, b""),
        _ => Ok(()),
    }
}

struct Host<'a> {
    switcher: Switcher<'a>,
    appearance: Appearance<'a>,
    pages: [HWND; 3],
    layout: Option<Layout>,
    auto_update: Option<bool>,
    error: Option<io::Error>,
}

impl Host<'_> {
    fn open_pages(&mut self, hwnd: HWND) -> io::Result<()> {
        let tabs = unsafe { GetDlgItem(hwnd, TABS) };
        for (index, name) in TAB_NAMES.iter().enumerate() {
            let mut text = wide(name);
            let item = TCITEMW {
                mask: TCIF_TEXT,
                pszText: text.as_mut_ptr(),
                ..Default::default()
            };
            if unsafe { SendMessageW(tabs, TCM_INSERTITEMW, index, (&item as *const TCITEMW) as LPARAM) } < 0 {
                return Err(io::Error::other("could not add a settings tab"));
            }
        }
        let pages: [(usize, DLGPROC, LPARAM); 3] = [
            (SWITCHER, Some(switcher_proc), (&mut self.switcher as *mut Switcher<'_>) as LPARAM),
            (APPEARANCE, Some(appearance_proc), (&mut self.appearance as *mut Appearance<'_>) as LPARAM),
            (MAINTENANCE, Some(maintenance_proc), 0),
        ];
        for (index, (resource, procedure, state)) in pages.into_iter().enumerate() {
            let page = unsafe {
                CreateDialogParamW(GetModuleHandleW(ptr::null()), resource as *const u16, hwnd, procedure, state)
            };
            if page.is_null() {
                return Err(io::Error::last_os_error());
            }
            unsafe { EnableThemeDialogTexture(page, ETDT_ENABLETAB) };
            self.pages[index] = page;
        }
        if let Some(error) = self.switcher.error.take().or_else(|| self.appearance.error.take()) {
            return Err(error);
        }
        self.place_pages(hwnd);
        self.show(0);
        Ok(())
    }

    /// Fits every page into the tab control's display area.
    fn place_pages(&self, hwnd: HWND) {
        let tabs = unsafe { GetDlgItem(hwnd, TABS) };
        let mut area = RECT::default();
        unsafe {
            GetWindowRect(tabs, &mut area);
            MapWindowPoints(ptr::null_mut(), hwnd, ptr::from_mut(&mut area).cast::<POINT>(), 2);
            SendMessageW(tabs, TCM_ADJUSTRECT, 0, (&mut area as *mut RECT) as LPARAM);
        }
        for &page in &self.pages {
            unsafe {
                SetWindowPos(
                    page,
                    HWND_TOP,
                    area.left,
                    area.top,
                    area.right - area.left,
                    area.bottom - area.top,
                    SWP_NOACTIVATE,
                )
            };
        }
    }

    fn show(&self, selected: usize) {
        for (index, &page) in self.pages.iter().enumerate() {
            unsafe { ShowWindow(page, if index == selected { SW_SHOW } else { SW_HIDE }) };
        }
    }

    /// Reads every page. False keeps the window open, after telling the user why.
    fn accept(&mut self, hwnd: HWND) -> bool {
        let list = unsafe { GetDlgItem(self.pages[0], SCHEMAS) };
        let selected: Vec<_> = (0..self.switcher.settings.schemas.len())
            .map(|index| unsafe {
                SendMessageW(list, LVM_GETITEMSTATE, index, LVIS_STATEIMAGEMASK as LPARAM)
                    == CHECKED_IMAGE as isize
            })
            .collect();
        if !selected.is_empty() && !selected.iter().any(|&on| on) {
            unsafe {
                self.show(0);
                SendDlgItemMessageW(hwnd, TABS, TCM_SETCURSEL, 0, 0);
                MessageBoxW(
                    hwnd,
                    w!("請至少選擇一個輸入方案。"),
                    w!("小狼毫 Rust"),
                    MB_OK | MB_ICONWARNING,
                )
            };
            return false;
        }
        self.switcher.selection = Some(selected);
        let appearance = self.pages[1];
        self.appearance.selection = self.appearance.current(appearance);
        if self.appearance.inline_touched {
            self.appearance.inline_selection =
                Some(unsafe { IsDlgButtonChecked(appearance, INLINE_PREEDIT) } == BST_CHECKED);
        }
        self.auto_update = Some(unsafe { IsDlgButtonChecked(self.pages[2], AUTO_UPDATE) } == BST_CHECKED);
        true
    }
}

unsafe extern "system" fn host_proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> isize {
    match message {
        WM_INITDIALOG => {
            unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, lparam) };
            let state = unsafe { &mut *(lparam as *mut Host<'_>) };
            let rules = [
                Rule::new(TABS, [Start, End], [Start, End]),
                Rule::new(IDOK, [End, End], [End, End]),
                Rule::new(IDCANCEL, [End, End], [End, End]),
            ];
            if let Err(error) = Layout::capture(hwnd, &rules).and_then(|layout| {
                state.layout = Some(layout);
                state.open_pages(hwnd)
            }) {
                state.error = Some(error);
                unsafe { EndDialog(hwnd, IDCANCEL as isize) };
            }
        }
        WM_SIZE | WM_GETMINMAXINFO => {
            let state = unsafe { (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Host<'_>).as_ref() };
            let Some(state) = state else {
                return 0;
            };
            let handled = state
                .layout
                .as_ref()
                .is_some_and(|layout| unsafe { layout.handle(hwnd, message, lparam) });
            if message == WM_SIZE && !state.pages[0].is_null() {
                state.place_pages(hwnd);
            }
            return isize::from(handled);
        }
        WM_NOTIFY if wparam == TABS as WPARAM => {
            let header = unsafe { &*(lparam as *const NMHDR) };
            if header.code == TCN_SELCHANGE {
                let state = unsafe { &*(GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Host<'_>) };
                let selected = unsafe { SendMessageW(header.hwndFrom, TCM_GETCURSEL, 0, 0) };
                state.show(usize::try_from(selected).unwrap_or(0));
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
            IDOK => {
                let state = unsafe { &mut *(GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Host<'_>) };
                if state.accept(hwnd) {
                    unsafe { EndDialog(hwnd, IDOK as isize) };
                }
            }
            _ => return 0,
        },
        _ => return 0,
    }
    1
}

unsafe extern "system" fn maintenance_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    _: LPARAM,
) -> isize {
    match message {
        WM_INITDIALOG => {
            let checked = if crate::control::auto_update_disabled_marker().is_ok_and(|marker| !marker.exists()) {
                BST_CHECKED
            } else {
                BST_UNCHECKED
            };
            unsafe { CheckDlgButton(hwnd, AUTO_UPDATE, checked) };
        }
        WM_COMMAND if (wparam >> 16) as u32 == BN_CLICKED => {
            let id = (wparam & 0xffff) as i32;
            let Some(&(_, argument)) = MAINTENANCE_ACTIONS.iter().find(|(action, _)| *action == id) else {
                return 0;
            };
            if let Err(error) = std::env::current_exe().and_then(|program| {
                std::process::Command::new(program)
                    .arg(argument)
                    .creation_flags(CREATE_NO_WINDOW)
                    .spawn()
            }) {
                let text = wide(&format!("無法完成操作：{error}"));
                unsafe { MessageBoxW(hwnd, text.as_ptr(), w!("小狼毫 Rust"), MB_OK | MB_ICONWARNING) };
            }
        }
        _ => return 0,
    }
    1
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
            ];
            if let Err(error) = Layout::capture(hwnd, &rules).and_then(|layout| {
                state.layout = Some(layout);
                populate_switcher(hwnd, state.settings)
            }) {
                state.error = Some(error);
            }
        }
        WM_SIZE => {
            let state =
                unsafe { (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Switcher<'_>).as_ref() };
            let Some(layout) = state.and_then(|state| state.layout.as_ref()) else {
                return 0;
            };
            if !unsafe { layout.handle(hwnd, message, lparam) } {
                return 0;
            }
            let list = unsafe { GetDlgItem(hwnd, SCHEMAS) };
            if let Ok(width) = schema_column_width(list) {
                unsafe { SendMessageW(list, LVM_SETCOLUMNWIDTH, 0, width as LPARAM) };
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
        unsafe { CheckDlgButton(hwnd, INLINE_PREEDIT, checked) };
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
                Rule::new(INLINE_PREEDIT, [Start, Start], [End, End]),
            ];
            if let Err(error) = Layout::capture(hwnd, &rules).and_then(|layout| {
                state.layout = Some(layout);
                state.populate(hwnd)
            }) {
                state.error = Some(error);
            }
        }
        WM_SIZE => {
            let state = unsafe {
                (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Appearance<'_>).as_ref()
            };
            return isize::from(
                state
                    .and_then(|state| state.layout.as_ref())
                    .is_some_and(|layout| unsafe { layout.handle(hwnd, message, lparam) }),
            );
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
