use crate::app::wide;
use std::ptr::{null, null_mut};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::{Dwm::DwmSetWindowAttribute, Gdi::*},
    UI::{Controls::*, WindowsAndMessaging::*},
};

pub(super) const BACKGROUND: COLORREF = 0x001b1612;
pub(super) const INPUT: COLORREF = 0x002c241e;
const BORDER: COLORREF = 0x00524438;
pub(super) const TEXT: COLORREF = 0x00f5eee8;
const MUTED: COLORREF = 0x00a09385;
const FOCUS: COLORREF = 0x00f3aa65;
const PRIMARY: COLORREF = 0x00bd641f;
const PRESSED: COLORREF = 0x009c5119;
const SELECTED: COLORREF = 0x00604428;
pub const GREEN: COLORREF = 0x00a1da71;
pub const RED: COLORREF = 0x008d8df5;

pub struct Theme {
    pub background: HBRUSH,
    input: HBRUSH,
}

impl Theme {
    pub unsafe fn new() -> Self {
        Self {
            background: CreateSolidBrush(BACKGROUND),
            input: CreateSolidBrush(INPUT),
        }
    }

    pub unsafe fn color(&self, dc: HDC, input: bool, color: COLORREF) -> LRESULT {
        SetBkMode(dc, if input { OPAQUE } else { TRANSPARENT } as i32);
        SetBkColor(dc, if input { INPUT } else { BACKGROUND });
        SetTextColor(dc, color);
        (if input { self.input } else { self.background }) as LRESULT
    }

    pub unsafe fn erase(&self, hwnd: HWND, dc: HDC, inputs: &[HWND]) {
        let mut rect = std::mem::zeroed();
        GetClientRect(hwnd, &mut rect);
        FillRect(dc, &rect, self.background);
        for &input in inputs.iter().filter(|input| !input.is_null()) {
            let mut rect = std::mem::zeroed();
            GetWindowRect(input, &mut rect);
            MapWindowPoints(null_mut(), hwnd, &mut rect as *mut RECT as *mut POINT, 2);
            InflateRect(&mut rect, 1, 1);
            fill(dc, &rect, BORDER);
        }
    }
}

impl Drop for Theme {
    fn drop(&mut self) {
        unsafe {
            DeleteObject(self.input);
            DeleteObject(self.background);
        }
    }
}

pub unsafe fn window(hwnd: HWND) {
    let dark = 1i32;
    // Windows 10 builds that precede attribute 20 use attribute 19.
    if DwmSetWindowAttribute(hwnd, 20, &dark as *const _ as _, 4) < 0 {
        DwmSetWindowAttribute(hwnd, 19, &dark as *const _ as _, 4);
    }
    for (attribute, value) in [(34, BORDER), (35, BACKGROUND), (36, TEXT)] {
        DwmSetWindowAttribute(hwnd, attribute, &value as *const _ as _, 4);
    }
}

pub unsafe fn combo(hwnd: HWND) {
    SetWindowTheme(hwnd, wide("DarkMode_CFD").as_ptr(), null());
    SendMessageW(hwnd, CB_SETITEMHEIGHT, usize::MAX, 23);
}

pub unsafe fn draw(item: &DRAWITEMSTRUCT, font: HFONT, primary: bool) -> bool {
    let mut bounds = item.rcItem;
    let mut label = [0u16; 128];
    let (background, color) = match item.CtlType {
        ODT_BUTTON => {
            let disabled = item.itemState & ODS_DISABLED != 0;
            let focused = item.itemState & ODS_FOCUS != 0;
            let pressed = item.itemState & ODS_SELECTED != 0;
            let face = match (disabled, primary, pressed) {
                (true, _, _) => BACKGROUND,
                (false, true, true) => PRESSED,
                (false, true, false) => PRIMARY,
                (false, false, true) => SELECTED,
                (false, false, false) => INPUT,
            };
            fill(item.hDC, &bounds, if focused { FOCUS } else { BORDER });
            InflateRect(&mut bounds, -1, -1);
            GetWindowTextW(item.hwndItem, label.as_mut_ptr(), label.len() as i32);
            (face, if disabled { MUTED } else { TEXT })
        }
        ODT_COMBOBOX => {
            // The CB_ADDSTRING callers only supply the two fixed display names.
            if item.itemID != u32::MAX {
                let length = SendMessageW(item.hwndItem, CB_GETLBTEXTLEN, item.itemID as usize, 0);
                if (0..label.len() as isize).contains(&length) {
                    SendMessageW(
                        item.hwndItem,
                        CB_GETLBTEXT,
                        item.itemID as usize,
                        label.as_mut_ptr() as isize,
                    );
                }
            }
            let active = item.itemState & (ODS_FOCUS | ODS_SELECTED) != 0;
            (if active { SELECTED } else { INPUT }, TEXT)
        }
        _ => return false,
    };
    fill(item.hDC, &bounds, background);
    let align = if item.CtlType == ODT_COMBOBOX {
        bounds.left += 6;
        DT_LEFT
    } else {
        DT_CENTER
    };
    let saved = SaveDC(item.hDC);
    SelectObject(item.hDC, font);
    SetBkMode(item.hDC, TRANSPARENT as i32);
    SetTextColor(item.hDC, color);
    DrawTextW(
        item.hDC,
        label.as_ptr(),
        -1,
        &mut bounds,
        align | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
    );
    RestoreDC(item.hDC, saved);
    true
}

pub unsafe fn control_color(theme: &Theme, dc: HDC, input: bool, enabled: bool) -> LRESULT {
    theme.color(dc, input, if enabled { TEXT } else { MUTED })
}

unsafe fn fill(dc: HDC, rect: &RECT, color: COLORREF) {
    let brush = GetStockObject(DC_BRUSH) as HBRUSH;
    let old = SetDCBrushColor(dc, color);
    FillRect(dc, rect, brush);
    SetDCBrushColor(dc, old);
}
