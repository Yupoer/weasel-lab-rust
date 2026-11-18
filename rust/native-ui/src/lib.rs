#![cfg(windows)]

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use weasel_native_protocol::{Composition, Menu, PanelColors};
use windows::Win32::Foundation::{
    ERROR_INVALID_WINDOW_HANDLE, ERROR_SUCCESS, GetLastError, HINSTANCE, HMODULE, HWND, LPARAM,
    LRESULT, POINT, RECT, SIZE, SetLastError, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromRect,
};
use windows::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
    GetModuleHandleExW,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::GetFocus;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_USERDATA, GetWindowLongPtrW, HWND_TOPMOST,
    IDC_ARROW, LoadCursorW, MA_NOACTIVATE, RegisterClassW, SW_HIDE, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SWP_SHOWWINDOW, SetWindowLongPtrW, SetWindowPos, ShowWindow, UnregisterClassW,
    WM_ERASEBKGND, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_NCDESTROY, WNDCLASSW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
};
use windows::core::{Error, PCWSTR, Result, w};

mod rendering;
use rendering::{Layout, Renderer};

/// A nonactivating candidate popup owned by the creating TSF thread.
pub struct CandidateWindow {
    state: Rc<WindowState>,
    renderer: Renderer,
    _class: WindowClass,
}

struct WindowState {
    hwnd: Cell<Option<HWND>>,
    layout: RefCell<Option<Layout>>,
    on_select: Rc<dyn Fn(usize)>,
}

impl CandidateWindow {
    /// `on_select` receives the zero-based candidate index within the displayed page.
    pub fn new(on_select: Rc<dyn Fn(usize)>) -> Result<Self> {
        let renderer = Renderer::new()?;
        let state = Rc::new(WindowState {
            hwnd: Cell::new(None),
            layout: RefCell::new(None),
            on_select,
        });
        let class = WindowClass::register(Rc::as_ptr(&state))?;
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_LAYERED,
                class.name,
                w!("Weasel Rust Candidates"),
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(class.instance),
                None,
            )?
        };
        state.hwnd.set(Some(hwnd));
        let window = Self {
            state,
            renderer,
            _class: class,
        };
        unsafe {
            SetLastError(ERROR_SUCCESS);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, Rc::as_ptr(&window.state) as _);
            if GetLastError() != ERROR_SUCCESS {
                return Err(Error::from_thread());
            }
        }
        Ok(window)
    }

    /// Presents the popup preedit and any candidates at the caret without taking focus.
    pub fn show(
        &self,
        composition: Option<&Composition>,
        menu: Option<&Menu>,
        colors: &PanelColors,
        anchor: RECT,
    ) -> Result<()> {
        let result = self.present(composition, menu, colors, anchor);
        if result.is_err() {
            self.hide();
        }
        result
    }

    fn present(
        &self,
        composition: Option<&Composition>,
        menu: Option<&Menu>,
        colors: &PanelColors,
        anchor: RECT,
    ) -> Result<()> {
        let hwnd = self
            .state
            .hwnd
            .get()
            .ok_or_else(|| Error::from(ERROR_INVALID_WINDOW_HANDLE.to_hresult()))?;
        let mut monitor_info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let dpi = unsafe {
            let monitor = MonitorFromRect(&anchor, MONITOR_DEFAULTTONEAREST);
            GetMonitorInfoW(monitor, &mut monitor_info).ok()?;
            let focus = GetFocus();
            GetDpiForWindow(if focus.is_invalid() { hwnd } else { focus }) as i32
        };
        let work = monitor_info.rcWork;
        let available = SIZE {
            cx: work.right - work.left,
            cy: work.bottom - work.top,
        };
        let layout = self.renderer.measure(dpi, composition, menu, available)?;
        let SIZE { cx, cy } = layout.size;
        let gap = (4 * dpi + 48) / 96;
        let left = anchor.left.clamp(work.left, work.right - cx);
        let below = anchor.bottom + gap;
        let top = if below + cy <= work.bottom {
            below
        } else {
            anchor.top - gap - cy
        }
        .clamp(work.top, work.bottom - cy);

        self.renderer
            .draw(&layout, colors)?
            .display(hwnd, POINT { x: left, y: top })?;
        self.state.layout.replace(Some(layout));
        unsafe {
            SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
            )
        }
    }

    pub fn hide(&self) {
        self.state.layout.replace(None);
        if let Some(hwnd) = self.state.hwnd.get() {
            let _ = unsafe { ShowWindow(hwnd, SW_HIDE) };
        }
    }
}

impl Drop for CandidateWindow {
    fn drop(&mut self) {
        if let Some(hwnd) = self.state.hwnd.take() {
            // The window never owns the state; detach it before dispatching destroy messages.
            unsafe {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                let _ = DestroyWindow(hwnd);
            }
        }
    }
}

struct WindowClass {
    name: PCWSTR,
    instance: HINSTANCE,
}

impl WindowClass {
    fn register(state: *const WindowState) -> Result<Self> {
        // Scope the class to this window so the TIP can unregister it before its DLL unloads.
        let name: Vec<u16> = format!("WeaselLabRustCandidate.{state:p}")
            .encode_utf16()
            .chain([0])
            .collect();
        let mut module = HMODULE::default();
        unsafe {
            GetModuleHandleExW(
                GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS
                    | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
                PCWSTR(window_proc as *const () as *const u16),
                &mut module,
            )?;
            let instance = HINSTANCE(module.0);
            let atom = RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(window_proc),
                hInstance: instance,
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                lpszClassName: PCWSTR(name.as_ptr()),
                ..Default::default()
            });
            if atom == 0 {
                return Err(Error::from_thread());
            }
            Ok(Self {
                name: PCWSTR(atom as usize as *const u16),
                instance,
            })
        }
    }
}

impl Drop for WindowClass {
    fn drop(&mut self) {
        let _ = unsafe { UnregisterClassW(self.name, Some(self.instance)) };
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_ERASEBKGND => return LRESULT(1),
        _ => {}
    }
    // The creating thread holds the Rc until it clears GWLP_USERDATA or destroys the HWND.
    let state = unsafe { (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const WindowState).as_ref() };
    if let Some(state) = state {
        match msg {
            WM_LBUTTONUP => {
                let point = POINT {
                    x: l.0 as i16 as i32,
                    y: (l.0 >> 16) as i16 as i32,
                };
                let index = state
                    .layout
                    .borrow()
                    .as_ref()
                    .and_then(|layout| layout.hit_test(point));
                if let Some(index) = index {
                    // Selection may replace the layout or destroy the window before returning.
                    let on_select = Rc::clone(&state.on_select);
                    on_select(index);
                }
                return LRESULT(0);
            }
            WM_NCDESTROY => {
                state.hwnd.set(None);
                unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) };
            }
            _ => {}
        }
    }
    unsafe { DefWindowProcW(hwnd, msg, w, l) }
}

#[cfg(test)]
mod tests;
