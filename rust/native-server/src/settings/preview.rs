use weasel_native_protocol::PanelColors;
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::{
    ANTIALIASED_QUALITY, COLOR_3DSHADOW, COLOR_BTNFACE, COLOR_BTNTEXT, COLOR_WINDOW,
    COLOR_WINDOWTEXT, CreateFontW, DC_BRUSH, DC_PEN, DEFAULT_CHARSET, DT_CALCRECT, DT_NOPREFIX,
    DT_SINGLELINE, DT_VCENTER, DeleteObject, DrawTextW, FW_NORMAL, FillRect, GetStockObject,
    GetSysColor, GetSysColorBrush, RestoreDC, RoundRect, SaveDC, SelectObject, SetBkMode,
    SetDCBrushColor, SetDCPenColor, SetTextColor, TRANSPARENT,
};
use windows_sys::Win32::UI::Controls::DRAWITEMSTRUCT;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::core::w;

const INPUT: *const u16 = w!("ㄕㄨ ㄖㄨˋ ㄈㄚˇ");
const CANDIDATES: [(*const u16, *const u16); 5] = [
    (w!("1."), w!("輸入法")),
    (w!("2."), w!("輸入")),
    (w!("3."), w!("數")),
    (w!("4."), w!("書")),
    (w!("5."), w!("輸")),
];

pub(super) fn draw(item: &DRAWITEMSTRUCT, colors: PanelColors, inline: bool) {
    let dc = item.hDC;
    let area = item.rcItem;
    let dpi = unsafe { GetDpiForWindow(item.hwndItem) } as i32;
    let px = |value| (value * dpi + 48) / 96;
    let x = area.left + (area.right - area.left - px(184)).max(0) / 2;
    let y = area.top + (area.bottom - area.top - px(185)).max(0) / 2;
    let rect = |left, top, right, bottom| RECT {
        left: x + px(left),
        top: y + px(top),
        right: x + px(right),
        bottom: y + px(bottom),
    };
    let saved = unsafe { SaveDC(dc) };
    if saved == 0 {
        return;
    }
    let font;
    unsafe {
        FillRect(dc, &area, GetSysColorBrush(COLOR_BTNFACE));
        SelectObject(dc, GetStockObject(DC_BRUSH));
        SelectObject(dc, GetStockObject(DC_PEN));
        SetBkMode(dc, TRANSPARENT as i32);
        font = CreateFontW(
            -px(15),
            0,
            0,
            0,
            FW_NORMAL as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            0,
            0,
            ANTIALIASED_QUALITY as u32,
            0,
            w!("Microsoft JhengHei UI"),
        );
        if !font.is_null() {
            SelectObject(dc, font);
        }
    }
    let text = |value, mut bounds: RECT, color| unsafe {
        SetTextColor(dc, color);
        DrawTextW(
            dc,
            value,
            -1,
            &mut bounds,
            DT_NOPREFIX | DT_SINGLELINE | DT_VCENTER,
        );
    };
    let rounded = |bounds: RECT, fill, stroke, radius| unsafe {
        SetDCBrushColor(dc, fill);
        SetDCPenColor(dc, stroke);
        RoundRect(
            dc,
            bounds.left,
            bounds.top,
            bounds.right,
            bounds.bottom,
            px(radius),
            px(radius),
        );
    };
    let mut measured = RECT::default();
    let window_text = unsafe { GetSysColor(COLOR_WINDOWTEXT) };
    text(w!("輸入框"), rect(0, 0, 184, 17), unsafe {
        GetSysColor(COLOR_BTNTEXT)
    });
    rounded(
        rect(0, 17, 184, 43),
        unsafe { GetSysColor(COLOR_WINDOW) },
        unsafe { GetSysColor(COLOR_3DSHADOW) },
        5,
    );
    unsafe {
        DrawTextW(
            dc,
            INPUT,
            -1,
            &mut measured,
            DT_CALCRECT | DT_NOPREFIX | DT_SINGLELINE,
        )
    };
    let mut caret = rect(8, 23, 9, 38);
    if inline {
        text(INPUT, rect(8, 17, 180, 43), window_text);
        let mut underline = rect(8, 38, 8, 39);
        underline.right = underline.left + measured.right;
        unsafe { FillRect(dc, &underline, GetSysColorBrush(COLOR_WINDOWTEXT)) };
        caret.left += measured.right + px(1);
        caret.right += measured.right + px(1);
    }
    unsafe { FillRect(dc, &caret, GetSysColorBrush(COLOR_WINDOWTEXT)) };

    let rows_top = if inline { 57 } else { 79 };
    let bottom = rows_top + 20 * CANDIDATES.len() as i32 + 6;
    rounded(
        rect(6, 51, 172, bottom),
        colors.background,
        colors.border,
        8,
    );
    if !inline {
        let mut selected = rect(13, 55, 13, 77);
        selected.right = selected.left + measured.right + px(8);
        rounded(
            selected,
            colors.preedit_highlight,
            colors.preedit_highlight,
            5,
        );
        text(INPUT, rect(17, 55, 166, 77), colors.selected_preedit);
    }
    rounded(
        rect(12, rows_top, 166, rows_top + 20),
        colors.candidate_highlight,
        colors.candidate_highlight,
        5,
    );
    for (index, (label, candidate)) in CANDIDATES.into_iter().enumerate() {
        let top = rows_top + index as i32 * 20;
        let (label_color, candidate_color) = if index == 0 {
            (colors.selected_label, colors.selected_candidate)
        } else {
            (colors.label, colors.candidate)
        };
        text(label, rect(18, top, 39, top + 20), label_color);
        text(candidate, rect(40, top, 164, top + 20), candidate_color);
    }

    unsafe {
        RestoreDC(dc, saved);
        if !font.is_null() {
            DeleteObject(font);
        }
    }
}
