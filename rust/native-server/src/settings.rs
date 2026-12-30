mod error_log;
mod preview;

use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::{io, ptr};

use weasel_native_protocol::PanelColors;
use weasel_rime_engine::settings::{Schema, Settings, SettingsDeployment};
use windows_sys::Win32::Foundation::{COLORREF, HWND, LPARAM, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    COLOR_3DLIGHT, CreateFontW, CreateRoundRectRgn, CreateSolidBrush, DT_CENTER, DT_LEFT,
    DT_SINGLELINE, DT_VCENTER, DeleteObject, DrawTextW, FW_NORMAL, FW_SEMIBOLD, FillRect, FillRgn,
    FrameRgn, GetStockObject, GetSysColorBrush, HBRUSH, HDC, HFONT, InvalidateRect,
    MapWindowPoints, OPAQUE, SetBkColor, SetBkMode, SetTextColor, SetWindowRgn, TRANSPARENT,
    WHITE_BRUSH,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
use windows_sys::Win32::UI::Controls::{
    BST_CHECKED, BST_UNCHECKED, CheckDlgButton, DRAWITEMSTRUCT, EM_SCROLLCARET, EM_SETLIMITTEXT,
    EM_SETSEL, ICC_LISTVIEW_CLASSES, ICC_PROGRESS_CLASS, ILC_COLOR32, INITCOMMONCONTROLSEX,
    ImageList_Create, InitCommonControlsEx, IsDlgButtonChecked, LVCF_TEXT, LVCF_WIDTH, LVCOLUMNW,
    LVIF_TEXT, LVIS_SELECTED, LVIS_STATEIMAGEMASK, LVITEMW, LVM_GETITEMSTATE, LVM_INSERTCOLUMNW,
    LVM_INSERTITEMW, LVM_SETCOLUMNWIDTH, LVM_SETEXTENDEDLISTVIEWSTYLE, LVM_SETIMAGELIST,
    LVM_SETITEMSTATE, LVN_ITEMCHANGED, LVS_EX_CHECKBOXES, LVS_EX_DOUBLEBUFFER, LVS_EX_FULLROWSELECT,
    LVSIL_SMALL, MEASUREITEMSTRUCT, NMHDR, NMLISTVIEW, ODS_FOCUS, ODS_SELECTED, PBM_SETPOS,
    SetWindowTheme,
};
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BN_CLICKED, CB_ADDSTRING, CB_GETCURSEL, CB_SETCURSEL, CBN_SELCHANGE, CreateDialogParamW, DLGPROC, DialogBoxParamW, EndDialog, GWLP_USERDATA,
    GetClientRect, GetDlgCtrlID, GetDlgItem, GetParent, GetWindowLongPtrW, GetWindowRect, HWND_TOP,
    IDCANCEL, IDOK, IDYES, LB_ADDSTRING, LB_GETCURSEL, LB_SETCURSEL, LBN_SELCHANGE, MB_DEFBUTTON2,
    MB_ICONINFORMATION, MB_ICONQUESTION, MB_ICONWARNING, MB_OK, MB_SETFOREGROUND, MB_YESNO,
    MessageBoxW, SW_HIDE, SW_SHOW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER, SendDlgItemMessageW,
    SendMessageW, SetDlgItemTextW, SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow, WM_APP,
    WM_CLOSE, WM_COMMAND, WM_COPY, WM_CTLCOLORBTN, WM_CTLCOLORDLG, WM_CTLCOLORLISTBOX,
    WM_CTLCOLORSTATIC, WM_DRAWITEM, WM_GETMINMAXINFO, WM_INITDIALOG, WM_MEASUREITEM, WM_NOTIFY,
    WM_SETFONT, WM_SIZE, WM_TIMER,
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
const ERROR_LOG: usize = 202;
const NAVIGATION: i32 = 2000;
const TITLE: i32 = 2001;
const PAGE_AREA: i32 = 2002;
const DEFAULTS: i32 = 2003;
const SCHEMAS: i32 = 1000;
const SCHEMA_DESCRIPTION: i32 = 1001;
const HOTKEYS: i32 = 1003;
const COLOR_SCHEME: i32 = 1004;
const PREVIEW: i32 = 1006;
const HOTKEY_HELP: i32 = 4100;
const INLINE_PREEDIT: i32 = 4103;
const PREVIEW_HINT: i32 = 4104;
const AUTO_UPDATE: i32 = 2106;
const UPDATE_BUTTON: i32 = 2107;
const UPDATE_TEXT: i32 = 2301;
const UPDATE_PROGRESS: i32 = 2318;
const UPDATE_HOUR: i32 = 2319;
const RESTART_SERVICE: i32 = 2110;
const UNINSTALL: i32 = 2109;
const ERROR_LOG_SUMMARY: i32 = 2501;
const ERROR_LOG_TEXT: i32 = 2502;
const ERROR_LOG_REFRESH: i32 = 2503;
const ERROR_LOG_COPY: i32 = 2504;
const ERROR_LOG_CLEAR: i32 = 2505;
const ERROR_LOG_OPEN_FOLDER: i32 = 2506;
const WM_REFRESH_ERROR_LOG: u32 = WM_APP + 10;
/// Hairline dividers drawn as 1-unit-high statics filled with the separator color.
const DIVIDERS: std::ops::RangeInclusive<i32> = 2401..=2405;
/// Descriptions and hints shown in the secondary text color.
const SECONDARY_TEXT: [i32; 11] = [
    2315,
    2317,
    2301,
    2302,
    2303,
    2304,
    2310,
    ERROR_LOG_SUMMARY,
    SCHEMA_DESCRIPTION,
    HOTKEYS,
    PREVIEW_HINT,
];
const MAINTENANCE_BUTTONS: [i32; 9] = [
    2101,
    2102,
    2103,
    2104,
    2105,
    UPDATE_BUTTON,
    2108,
    RESTART_SERVICE,
    UNINSTALL,
];
const CHECKED_IMAGE: u32 = 2 << 12;
const UNCHECKED_IMAGE: u32 = 1 << 12;
/// ERROR_SUCCESS_REBOOT_REQUIRED: uninstall_weasel_rust.py removed everything but files programs still use.
const RESTART_NEEDED: i32 = 3010;
/// ERROR_CANCELLED: the Windows permission prompt was declined.
const CANCELLED: i32 = 1223;
const PAGE_NAMES: [&str; 4] = ["輸入方案", "外觀", "維護", "錯誤日誌"];

// Windows 11 Settings colors: a light gray window behind white page cards.
const BACKGROUND: COLORREF = 0x00F3F3F3;
const NAV_SELECTED: COLORREF = 0x00E9E9E9;
const TEXT: COLORREF = 0x001A1A1A; // 17.4:1 on white
const SECONDARY: COLORREF = 0x005F5F5F; // 6.4:1 on white, 5.8:1 on the window gray
// COLORREF is 0x00BBGGRR: Windows 11's default accent #005FB8, and #004C93 while pressed.
const ACCENT: COLORREF = 0x00B85F00; // white text on it: 6.2:1
const ACCENT_PRESSED: COLORREF = 0x00934C00;

/// Maintenance buttons run the same commands as the tray did, each in its own process.
const MAINTENANCE_ACTIONS: [(i32, &str); 7] = [
    (2101, "--open-user-data"),
    (2102, "--open-program"),
    (2103, "--open-logs"),
    (2104, "--sync"),
    (2105, "--dictionary"),
    (2108, "--redeploy"),
    (RESTART_SERVICE, "--restart"),
];

pub(crate) fn run(
    config: &Config,
    redeploy: impl FnOnce(SettingsDeployment) -> io::Result<()>,
) -> io::Result<()> {
    let settings = unsafe { Settings::open(&config.dll, &config.shared, &config.user) }?;
    let controls = INITCOMMONCONTROLSEX {
        dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
        dwICC: ICC_LISTVIEW_CLASSES | ICC_PROGRESS_CLASS,
    };
    if unsafe { InitCommonControlsEx(&controls) } == 0 {
        return Err(io::Error::other(
            "could not initialize Windows list controls",
        ));
    }

    let (primary_logs, local_low_logs) = error_log::log_locations(&config.user);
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
        maintenance: None,
        error_log: ErrorLogPage {
            primary_dir: primary_logs,
            local_low_dir: local_low_logs,
            layout: None,
            font: ptr::null_mut(),
            text_len: 0,
        },
        pages: [ptr::null_mut(); 4],
        layout: None,
        background: unsafe { CreateSolidBrush(BACKGROUND) },
        fonts: Vec::new(),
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
    if let Some(error) = host.error.take() {
        return Err(error);
    }
    if let Some(enabled) = host.auto_update {
        set_auto_update(enabled)?;
    }
    let Some(schemas) = host.switcher.selection.take() else {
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

/// Scales 96-DPI pixels to the window's DPI.
fn px(hwnd: HWND, pixels: i32) -> i32 {
    pixels * unsafe { GetDpiForWindow(hwnd) } as i32 / 96
}

/// Keeps every divider on a page one pixel tall after the layout has stretched it.
fn thin_dividers(page: HWND) {
    for id in DIVIDERS {
        let divider = unsafe { GetDlgItem(page, id) };
        let mut rect = RECT::default();
        if divider.is_null() || unsafe { GetWindowRect(divider, &mut rect) } == 0 {
            continue;
        }
        unsafe {
            SetWindowPos(
                divider,
                ptr::null_mut(),
                0,
                0,
                rect.right - rect.left,
                1,
                SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
            )
        };
    }
}

/// Pages and their controls paint on the white card; dividers and secondary text by control id.
fn card(hdc: WPARAM, control: LPARAM) -> isize {
    let id = unsafe { GetDlgCtrlID(control as HWND) };
    unsafe {
        if DIVIDERS.contains(&id) {
            return GetSysColorBrush(COLOR_3DLIGHT) as isize;
        }
        // Scrolling read-only edits repaint only newly exposed lines, so their text needs
        // an opaque background.
        if id == SCHEMA_DESCRIPTION || id == ERROR_LOG_TEXT {
            SetBkMode(hdc as HDC, OPAQUE as _);
            SetBkColor(hdc as HDC, 0x00FFFFFF);
        } else {
            SetBkMode(hdc as HDC, TRANSPARENT as _);
        }
        SetTextColor(
            hdc as HDC,
            if SECONDARY_TEXT.contains(&id) { SECONDARY } else { TEXT },
        );
        GetStockObject(WHITE_BRUSH) as isize
    }
}

struct Host<'a> {
    switcher: Switcher<'a>,
    appearance: Appearance<'a>,
    maintenance: Option<Layout>,
    error_log: ErrorLogPage,
    pages: [HWND; 4],
    layout: Option<Layout>,
    background: HBRUSH,
    fonts: Vec<HFONT>,
    auto_update: Option<bool>,
    error: Option<io::Error>,
}

impl Drop for Host<'_> {
    fn drop(&mut self) {
        unsafe {
            DeleteObject(self.background as _);
            for &font in &self.fonts {
                DeleteObject(font as _);
            }
        }
    }
}

impl Host<'_> {
    fn font(&mut self, hwnd: HWND, points: i32) -> HFONT {
        let height = -(points * unsafe { GetDpiForWindow(hwnd) } as i32 / 72);
        let font = unsafe {
            CreateFontW(
                height,
                0,
                0,
                0,
                FW_SEMIBOLD as _,
                0,
                0,
                0,
                0,
                0,
                0,
                5, // CLEARTYPE_QUALITY
                0,
                w!("Microsoft JhengHei UI"),
            )
        };
        self.fonts.push(font);
        font
    }

    fn open_pages(&mut self, hwnd: HWND) -> io::Result<()> {
        let navigation = unsafe { GetDlgItem(hwnd, NAVIGATION) };
        for name in PAGE_NAMES {
            let text = wide(name);
            if unsafe { SendMessageW(navigation, LB_ADDSTRING, 0, text.as_ptr() as LPARAM) } < 0 {
                return Err(io::Error::other("could not add a settings page"));
            }
        }
        let title = self.font(hwnd, 20);
        unsafe { SendDlgItemMessageW(hwnd, TITLE, WM_SETFONT, title as WPARAM, 0) };

        let pages: [(usize, DLGPROC, LPARAM); 4] = [
            (
                SWITCHER,
                Some(switcher_proc),
                (&mut self.switcher as *mut Switcher<'_>) as LPARAM,
            ),
            (
                APPEARANCE,
                Some(appearance_proc),
                (&mut self.appearance as *mut Appearance<'_>) as LPARAM,
            ),
            (
                MAINTENANCE,
                Some(maintenance_proc),
                (&mut self.maintenance as *mut Option<Layout>) as LPARAM,
            ),
            (
                ERROR_LOG,
                Some(error_log_proc),
                (&mut self.error_log as *mut ErrorLogPage) as LPARAM,
            ),
        ];
        for (index, (resource, procedure, state)) in pages.into_iter().enumerate() {
            let page = unsafe {
                CreateDialogParamW(
                    GetModuleHandleW(ptr::null()),
                    resource as *const u16,
                    hwnd,
                    procedure,
                    state,
                )
            };
            if page.is_null() {
                return Err(io::Error::last_os_error());
            }
            self.pages[index] = page;
        }
        if let Some(error) = self
            .switcher
            .error
            .take()
            .or_else(|| self.appearance.error.take())
        {
            return Err(error);
        }
        self.place_pages(hwnd);
        self.show(hwnd, 0);
        Ok(())
    }

    /// Fits every page, as a rounded card, into the area that control 2002 marks.
    fn place_pages(&self, hwnd: HWND) {
        let mut area = RECT::default();
        unsafe {
            GetWindowRect(GetDlgItem(hwnd, PAGE_AREA), &mut area);
            MapWindowPoints(
                ptr::null_mut(),
                hwnd,
                ptr::from_mut(&mut area).cast::<POINT>(),
                2,
            );
        }
        let (width, height) = (area.right - area.left, area.bottom - area.top);
        let radius = px(hwnd, 16);
        for &page in &self.pages {
            unsafe {
                SetWindowPos(page, HWND_TOP, area.left, area.top, width, height, SWP_NOACTIVATE);
                // The window owns the region after this call.
                SetWindowRgn(page, CreateRoundRectRgn(0, 0, width + 1, height + 1, radius, radius), 1);
            }
            // A page placed at its own size gets no WM_SIZE, so thin its dividers here too.
            thin_dividers(page);
        }
    }

    fn show(&self, hwnd: HWND, selected: usize) {
        for (index, &page) in self.pages.iter().enumerate() {
            unsafe { ShowWindow(page, if index == selected { SW_SHOW } else { SW_HIDE }) };
        }
        if selected == 3 && !self.pages[3].is_null() {
            unsafe { SendMessageW(self.pages[3], WM_REFRESH_ERROR_LOG, 0, 0) };
        }
        let title = wide(PAGE_NAMES[selected]);
        unsafe {
            SendDlgItemMessageW(hwnd, NAVIGATION, LB_SETCURSEL, selected, 0);
            SetDlgItemTextW(hwnd, TITLE, title.as_ptr());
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
            self.show(hwnd, 0);
            unsafe {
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
        self.auto_update =
            Some(unsafe { IsDlgButtonChecked(self.pages[2], AUTO_UPDATE) } == BST_CHECKED);
        true
    }

    /// Sets every page to what a fresh installation uses. Nothing is saved until 確定.
    fn apply_defaults(&mut self, hwnd: HWND) {
        let settings = self.switcher.settings;
        let defaults = match settings.defaults() {
            Ok(defaults) => defaults,
            Err(error) => {
                let text = wide(&format!("無法讀取預設值：{error}"));
                unsafe {
                    MessageBoxW(hwnd, text.as_ptr(), w!("小狼毫 Rust"), MB_OK | MB_ICONWARNING)
                };
                return;
            }
        };
        let list = unsafe { GetDlgItem(self.pages[0], SCHEMAS) };
        for (index, &on) in defaults.schemas.iter().enumerate() {
            let item = LVITEMW {
                state: if on { CHECKED_IMAGE } else { UNCHECKED_IMAGE },
                stateMask: LVIS_STATEIMAGEMASK,
                ..Default::default()
            };
            unsafe { SendMessageW(list, LVM_SETITEMSTATE, index, (&item as *const LVITEMW) as LPARAM) };
        }
        let appearance = self.pages[1];
        if let Some(index) = defaults.color_scheme {
            unsafe { SendDlgItemMessageW(appearance, COLOR_SCHEME, LB_SETCURSEL, index, 0) };
        }
        let inline = if defaults.inline_preedit { BST_CHECKED } else { BST_UNCHECKED };
        unsafe { CheckDlgButton(appearance, INLINE_PREEDIT, inline) };
        self.appearance.inline_touched = true;
        self.appearance.update_palette(appearance);

        let schemas: Vec<_> = settings
            .schemas
            .iter()
            .zip(&defaults.schemas)
            .filter_map(|(schema, &on)| on.then_some(schema.choice.name.as_str()))
            .collect();
        let color = defaults
            .color_scheme
            .map_or("未指定", |index| settings.schemes[index].name.as_str());
        let summary = wide(&format!(
            "已套用預設值。按「確定」儲存，按「取消」放棄。\n\n輸入方案：{}\n配色：{color}\n行內組字：{}",
            schemas.join("、"),
            if defaults.inline_preedit { "開啟" } else { "關閉" },
        ));
        unsafe { MessageBoxW(hwnd, summary.as_ptr(), w!("小狼毫 Rust"), MB_OK | MB_ICONINFORMATION) };
    }
}

/// Draws one row of a single-choice list (the navigation, the color schemes): the selected row
/// gets a rounded highlight and an accent bar, the same in both lists.
fn draw_choice(hwnd: HWND, item: &DRAWITEMSTRUCT, background: HBRUSH, name: &str) {
    let hdc = item.hDC;
    let mut rect = item.rcItem;
    unsafe { FillRect(hdc, &rect, background) };
    if item.itemState & ODS_SELECTED != 0 {
        let inset = px(hwnd, 2);
        let radius = px(hwnd, 8);
        unsafe {
            let shape = CreateRoundRectRgn(
                rect.left + inset,
                rect.top + inset,
                rect.right - inset + 1,
                rect.bottom - inset + 1,
                radius,
                radius,
            );
            let fill = CreateSolidBrush(NAV_SELECTED);
            FillRgn(hdc, shape, fill);
            DeleteObject(fill as _);
            DeleteObject(shape as _);
            let bar_height = px(hwnd, 16);
            let top = rect.top + (rect.bottom - rect.top - bar_height) / 2;
            let bar = RECT {
                left: rect.left + inset,
                top,
                right: rect.left + inset + px(hwnd, 3),
                bottom: top + bar_height,
            };
            let accent = CreateSolidBrush(ACCENT);
            FillRect(hdc, &bar, accent);
            DeleteObject(accent as _);
        }
    }
    rect.left += px(hwnd, 16);
    let text = wide(name);
    unsafe {
        SetBkMode(hdc, TRANSPARENT as _);
        SetTextColor(hdc, TEXT);
        DrawTextW(hdc, text.as_ptr(), -1, &mut rect, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
    }
}

unsafe extern "system" fn host_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> isize {
    let state = unsafe { (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Host<'_>).as_mut() };
    match message {
        WM_INITDIALOG => {
            unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, lparam) };
            let state = unsafe { &mut *(lparam as *mut Host<'_>) };
            let rules = [
                Rule::new(NAVIGATION, [Start, Start], [Start, End]),
                Rule::new(TITLE, [Start, End], [Start, Start]),
                Rule::new(PAGE_AREA, [Start, End], [Start, End]),
                Rule::new(DEFAULTS, [Start, Start], [End, End]),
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
        // Sent before WM_INITDIALOG, so it only uses the window's DPI.
        WM_MEASUREITEM if wparam == NAVIGATION as WPARAM => {
            let item = unsafe { &mut *(lparam as *mut MEASUREITEMSTRUCT) };
            item.itemHeight = px(hwnd, 36) as u32;
        }
        WM_DRAWITEM if wparam == IDOK as WPARAM => {
            draw_primary(hwnd, unsafe { &*(lparam as *const DRAWITEMSTRUCT) });
        }
        WM_DRAWITEM if wparam == NAVIGATION as WPARAM => {
            let Some(state) = state else {
                return 0;
            };
            let item = unsafe { &*(lparam as *const DRAWITEMSTRUCT) };
            if let Some(name) = PAGE_NAMES.get(item.itemID as usize) {
                draw_choice(hwnd, item, state.background, name);
            }
        }
        WM_CTLCOLORDLG | WM_CTLCOLORSTATIC | WM_CTLCOLORBTN | WM_CTLCOLORLISTBOX => {
            let Some(state) = state else {
                return 0;
            };
            unsafe {
                SetBkMode(wparam as HDC, TRANSPARENT as _);
                SetTextColor(wparam as HDC, TEXT);
            }
            return state.background as isize;
        }
        WM_SIZE | WM_GETMINMAXINFO => {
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
        WM_CLOSE => {
            unsafe { EndDialog(hwnd, IDCANCEL as isize) };
        }
        WM_COMMAND => match (wparam & 0xffff) as i32 {
            IDCANCEL => {
                unsafe { EndDialog(hwnd, IDCANCEL as isize) };
            }
            IDOK => {
                if state.is_some_and(|state| state.accept(hwnd)) {
                    unsafe { EndDialog(hwnd, IDOK as isize) };
                }
            }
            DEFAULTS => {
                if let Some(state) = state {
                    state.apply_defaults(hwnd);
                }
            }
            NAVIGATION if (wparam >> 16) as u32 == LBN_SELCHANGE => {
                let selected =
                    unsafe { SendDlgItemMessageW(hwnd, NAVIGATION, LB_GETCURSEL, 0, 0) };
                if let (Some(state), Ok(selected)) = (state, usize::try_from(selected)) {
                    state.show(hwnd, selected.min(PAGE_NAMES.len() - 1));
                }
            }
            _ => return 0,
        },
        _ => return 0,
    }
    1
}

/// Draws 確定 as the Windows 11 accent button: white text on the accent color.
fn draw_primary(hwnd: HWND, item: &DRAWITEMSTRUCT) {
    let hdc = item.hDC;
    let mut rect = item.rcItem;
    let radius = px(hwnd, 8);
    let fill = if item.itemState & ODS_SELECTED != 0 {
        ACCENT_PRESSED
    } else {
        ACCENT
    };
    unsafe {
        let background = CreateSolidBrush(BACKGROUND);
        FillRect(hdc, &rect, background);
        DeleteObject(background as _);
        let shape = CreateRoundRectRgn(
            rect.left,
            rect.top,
            rect.right + 1,
            rect.bottom + 1,
            radius,
            radius,
        );
        let brush = CreateSolidBrush(fill);
        FillRgn(hdc, shape, brush);
        if item.itemState & ODS_FOCUS != 0 {
            // Keyboard focus stays visible: a ring in the text color around the button.
            let ring = CreateSolidBrush(TEXT);
            FrameRgn(hdc, shape, ring, 1, 1);
            DeleteObject(ring as _);
        }
        DeleteObject(brush as _);
        DeleteObject(shape as _);
        SetBkMode(hdc, TRANSPARENT as _);
        SetTextColor(hdc, 0x00FFFFFF);
        DrawTextW(
            hdc,
            w!("確定"),
            -1,
            &mut rect,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );
    }
}

unsafe extern "system" fn maintenance_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> isize {
    match message {
        WM_INITDIALOG => {
            unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, lparam) };
            let layout = unsafe { &mut *(lparam as *mut Option<Layout>) };
            let mut rules: Vec<_> = MAINTENANCE_BUTTONS
                .iter()
                .map(|&id| Rule::new(id, [End, End], [Start, Start]))
                .collect();
            rules.extend(
                DIVIDERS
                    .take(5)
                    .map(|id| Rule::new(id, [Start, End], [Start, Start])),
            );
            rules.push(Rule::new(UPDATE_PROGRESS, [Start, End], [Start, Start]));
            *layout = Layout::capture(hwnd, &rules).ok();
            let checked = if crate::control::auto_update_disabled_marker()
                .is_ok_and(|marker| !marker.exists())
            {
                BST_CHECKED
            } else {
                BST_UNCHECKED
            };
            unsafe { CheckDlgButton(hwnd, AUTO_UPDATE, checked) };
            let release = weasel_native_protocol::update::installed_release();
            // A release install names its tag in show_update_status instead.
            if release.is_none() {
                let version = wide(&format!(
                    "版本 {}（{}）",
                    env!("WEASEL_BUILD_VERSION"),
                    env!("WEASEL_BUILD_COMMIT")
                ));
                unsafe { SetDlgItemTextW(hwnd, 2315, version.as_ptr()) };
            }
            if release.is_some() {
                show_update_hour(hwnd);
                // So a release published since the last daily check is offered now.
                let _ = std::env::current_exe().and_then(|program| {
                    std::process::Command::new(program)
                        .arg("--check-update")
                        .creation_flags(CREATE_NO_WINDOW)
                        .spawn()
                });
            } else {
                unsafe { ShowWindow(GetDlgItem(hwnd, UPDATE_HOUR), SW_HIDE) };
            }
            unsafe { SetTimer(hwnd, 1, 400, None) };
            show_update_status(hwnd);
        }
        WM_TIMER => {
            show_update_status(hwnd);
            offer_update(hwnd);
        }
        WM_COMMAND
            if (wparam >> 16) as u32 == CBN_SELCHANGE
                && (wparam & 0xffff) as i32 == UPDATE_HOUR =>
        {
            let picked =
                unsafe { SendMessageW(GetDlgItem(hwnd, UPDATE_HOUR), CB_GETCURSEL, 0, 0) };
            if let Ok(hour) = u16::try_from(picked)
                && let Err(error) = crate::schedule::set_hour(hour)
            {
                crate::control::show_error(&error);
            }
        }
        WM_CTLCOLORDLG | WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => return card(wparam, lparam),
        WM_SIZE => {
            let layout = unsafe {
                (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Option<Layout>).as_ref()
            };
            if let Some(layout) = layout.and_then(Option::as_ref) {
                unsafe { layout.handle(hwnd, message, lparam) };
            }
            thin_dividers(hwnd);
        }
        WM_COMMAND if (wparam >> 16) as u32 == BN_CLICKED => {
            let id = (wparam & 0xffff) as i32;
            if id == UNINSTALL {
                uninstall(hwnd);
                return 1;
            }
            let argument = if id == UPDATE_BUTTON {
                let state = weasel_native_protocol::update::UpdateState::read_installed();
                let view = weasel_native_protocol::update::UpdateState::settings_view(
                    state.as_ref(),
                    &installed_version(),
                );
                if !view.button_enabled {
                    return 1;
                }
                view.button_action
            } else {
                let Some(&(_, argument)) =
                    MAINTENANCE_ACTIONS.iter().find(|(action, _)| *action == id)
                else {
                    return 0;
                };
                argument
            };
            if let Err(error) = std::env::current_exe().and_then(|program| {
                std::process::Command::new(program)
                    .arg(argument)
                    .creation_flags(CREATE_NO_WINDOW)
                    .spawn()
            }) {
                let text = wide(&format!("無法完成操作：{error}"));
                unsafe {
                    MessageBoxW(hwnd, text.as_ptr(), w!("小狼毫 Rust"), MB_OK | MB_ICONWARNING)
                };
            } else if id == UPDATE_BUTTON {
                show_update_status(hwnd);
            }
        }
        _ => return 0,
    }
    1
}

/// 移除輸入法: asks first, then runs uninstall_weasel_rust.py from the program folder and reports how it ended.
/// The window stays hidden meanwhile; the script asks for the administrator permission itself.
fn uninstall(page: HWND) {
    let data = std::env::var("LOCALAPPDATA").map_or_else(
        |_| "%LOCALAPPDATA%\\WeaselRustLab".to_owned(),
        |base| format!("{base}\\WeaselRustLab"),
    );
    let question = wide(&format!(
        "要從這台電腦移除小狼毫 Rust 嗎？\n\n\
         會移除：\n\
         ．Windows 輸入法清單中的「小狼毫 Rust」鍵盤與輸入法註冊\n\
         ．開機啟動項目與自動更新\n\
         ．程式檔（C:\\Program Files\\WeaselRustLab）\n\n\
         會保留：\n\
         ．你的詞庫與設定（{data}）\n\n\
         過程中會跳出一次 Windows 權限確認。"
    ));
    let asked = unsafe {
        MessageBoxW(
            page,
            question.as_ptr(),
            w!("移除小狼毫 Rust"),
            MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
        )
    };
    if asked != IDYES {
        return;
    }
    let host = unsafe { GetParent(page) };
    unsafe { ShowWindow(host, SW_HIDE) };
    let (icon, text) = match run_uninstall() {
        Ok(0) => (MB_ICONINFORMATION, "已移除小狼毫 Rust。".to_owned()),
        Ok(RESTART_NEEDED) => (
            MB_ICONINFORMATION,
            "已移除小狼毫 Rust。仍被其他程式使用的檔案，會在重新啟動電腦後自動清除。".to_owned(),
        ),
        Ok(CANCELLED) => (
            MB_ICONWARNING,
            "已取消：沒有取得系統管理員權限。輸入法鍵盤與開機啟動項目已先移除，再按一次「移除…」即可完成。".to_owned(),
        ),
        Ok(code) => (
            MB_ICONWARNING,
            format!(
                "移除沒有完成（結束代碼 {code}）。詳細記錄在 {data}\\logs\\uninstall.log。\n\n\
                 可以先到 Windows 設定的「時間與語言 > 語言與地區」移除「小狼毫 Rust」鍵盤，再重試一次。"
            ),
        ),
        Err(error) => (MB_ICONWARNING, format!("無法完成操作：{error}")),
    };
    let text = wide(&text);
    unsafe {
        MessageBoxW(ptr::null_mut(), text.as_ptr(), w!("移除小狼毫 Rust"), MB_OK | icon | MB_SETFOREGROUND)
    };
    if icon == MB_ICONINFORMATION {
        unsafe { EndDialog(host, IDCANCEL as isize) };
    } else {
        unsafe { ShowWindow(host, SW_SHOW) };
    }
}

/// Resolves Python for installed runtime scripts: bundled `<exe_dir>\python\python.exe` first,
/// then `py.exe -3`, then `python.exe` on PATH.
fn python_command() -> io::Result<(std::path::PathBuf, Vec<&'static str>)> {
    let bundled = std::env::current_exe()?
        .parent()
        .map(|dir| dir.join("python").join("python.exe"));
    if let Some(bundled) = bundled
        && bundled.is_file()
    {
        return Ok((bundled, Vec::new()));
    }
    let py_launcher = std::path::Path::new(&std::env::var_os("SystemRoot").unwrap_or_default())
        .join("py.exe");
    if py_launcher.is_file() {
        return Ok((py_launcher, vec!["-3"]));
    }
    Ok((std::path::PathBuf::from("python.exe"), Vec::new()))
}

/// Waits for the script and returns its exit code.
fn run_uninstall() -> io::Result<i32> {
    let script = std::env::current_exe()?.with_file_name("uninstall_weasel_rust.py");
    std::fs::metadata(&script)?;
    crate::control::info("正在移除小狼毫 Rust，完成後會再通知。");
    let (python, prefix_args) = python_command()?;
    std::process::Command::new(python)
        .args(prefix_args)
        .arg(script)
        .creation_flags(CREATE_NO_WINDOW)
        .status()?
        .code()
        .ok_or_else(|| io::Error::other("the removal was stopped"))
}

/// The release tag of this installation, or the commit of a build made from source.
fn installed_version() -> String {
    weasel_native_protocol::update::installed_release()
        .unwrap_or_else(|| env!("WEASEL_BUILD_COMMIT").to_owned())
}

/// Every day at 00:00 to 23:00, with the saved hour selected.
fn show_update_hour(hwnd: HWND) {
    let checkbox = wide("每天自動安裝更新");
    unsafe { SetDlgItemTextW(hwnd, AUTO_UPDATE, checkbox.as_ptr()) };
    let list = unsafe { GetDlgItem(hwnd, UPDATE_HOUR) };
    for hour in 0..24 {
        let label = wide(&format!("{hour:02}:00"));
        unsafe { SendMessageW(list, CB_ADDSTRING, 0, label.as_ptr() as LPARAM) };
    }
    unsafe { SendMessageW(list, CB_SETCURSEL, crate::schedule::hour() as WPARAM, 0) };
}

/// Asks once per window whether to install a newer release.
fn offer_update(page: HWND) {
    static ASKED: AtomicBool = AtomicBool::new(false);
    let Some(installed) = weasel_native_protocol::update::installed_release() else {
        return;
    };
    let Some(state) = weasel_native_protocol::update::UpdateState::read_installed() else {
        return;
    };
    if !state.has_available_update()
        || state.remote_short == installed
        || ASKED.swap(true, Ordering::Relaxed)
    {
        return;
    }
    let question = wide(&format!(
        "有新版本 {}（目前 {installed}）。要現在安裝嗎？\n\n\
         安裝在背景進行，不需要系統管理員權限，完成後輸入法服務會自動重啟。",
        state.remote_short
    ));
    let answer = unsafe {
        MessageBoxW(
            GetParent(page),
            question.as_ptr(),
            w!("小狼毫 Rust 更新"),
            MB_YESNO | MB_ICONINFORMATION,
        )
    };
    if answer == IDYES
        && let Err(error) = std::env::current_exe().and_then(|program| {
            std::process::Command::new(program)
                .arg("--apply-update")
                .creation_flags(CREATE_NO_WINDOW)
                .spawn()
        })
    {
        crate::control::show_error(&error);
    }
}

/// Mirrors installer\auto_update.py's structured progress next to the update button.
/// Shows version + behind count + percentage while active, and hides the progress bar once done.
fn show_update_status(hwnd: HWND) {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn EnableWindow(hwnd: HWND, enable: i32) -> i32;
    }
    use weasel_native_protocol::update::UpdateState;

    let state = UpdateState::read_installed();
    let view = UpdateState::settings_view(state.as_ref(), &installed_version());
    let message = wide(&view.status_text);
    let button_label = wide(view.button_text);
    let bar = unsafe { GetDlgItem(hwnd, UPDATE_PROGRESS) };
    let button = unsafe { GetDlgItem(hwnd, UPDATE_BUTTON) };
    // Read every time: this window stays open while an update restarts only the server.
    if let Some(release) = weasel_native_protocol::update::installed_release() {
        let version = wide(&format!("版本 {release}"));
        unsafe { SetDlgItemTextW(hwnd, 2315, version.as_ptr()) };
    }
    unsafe {
        SetDlgItemTextW(hwnd, UPDATE_TEXT, message.as_ptr());
        SetDlgItemTextW(hwnd, UPDATE_BUTTON, button_label.as_ptr());
        EnableWindow(button, i32::from(view.button_enabled));
        match view.progress_percent {
            Some(percent) => {
                SendMessageW(bar, PBM_SETPOS, percent as WPARAM, 0);
                ShowWindow(bar, SW_SHOW);
            }
            None => {
                SendMessageW(bar, PBM_SETPOS, 0, 0);
                ShowWindow(bar, SW_HIDE);
            }
        }
    }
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
        WM_CTLCOLORDLG | WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => return card(wparam, lparam),
        WM_INITDIALOG => {
            let state = unsafe { &mut *(lparam as *mut Switcher<'_>) };
            unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, lparam) };
            let rules = [
                Rule::new(2310, [Start, End], [Start, Start]),
                Rule::new(SCHEMAS, [Start, Half], [Start, End]),
                Rule::new(SCHEMA_DESCRIPTION, [Half, End], [Start, End]),
                Rule::new(2401, [Start, End], [End, End]),
                Rule::new(HOTKEY_HELP, [Start, Start], [End, End]),
                Rule::new(HOTKEYS, [Start, End], [End, End]),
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
            thin_dividers(hwnd);
            fill_schema_column(unsafe { GetDlgItem(hwnd, SCHEMAS) });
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
                        let details = wide(&describe(schema, &hotkey_text(state.settings)));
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

/// Sizes the only column to the list's client width, which already excludes a shown scroll bar.
fn fill_schema_column(list: HWND) {
    let mut area = RECT::default();
    if unsafe { GetClientRect(list, &mut area) } != 0 {
        unsafe { SendMessageW(list, LVM_SETCOLUMNWIDTH, 0, area.right as LPARAM) };
    }
}

fn populate_switcher(hwnd: HWND, settings: &Settings) -> io::Result<()> {
    let list = unsafe { GetDlgItem(hwnd, SCHEMAS) };
    let flags = LVS_EX_CHECKBOXES | LVS_EX_FULLROWSELECT | LVS_EX_DOUBLEBUFFER;
    unsafe {
        // The Explorer theme gives the list Windows 11 selection; a 1-pixel-wide image list
        // sets a roomier 28-pixel row height.
        SetWindowTheme(list, w!("Explorer"), ptr::null());
        let rows = ImageList_Create(1, px(hwnd, 28), ILC_COLOR32, 1, 0);
        SendMessageW(list, LVM_SETIMAGELIST, LVSIL_SMALL as usize, rows as LPARAM);
    }
    let mut heading = wide("方案名稱");
    let column = LVCOLUMNW {
        mask: LVCF_WIDTH | LVCF_TEXT,
        cx: 100,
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
    fill_schema_column(list);
    let hotkeys = wide(&hotkey_text(settings));
    unsafe {
        SetDlgItemTextW(hwnd, HOTKEYS, hotkeys.as_ptr());
        SetDlgItemTextW(hwnd, SCHEMA_DESCRIPTION, w!("選取一個輸入方案以查看說明"));
    }
    Ok(())
}

/// librime names keys the X11 way ("Control+grave, F4"); show them as people type them.
fn hotkey_text(settings: &Settings) -> String {
    settings
        .hotkeys
        .replace("Control", "Ctrl")
        .replace("grave", "`")
        .replace(", ", "、")
}

/// The schema's own description, then how to use what its deployed settings declare.
fn describe(schema: &Schema, hotkeys: &str) -> String {
    let mut text = schema.details.trim_end().to_owned();
    if !schema.prefixes.is_empty() {
        text.push_str(
            "\n\n【前綴與結束鍵】\n\
             前綴是打在最前面的鍵：先打前綴，後面的按鍵就改查另一套字典，組字區會出現下表的模式名稱，\
             有的模式還會在候選列出用法。\n\
             結束鍵寫在「…」後面：按下後，接著打的字回到本方案。沒有結束鍵的模式，打完直接選字。\n",
        );
        for prefix in &schema.prefixes {
            text.push_str(&format!("\n「{}」", prefix.keys));
            if let Some(suffix) = &prefix.suffix {
                text.push_str(&format!(" … 「{suffix}」"));
            }
            if let Some(name) = &prefix.name {
                text.push_str(&format!("　{name}"));
            }
        }
        let phonetic = schema
            .prefixes
            .iter()
            .find(|prefix| prefix.name.as_deref().is_some_and(|name| name.contains("注音文")));
        if let Some(prefix) = phonetic {
            text.push_str(&format!(
                "\n\n【注音文】\n先打「{}」，再照平常打注音的按鍵輸入，候選就是注音符號本身（例如 ㄅㄆㄇ），不會轉成國字。",
                prefix.keys
            ));
            if let Some(suffix) = &prefix.suffix {
                text.push_str(&format!("按結束鍵「{suffix}」後，可以接著打中文。"));
            }
        }
    }
    // Schemas that mix languages, such as 洋蔥 mix-in, list in their name which key after a
    // spelling gives which script, such as 〔拉日 ˇ ˋ 韓〕.
    let legend = schema
        .choice
        .name
        .split_once('〔')
        .and_then(|(_, rest)| rest.split_once('〕'))
        .map(|(legend, _)| legend.trim());
    if let Some(legend) = legend.filter(|legend| !legend.is_empty()) {
        text.push_str(&format!(
            "\n\n【聲調尾綴】\n這個方案可以直接打外語：用同一組按鍵照外語的拼字打（例如英文、日文羅馬字），最後補一個尾綴鍵，\
             候選就會出現拉丁字母、假名或韓文。哪個鍵出哪種文字，看方案名稱的〔{legend}〕，細節見最上面的作者說明。"
        ));
    }
    if !schema.switches.is_empty() {
        let switches: Vec<_> = schema.switches.iter().map(|states| states.join("／")).collect();
        text.push_str(&format!(
            "\n\n【方案選單】\n按 {hotkeys} 開啟，可以切換輸入方案，以及：{}。",
            switches.join("、")
        ));
    }
    text.replace('\n', "\r\n")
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
            CheckDlgButton(hwnd, INLINE_PREEDIT, checked);
            SetWindowTheme(GetDlgItem(hwnd, COLOR_SCHEME), w!("Explorer"), ptr::null());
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
        WM_CTLCOLORDLG | WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => return card(wparam, lparam),
        WM_INITDIALOG => {
            unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, lparam) };
            let state = unsafe { &mut *(lparam as *mut Appearance<'_>) };
            let rules = [
                Rule::new(2310, [Start, End], [Start, Start]),
                Rule::new(COLOR_SCHEME, [Start, Half], [Start, End]),
                Rule::new(PREVIEW, [Half, End], [Start, End]),
                Rule::new(PREVIEW_HINT, [Half, End], [End, End]),
                Rule::new(2401, [Start, End], [End, End]),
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
            let handled = state
                .and_then(|state| state.layout.as_ref())
                .is_some_and(|layout| unsafe { layout.handle(hwnd, message, lparam) });
            thin_dividers(hwnd);
            return isize::from(handled);
        }
        // Sent before WM_INITDIALOG, so it only uses the window's DPI.
        WM_MEASUREITEM if wparam == COLOR_SCHEME as WPARAM => {
            let item = unsafe { &mut *(lparam as *mut MEASUREITEMSTRUCT) };
            item.itemHeight = px(hwnd, 32) as u32;
        }
        WM_DRAWITEM if wparam == COLOR_SCHEME as WPARAM => {
            let state = unsafe {
                (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Appearance<'_>).as_ref()
            };
            let item = unsafe { &*(lparam as *const DRAWITEMSTRUCT) };
            if let Some(scheme) = state.and_then(|state| state.settings.schemes.get(item.itemID as usize)) {
                let white = unsafe { GetStockObject(WHITE_BRUSH) } as HBRUSH;
                draw_choice(hwnd, item, white, &scheme.name);
            }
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

struct ErrorLogPage {
    primary_dir: PathBuf,
    local_low_dir: Option<PathBuf>,
    layout: Option<Layout>,
    font: HFONT,
    text_len: usize,
}

impl Drop for ErrorLogPage {
    fn drop(&mut self) {
        if !self.font.is_null() {
            unsafe { DeleteObject(self.font as _) };
        }
    }
}

impl ErrorLogPage {
    fn refresh(&mut self, hwnd: HWND) {
        #[link(name = "user32")]
        unsafe extern "system" {
            fn EnableWindow(hwnd: HWND, enable: i32) -> i32;
        }
        let snapshot = error_log::load(&self.primary_dir, self.local_low_dir.as_deref());
        let summary = wide(&snapshot.summary);
        let body = wide(&snapshot.body);
        self.text_len = body.len().saturating_sub(1);
        let edit = unsafe { GetDlgItem(hwnd, ERROR_LOG_TEXT) };
        unsafe {
            SetDlgItemTextW(hwnd, ERROR_LOG_SUMMARY, summary.as_ptr());
            SetDlgItemTextW(hwnd, ERROR_LOG_TEXT, body.as_ptr());
            EnableWindow(GetDlgItem(hwnd, ERROR_LOG_COPY), i32::from(snapshot.has_entries));
            EnableWindow(GetDlgItem(hwnd, ERROR_LOG_CLEAR), i32::from(snapshot.has_entries));
            if snapshot.has_entries {
                let end = self.text_len;
                SendMessageW(edit, EM_SETSEL, end, end as LPARAM);
                SendMessageW(edit, EM_SCROLLCARET, 0, 0);
            }
        }
    }

    fn copy(&self, hwnd: HWND) {
        let edit = unsafe { GetDlgItem(hwnd, ERROR_LOG_TEXT) };
        let end = self.text_len;
        unsafe {
            SendMessageW(edit, EM_SETSEL, 0, -1);
            SendMessageW(edit, WM_COPY, 0, 0);
            SendMessageW(edit, EM_SETSEL, end, end as LPARAM);
            SendMessageW(edit, EM_SCROLLCARET, 0, 0);
            SetDlgItemTextW(hwnd, ERROR_LOG_SUMMARY, w!("已複製錯誤記錄到剪貼簿。"));
        }
    }

    fn clear(&mut self, hwnd: HWND) {
        let asked = unsafe {
            MessageBoxW(
                hwnd,
                w!("確定要清除所有錯誤記錄嗎？"),
                w!("小狼毫 Rust"),
                MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2,
            )
        };
        if asked != IDYES {
            return;
        }
        if let Err(error) = error_log::clear(&self.primary_dir, self.local_low_dir.as_deref()) {
            let text = wide(&format!("無法清除錯誤記錄：{error}"));
            unsafe {
                MessageBoxW(hwnd, text.as_ptr(), w!("小狼毫 Rust"), MB_OK | MB_ICONWARNING)
            };
        }
        self.refresh(hwnd);
    }

    fn open_folder(&self, hwnd: HWND) {
        let result = std::fs::create_dir_all(&self.primary_dir)
            .and_then(|()| crate::control::open(self.primary_dir.as_os_str()));
        if let Err(error) = result {
            let text = wide(&format!("無法開啟資料夾：{error}"));
            unsafe {
                MessageBoxW(hwnd, text.as_ptr(), w!("小狼毫 Rust"), MB_OK | MB_ICONWARNING)
            };
        }
    }
}

unsafe extern "system" fn error_log_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> isize {
    match message {
        WM_INITDIALOG => {
            unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, lparam) };
            let state = unsafe { &mut *(lparam as *mut ErrorLogPage) };
            let rules = [
                Rule::new(ERROR_LOG_SUMMARY, [Start, End], [Start, Start]),
                Rule::new(ERROR_LOG_TEXT, [Start, End], [Start, End]),
                Rule::new(2401, [Start, End], [End, End]),
                Rule::new(ERROR_LOG_REFRESH, [Start, Start], [End, End]),
                Rule::new(ERROR_LOG_COPY, [Start, Start], [End, End]),
                Rule::new(ERROR_LOG_CLEAR, [Start, Start], [End, End]),
                Rule::new(ERROR_LOG_OPEN_FOLDER, [End, End], [End, End]),
            ];
            state.layout = Layout::capture(hwnd, &rules).ok();
            let height = -(9 * unsafe { GetDpiForWindow(hwnd) } as i32 / 72);
            state.font = unsafe {
                CreateFontW(
                    height,
                    0,
                    0,
                    0,
                    FW_NORMAL as _,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    5, // CLEARTYPE_QUALITY
                    0,
                    w!("Consolas"),
                )
            };
            unsafe {
                SendDlgItemMessageW(hwnd, ERROR_LOG_TEXT, WM_SETFONT, state.font as WPARAM, 0);
                SendDlgItemMessageW(hwnd, ERROR_LOG_TEXT, EM_SETLIMITTEXT, 256 * 1024, 0);
            }
            state.refresh(hwnd);
        }
        WM_REFRESH_ERROR_LOG => {
            if let Some(state) =
                unsafe { (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut ErrorLogPage).as_mut() }
            {
                state.refresh(hwnd);
            }
        }
        WM_CTLCOLORDLG | WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => return card(wparam, lparam),
        WM_SIZE => {
            let state =
                unsafe { (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const ErrorLogPage).as_ref() };
            let handled = state
                .and_then(|state| state.layout.as_ref())
                .is_some_and(|layout| unsafe { layout.handle(hwnd, message, lparam) });
            thin_dividers(hwnd);
            return isize::from(handled);
        }
        WM_COMMAND if (wparam >> 16) as u32 == BN_CLICKED => {
            let state =
                unsafe { (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut ErrorLogPage).as_mut() };
            let Some(state) = state else {
                return 0;
            };
            match (wparam & 0xffff) as i32 {
                ERROR_LOG_REFRESH => state.refresh(hwnd),
                ERROR_LOG_COPY => state.copy(hwnd),
                ERROR_LOG_CLEAR => state.clear(hwnd),
                ERROR_LOG_OPEN_FOLDER => state.open_folder(hwnd),
                _ => return 0,
            }
        }
        _ => return 0,
    }
    1
}

