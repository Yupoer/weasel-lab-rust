use super::*;
use std::rc::Weak;
use weasel_native_protocol::Candidate;
use windows::Win32::System::Diagnostics::Debug::{
    GetErrorMode, SEM_NOGPFAULTERRORBOX, SetErrorMode, THREAD_ERROR_MODE,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetActiveWindow, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::{
    GW_HWNDNEXT, GW_OWNER, GWL_EXSTYLE, GetWindow, GetWindowRect, HTCLIENT, IsWindow,
    IsWindowVisible, LWA_ALPHA, SendMessageW, SetLayeredWindowAttributes, WINDOW_EX_STYLE,
    WM_LBUTTONDOWN, WS_EX_TRANSPARENT, WS_VISIBLE,
};

#[test]
fn popup_renders_preedit_and_selects_a_candidate_without_taking_focus() {
    let error_mode =
        unsafe { SetErrorMode(THREAD_ERROR_MODE(GetErrorMode()) | SEM_NOGPFAULTERRORBOX) };
    let input = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("EDIT"),
            PCWSTR::null(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            None,
            None,
        )
        .unwrap()
    };
    let _ = unsafe { SetFocus(Some(input)) };
    assert_eq!(unsafe { GetFocus() }, input);
    let active = unsafe { GetActiveWindow() };

    let clicked = Rc::new(Cell::new(None));
    let window = Rc::new_cyclic(|weak: &Weak<CandidateWindow>| {
        let weak = weak.clone();
        let clicked = clicked.clone();
        CandidateWindow::new(
            None,
            Rc::new(move |index| {
                clicked.set(Some(index));
                if let Some(window) = weak.upgrade() {
                    window.hide();
                }
            }),
        )
        .unwrap()
    });
    let hwnd = window.state.hwnd.get().unwrap();
    assert!(!unsafe { IsWindowVisible(hwnd).as_bool() });

    let menu = Menu {
        number: 1,
        highlight: 0,
        is_last: true,
        candidates: [
            ("⒈𝚀𝚈.", "我爸"),
            ("⒉𝙰𝙷.", "我把"),
            ("⒊𝚉𝙽.", "我幫"),
            ("⒋𝚆𝚄.", "我被"),
            ("⒌𝚂𝙹.", "我辦"),
            ("⒍𝚇𝙼.", "我不"),
            ("⒎𝙴𝙸.", "我畫"),
            ("⒏𝙳𝙺.", "我抱"),
        ]
        .into_iter()
        .map(|(label, text)| Candidate {
            label: label.into(),
            text: text.into(),
            comment: String::new(),
        })
        .collect(),
    };
    let input_text = "ㄨㄛˇㄅ 𝙹𝚁³₁";
    let composition = Composition {
        preedit: format!("{input_text}‸"),
        selection: 0..input_text.len(),
        caret: input_text.len(),
        inline: false,
    };
    let mut monitor = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        let primary = MonitorFromRect(&RECT::default(), MONITOR_DEFAULTTONEAREST);
        GetMonitorInfoW(primary, &mut monitor).ok().unwrap();
    }
    let anchor = RECT {
        left: monitor.rcWork.right - 3,
        top: monitor.rcWork.bottom - 22,
        right: monitor.rcWork.right - 2,
        bottom: monitor.rcWork.bottom - 2,
    };
    let colors = PanelColors::default();
    window
        .show(Some(&composition), Some(&menu), &colors, anchor)
        .unwrap();
    assert!(unsafe { IsWindowVisible(hwnd).as_bool() });
    assert_eq!(unsafe { GetFocus() }, input);
    assert_eq!(unsafe { GetActiveWindow() }, active);

    let mut bounds = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut bounds).unwrap() };
    assert!(
        bounds.bottom < anchor.top,
        "popup should flip above the caret"
    );
    assert_eq!(bounds.right, monitor.rcWork.right);
    let (preedit_point, third_row) = {
        let state = window.state.layout.borrow();
        let layout = state.as_ref().unwrap();
        let surface = window.renderer.draw(layout, &colors).unwrap();
        let pixels = surface.pixels();
        let size = layout.size;
        let pixel = |x, y| pixel_at(pixels, size, x, y);
        capture_client(pixels, size);

        assert_eq!(pixel(0, 0), 0, "panel corners are transparent");
        assert_eq!(pixel(size.cx / 2, 4), 0xffde_dede);
        let red = 0xff23_0dc3;
        let first = (0..size.cy)
            .find(|&y| (0..size.cx).filter(|&x| pixel(x, y) == red).count() > size.cx as usize / 2)
            .expect("the selected candidate has a red background");
        let selected_preedit = (0..first)
            .find(|&y| pixel(size.cx / 3, y) == 0xffff_ffff)
            .expect("the white preedit selection is above the candidate highlight");
        assert!(
            pixels[..(first * size.cx * 4) as usize]
                .chunks_exact(4)
                .any(|p| p == [0x23, 0x0d, 0xc3, 0xff]),
            "selected preedit glyphs are red"
        );
        assert!(
            pixels[..(first * size.cx * 4) as usize]
                .chunks_exact(4)
                .any(|p| p[3] == 255 && p[0] == p[1] && p[1] == p[2] && p[0] < 128),
            "the soft caret outside the selected preedit uses the plain text color"
        );
        let third = (0..size.cy)
            .find(|&y| layout.hit_test(POINT { x: size.cx / 2, y }) == Some(2))
            .unwrap();
        (
            POINT {
                x: size.cx / 3,
                y: selected_preedit,
            },
            POINT {
                x: size.cx / 2,
                y: third,
            },
        )
    };

    let mouse_activate = LPARAM((WM_LBUTTONDOWN as isize) << 16 | (HTCLIENT as isize));
    let policy = unsafe { SendMessageW(hwnd, WM_MOUSEACTIVATE, None, Some(mouse_activate)) };
    assert_eq!(policy.0, MA_NOACTIVATE as isize);
    let click = |point: POINT| unsafe {
        let lparam = LPARAM((point.y as isize) << 16 | (point.x as isize));
        SendMessageW(hwnd, WM_LBUTTONDOWN, None, Some(lparam));
        SendMessageW(hwnd, WM_LBUTTONUP, None, Some(lparam));
    };
    click(preedit_point);
    assert_eq!(clicked.get(), None, "preedit is not a candidate");
    click(third_row);
    assert_eq!(clicked.get(), Some(2));
    assert!(!unsafe { IsWindowVisible(hwnd).as_bool() });
    assert_eq!(unsafe { GetFocus() }, input);
    assert_eq!(unsafe { GetActiveWindow() }, active);

    let swapped = PanelColors {
        background: 0x00_66_44,
        ..colors
    };
    window
        .show(Some(&composition), None, &swapped, anchor)
        .unwrap();
    assert!(unsafe { IsWindowVisible(hwnd).as_bool() });
    let mut only_preedit = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut only_preedit).unwrap() };
    assert!(only_preedit.bottom - only_preedit.top < (bounds.bottom - bounds.top) / 2);
    {
        let state = window.state.layout.borrow();
        let layout = state.as_ref().unwrap();
        let surface = window.renderer.draw(layout, &swapped).unwrap();
        assert_eq!(
            pixel_at(surface.pixels(), layout.size, layout.size.cx / 2, 4),
            0xff00_6644
        );
    }
    drop(window);
    assert!(!unsafe { IsWindow(Some(hwnd)).as_bool() });
    unsafe {
        DestroyWindow(input).unwrap();
        SetErrorMode(error_mode);
    }
}

#[test]
fn owned_popup_stays_above_borderless_fullscreen_topmost_owner_without_promoting_normal_windows() {
    let error_mode =
        unsafe { SetErrorMode(THREAD_ERROR_MODE(GetErrorMode()) | SEM_NOGPFAULTERRORBOX) };
    let mut monitor = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        let primary = MonitorFromRect(&RECT::default(), MONITOR_DEFAULTTONEAREST);
        GetMonitorInfoW(primary, &mut monitor).ok().unwrap();
    }
    let full = monitor.rcMonitor;
    let create_host = |ex_style: WINDOW_EX_STYLE| unsafe {
        let hwnd = CreateWindowExW(
            ex_style | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT,
            w!("STATIC"),
            PCWSTR::null(),
            WS_POPUP | WS_VISIBLE,
            full.left,
            full.top,
            full.right - full.left,
            full.bottom - full.top,
            None,
            None,
            None,
            None,
        )
        .unwrap();
        let _ = SetLayeredWindowAttributes(hwnd, windows::Win32::Foundation::COLORREF(0), 0, LWA_ALPHA);
        hwnd
    };
    let is_above = |upper: HWND, lower: HWND| -> bool {
        let mut current = unsafe { GetWindow(upper, GW_HWNDNEXT) };
        while let Ok(hwnd) = current {
            if hwnd == lower {
                return true;
            }
            current = unsafe { GetWindow(hwnd, GW_HWNDNEXT) };
        }
        false
    };

    let composition = Composition {
        preedit: "ㄅㄚ".into(),
        selection: 0.."ㄅㄚ".len(),
        caret: "ㄅㄚ".len(),
        inline: false,
    };
    let colors = PanelColors::default();

    // Borderless fullscreen topmost game window: owned popup must stay above it even if the game
    // reasserts HWND_TOPMOST, and must accept a zero-height point anchor (CFS_POINT).
    let game = create_host(WS_EX_TOPMOST);
    let popup = CandidateWindow::new(Some(game), Rc::new(|_| {})).unwrap();
    let popup_hwnd = popup.state.hwnd.get().unwrap();
    assert_eq!(unsafe { GetWindow(popup_hwnd, GW_OWNER) }.ok(), Some(game));
    let point_anchor = RECT {
        left: full.left + 24,
        top: full.bottom - 24,
        right: full.left + 24,
        bottom: full.bottom - 24,
    };
    popup
        .show(Some(&composition), None, &colors, point_anchor)
        .unwrap();
    assert!(unsafe { IsWindowVisible(popup_hwnd).as_bool() });
    assert!(is_above(popup_hwnd, game));
    unsafe {
        SetWindowPos(
            game,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        )
        .unwrap();
    }
    assert!(
        is_above(popup_hwnd, game),
        "owned popup must stay above a topmost fullscreen game"
    );
    drop(popup);

    // Regular non-topmost host window: owning a topmost popup must not promote the host itself
    // to WS_EX_TOPMOST.
    let normal = create_host(WINDOW_EX_STYLE::default());
    assert_eq!(
        unsafe { GetWindowLongPtrW(normal, GWL_EXSTYLE) } as u32 & WS_EX_TOPMOST.0,
        0
    );
    let popup = CandidateWindow::new(Some(normal), Rc::new(|_| {})).unwrap();
    let popup_hwnd = popup.state.hwnd.get().unwrap();
    popup
        .show(Some(&composition), None, &colors, point_anchor)
        .unwrap();
    assert!(unsafe { IsWindowVisible(popup_hwnd).as_bool() });
    assert!(is_above(popup_hwnd, normal));
    assert_eq!(
        unsafe { GetWindowLongPtrW(normal, GWL_EXSTYLE) } as u32 & WS_EX_TOPMOST.0,
        0,
        "owning the candidate popup must not promote a normal window to WS_EX_TOPMOST"
    );
    drop(popup);

    unsafe {
        DestroyWindow(normal).unwrap();
        DestroyWindow(game).unwrap();
        SetErrorMode(error_mode);
    }
}

fn pixel_at(pixels: &[u8], size: SIZE, x: i32, y: i32) -> u32 {
    let start = ((y * size.cx + x) * 4) as usize;
    u32::from_be_bytes([
        pixels[start + 3],
        pixels[start],
        pixels[start + 1],
        pixels[start + 2],
    ])
}

fn capture_client(pixels: &[u8], size: SIZE) {
    if let Some(path) = std::env::var_os("WEASEL_CANDIDATE_BMP") {
        let mut bmp = [0u8; 54];
        bmp[..2].copy_from_slice(b"BM");
        bmp[2..6].copy_from_slice(&(54 + pixels.len() as u32).to_le_bytes());
        bmp[10] = 54;
        bmp[14] = 40;
        bmp[18..22].copy_from_slice(&size.cx.to_le_bytes());
        bmp[22..26].copy_from_slice(&(-size.cy).to_le_bytes());
        bmp[26] = 1;
        bmp[28] = 32;
        std::fs::write(path, [bmp.as_slice(), pixels].concat()).unwrap();
    }
}
