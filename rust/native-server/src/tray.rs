use std::cell::Cell;
use std::fs::{self, OpenOptions};
use std::io;
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::ptr::{null, null_mut};
use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use weasel_native_protocol::{
    PROFILE_NAME,
    menu::{RESIDENT_TRAY_CLASS, ResolvedMenuEntry, SHOW_TRAY_MENU, resolve_menu},
    update::UpdateState,
};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
use windows_sys::Win32::UI::Controls::{LIM_SMALL, LoadIconMetric};
use std::time::Duration;
use windows_sys::Win32::UI::Shell::{
    NIF_GUID, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIIF_ERROR, NIIF_INFO,
    NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETFOCUS, NIM_SETVERSION, NIN_SELECT,
    NOTIFYICON_VERSION_4, NOTIFYICONDATAW, NOTIFYICONIDENTIFIER, Shell_NotifyIconGetRect,
    Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::{GUID, w};

const ICON_GUID: GUID = GUID::from_u128(0xe0f2b4fa_44d9_49b1_a604_9bb79e7d00b6);
const WM_NOTIFY_ICON: u32 = WM_APP + 1;
const NIN_KEYSELECT: u32 = NIN_SELECT | 1;

thread_local! {
    static TASKBAR_CREATED: Cell<u32> = const { Cell::new(0) };
}

pub(crate) struct Tray {
    hwnd: usize,
    thread: Option<JoinHandle<()>>,
}

pub(crate) fn start() -> io::Result<Tray> {
    let (ready, handle) = mpsc::sync_channel(1);
    let thread = thread::Builder::new()
        .name("weasel-tray".into())
        .spawn(move || {
            let class: Vec<_> = RESIDENT_TRAY_CLASS.encode_utf16().chain([0]).collect();
            let window = match Window::new(class.as_ptr()) {
                Ok(window) => window,
                Err(error) => {
                    let _ = ready.send(Err(error));
                    return;
                }
            };
            // Explorer can be unavailable at startup. The engine only waits for the HWND.
            if ready.send(Ok(window.0 as usize)).is_ok()
                && let Err(error) = window.run_tray()
            {
                eprintln!("Weasel Rust tray: {error}");
            }
        })?;
    let hwnd = handle
        .recv()
        .map_err(|_| io::Error::other("tray window thread stopped during startup"))??;
    Ok(Tray {
        hwnd,
        thread: Some(thread),
    })
}

impl Drop for Tray {
    fn drop(&mut self) {
        // A window message can be dispatched even in TrackPopupMenuEx's modal loop.
        if unsafe { PostMessageW(self.hwnd as HWND, WM_CLOSE, 0, 0) } != 0 {
            let _ = self.thread.take().expect("tray owns its thread").join();
        }
    }
}

pub(crate) fn show_menu(x: i32, y: i32) -> io::Result<()> {
    let mut point = POINT { x, y };
    if (x, y) == (-1, -1) && unsafe { GetCursorPos(&mut point) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let window = Window::new(w!("WeaselRust.Tray"))?;
    popup(window.0, point)?;
    Ok(())
}

struct Window(HWND);

impl Window {
    fn new(class_name: *const u16) -> io::Result<Self> {
        let instance = unsafe { GetModuleHandleW(null()) };
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            lpszClassName: class_name,
            ..Default::default()
        };
        if unsafe { RegisterClassW(&class) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                class.lpszClassName,
                null(),
                WS_POPUP,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                instance,
                null(),
            )
        };
        if hwnd.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(hwnd))
    }

    fn run_tray(&self) -> io::Result<()> {
        let taskbar_created = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
        if taskbar_created == 0 {
            return Err(io::Error::last_os_error());
        }
        TASKBAR_CREATED.set(taskbar_created);
        if let Err(error) = add_icon(self.0) {
            eprintln!("Weasel Rust tray: {error}");
        }
        let mut message = MSG::default();
        let result = loop {
            match unsafe { GetMessageW(&mut message, null_mut(), 0, 0) } {
                -1 => break Err(io::Error::last_os_error()),
                0 => break Ok(()),
                _ => unsafe {
                    TranslateMessage(&message);
                    DispatchMessageW(&message);
                },
            }
        };
        unsafe { Shell_NotifyIconW(NIM_DELETE, &icon_data(self.0)) };
        result
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        unsafe { DestroyWindow(self.0) };
    }
}

/// A Windows notification banner (no buttons) for the tray icon.
pub(crate) fn banner(text: &str, error: bool) -> NOTIFYICONDATAW {
    let mut info = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        uFlags: NIF_INFO,
        dwInfoFlags: if error { NIIF_ERROR } else { NIIF_INFO },
        ..Default::default()
    };
    fill(&mut info.szInfoTitle, PROFILE_NAME);
    fill(&mut info.szInfo, text);
    info
}

/// Shows the banner on the running server's resident tray icon. False when no server owns one
/// or Windows refuses the icon (for example a build outside the installed program directory).
pub(crate) fn notify_resident(banner: &NOTIFYICONDATAW) -> bool {
    let class: Vec<_> = RESIDENT_TRAY_CLASS.encode_utf16().chain([0]).collect();
    let hwnd = unsafe { FindWindowW(class.as_ptr(), null()) };
    if hwnd.is_null() {
        return false;
    }
    let mut modify = *banner;
    modify.hWnd = hwnd;
    modify.uFlags |= NIF_GUID;
    modify.guidItem = ICON_GUID;
    // Windows queues a new banner behind the one on screen, so a quick redeploy's result
    // would wait out the whole "正在重新部署" banner. An empty text removes the shown one first.
    let mut dismiss = modify;
    dismiss.szInfo = [0; 256];
    unsafe { Shell_NotifyIconW(NIM_MODIFY, &dismiss) };
    unsafe { Shell_NotifyIconW(NIM_MODIFY, &modify) != 0 }
}

/// Posts a deploy state (`DEPLOY_*`) to every input indicator, which shows it instead of 中/英.
pub(crate) fn deploy_status(status: usize) {
    use weasel_native_protocol::menu::{DEPLOY_STATUS, DEPLOY_STATUS_CLASS};
    let class: Vec<_> = DEPLOY_STATUS_CLASS.encode_utf16().chain([0]).collect();
    let mut window = null_mut();
    loop {
        window = unsafe { FindWindowExW(HWND_MESSAGE, window, class.as_ptr(), null()) };
        if window.is_null() {
            break;
        }
        unsafe { PostMessageW(window, DEPLOY_STATUS, status, 0) };
    }
}

/// Shows a Windows notification, on the resident tray icon when possible and otherwise on a
/// short-lived icon of this process, which is kept until the banner has been read.
pub(crate) fn notify(text: &str, error: bool) {
    let mut info = banner(text, error);
    if notify_resident(&info) {
        return;
    }
    let window = unsafe {
        CreateWindowExW(
            0,
            w!("STATIC"),
            null(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        )
    };
    if window.is_null() {
        eprintln!("Weasel Rust notification: {}", io::Error::last_os_error());
        return;
    }
    info.hWnd = window;
    info.uID = 1;
    info.uFlags |= NIF_ICON | NIF_TIP;
    fill(&mut info.szTip, PROFILE_NAME);
    unsafe { LoadIconMetric(GetModuleHandleW(null()), 100 as _, LIM_SMALL, &mut info.hIcon) };
    if unsafe { Shell_NotifyIconW(NIM_ADD, &info) } != 0 {
        thread::sleep(Duration::from_secs(6));
        unsafe { Shell_NotifyIconW(NIM_DELETE, &info) };
    } else {
        eprintln!("Weasel Rust notification: {}", io::Error::last_os_error());
    }
    unsafe {
        DestroyIcon(info.hIcon);
        DestroyWindow(window);
    }
}

fn fill(target: &mut [u16], text: &str) {
    let limit = target.len() - 1;
    for (unit, value) in target.iter_mut().zip(text.encode_utf16().take(limit)) {
        *unit = value;
    }
}

fn icon_data(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uFlags: NIF_GUID,
        guidItem: ICON_GUID,
        ..Default::default()
    }
}

fn add_icon(hwnd: HWND) -> io::Result<()> {
    let mut icon = icon_data(hwnd);
    icon.uFlags |= NIF_ICON | NIF_MESSAGE | NIF_SHOWTIP | NIF_TIP;
    icon.uCallbackMessage = WM_NOTIFY_ICON;
    for (unit, value) in icon.szTip.iter_mut().zip(PROFILE_NAME.encode_utf16()) {
        *unit = value;
    }
    let status = unsafe {
        LoadIconMetric(
            GetModuleHandleW(null()),
            100 as _,
            LIM_SMALL,
            &mut icon.hIcon,
        )
    };
    if status < 0 {
        return Err(io::Error::other(format!(
            "could not load Weasel icon (0x{status:08x})"
        )));
    }
    let added = unsafe { Shell_NotifyIconW(NIM_ADD, &icon) };
    unsafe { DestroyIcon(icon.hIcon) };
    if added == 0 {
        return Err(io::Error::other("Shell_NotifyIconW(NIM_ADD) failed"));
    }
    let mut icon = icon_data(hwnd);
    icon.Anonymous.uVersion = NOTIFYICON_VERSION_4;
    if unsafe { Shell_NotifyIconW(NIM_SETVERSION, &icon) } == 0 {
        unsafe { Shell_NotifyIconW(NIM_DELETE, &icon) };
        return Err(io::Error::other("Shell_NotifyIconW(NIM_SETVERSION) failed"));
    }
    Ok(())
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_CLOSE => unsafe {
            EndMenu();
            PostQuitMessage(0);
        },
        SHOW_TRAY_MENU => {
            let point = POINT {
                x: wparam as i32,
                y: lparam as i32,
            };
            if let Err(error) = tray_popup(hwnd, point) {
                crate::control::show_error(&error);
            }
        }
        WM_NOTIFY_ICON => {
            if matches!(
                lparam as u16 as u32,
                WM_CONTEXTMENU | NIN_SELECT | NIN_KEYSELECT
            ) {
                let point = POINT {
                    x: wparam as i16 as i32,
                    y: (wparam >> 16) as i16 as i32,
                };
                match tray_popup(hwnd, point) {
                    Ok(true) => (),
                    Ok(false) => {
                        unsafe { Shell_NotifyIconW(NIM_SETFOCUS, &icon_data(hwnd)) };
                    }
                    Err(error) => crate::control::show_error(&error),
                }
            }
        }
        other if other >= 0xc000 && other == TASKBAR_CREATED.get() => {
            if let Err(error) = add_icon(hwnd) {
                eprintln!("Weasel Rust tray: {error}");
            }
        }
        _ => return unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
    0
}

fn tray_popup(hwnd: HWND, mut point: POINT) -> io::Result<bool> {
    if (point.x, point.y) == (-1, -1) {
        let icon = NOTIFYICONIDENTIFIER {
            cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
            guidItem: ICON_GUID,
            ..Default::default()
        };
        let mut rect = RECT::default();
        let status = unsafe { Shell_NotifyIconGetRect(&icon, &mut rect) };
        if status < 0 {
            return Err(io::Error::other(format!(
                "Shell_NotifyIconGetRect failed (0x{status:08x})"
            )));
        }
        point = POINT {
            x: rect.left,
            y: rect.top,
        };
    }
    popup(hwnd, point)
}

struct PopupMenu(HMENU);

impl Drop for PopupMenu {
    fn drop(&mut self) {
        unsafe { DestroyMenu(self.0) };
    }
}

fn popup(hwnd: HWND, point: POINT) -> io::Result<bool> {
    let menu = PopupMenu(unsafe { CreatePopupMenu() });
    if menu.0.is_null() {
        return Err(io::Error::last_os_error());
    }
    let state = UpdateState::read_installed();
    let entries = resolve_menu(state.as_ref());
    for entry in &entries {
        let appended = match entry {
            ResolvedMenuEntry::Separator => unsafe { AppendMenuW(menu.0, MF_SEPARATOR, 0, null()) },
            ResolvedMenuEntry::Command { id, text, .. } => {
                let text: Vec<u16> = text.encode_utf16().chain([0]).collect();
                unsafe { AppendMenuW(menu.0, MF_STRING, *id as usize, text.as_ptr()) }
            }
        };
        if appended == 0 {
            return Err(io::Error::last_os_error());
        }
    }
    let alignment = if unsafe { GetSystemMetrics(SM_MENUDROPALIGNMENT) } == 0 {
        TPM_LEFTALIGN
    } else {
        TPM_RIGHTALIGN
    };
    let selected = unsafe {
        SetForegroundWindow(hwnd);
        let id = TrackPopupMenuEx(
            menu.0,
            TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON | alignment,
            point.x,
            point.y,
            hwnd,
            null(),
        );
        PostMessageW(hwnd, WM_NULL, 0, 0);
        id as u32
    };
    if selected == 0 {
        return Ok(false);
    }
    let argument = entries.iter().find_map(|entry| match entry {
        ResolvedMenuEntry::Command { id, argument, .. } if *id == selected => Some(*argument),
        _ => None,
    });
    let argument = argument.ok_or_else(|| io::Error::other("unexpected tray menu selection"))?;
    let program = std::env::current_exe()?;
    let mut command = Command::new(&program);
    command
        .current_dir(program.parent().expect("absolute executable path"))
        .creation_flags(CREATE_NO_WINDOW);
    if argument == "--restart" {
        let logs = crate::control::installed_logs()?;
        fs::create_dir_all(&logs)?;
        // The old service still owns its log streams while its successor starts.
        let append = |file| {
            OpenOptions::new()
                .create(true)
                .append(true)
                .open(logs.join(file))
        };
        command
            .arg(crate::control::RESTART_AND_SERVE)
            .stdin(Stdio::null())
            .stdout(append("server.stdout")?)
            .stderr(append("server.stderr")?);
    } else {
        command.arg(argument);
    }
    command.spawn()?;
    Ok(true)
}
