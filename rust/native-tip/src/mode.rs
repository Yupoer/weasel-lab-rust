use crate::ModuleRef;
use std::cell::{Cell, RefCell};
use std::ffi::OsString;
use std::os::windows::{ffi::OsStringExt, process::CommandExt};
use std::path::Path;
use std::process::{Child, Command};
use std::{ptr, rc::Rc};
use weasel_native_protocol::menu::{MENU, MenuEntry, RESIDENT_TRAY_CLASS, SHOW_TRAY_MENU};
use weasel_native_protocol::{PROFILE_NAME, TIP_CLSID};
use windows::Win32::Foundation::{
    E_FAIL, E_INVALIDARG, E_POINTER, HMODULE, LPARAM, POINT, RECT, WPARAM,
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
    AllowSetForegroundWindow, FindWindowW, GetSystemMetrics, GetWindowThreadProcessId, HICON,
    IMAGE_FLAGS, IMAGE_ICON, LoadImageW, PostMessageW, SM_CXSMICON, SM_CYSMICON,
};
use windows::core::{BOOL, BSTR, Error, GUID, IUnknown, Interface, PCWSTR, Ref, Result, implement};

pub(crate) struct ModeIndicator {
    manager: ITfLangBarItemMgr,
    item: ITfLangBarItem,
    state: Rc<Mode>,
}

struct Mode {
    ascii: Cell<Option<bool>>,
    visible: Cell<bool>,
    sink: RefCell<Option<ITfLangBarItemSink>>,
}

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
        Ok(Self {
            manager,
            item,
            state,
        })
    }

    pub(crate) fn update(&self, ascii: Option<bool>) {
        if self.state.ascii.replace(ascii) != ascii {
            self.state
                .notify(TF_LBI_ICON | TF_LBI_TEXT | TF_LBI_TOOLTIP);
        }
    }
}

impl Drop for ModeIndicator {
    fn drop(&mut self) {
        let _ = unsafe { self.manager.RemoveItem(&self.item) };
    }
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
        for entry in MENU.iter() {
            let (id, flags, label) = match entry.item() {
                Some((id, text, _, checked)) => (
                    id,
                    if checked { TF_LBMENUF_CHECKED } else { 0 },
                    text.encode_utf16().collect(),
                ),
                None => (0, TF_LBMENUF_SEPARATOR, Vec::new()),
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
        let argument = MENU
            .iter()
            .find_map(|entry| match entry.item() {
                Some((item, _, argument, _)) if item == id => Some(argument),
                _ => None,
            })
            .ok_or(E_INVALIDARG)?;
        self.start_server(&[argument]).map(|_| ())
    }

    fn GetIcon(&self) -> Result<HICON> {
        // Resource IDs from icons.rc. The profile logo lives at index 0.
        let id = match self.state.ascii.get() {
            Some(true) => 101,
            _ => 102,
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
