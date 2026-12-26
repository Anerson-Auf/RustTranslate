use crate::{
    regions::{Area, Frame},
    translate::Caption,
};
use std::ptr::{null, null_mut};
use windows_sys::{
    Win32::{Foundation::*, Graphics::Gdi::*},
    core::w,
};

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}
pub const fn color(rgb: u32) -> u32 {
    rgb.swap_bytes() >> 8
}
pub const KEY: u32 = color(0xff00fe);
pub const BASE: u32 = color(0x14131d);
pub const WHITE: u32 = color(0xf7f5ff);
pub const MUTED: u32 = color(0xb9b5ca);
pub const LILAC: u32 = color(0xcab1ff);
pub fn rect(x: i32, y: i32, w: i32, h: i32) -> RECT {
    RECT {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    }
}

pub fn fill(dc: HDC, r: RECT, c: u32) {
    unsafe {
        let brush = CreateSolidBrush(c);
        FillRect(dc, &r, brush);
        DeleteObject(brush);
    }
}
pub fn rounded(dc: HDC, r: RECT, c: u32, radius: i32) {
    unsafe {
        let brush = CreateSolidBrush(c);
        let b = SelectObject(dc, brush);
        let p = SelectObject(dc, GetStockObject(NULL_PEN));
        RoundRect(dc, r.left, r.top, r.right + 1, r.bottom + 1, radius, radius);
        SelectObject(dc, p);
        SelectObject(dc, b);
        DeleteObject(brush);
    }
}
fn font<T>(dc: HDC, size: i32, bold: bool, f: impl FnOnce() -> T) -> T {
    unsafe {
        let handle = CreateFontW(
            -size,
            0,
            0,
            0,
            if bold { 600 } else { 400 },
            0,
            0,
            0,
            DEFAULT_CHARSET as _,
            0,
            0,
            ANTIALIASED_QUALITY as _,
            0,
            w!("Segoe UI"),
        );
        let prev = SelectObject(dc, handle);
        SetBkMode(dc, TRANSPARENT as _);
        let value = f();
        SelectObject(dc, prev);
        DeleteObject(handle);
        value
    }
}
pub fn label(dc: HDC, mut r: RECT, s: &str, size: i32, c: u32, bold: bool, center: bool) {
    font(dc, size, bold, || unsafe {
        SetTextColor(dc, c);
        DrawTextW(
            dc,
            wide(s).as_ptr(),
            -1,
            &mut r,
            DT_NOPREFIX
                | DT_SINGLELINE
                | DT_VCENTER
                | DT_END_ELLIPSIS
                | if center { DT_CENTER } else { DT_LEFT },
        );
    });
}

fn wrap(dc: HDC, text: &str, width: i32) -> Vec<String> {
    let fits = |s: &str| unsafe {
        let mut size = SIZE::default();
        let data = wide(s);
        GetTextExtentPoint32W(dc, data.as_ptr(), data.len() as i32 - 1, &mut size);
        size.cx <= width
    };
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        if !line.is_empty() {
            if fits(&format!("{line} {word}")) {
                line.push(' ');
            } else {
                lines.push(std::mem::take(&mut line));
            }
        }
        if fits(word) {
            line.push_str(word);
            continue;
        }
        let mut tail = word;
        while !fits(tail) {
            let cut = tail
                .char_indices()
                .skip(1)
                .take_while(|(i, _)| fits(&format!("{}-", &tail[..*i])))
                .filter(|(i, _)| tail[*i..].chars().count() >= 2)
                .max_by_key(|(i, _)| {
                    let prefix = &tail[..*i];
                    (
                        prefix.ends_with(['а', 'е', 'ё', 'и', 'о', 'у', 'ы', 'э', 'ю', 'я']),
                        *i,
                    )
                });
            let Some((cut, _)) = cut else { break };
            lines.push(format!("{}-", &tail[..cut]));
            tail = &tail[cut..];
        }
        line.push_str(tail);
    }
    if !line.is_empty() {
        lines.push(line)
    }
    lines
}

pub fn caption(dc: HDC, cap: &Caption) -> bool {
    let a = cap.rect;
    let (fg, bg) = if cap.dark {
        (0xffffff, 0x080808)
    } else {
        (0x111111, 0xffffff)
    };
    for (size, split) in (10..=24)
        .rev()
        .map(|size| (size, false))
        .chain((10..=18).rev().map(|size| (size, true)))
    {
        let done = font(dc, size, true, || unsafe {
            let lines = wrap(dc, &cap.text, a.w - 4);
            if lines.iter().any(|s| {
                let mut size = SIZE::default();
                GetTextExtentPoint32W(
                    dc,
                    wide(s).as_ptr(),
                    s.encode_utf16().count() as _,
                    &mut size,
                );
                size.cx > a.w - 4
            }) {
                return false;
            }
            if !split
                && lines.join(" ") != cap.text.split_whitespace().collect::<Vec<_>>().join(" ")
            {
                return false;
            }
            let mut metric = TEXTMETRICW::default();
            GetTextMetricsW(dc, &mut metric);
            let height = metric.tmHeight * lines.len() as i32;
            if lines.is_empty() || height > a.h || a.w < size + 4 {
                return false;
            }
            let ink = cap.ink;
            fill(dc, rect(ink.x - 1, ink.y - 1, ink.w + 2, ink.h + 2), bg);
            fill(dc, rect(a.x, a.y, a.w, a.h), bg);
            SetTextColor(dc, fg);
            let mut y = a.y + (a.h - height) / 2;
            for line in lines {
                let mut row = rect(a.x, y, a.w, metric.tmHeight);
                DrawTextW(
                    dc,
                    wide(&line).as_ptr(),
                    -1,
                    &mut row,
                    DT_SINGLELINE | DT_CENTER | DT_NOPREFIX,
                );
                y += metric.tmHeight;
            }
            true
        });
        if done {
            return true;
        }
    }
    false
}

pub fn capture(area: Area, small: bool) -> Option<Frame> {
    let w = if small { area.w.min(192) } else { area.w };
    let h = if small { area.h.min(160) } else { area.h };
    unsafe {
        let screen = GetDC(null_mut());
        if screen.is_null() {
            return None;
        }
        let dc = CreateCompatibleDC(screen);
        let mut ptr = null_mut();
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as _,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        let bitmap = CreateDIBSection(screen, &info, DIB_RGB_COLORS, &mut ptr, null_mut(), 0);
        let mut result = None;
        if !bitmap.is_null() && !dc.is_null() {
            let prev = SelectObject(dc, bitmap);
            SetStretchBltMode(dc, COLORONCOLOR);
            let ok = StretchBlt(
                dc, 0, 0, w, h, screen, area.x, area.y, area.w, area.h, SRCCOPY,
            );
            GdiFlush();
            if ok != 0 {
                let data = std::slice::from_raw_parts(ptr.cast::<u8>(), (w * h * 4) as usize);
                let gray = data
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|p| ((p[0] as u16 * 29 + p[1] as u16 * 150 + p[2] as u16 * 77) >> 8) as u8)
                    .collect();
                result = Some(Frame {
                    w: w as _,
                    h: h as _,
                    gray,
                });
            }
            SelectObject(dc, prev);
        }
        DeleteObject(bitmap);
        DeleteDC(dc);
        ReleaseDC(null_mut(), screen);
        result
    }
}

pub fn repaint(hwnd: HWND) {
    unsafe {
        InvalidateRect(hwnd, null(), 0);
    }
}
