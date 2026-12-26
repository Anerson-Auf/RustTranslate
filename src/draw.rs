use crate::{
    locale::{Face, Mode},
    regions::{Area, Frame},
    translate::Caption,
};
use std::ptr::{null, null_mut};
use windows_sys::Win32::{Foundation::*, Graphics::Gdi::*};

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
fn font<T>(dc: HDC, face: Face, size: i32, bold: bool, f: impl FnOnce() -> T) -> T {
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
            wide(face.name()).as_ptr(),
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
    font(dc, Face::Segoe, size, bold, || unsafe {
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

pub fn sample_text(dc: HDC, mut area: RECT, face: Face, size: i32, text: &str) {
    font(dc, face, size, true, || unsafe {
        SetTextColor(dc, BASE);
        DrawTextW(
            dc,
            wide(text).as_ptr(),
            -1,
            &mut area,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );
    });
}

fn width(dc: HDC, text: &str) -> i32 {
    let mut size = SIZE::default();
    let data = wide(text);
    unsafe {
        GetTextExtentPoint32W(dc, data.as_ptr(), data.len() as i32 - 1, &mut size);
    }
    size.cx
}

fn wrap(dc: HDC, text: &str, max_width: i32) -> Option<Vec<String>> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        if width(dc, word) > max_width {
            return None;
        }
        if !line.is_empty() {
            if width(dc, &format!("{line} {word}")) > max_width {
                lines.push(std::mem::take(&mut line));
            } else {
                line.push(' ');
            }
        }
        line.push_str(word);
    }
    if !line.is_empty() {
        lines.push(line);
    }
    (!lines.is_empty()).then_some(lines)
}

struct Layout {
    area: Area,
    lines: Vec<String>,
    centers: Vec<i32>,
    size: i32,
    step: i32,
    expanded: bool,
    bold: bool,
}

fn layout(dc: HDC, cap: &Caption, face: Face, w: i32, h: i32, reserved: &[Area]) -> Option<Layout> {
    use crate::scan::Style;
    let a = cap.rect;
    let (limit, pad) = match cap.style {
        Style::Bubble => (22, 3),
        Style::Title => (23, 9),
        _ => (16, 6),
    };
    for size in (15..=limit).rev() {
        let bold = cap.style != Style::Bubble || cap.text.chars().count() < 36;
        let fit = font(dc, face, size, bold, || {
            let mut metric = TEXTMETRICW::default();
            unsafe {
                GetTextMetricsW(dc, &mut metric);
            }
            let step = metric.tmHeight;
            let make = |area: Area, lines: Vec<String>, expanded: bool| Layout {
                area,
                lines,
                centers: Vec::new(),
                size,
                step,
                expanded,
                bold,
            };
            if let Some(lines) = wrap(dc, &cap.text, a.w - 2 * pad)
                && step * lines.len() as i32 + 2 * pad <= a.h
            {
                let widest = lines.iter().map(|s| width(dc, s)).max().unwrap();
                let bw = widest + 2 * pad;
                let bh = step * lines.len() as i32 + 2 * pad;
                return Some(make(
                    Area {
                        x: a.x + (a.w - bw) / 2,
                        y: a.y + (a.h - bh) / 2,
                        w: bw,
                        h: bh,
                    },
                    lines,
                    false,
                ));
            }
            if size > 16 {
                return None;
            }
            let (cx, cy) = (a.x + a.w / 2, a.y + a.h / 2);
            for max in [100, 128, 142, 156, 196, 252, 320, 420, w] {
                if max < a.w && max < w {
                    continue;
                }
                let Some(lines) = wrap(dc, &cap.text, max.min(w) - 16) else {
                    continue;
                };
                let bw = lines.iter().map(|s| width(dc, s)).max().unwrap() + 16;
                let bh = step * lines.len() as i32 + 12;
                if bh > h || (bh > bw.max(a.h) && max < w) {
                    continue;
                }
                let left = cx - bw / 2;
                let top = cy - bh / 2;
                for (dx, dy) in [
                    (0, 0),
                    (-bw / 6, 0),
                    (bw / 6, 0),
                    (-bw / 3, 0),
                    (bw / 3, 0),
                    (0, -bh / 3),
                    (0, bh / 3),
                ] {
                    let area = Area {
                        x: (left + dx).clamp(0, w - bw),
                        y: (top + dy).clamp(0, h - bh),
                        w: bw,
                        h: bh,
                    };
                    let gap = Area {
                        x: area.x - 2,
                        y: area.y - 2,
                        w: bw + 4,
                        h: bh + 4,
                    };
                    if !reserved.iter().any(|r| r.overlaps(gap)) {
                        return Some(make(area, lines, true));
                    }
                }
            }
            None
        });
        if fit.is_some() {
            return fit;
        }
    }
    None
}

fn shaped(
    dc: HDC,
    cap: &Caption,
    face: Face,
    canvas: &crate::art::Canvas,
    reserved: &[Area],
) -> Option<Layout> {
    let rows = canvas.interior(cap);
    let words: Vec<_> = cap.text.split_whitespace().collect();
    let bold = cap.text.chars().count() < 36;
    for size in (15..=22).rev() {
        let plan = font(dc, face, size, bold, || {
            let mut metric = TEXTMETRICW::default();
            unsafe {
                GetTextMetricsW(dc, &mut metric);
            }
            let step = metric.tmHeight.max(1) as usize;
            let widths: Vec<_> = words.iter().map(|s| width(dc, s)).collect();
            let gap = width(dc, " ");
            for count in 1..=words.len().min(rows.len().saturating_sub(4) / step) {
                let top = (rows.len() - count * step) / 2;
                let mut lines = Vec::new();
                let mut centers = Vec::new();
                let mut start = 0;
                let mut bounds = None::<Area>;
                for line in 0..count {
                    let first = top + line * step;
                    let strip = &rows[first..first + step];
                    let l = strip.iter().map(|r| r.1).max()?;
                    let r = strip.iter().map(|r| r.2).min()?;
                    let mut end = start;
                    let mut len = 0;
                    while end < words.len() - (count - line - 1) {
                        let next = len + widths[end] + if end > start { gap } else { 0 };
                        if next > r - l {
                            break;
                        }
                        len = next;
                        end += 1;
                    }
                    if end == start {
                        break;
                    }
                    let text = words[start..end].join(" ");
                    let actual = width(dc, &text);
                    if actual > r - l {
                        break;
                    }
                    let area = Area {
                        x: (l + r - actual) / 2,
                        y: strip[0].0,
                        w: actual,
                        h: step as i32,
                    };
                    if reserved.iter().any(|a| area.overlaps(*a)) {
                        break;
                    }
                    bounds = Some(bounds.map_or(area, |b| b.union(area)));
                    centers.push((l + r) / 2);
                    lines.push(text);
                    start = end;
                }
                if start == words.len() {
                    return Some(Layout {
                        area: bounds?,
                        lines,
                        centers,
                        size,
                        step: step as i32,
                        bold,
                        expanded: false,
                    });
                }
            }
            None
        });
        if plan.is_some() {
            return plan;
        }
    }
    None
}

#[cfg(test)]
pub fn captions(dc: HDC, items: &[Caption], w: i32, h: i32) -> usize {
    paint_dialogue(dc, items, w, h, Face::Segoe, Mode::Overlay, None)
}

pub fn paint_dialogue(
    dc: HDC,
    items: &[Caption],
    w: i32,
    h: i32,
    face: Face,
    mode: Mode,
    canvas: Option<&crate::art::Canvas>,
) -> usize {
    use crate::scan::Style;
    let mut occupied = Vec::new();
    let mut shown = 0;
    for (i, cap) in items.iter().enumerate() {
        let mut reserved = occupied.clone();
        for other in &items[i + 1..] {
            reserved.push(other.rect);
            if other.style != Style::Title {
                reserved.push(other.ink);
            }
        }
        let fit = canvas
            .filter(|_| mode != Mode::Overlay && cap.style == Style::Bubble)
            .and_then(|source| shaped(dc, cap, face, source, &reserved));
        let Some(plan) = fit.or_else(|| layout(dc, cap, face, w, h, &reserved)) else {
            occupied.push(cap.ink);
            continue;
        };
        let a = plan.area;
        occupied.push(a);
        shown += 1;
        let ink = cap.ink;
        let (fg, bg) = match cap.style {
            Style::Bubble if cap.dark => (0xffffff, 0x080808),
            Style::Bubble => (0x111111, 0xffffff),
            Style::Band(c) => (0xffffff, ((c & 0xfefefe) >> 1) | 0x100b0b),
            Style::Title => (color(0xffe6a3), color(0x211c22)),
            Style::Label => (WHITE, BASE),
        };
        let native = !plan.centers.is_empty();
        let cleaned = canvas
            .filter(|_| mode == Mode::Clean)
            .and_then(|c| c.erase(dc, cap));
        let fg = if let Some(light) = cleaned {
            if light { 0x101010 } else { 0xffffff }
        } else {
            match cap.style {
                Style::Bubble => {
                    fill(dc, rect(ink.x - 1, ink.y - 1, ink.w + 2, ink.h + 2), bg);
                    if plan.expanded {
                        rounded(dc, rect(a.x - 1, a.y - 1, a.w + 2, a.h + 2), fg, 19);
                    }
                }
                Style::Band(c) => fill(dc, rect(ink.x, ink.y + 2, ink.w, ink.h - 4), c),
                _ => {}
            }
            if !native {
                rounded(
                    dc,
                    rect(a.x, a.y, a.w, a.h),
                    bg,
                    if cap.style == Style::Bubble { 18 } else { 10 },
                );
            }
            fg
        };
        font(dc, face, plan.size, plan.bold, || unsafe {
            let mut y = a.y + (a.h - plan.step * plan.lines.len() as i32) / 2;
            for (i, line) in plan.lines.iter().enumerate() {
                let cx = plan.centers.get(i).copied().unwrap_or(a.x + a.w / 2);
                let len = width(dc, line);
                let row = rect(cx - len / 2, y, len + 1, plan.step);
                let text = wide(line);
                let draw = |mut bounds: RECT| {
                    DrawTextW(
                        dc,
                        text.as_ptr(),
                        -1,
                        &mut bounds,
                        DT_SINGLELINE | DT_CENTER | DT_NOPREFIX,
                    );
                };
                if native && cleaned.is_none() {
                    fill(dc, row, bg);
                }
                if cleaned.is_some() {
                    SetTextColor(dc, if fg == 0xffffff { 0x101010 } else { 0xffffff });
                    for (dx, dy) in [
                        (-1, -1),
                        (0, -1),
                        (1, -1),
                        (-1, 0),
                        (1, 0),
                        (-1, 1),
                        (0, 1),
                        (1, 1),
                    ] {
                        draw(rect(row.left + dx, row.top + dy, len + 1, plan.step));
                    }
                }
                SetTextColor(dc, fg);
                draw(row);
                y += plan.step;
            }
        });
    }
    shown
}

#[test]
fn native_centers_text_inside_a_curved_bubble() {
    let mut data = vec![0; 160 * 100 * 4];
    for y in 0..100i32 {
        for x in 0..160i32 {
            if (x - 80).pow(2) * 4 + (y - 50).pow(2) * 9 < 120 * 120 {
                let i = (y * 160 + x) as usize * 4;
                data[i..i + 3].fill(255);
            }
        }
    }
    let frame = Frame::from_pixels(160, 100, &data, true);
    let source = crate::art::Canvas::new(&frame);
    let ink = Area {
        x: 70,
        y: 35,
        w: 20,
        h: 30,
    };
    let cap = Caption {
        ink,
        rect: ink,
        dark: false,
        text: "Пора идти".into(),
        style: crate::scan::Style::Bubble,
    };
    let dc = unsafe { CreateCompatibleDC(null_mut()) };
    let plan = shaped(dc, &cap, Face::Segoe, &source, &[]).unwrap();
    unsafe {
        DeleteDC(dc);
    }
    assert!(plan.centers.iter().all(|&x| (x - 80).abs() <= 1));
    assert_eq!(plan.lines.join(" "), cap.text);
    assert!(plan.size >= 15 && plan.area.y >= 10 && plan.area.bottom() <= 90);
}

#[test]
fn narrow_dialogue_keeps_words_intact() {
    let dc = unsafe { CreateCompatibleDC(null_mut()) };
    let ink = Area {
        x: 99,
        y: 627,
        w: 9,
        h: 115,
    };
    let cap = Caption {
        rect: Area {
            x: 87,
            y: 636,
            w: 40,
            h: 95,
        },
        ink,
        dark: false,
        text: "Прекрати, он же услышит.".into(),
        style: crate::scan::Style::Bubble,
    };
    let neighbor = Area {
        x: 148,
        y: 630,
        w: 62,
        h: 90,
    };
    let plan = layout(dc, &cap, Face::Segoe, 540, 800, &[neighbor]).unwrap();
    unsafe {
        DeleteDC(dc);
    }
    assert!(plan.size >= 15);
    assert_eq!(plan.lines.join(" "), cap.text);
    assert!(plan.area.overlaps(ink) && !plan.area.overlaps(neighbor));
}

#[test]
fn expanded_caption_keeps_the_untranslated_neighbor_visible() {
    let bubble = |x, w, text| {
        let ink = Area { x, y: 0, w, h: 64 };
        Caption {
            rect: ink,
            ink,
            text,
            dark: false,
            style: crate::scan::Style::Bubble,
        }
    };
    let items = [
        bubble(0, 68, "W".repeat(200)),
        bubble(70, 30, "Привет".into()),
    ];
    unsafe {
        let dc = CreateCompatibleDC(null_mut());
        let bitmap = CreateBitmap(100, 64, 1, 32, null());
        assert!(!dc.is_null() && !bitmap.is_null());
        let previous = SelectObject(dc, bitmap);
        fill(dc, rect(0, 0, 100, 64), KEY);
        assert_eq!(captions(dc, &items[1..], 100, 64), 1);
        let pixel = GetPixel(dc, 56, 32);
        fill(dc, rect(0, 0, 100, 64), KEY);
        let shown = captions(dc, &items, 100, 64);
        let original = GetPixel(dc, 56, 32);
        SelectObject(dc, previous);
        DeleteObject(bitmap);
        DeleteDC(dc);
        assert_ne!(pixel, KEY);
        assert_eq!(original, KEY);
        assert_eq!(shown, 0);
    }
}

pub struct Snapshot {
    pub stamp: crate::stamp::Stamp,
    pub frame: Option<Frame>,
}

impl Snapshot {
    pub fn from_pixels(w: usize, h: usize, data: &[u8], for_ocr: bool) -> Self {
        Self {
            stamp: crate::stamp::Stamp::new(w, h, data),
            frame: for_ocr.then(|| Frame::from_pixels(w, h, data, true)),
        }
    }
}

pub fn thumbnail(area: Area) -> Option<Vec<u8>> {
    capture(area, true, |w, h, data| {
        Frame::from_pixels(w, h, data, false).gray
    })
}

pub fn snapshot(area: Area, for_ocr: bool) -> Option<Snapshot> {
    capture(area, false, |w, h, data| {
        Snapshot::from_pixels(w, h, data, for_ocr)
    })
}

fn capture<T>(area: Area, small: bool, read: impl FnOnce(usize, usize, &[u8]) -> T) -> Option<T> {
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
            if ok != 0 && !prev.is_null() && !ptr.is_null() {
                let data = std::slice::from_raw_parts(ptr.cast::<u8>(), (w * h * 4) as usize);
                result = Some(read(w as _, h as _, data));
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
