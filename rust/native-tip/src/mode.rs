use crate::ModuleRef;
use std::cell::{Cell, RefCell};
use std::ffi::OsString;
use std::os::windows::{ffi::OsStringExt, process::CommandExt};
use std::path::Path;
use std::process::{Child, Command};
use std::{ptr, rc::Rc};
use weasel_native_protocol::menu::{
    DEPLOY_DONE, DEPLOY_FAILED, DEPLOY_RUNNING, DEPLOY_STATUS, DEPLOY_STATUS_CLASS,
    RESIDENT_TRAY_CLASS, ResolvedMenuEntry, SHOW_TRAY_MENU, resolve_menu,
};
use weasel_native_protocol::update::UpdateState;
use weasel_native_protocol::{PROFILE_NAME, TIP_CLSID};
use windows::Win32::Foundation::{
    E_FAIL, E_INVALIDARG, E_POINTER, HMODULE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
    GetModuleFileNameW, GetModuleHandleExW,
};
use windows::Win32::System::Ole::{
    CONNECT_E_ADVISELIMIT, CONNECT_E_CANNOTCONNECT, CONNECT_E_NOCONNECTION,
};
use windows::Win32::System::Threading::CREATE_NO_WINDOW;
use windows::Win32::UI::TextServices::*;
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, ChangeWindowMessageFilterEx, CreateWindowExW, DefWindowProcW,
    DestroyWindow, FindWindowW, GWLP_USERDATA, GetSystemMetrics, GetWindowLongPtrW,
    GetWindowThreadProcessId, HICON, HWND_MESSAGE, IMAGE_FLAGS, IMAGE_ICON, KillTimer, LoadImageW,
    MSGFLT_ALLOW, PostMessageW, RegisterClassW, SM_CXSMICON, SM_CYSMICON, SetTimer,
    SetWindowLongPtrW, UnregisterClassW, WINDOW_EX_STYLE, WINDOW_STYLE, WM_TIMER, WNDCLASSW,
};
use windows::core::{BOOL, BSTR, Error, GUID, IUnknown, Interface, PCWSTR, Ref, Result, implement};

pub(crate) struct ModeIndicator {
    manager: ITfLangBarItemMgr,
    item: ITfLangBarItem,
    state: Rc<Mode>,
    deploy_window: Option<HWND>,
    module: HMODULE,
}

struct Mode {
    ascii: Cell<Option<bool>>,
    /// A redeploy's state, shown in place of 中/英 until it clears.
    deploy: Cell<Option<Deploy>>,
    visible: Cell<bool>,
    sink: RefCell<Option<ITfLangBarItemSink>>,
}

#[derive(Clone, Copy, PartialEq)]
enum Deploy {
    /// The spinner frame, 0..SPIN_FRAMES.
    Running(u16),
    Done,
    Failed,
}

const SPIN_FRAMES: u16 = 8;
const SPIN_TIMER: usize = 1;
const CLEAR_TIMER: usize = 2;
const SPIN_INTERVAL_MS: u32 = 120;
/// How long a result stays before 中/英 returns, unless typing clears it first.
const RESULT_MS: u32 = 4000;
/// A deploy whose result never arrives (its process was killed) stops spinning after this.
const RUNNING_LIMIT_MS: u32 = 120_000;

impl ModeIndicator {
    pub(crate) fn attach(thread: &ITfThreadMgr) -> Result<Self> {
        let manager = thread.cast::<ITfLangBarItemMgr>()?;
        let mut module = HMODULE::default();
        unsafe {
            GetModuleHandleExW(
                GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS
                    | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
                PCWSTR((crate::DllGetClassObject as *const ()).cast()),
                &mut module,
            )?;
        }
        let state = Rc::new(Mode {
            ascii: Cell::new(None),
            deploy: Cell::new(None),
            visible: Cell::new(true),
            sink: RefCell::default(),
        });
        let button: ITfLangBarItemButton = Button {
            state: state.clone(),
            module,
            _module: ModuleRef::new(),
        }
        .into();
        let item = button.cast::<ITfLangBarItem>()?;
        unsafe { manager.AddItem(&item)? };
        // Without this window the indicator still works; it only misses deploy status.
        let deploy_window = deploy_window(module, &state);
        Ok(Self {
            manager,
            item,
            state,
            deploy_window,
            module,
        })
    }

    pub(crate) fn update(&self, ascii: Option<bool>) {
        let typed_over_result = matches!(self.state.deploy.get(), Some(Deploy::Done | Deploy::Failed));
        if typed_over_result {
            self.state.deploy.set(None);
        }
        if self.state.ascii.replace(ascii) != ascii || typed_over_result {
            self.state
                .notify(TF_LBI_ICON | TF_LBI_TEXT | TF_LBI_TOOLTIP);
        }
    }
}

impl Drop for ModeIndicator {
    fn drop(&mut self) {
        let _ = unsafe { self.manager.RemoveItem(&self.item) };
        if let Some(window) = self.deploy_window {
            let _ = unsafe { DestroyWindow(window) };
            // Fails while another thread's indicator still uses the class; the last one removes it,
            // so a reloaded DLL never finds the class pointing into the unloaded one.
            let class: Vec<u16> = DEPLOY_STATUS_CLASS.encode_utf16().chain([0]).collect();
            let _ = unsafe { UnregisterClassW(PCWSTR(class.as_ptr()), Some(self.module.into())) };
        }
    }
}

fn deploy_window(module: HMODULE, state: &Rc<Mode>) -> Option<HWND> {
    let class: Vec<u16> = DEPLOY_STATUS_CLASS.encode_utf16().chain([0]).collect();
    let registration = WNDCLASSW {
        lpfnWndProc: Some(deploy_proc),
        hInstance: module.into(),
        lpszClassName: PCWSTR(class.as_ptr()),
        ..Default::default()
    };
    // Another thread of this process may have registered it already.
    unsafe { RegisterClassW(&registration) };
    let window = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(class.as_ptr()),
            PCWSTR::null(),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(module.into()),
            None,
        )
    }
    .ok()?;
    // The window lives no longer than the ModeIndicator, which keeps this Rc.
    unsafe { SetWindowLongPtrW(window, GWLP_USERDATA, Rc::as_ptr(state) as _) };
    // An elevated app would otherwise drop the status posted by a deploy at medium integrity.
    let _ = unsafe { ChangeWindowMessageFilterEx(window, DEPLOY_STATUS, MSGFLT_ALLOW, None) };
    Some(window)
}

unsafe extern "system" fn deploy_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let mode = unsafe { GetWindowLongPtrW(window, GWLP_USERDATA) } as *const Mode;
    if mode.is_null() || !matches!(message, DEPLOY_STATUS | WM_TIMER) {
        return unsafe { DefWindowProcW(window, message, wparam, lparam) };
    }
    let mode = unsafe { &*mode };
    let next = match (message, wparam.0) {
        (DEPLOY_STATUS, DEPLOY_RUNNING) => {
            unsafe { SetTimer(Some(window), SPIN_TIMER, SPIN_INTERVAL_MS, None) };
            unsafe { SetTimer(Some(window), CLEAR_TIMER, RUNNING_LIMIT_MS, None) };
            Some(Deploy::Running(0))
        }
        (DEPLOY_STATUS, DEPLOY_DONE | DEPLOY_FAILED) => {
            let _ = unsafe { KillTimer(Some(window), SPIN_TIMER) };
            unsafe { SetTimer(Some(window), CLEAR_TIMER, RESULT_MS, None) };
            Some(if wparam.0 == DEPLOY_DONE { Deploy::Done } else { Deploy::Failed })
        }
        (WM_TIMER, SPIN_TIMER) => match mode.deploy.get() {
            Some(Deploy::Running(frame)) => Some(Deploy::Running((frame + 1) % SPIN_FRAMES)),
            other => other,
        },
        (WM_TIMER, CLEAR_TIMER) => {
            let _ = unsafe { KillTimer(Some(window), SPIN_TIMER) };
            let _ = unsafe { KillTimer(Some(window), CLEAR_TIMER) };
            None
        }
        _ => return LRESULT(0),
    };
    if mode.deploy.replace(next) != next {
        mode.notify(TF_LBI_ICON | TF_LBI_TOOLTIP);
    }
    LRESULT(0)
}

impl Mode {
    fn notify(&self, flags: u32) {
        let sink = self.sink.borrow().clone();
        if let Some(sink) = sink {
            let _ = unsafe { sink.OnUpdate(flags) };
        }
    }
}

#[implement(ITfLangBarItemButton, ITfSource, Agile = false)]
struct Button {
    state: Rc<Mode>,
    module: HMODULE,
    _module: ModuleRef,
}

impl Button_Impl {
    fn start_server(&self, arguments: &[&str]) -> Result<Child> {
        let mut buffer = vec![0; 32_768];
        let len = unsafe { GetModuleFileNameW(Some(self.module), &mut buffer) } as usize;
        if len == 0 || len == buffer.len() {
            return Err(Error::from_thread());
        }

        let dll = OsString::from_wide(&buffer[..len]);
        let arch = Path::new(&dll).parent().ok_or(E_FAIL)?;
        if !matches!(
            arch.file_name().and_then(|name| name.to_str()),
            Some("x64" | "x86")
        ) {
            return Err(Error::new(
                E_FAIL,
                "Rust TIP is outside its package architecture directory",
            ));
        }
        let package = arch.parent().ok_or(E_FAIL)?;
        Command::new(package.join("weasel-native-server.exe"))
            .args(arguments)
            .current_dir(package)
            .creation_flags(CREATE_NO_WINDOW.0)
            .spawn()
            .map_err(|error| Error::new(E_FAIL, error.to_string()))
    }
}

impl ITfLangBarItem_Impl for Button_Impl {
    fn GetInfo(&self, info: *mut TF_LANGBARITEMINFO) -> Result<()> {
        if info.is_null() {
            return Err(E_POINTER.into());
        }
        let mut description = [0u16; TF_LBI_DESC_MAXLEN as usize];
        for (unit, name) in description.iter_mut().zip(PROFILE_NAME.encode_utf16()) {
            *unit = name;
        }
        unsafe {
            info.write(TF_LANGBARITEMINFO {
                clsidService: GUID::from_u128(TIP_CLSID),
                guidItem: GUID_LBI_INPUTMODE,
                dwStyle: TF_LBI_STYLE_BTN_BUTTON | TF_LBI_STYLE_BTN_MENU | TF_LBI_STYLE_SHOWNINTRAY,
                ulSort: 1,
                szDescription: description,
            })
        };
        Ok(())
    }

    fn GetStatus(&self) -> Result<u32> {
        Ok(if self.state.visible.get() {
            0
        } else {
            TF_LBI_STATUS_HIDDEN
        })
    }

    fn Show(&self, show: BOOL) -> Result<()> {
        if self.state.visible.replace(show.as_bool()) != show.as_bool() {
            self.state.notify(TF_LBI_STATUS);
        }
        Ok(())
    }

    fn GetTooltipString(&self) -> Result<BSTR> {
        match self.state.deploy.get() {
            Some(Deploy::Running(_)) => return Ok(BSTR::from("小狼毫 Rust 正在重新部署…")),
            Some(Deploy::Done) => return Ok(BSTR::from("小狼毫 Rust 已重新部署。")),
            Some(Deploy::Failed) => return Ok(BSTR::from("小狼毫 Rust 重新部署失敗。")),
            None => {}
        }
        Ok(BSTR::from(match self.state.ascii.get() {
            Some(true) => "英文模式。單按 Shift 切換，按右鍵開啟選單。",
            Some(false) => "中文模式。單按 Shift 切換，按右鍵開啟選單。",
            None => "小狼毫 Rust。單按 Shift 切換中英，按右鍵開啟選單。",
        }))
    }
}

impl ITfLangBarItemButton_Impl for Button_Impl {
    fn OnClick(&self, click: TfLBIClick, point: &POINT, _: *const RECT) -> Result<()> {
        if click == TF_LBI_CLK_RIGHT {
            let class: Vec<_> = RESIDENT_TRAY_CLASS.encode_utf16().chain([0]).collect();
            if let Ok(tray) = unsafe { FindWindowW(PCWSTR(class.as_ptr()), PCWSTR::null()) } {
                let mut pid = 0;
                if unsafe { GetWindowThreadProcessId(tray, Some(&mut pid)) } != 0 {
                    let _ = unsafe { AllowSetForegroundWindow(pid) };
                    if unsafe {
                        PostMessageW(
                            Some(tray),
                            SHOW_TRAY_MENU,
                            WPARAM(point.x as isize as usize),
                            LPARAM(point.y as isize),
                        )
                    }
                    .is_ok()
                    {
                        return Ok(());
                    }
                }
            }
            let child =
                self.start_server(&["--menu", &point.x.to_string(), &point.y.to_string()])?;
            let _ = unsafe { AllowSetForegroundWindow(child.id()) };
        }
        Ok(())
    }

    fn InitMenu(&self, menu: Ref<ITfMenu>) -> Result<()> {
        let menu = menu.ok()?;
        let state = UpdateState::read_installed();
        for entry in resolve_menu(state.as_ref()) {
            let (id, flags, label) = match entry {
                ResolvedMenuEntry::Command { id, text, .. } => {
                    (id, 0, text.encode_utf16().collect())
                }
                ResolvedMenuEntry::Separator => (0, TF_LBMENUF_SEPARATOR, Vec::new()),
            };
            unsafe {
                menu.AddMenuItem(
                    id,
                    flags,
                    Default::default(),
                    Default::default(),
                    &label,
                    ptr::null_mut(),
                )?;
            }
        }
        Ok(())
    }

    fn OnMenuSelect(&self, id: u32) -> Result<()> {
        let state = UpdateState::read_installed();
        let argument = resolve_menu(state.as_ref())
            .into_iter()
            .find_map(|entry| match entry {
                ResolvedMenuEntry::Command {
                    id: item, argument, ..
                } if item == id => Some(argument),
                _ => None,
            })
            .ok_or(E_INVALIDARG)?;
        self.start_server(&[argument]).map(|_| ())
    }

    fn GetIcon(&self) -> Result<HICON> {
        // Resource IDs from icons.rc and resource.h. The profile logo lives at index 0.
        let id = match (self.state.deploy.get(), self.state.ascii.get()) {
            (Some(Deploy::Running(frame)), _) => 110 + frame,
            (Some(Deploy::Done), _) => 120,
            (Some(Deploy::Failed), _) => 121,
            (None, Some(true)) => 101,
            (None, _) => 102,
        };
        let icon = unsafe {
            LoadImageW(
                Some(self.module.into()),
                PCWSTR(id as *const u16),
                IMAGE_ICON,
                GetSystemMetrics(SM_CXSMICON),
                GetSystemMetrics(SM_CYSMICON),
                IMAGE_FLAGS(0),
            )?
        };
        Ok(HICON(icon.0))
    }

    fn GetText(&self) -> Result<BSTR> {
        Ok(BSTR::from(match self.state.ascii.get() {
            Some(true) => "英",
            Some(false) => "中",
            None => PROFILE_NAME,
        }))
    }
}

impl ITfSource_Impl for Button_Impl {
    fn AdviseSink(&self, iid: *const GUID, sink: Ref<IUnknown>) -> Result<u32> {
        if iid.is_null() {
            return Err(E_POINTER.into());
        }
        if unsafe { *iid } != ITfLangBarItemSink::IID {
            return Err(CONNECT_E_CANNOTCONNECT.into());
        }
        let sink = sink.ok()?.cast::<ITfLangBarItemSink>()?;
        let mut current = self.state.sink.borrow_mut();
        if current.is_some() {
            return Err(CONNECT_E_ADVISELIMIT.into());
        }
        *current = Some(sink);
        Ok(1)
    }

    fn UnadviseSink(&self, cookie: u32) -> Result<()> {
        if cookie != 1 || self.state.sink.borrow().is_none() {
            return Err(CONNECT_E_NOCONNECTION.into());
        }
        let sink = self.state.sink.borrow_mut().take();
        drop(sink);
        Ok(())
    }
}
