use std::cell::{Cell, RefCell};
use std::error::Error;
use std::io::{self, Write};
use std::time::Instant;

use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{COLOR_WINDOW, GetSysColorBrush};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoUninitialize,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::Ime::{GCS_COMPSTR, GCS_RESULTSTR};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyboardLayout, SetFocus, VK_F5, VK_F6, VK_LSHIFT, VK_PROCESSKEY, VK_SHIFT,
};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::TextServices::{
    CLSID_TF_InputProcessorProfiles, GUID_TFCAT_TIP_KEYBOARD, ITfInputProcessorProfileMgr,
    TF_INPUTPROCESSORPROFILE, TF_PROFILETYPE_INPUTPROCESSOR, TF_PROFILETYPE_KEYBOARDLAYOUT,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Error as WinError, w};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const MAX_EVENTS: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Event {
    Request(usize),
    LocaleChanged(usize),
    LeftShiftUp,
    FirstKey,
    FirstImeKey,
    CompositionStarted,
    CompositionUpdated,
    CompositionResult,
    PrintableAscii,
    TextChanged,
}

impl Event {
    fn name(self) -> &'static str {
        match self {
            Self::Request(_) => "input_locale_request",
            Self::LocaleChanged(_) => "input_locale_changed",
            Self::LeftShiftUp => "left_shift_up",
            Self::FirstKey => "first_printable_key_message",
            Self::FirstImeKey => "first_key_message_is_vk_processkey",
            Self::CompositionStarted => "ime_composition_started",
            Self::CompositionUpdated => "ime_composition_updated",
            Self::CompositionResult => "ime_composition_result",
            Self::PrintableAscii => "printable_ascii_wm_char",
            Self::TextChanged => "edit_text_changed",
        }
    }
}

struct Entry {
    event: Event,
    at: Instant,
    layout: usize,
}

struct Snapshot {
    layout: usize,
    tsf: String,
}

struct Trial {
    before: Snapshot,
    started: Instant,
    events: Vec<Entry>,
    truncated: bool,
}

thread_local! {
    static TRIAL: RefCell<Option<Trial>> = const { RefCell::new(None) };
    static REJECT_REQUEST: Cell<bool> = const { Cell::new(false) };
}

fn current_layout() -> usize {
    // Zero queries the thread that owns the probe windows and message loop.
    unsafe { GetKeyboardLayout(0).0 as usize }
}

fn mark(event: Event) {
    let at = Instant::now();
    TRIAL.with_borrow_mut(|slot| {
        let Some(trial) = slot else { return };
        let duplicate = match event {
            Event::Request(_) => false,
            Event::LocaleChanged(_) => {
                trial
                    .events
                    .iter()
                    .rev()
                    .find_map(|entry| match entry.event {
                        Event::LocaleChanged(layout) => Some(Event::LocaleChanged(layout)),
                        _ => None,
                    })
                    == Some(event)
            }
            Event::FirstKey | Event::FirstImeKey => trial
                .events
                .iter()
                .any(|entry| matches!(entry.event, Event::FirstKey | Event::FirstImeKey)),
            _ => trial.events.iter().any(|entry| entry.event == event),
        };
        if duplicate {
            return;
        }
        if trial.events.len() == MAX_EVENTS {
            trial.truncated = true;
            return;
        }
        trial.events.push(Entry {
            event,
            at,
            layout: current_layout(),
        });
    });
}

fn observe_layout(message: u32, payload: LPARAM) -> bool {
    match message {
        WM_INPUTLANGCHANGEREQUEST => {
            mark(Event::Request(payload.0 as usize));
            REJECT_REQUEST.get()
        }
        WM_INPUTLANGCHANGE => {
            mark(Event::LocaleChanged(payload.0 as usize));
            false
        }
        _ => false,
    }
}

unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if observe_layout(message, lparam) {
        return LRESULT(0);
    }
    match message {
        WM_COMMAND if (wparam.0 >> 16) as u32 == EN_CHANGE => mark(Event::TextChanged),
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            return LRESULT(0);
        }
        _ => {}
    }
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

unsafe extern "system" fn edit_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    if observe_layout(message, lparam) {
        return LRESULT(0);
    }
    match message {
        WM_IME_STARTCOMPOSITION => mark(Event::CompositionStarted),
        WM_IME_COMPOSITION => {
            if (lparam.0 as u32 & GCS_COMPSTR.0) != 0 {
                mark(Event::CompositionUpdated);
            }
            if (lparam.0 as u32 & GCS_RESULTSTR.0) != 0 {
                mark(Event::CompositionResult);
            }
        }
        WM_CHAR if matches!(wparam.0, 0x20..=0x7e) => mark(Event::PrintableAscii),
        _ => {}
    }
    unsafe { DefSubclassProc(window, message, wparam, lparam) }
}

struct ComApartment;

impl ComApartment {
    fn init() -> windows::core::Result<Self> {
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
        Ok(Self)
    }
}

impl Drop for ComApartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

fn snapshot(manager: &windows::core::Result<ITfInputProcessorProfileMgr>) -> Snapshot {
    let layout = current_layout();
    let tsf = match manager.as_ref() {
        Ok(manager) => {
            let mut profile = TF_INPUTPROCESSORPROFILE::default();
            let result =
                unsafe { manager.GetActiveProfile(&GUID_TFCAT_TIP_KEYBOARD, &mut profile) };
            match result {
                Err(error) => format!("unavailable ({error})"),
                Ok(()) => match profile.dwProfileType {
                    TF_PROFILETYPE_INPUTPROCESSOR => format!(
                        "text_service langid=0x{:04x} clsid={:?} profile={:?}",
                        profile.langid, profile.clsid, profile.guidProfile
                    ),
                    TF_PROFILETYPE_KEYBOARDLAYOUT => format!(
                        "keyboard_layout langid=0x{:04x} hkl=0x{:08x}",
                        profile.langid, profile.hkl.0 as usize
                    ),
                    _ => "no active profile returned".to_owned(),
                },
            }
        }
        Err(error) => format!("unavailable ({error})"),
    };
    Snapshot { layout, tsf }
}

fn arm(before: Snapshot) {
    let trial = Trial {
        before,
        started: Instant::now(),
        events: Vec::with_capacity(MAX_EVENTS),
        truncated: false,
    };
    TRIAL.replace(Some(trial));
}

fn finish(trial: Trial, after: Snapshot, output: &mut impl Write) -> io::Result<()> {
    writeln!(
        output,
        "\ntrial: before hkl=0x{:08x} tsf={}",
        trial.before.layout, trial.before.tsf
    )?;
    for entry in trial.events {
        write!(
            output,
            "  {:8.3} ms  {:<36} current_hkl=0x{:08x}",
            entry.at.duration_since(trial.started).as_secs_f64() * 1_000.0,
            entry.event.name(),
            entry.layout,
        )?;
        match entry.event {
            Event::Request(layout) | Event::LocaleChanged(layout) => {
                write!(output, " message_hkl=0x{layout:08x}")?;
            }
            _ => {}
        }
        writeln!(output)?;
    }
    if trial.truncated {
        writeln!(output, "  trace truncated; discard this trial")?;
    }
    writeln!(output, "after hkl=0x{:08x} tsf={}", after.layout, after.tsf)?;
    output.flush()
}

fn create_windows() -> windows::core::Result<(HWND, HWND)> {
    unsafe {
        let instance = HINSTANCE(GetModuleHandleW(None)?.0);
        let class = WNDCLASSW {
            hInstance: instance,
            lpfnWndProc: Some(window_proc),
            lpszClassName: w!("WeaselProfileProbe"),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hbrBackground: GetSysColorBrush(COLOR_WINDOW),
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            return Err(WinError::from_thread());
        }
        let window = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            class.lpszClassName,
            w!("Weasel profile probe | F5 arm | F6 report"),
            WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            520,
            112,
            None,
            None,
            Some(instance),
            None,
        )?;
        let edit = CreateWindowExW(
            WS_EX_CLIENTEDGE,
            w!("EDIT"),
            w!(""),
            WS_VISIBLE | WS_CHILD | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
            8,
            8,
            486,
            32,
            Some(window),
            None,
            Some(instance),
            None,
        )?;
        if !SetWindowSubclass(edit, Some(edit_proc), 1, 0).as_bool() {
            return Err(WinError::new(
                windows::core::HRESULT(0x8000_4005_u32 as i32),
                "could not observe the probe EDIT control",
            ));
        }
        Ok((window, edit))
    }
}

fn self_test() -> Result<()> {
    REJECT_REQUEST.set(true);
    let (window, edit) = create_windows()?;
    let before = current_layout();
    arm(Snapshot {
        layout: before,
        tsf: "not queried by self-test".to_owned(),
    });
    let target = if before == 0x0409_0409 {
        0x0404_0404
    } else {
        0x0409_0409
    };
    unsafe {
        PostMessageW(
            Some(edit),
            WM_INPUTLANGCHANGEREQUEST,
            WPARAM(0),
            LPARAM(target as isize),
        )?;
        if !TRIAL.with_borrow(|slot| slot.as_ref().unwrap().events.is_empty()) {
            return Err("PostMessage delivered the request before the test pumped messages".into());
        }
        let mut message = MSG::default();
        if !PeekMessageW(
            &mut message,
            Some(edit),
            WM_INPUTLANGCHANGEREQUEST,
            WM_INPUTLANGCHANGEREQUEST,
            PM_REMOVE,
        )
        .as_bool()
        {
            return Err("posted request never reached the probe window queue".into());
        }
        DispatchMessageW(&message);
        DestroyWindow(window)?;
    }

    let trial = TRIAL.take().unwrap();
    if !matches!(trial.events.as_slice(), [entry] if entry.event == Event::Request(target)) {
        return Err("probe did not observe exactly one unaccepted request".into());
    }
    if before != current_layout() {
        return Err("the probe thread's locale changed after it rejected the request".into());
    }
    println!(
        "PASS: PostMessage queued the request; the probe observed it and the locale stayed unchanged after rejection."
    );
    Ok(())
}

pub fn run() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    match args.as_slice() {
        [] => {}
        [arg] if arg == "--self-test" => return self_test(),
        [arg] if arg == "--help" || arg == "-h" => {
            println!(
                "weasel-profile-probe [--self-test]\nWithout arguments: open the test EDIT, use F5 to arm and F6 to report."
            );
            return Ok(());
        }
        _ => return Err("usage: weasel-profile-probe [--self-test]".into()),
    }

    let com = ComApartment::init();
    let manager = match &com {
        Ok(_) => unsafe {
            CoCreateInstance(&CLSID_TF_InputProcessorProfiles, None, CLSCTX_INPROC_SERVER)
        },
        Err(error) => Err(error.clone()),
    };
    let (window, edit) = create_windows()?;
    unsafe {
        let _ = ShowWindow(window, SW_SHOW);
        // The return value is the previous focus; NULL is normal on first entry.
        let _ = SetFocus(Some(edit));
    }
    println!(
        "Click the probe's text field. F5 arms one trial. Switch profiles and tap one test key. F6 writes the report here."
    );
    println!("The report contains only event kinds, timestamps, and input profile identifiers.");

    let mut message = MSG::default();
    loop {
        match unsafe { GetMessageW(&mut message, None, 0, 0) }.0 {
            -1 => return Err(WinError::from_thread().into()),
            0 => return Ok(()),
            _ => {}
        }
        if message.hwnd == edit {
            let key = message.wParam.0;
            match message.message {
                WM_KEYDOWN if key == VK_F5.0 as usize => {
                    TRIAL.take();
                    unsafe {
                        SetWindowTextW(edit, w!(""))?;
                        SetWindowTextW(window, w!("Weasel profile probe | Armed | F6 report"))?;
                    }
                    arm(snapshot(&manager));
                    continue;
                }
                WM_KEYDOWN if key == VK_F6.0 as usize => {
                    if let Some(trial) = TRIAL.take() {
                        finish(trial, snapshot(&manager), &mut io::stdout().lock())?;
                        unsafe {
                            SetWindowTextW(
                                window,
                                w!("Weasel profile probe | F5 arm | F6 report"),
                            )?;
                        }
                    }
                    continue;
                }
                WM_KEYUP
                    if key == VK_LSHIFT.0 as usize
                        || (key == VK_SHIFT.0 as usize
                            && (message.lParam.0 >> 16) & 0xff == 0x2a) =>
                {
                    mark(Event::LeftShiftUp);
                }
                WM_KEYDOWN if key == VK_PROCESSKEY.0 as usize => mark(Event::FirstImeKey),
                WM_KEYDOWN if matches!(key, 0x30..=0x39 | 0x41..=0x5a) => mark(Event::FirstKey),
                _ => {}
            }
        }
        unsafe {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}
