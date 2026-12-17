use std::{io, ptr};
use windows_sys::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::MapWindowPoints;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BeginDeferWindowPos, DeferWindowPos, EndDeferWindowPos, GetClientRect, GetDlgItem,
    GetWindowRect, MINMAXINFO, SWP_NOACTIVATE, SWP_NOCOPYBITS, SWP_NOZORDER, WM_GETMINMAXINFO,
    WM_SIZE,
};

#[derive(Clone, Copy)]
pub(crate) enum Edge {
    Start,
    Half,
    End,
}

impl Edge {
    fn offset(self, space: i32) -> i32 {
        match self {
            Self::Start => 0,
            Self::Half => space / 2,
            Self::End => space,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Rule {
    id: i32,
    horizontal: [Edge; 2],
    vertical: [Edge; 2],
}

impl Rule {
    pub(crate) const fn new(id: i32, horizontal: [Edge; 2], vertical: [Edge; 2]) -> Self {
        Self {
            id,
            horizontal,
            vertical,
        }
    }
}

struct Item {
    hwnd: HWND,
    rect: RECT,
    rule: Rule,
}

pub(crate) struct Layout {
    dpi: u32,
    client: RECT,
    outer: RECT,
    items: Vec<Item>,
}

impl Layout {
    pub(crate) fn capture(hwnd: HWND, rules: &[Rule]) -> io::Result<Self> {
        let dpi = unsafe { GetDpiForWindow(hwnd) };
        let mut client = RECT::default();
        let mut outer = RECT::default();
        if dpi == 0
            || unsafe { GetClientRect(hwnd, &mut client) } == 0
            || unsafe { GetWindowRect(hwnd, &mut outer) } == 0
        {
            return Err(io::Error::other("could not measure settings window"));
        }
        let mut items = Vec::with_capacity(rules.len());
        for &rule in rules {
            let child = unsafe { GetDlgItem(hwnd, rule.id) };
            let mut rect = RECT::default();
            if child.is_null() || unsafe { GetWindowRect(child, &mut rect) } == 0 {
                return Err(io::Error::other(format!(
                    "could not measure settings control {}",
                    rule.id
                )));
            }
            unsafe {
                MapWindowPoints(
                    ptr::null_mut(),
                    hwnd,
                    ptr::from_mut(&mut rect).cast::<POINT>(),
                    2,
                )
            };
            items.push(Item {
                hwnd: child,
                rect,
                rule,
            });
        }
        Ok(Self {
            dpi,
            client,
            outer,
            items,
        })
    }

    // `lparam` belongs to the two Windows messages accepted here.
    pub(crate) unsafe fn handle(&self, hwnd: HWND, message: u32, lparam: LPARAM) -> bool {
        let dpi = unsafe { GetDpiForWindow(hwnd) };
        if dpi == 0 {
            return false;
        }
        let px = |pixels: i32| {
            ((i64::from(pixels) * i64::from(dpi) + i64::from(self.dpi / 2)) / i64::from(self.dpi))
                as i32
        };
        match message {
            WM_GETMINMAXINFO => {
                if let Some(info) = unsafe { (lparam as *mut MINMAXINFO).as_mut() } {
                    info.ptMinTrackSize.x = info
                        .ptMinTrackSize
                        .x
                        .max(px(self.outer.right - self.outer.left));
                    info.ptMinTrackSize.y = info
                        .ptMinTrackSize
                        .y
                        .max(px(self.outer.bottom - self.outer.top));
                }
                true
            }
            WM_SIZE => {
                let mut client = RECT::default();
                if unsafe { GetClientRect(hwnd, &mut client) } == 0
                    || client.right == 0
                    || client.bottom == 0
                {
                    return true;
                }
                let extra_x = (client.right - px(self.client.right)).max(0);
                let extra_y = (client.bottom - px(self.client.bottom)).max(0);
                let mut positions = unsafe { BeginDeferWindowPos(self.items.len() as i32) };
                if positions.is_null() {
                    return true;
                }
                for item in &self.items {
                    let [left, right] = item.rule.horizontal;
                    let [top, bottom] = item.rule.vertical;
                    let x = px(item.rect.left) + left.offset(extra_x);
                    let y = px(item.rect.top) + top.offset(extra_y);
                    let width = px(item.rect.right) + right.offset(extra_x) - x;
                    let height = px(item.rect.bottom) + bottom.offset(extra_y) - y;
                    positions = unsafe {
                        DeferWindowPos(
                            positions,
                            item.hwnd,
                            ptr::null_mut(),
                            x,
                            y,
                            width,
                            height,
                            // Statics do not repaint on resize; copied pixels of rewrapped
                            // text would overlap the new text.
                            SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOCOPYBITS,
                        )
                    };
                    if positions.is_null() {
                        return true;
                    }
                }
                unsafe { EndDeferWindowPos(positions) };
                true
            }
            _ => false,
        }
    }
}
