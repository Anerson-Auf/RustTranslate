use crate::{draw::*, ocr::Language, regions::Area, translate::Caption};
use anyhow::{Result, ensure};
use std::{
    cell::RefCell,
    ptr::{null, null_mut},
};
use windows_sys::{
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*},
        System::LibraryLoader::GetModuleHandleW,
        UI::{Controls::*, HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::w,
};

pub const LANGS: [Language; 4] = [
    Language::English,
    Language::Vertical,
    Language::Japanese,
    Language::Korean,
];
const NAMES: [&str; 4] = ["Английский", "Японский ↓", "Японский →", "Корейский"];
pub const SELECT: usize = 10;
pub const PAUSE: usize = 11;
pub const STOP: usize = 12;
pub const UPDATE: usize = 13;
pub const ACTION: u32 = WM_APP + 1;

#[derive(Default)]
pub struct View {
    pub lang: usize,
    pub status: String,
    pub note: String,
    pub captions: Vec<Caption>,
    pub update: String,
    pub drag: Option<(POINT, POINT)>,
    pub hover: usize,
    pub active: bool,
    pub paused: bool,
}
thread_local! {
    static VIEW:RefCell<View>=RefCell::new(View{status:"Откройте главу и выберите язык оригинала".into(),update:"Проверить обновления".into(),..View::default()});
}
pub fn edit(f: impl FnOnce(&mut View)) {
    VIEW.with_borrow_mut(f)
}
pub fn view<T>(f: impl FnOnce(&View) -> T) -> T {
    VIEW.with_borrow(f)
}

pub fn px(i: i32) -> i32 {
    unsafe { (i * GetDpiForSystem() as i32 + 48) / 96 }
}
fn box_at(x: i32, y: i32, w: i32, h: i32) -> RECT {
    rect(px(x), px(y), px(w), px(h))
}
fn title(id: usize, v: &View) -> String {
    match id {
        1..=4 => format!(
            "{}{}",
            if id == v.lang + 1 { "✓  " } else { "" },
            NAMES[id - 1]
        ),
        SELECT => if v.active {
            "Выбрать заново    Ctrl + Alt + S"
        } else {
            "Выбрать область    Ctrl + Alt + S"
        }
        .into(),
        PAUSE => if v.paused {
            "Продолжить    Ctrl + Alt + Z"
        } else {
            "Пауза    Ctrl + Alt + Z"
        }
        .into(),
        STOP => "Стоп    Ctrl + Alt + X".into(),
        UPDATE => v.update.clone(),
        _ => String::new(),
    }
}
fn panel(dc: HDC) {
    fill(dc, box_at(0, 0, 462, 408), BASE);
    view(|v| {
        label(
            dc,
            box_at(22, 12, 324, 36),
            "Перевод на русский",
            px(23),
            WHITE,
            true,
            false,
        );
        label(
            dc,
            box_at(23, 51, 418, 23),
            &v.status,
            px(14),
            MUTED,
            false,
            false,
        );
        label(
            dc,
            box_at(23, 84, 318, 22),
            "Язык оригинала",
            px(14),
            LILAC,
            true,
            false,
        );
        label(
            dc,
            box_at(22, 312, 418, 20),
            "Распознавание на ПК. В MyMemory уходит только текст.",
            px(13),
            MUTED,
            false,
            false,
        );
        label(
            dc,
            box_at(22, 333, 418, 20),
            "Бесплатно до 5 000 знаков в день. Не выделяйте личные данные.",
            px(13),
            MUTED,
            false,
            false,
        );
        fill(dc, box_at(22, 361, 418, 1), color(0x343040));
        label(
            dc,
            box_at(22, 368, 156, 30),
            concat!("RustTranslate  ", env!("CARGO_PKG_VERSION")),
            px(13),
            MUTED,
            false,
            false,
        );
    });
}
fn button(item: &DRAWITEMSTRUCT) {
    let dc = item.hDC;
    let id = item.CtlID as usize;
    let r = item.rcItem;
    let state = item.itemState;
    view(|v| {
        let hot = v.hover == id;
        let selected = id == v.lang + 1;
        let pressed = state & ODS_SELECTED != 0;
        let disabled = state & ODS_DISABLED != 0;
        let (bg, fg) = if id == SELECT {
            (
                if pressed {
                    color(0xab85f2)
                } else if hot {
                    color(0xdacaff)
                } else {
                    LILAC
                },
                BASE,
            )
        } else if selected {
            (color(0x403058), color(0xe4cfff))
        } else if disabled {
            (color(0x1d1b29), color(0x9a95aa))
        } else if pressed {
            (color(0x39314e), WHITE)
        } else if hot {
            (color(0x332e46), WHITE)
        } else if id == UPDATE {
            (BASE, LILAC)
        } else {
            (color(0x252333), WHITE)
        };
        fill(dc, r, BASE);
        if state & ODS_FOCUS != 0 && state & ODS_NOFOCUSRECT == 0 {
            rounded(dc, r, WHITE, px(15));
            rounded(dc, rect(2, 2, r.right - 4, r.bottom - 4), bg, px(12));
        } else {
            rounded(dc, r, bg, px(14));
        }
        label(
            dc,
            r,
            &title(id, v),
            px(if id == SELECT {
                16
            } else if id >= PAUSE {
                13
            } else {
                15
            }),
            fg,
            id <= SELECT,
            true,
        );
    })
}

pub fn selection(a: POINT, b: POINT) -> Area {
    Area {
        x: a.x.min(b.x),
        y: a.y.min(b.y),
        w: (a.x - b.x).abs(),
        h: (a.y - b.y).abs(),
    }
}
fn layer(dc: HDC, w: i32, h: i32, selecting: bool) {
    fill(dc, rect(0, 0, w, h), if selecting { BASE } else { KEY });
    view(|v| {
        if selecting {
            if let Some((a, b)) = v.drag {
                let area = selection(a, b);
                fill(dc, rect(area.x, area.y, area.w, area.h), LILAC);
                if area.w > 6 && area.h > 6 {
                    fill(
                        dc,
                        rect(area.x + 3, area.y + 3, area.w - 6, area.h - 6),
                        KEY,
                    )
                }
            } else {
                label(
                    dc,
                    rect(0, px(42), w, px(50)),
                    "Выделите страницу мышью    ·    Esc для отмены",
                    px(24),
                    WHITE,
                    true,
                    true,
                );
            }
        } else {
            let mut shown = 0;
            for cap in &v.captions {
                shown += caption(dc, cap) as usize
            }
            let note = if shown == 0 && !v.captions.is_empty() && v.note.is_empty() {
                "Увеличьте масштаб страницы"
            } else {
                &v.note
            };
            if !note.is_empty() {
                let width = px(415).min(w - 8);
                rounded(dc, rect(4, 4, width, px(32)), BASE, px(12));
                label(
                    dc,
                    rect(10, 4, width - 12, px(32)),
                    note,
                    px(14),
                    WHITE,
                    true,
                    true,
                );
            }
        }
    })
}
unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        let kind = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
        match msg {
            WM_ERASEBKGND => return 1,
            WM_COMMAND if kind == 1 => {
                PostMessageW(hwnd, ACTION, wp & 65535, 0);
                return 0;
            }
            WM_DRAWITEM if lp != 0 => {
                button(&*(lp as *const DRAWITEMSTRUCT));
                return 1;
            }
            WM_PAINT | WM_PRINTCLIENT if kind != 0 => {
                let mut ps = PAINTSTRUCT::default();
                let dc = if msg == WM_PAINT {
                    BeginPaint(hwnd, &mut ps)
                } else {
                    wp as HDC
                };
                let mut r = RECT::default();
                GetClientRect(hwnd, &mut r);
                if kind == 1 {
                    panel(dc)
                } else {
                    layer(dc, r.right, r.bottom, kind == 2)
                }
                if msg == WM_PAINT {
                    EndPaint(hwnd, &ps);
                }
                return 0;
            }
            WM_CLOSE if kind == 1 => {
                PostQuitMessage(0);
                return 0;
            }
            WM_CLOSE => {
                PostMessageW(hwnd, ACTION, STOP, 0);
                return 0;
            }
            WM_NCHITTEST if kind == 3 => return HTTRANSPARENT as isize,
            _ => {}
        }
        DefWindowProcW(hwnd, msg, wp, lp)
    }
}

pub struct Windows {
    pub main: HWND,
    pub picker: HWND,
    pub overlay: HWND,
    pub desktop: Area,
}
impl Windows {
    pub fn create() -> Result<Self> {
        unsafe {
            SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_SYSTEM_AWARE);
            let instance = GetModuleHandleW(null());
            let class = w!("RustTranslate.Window");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(procedure),
                hInstance: instance,
                lpszClassName: class,
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                hIcon: LoadIconW(instance, 1 as _),
                ..Default::default()
            };
            RegisterClassW(&wc);
            let create = |kind, ex, style, x, y, w, h| {
                let hwnd = CreateWindowExW(
                    ex,
                    class,
                    w!("RustTranslate"),
                    style,
                    x,
                    y,
                    w,
                    h,
                    null_mut(),
                    null_mut(),
                    instance,
                    null(),
                );
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, kind);
                hwnd
            };
            let style = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
            let mut size = box_at(0, 0, 462, 408);
            AdjustWindowRect(&mut size, style, 0);
            let (w, h) = (size.right - size.left, size.bottom - size.top);
            let main = create(
                1,
                0,
                style,
                (GetSystemMetrics(SM_CXSCREEN) - w) / 2,
                (GetSystemMetrics(SM_CYSCREEN) - h) / 2,
                w,
                h,
            );
            DwmSetWindowAttribute(
                main,
                DWMWA_USE_IMMERSIVE_DARK_MODE as _,
                (&1i32 as *const i32).cast(),
                4,
            );
            let desktop = Area {
                x: GetSystemMetrics(SM_XVIRTUALSCREEN),
                y: GetSystemMetrics(SM_YVIRTUALSCREEN),
                w: GetSystemMetrics(SM_CXVIRTUALSCREEN),
                h: GetSystemMetrics(SM_CYVIRTUALSCREEN),
            };
            let ex = WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_TOOLWINDOW;
            let picker = create(2, ex, WS_POPUP, desktop.x, desktop.y, desktop.w, desktop.h);
            let overlay = create(
                3,
                ex | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE,
                WS_POPUP,
                0,
                0,
                1,
                1,
            );
            ensure!(
                !main.is_null() && !overlay.is_null() && !picker.is_null(),
                "Не удалось создать окно"
            );
            SetLayeredWindowAttributes(picker, KEY, 160, LWA_COLORKEY | LWA_ALPHA);
            SetLayeredWindowAttributes(overlay, KEY, 255, LWA_COLORKEY);
            ensure!(
                SetWindowDisplayAffinity(overlay, WDA_EXCLUDEFROMCAPTURE) != 0,
                "Для перевода требуется Windows 10 2004 или новее"
            );
            for (id, x, y, w, h) in [
                (1, 22, 112, 205, 38),
                (2, 235, 112, 205, 38),
                (3, 22, 158, 205, 38),
                (4, 235, 158, 205, 38),
                (SELECT, 22, 210, 418, 44),
                (PAUSE, 22, 262, 205, 36),
                (STOP, 235, 262, 205, 36),
                (UPDATE, 180, 368, 260, 30),
            ] {
                let name = view(|v| title(id, v));
                CreateWindowExW(
                    0,
                    w!("BUTTON"),
                    wide(&name).as_ptr(),
                    WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW as u32,
                    px(x),
                    px(y),
                    px(w),
                    px(h),
                    main,
                    id as HMENU,
                    instance,
                    null(),
                );
            }
            let windows = Self {
                main,
                picker,
                overlay,
                desktop,
            };
            windows.refresh();
            Ok(windows)
        }
    }
    pub fn refresh(&self) {
        unsafe {
            for id in [1, 2, 3, 4, SELECT, PAUSE, STOP, UPDATE] {
                let button = GetDlgItem(self.main, id as i32);
                let name = view(|v| title(id, v));
                SetWindowTextW(button, wide(&name).as_ptr());
                if id == PAUSE || id == STOP {
                    EnableWindow(button, view(|v| v.active) as _);
                }
                repaint(button);
            }
            repaint(self.main);
        }
    }
    pub fn hover(&self) {
        unsafe {
            let mut pos = POINT::default();
            GetCursorPos(&mut pos);
            let btn = WindowFromPoint(pos);
            let id = if GetParent(btn) == self.main {
                GetDlgCtrlID(btn) as usize
            } else {
                0
            };
            let old = view(|v| v.hover);
            if id != old {
                edit(|v| v.hover = id);
                if id != 0 {
                    repaint(btn)
                }
                if old != 0 {
                    repaint(GetDlgItem(self.main, old as _))
                }
            }
        }
    }
}
