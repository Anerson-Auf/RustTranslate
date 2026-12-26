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

pub const LANGS: [Language; 5] = [
    Language::English,
    Language::Vertical,
    Language::Japanese,
    Language::Korean,
    Language::Auto,
];
pub const SELECT: usize = 10;
pub const PAUSE: usize = 11;
pub const STOP: usize = 12;
pub const UPDATE: usize = 13;
pub const SETTINGS: usize = 14;
pub const DOWNLOAD: usize = 27;
pub const QWEN: usize = 28;
pub const APPEARANCE: usize = 29;
pub const REREAD: usize = 38;
pub const NEW_CHAPTER: usize = 39;
pub const AUTO: usize = 15;
pub const MANUAL: usize = 16;
pub const REBIND: usize = 17;
pub const CHAPTER_KEY: usize = 40;
pub const ACTION: u32 = WM_APP + 1;
pub const DEACTIVATE: u32 = WM_APP + 2;
use crate::locale::{Face, Mode, Provider, Settings, Target, tr};

pub struct View {
    pub recording: bool,
    pub binding: Option<crate::hotkey::Registration>,
    pub chapter_binding: Option<crate::hotkey::Registration>,
    pub detected: Option<Language>,
    pub settings: Settings,
    pub downloading: Option<u64>,
    pub preferences: bool,
    pub typography: bool,
    pub canvas: Option<crate::art::Canvas>,
    pub status: String,
    pub note: String,
    pub captions: Vec<Caption>,
    pub update: String,
    pub drag: Option<(POINT, POINT)>,
    pub hover: usize,
    pub active: bool,
    pub paused: bool,
}

impl View {
    pub fn hint(&self) -> &'static str {
        if self.recording {
            tr(
                "Press a shortcut or F-key. Esc cancels.",
                "Нажмите сочетание или F-клавишу. Esc — отмена.",
            )
        } else if self.paused {
            tr("Paused. Showing the original", "Пауза. На экране оригинал")
        } else if self.settings.manual && self.active {
            tr(
                "Press your shortcut in the reader to translate",
                "Нажмите клавишу перевода в окне читалки",
            )
        } else if self.settings.manual {
            tr(
                "Select an area, then use your shortcut on each page",
                "Выделите область и нажимайте клавишу на каждой странице",
            )
        } else if self.active {
            tr(
                "Switch back to your reader to continue",
                "Вернитесь в окно с мангой",
            )
        } else {
            tr(
                "Open a chapter and select the source language",
                "Откройте главу и выберите язык оригинала",
            )
        }
    }
    pub fn selected(&self, id: usize) -> bool {
        match id {
            AUTO => !self.settings.manual,
            MANUAL => self.settings.manual,
            REBIND | CHAPTER_KEY => self.recording,
            1..=5 => id == self.settings.source + 1,
            30..=32 => self.settings.mode == Mode::ALL[id - 30],
            33..=35 => self.settings.font == Face::ALL[id - 33],
            20..=22 => id == self.settings.interface + 20,
            23 => self.settings.target == Target::English,
            24 => self.settings.target == Target::Russian,
            25 => self.settings.provider == Provider::Opus,
            26 => self.settings.provider == Provider::MyMemory,
            QWEN => self.settings.provider == Provider::Qwen,
            _ => false,
        }
    }
}
thread_local! {
    static VIEW:RefCell<View>=RefCell::new(View{recording:false,binding:None,chapter_binding:None,detected:None,settings:Settings::load(),downloading:None,preferences:false,typography:false,canvas:None,status:String::new(),note:String::new(),captions:Vec::new(),update:String::new(),drag:None,hover:0,active:false,paused:false});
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
    let name = match id {
        1 => tr("English", "Английский"),
        2 => tr("Japanese ↓", "Японский ↓"),
        3 => tr("Japanese →", "Японский →"),
        4 => tr("Korean", "Корейский"),
        5 => match v.detected.filter(|_| v.settings.source == 4) {
            Some(Language::English) => tr("Auto · English", "Авто · английский"),
            Some(Language::Vertical) => tr("Auto · Japanese ↓", "Авто · японский ↓"),
            Some(Language::Japanese) => tr("Auto · Japanese →", "Авто · японский →"),
            Some(Language::Korean) => tr("Auto · Korean", "Авто · корейский"),
            _ => tr("Detect language", "Определить язык"),
        },
        SELECT if v.active => tr(
            "Reselect area    Ctrl + Alt + S",
            "Выбрать заново    Ctrl + Alt + S",
        ),
        SELECT => tr(
            "Select area    Ctrl + Alt + S",
            "Выбрать область    Ctrl + Alt + S",
        ),
        PAUSE if v.paused => tr("Resume    Ctrl + Alt + Z", "Продолжить    Ctrl + Alt + Z"),
        PAUSE => tr("Pause    Ctrl + Alt + Z", "Пауза    Ctrl + Alt + Z"),
        STOP => tr("Stop    Ctrl + Alt + X", "Стоп    Ctrl + Alt + X"),
        UPDATE if v.update.is_empty() => tr("Check for updates", "Проверить обновления"),
        UPDATE => return v.update.clone(),
        APPEARANCE if v.typography => tr("Back", "Назад"),
        APPEARANCE => tr("Reading", "Чтение"),
        30..=32 => Mode::ALL[id - 30].name(),
        33..=35 => Face::ALL[id - 33].name(),
        NEW_CHAPTER => tr("New chapter", "Новая глава"),
        AUTO => tr("Auto", "Авто"),
        MANUAL => tr("On key", "По клавише"),
        REBIND | CHAPTER_KEY if v.recording => tr("Press keys…", "Нажмите клавиши…"),
        REBIND | CHAPTER_KEY => {
            let name = if id == CHAPTER_KEY {
                v.settings.chapter_key
            } else {
                v.settings.shortcut
            }
            .name();
            if name.len() > 12 {
                return name;
            }
            return format!("{}   {}", tr("Key", "Клавиша"), name);
        }
        REREAD if v.settings.manual => tr("Translate", "Перевести"),
        REREAD => tr("Retry", "Повторить"),
        SETTINGS if v.preferences => tr("Done", "Готово"),
        SETTINGS => tr("Settings", "Настройки"),
        20 => tr("System", "Система"),
        21 | 23 => "English",
        22 | 24 => "Русский",
        25 => "OPUS-MT",
        QWEN => "Qwen3 4B",
        26 => "MyMemory",
        DOWNLOAD => {
            if let Some(percent) = v.downloading {
                return format!("{} · {percent}%", tr("Downloading", "Загрузка"));
            }
            let size = crate::local::missing(
                v.settings.provider,
                LANGS[v.settings.source],
                v.settings.target,
            );
            if v.settings.provider == Provider::Qwen {
                return if size > 0 {
                    format!(
                        "{} · {} {}",
                        tr("Download Qwen3", "Скачать Qwen3"),
                        size.div_ceil(1_000_000),
                        tr("MB", "МБ")
                    )
                } else {
                    tr(
                        "Qwen3 installed · Verify files",
                        "Qwen3 установлена · Проверить файлы",
                    )
                    .into()
                };
            }
            if size > 0 {
                return format!(
                    "{} · {} {}",
                    tr("Download OPUS-MT", "Скачать OPUS-MT"),
                    size.div_ceil(1_000_000),
                    tr("MB", "МБ")
                );
            }
            tr(
                "OPUS-MT installed · Verify files",
                "OPUS-MT установлена · Проверить файлы",
            )
        }
        _ => "",
    };
    if v.selected(id) {
        format!("✓  {name}")
    } else {
        name.into()
    }
}
fn panel(dc: HDC) {
    fill(dc, box_at(0, 0, 462, 408), BASE);
    view(|v| {
        let heading = if v.preferences && v.typography {
            tr("Reading", "Чтение")
        } else if v.preferences {
            tr("Settings", "Настройки")
        } else if v.settings.target == Target::Russian {
            tr("Translate into Russian", "Перевод на русский")
        } else {
            tr("Translate into English", "Перевод на английский")
        };
        label(
            dc,
            box_at(22, 12, 300, 36),
            heading,
            px(22),
            WHITE,
            true,
            false,
        );
        if v.preferences && v.typography {
            label(
                dc,
                box_at(23, 49, 410, 22),
                tr("Lettering", "Оформление текста"),
                px(14),
                LILAC,
                true,
                false,
            );
            let message = match v.settings.mode {
                Mode::Clean => tr(
                    "Restore the background and outline the translation.",
                    "Восстанавливает фон и добавляет обводку букв.",
                ),
                Mode::Native => tr(
                    "Fit each line to the shape of the speech bubble.",
                    "Подстраивает строки под форму облачка.",
                ),
                Mode::Overlay => tr(
                    "Solid captions for fast, high-contrast reading.",
                    "Контрастная подложка для быстрого чтения.",
                ),
            };
            label(
                dc,
                box_at(23, 113, 417, 22),
                message,
                px(13),
                MUTED,
                false,
                false,
            );
            label(
                dc,
                box_at(23, 142, 417, 22),
                tr("Dialogue font", "Шрифт реплик"),
                px(14),
                LILAC,
                true,
                false,
            );
            let sample = box_at(22, 213, 418, 47);
            rounded(dc, sample, color(0xf2effa), px(16));
            sample_text(
                dc,
                sample,
                v.settings.font,
                px(19),
                if v.settings.target == Target::Russian {
                    "Подожди меня!"
                } else {
                    "Wait for me!"
                },
            );
            label(
                dc,
                box_at(23, 266, 416, 33),
                if v.recording {
                    v.hint()
                } else if v.status.is_empty() {
                    tr(
                        "New chapter clears memory. Click Key to change its shortcut.",
                        "«Новая глава» очищает память. «Клавиша» меняет сочетание.",
                    )
                } else {
                    &v.status
                },
                px(13),
                MUTED,
                false,
                false,
            );
        } else if v.preferences {
            label(
                dc,
                box_at(23, 49, 410, 22),
                tr("App language", "Язык интерфейса"),
                px(14),
                LILAC,
                true,
                false,
            );
            label(
                dc,
                box_at(23, 119, 410, 22),
                tr("Translate into", "Язык перевода"),
                px(14),
                LILAC,
                true,
                false,
            );
            label(
                dc,
                box_at(23, 189, 416, 22),
                tr("Translation engine", "Способ перевода"),
                px(14),
                LILAC,
                true,
                false,
            );
            label(
                dc,
                box_at(23, 257, 416, 24),
                if v.settings.provider == Provider::Qwen {
                    tr(
                        "Offline · Direct translation · CUDA GPU, 4 GB+",
                        "Без сети · Прямой перевод · CUDA, от 4 ГБ видеопамяти",
                    )
                } else if v.settings.provider == Provider::Opus {
                    if v.settings.target == Target::Russian && v.settings.source != 0 {
                        tr(
                            "Offline · CPU · Russian via English",
                            "Без сети · CPU · Перевод через английский",
                        )
                    } else {
                        tr(
                            "Offline · CPU · No daily limit",
                            "Без сети · CPU · Без суточного лимита",
                        )
                    }
                } else {
                    tr(
                        "Online · 5,000 characters a day",
                        "Через интернет · 5 000 знаков в день",
                    )
                },
                px(13),
                MUTED,
                false,
                false,
            );
            label(
                dc,
                box_at(23, 325, 416, 28),
                &v.status,
                px(13),
                MUTED,
                false,
                false,
            );
        } else {
            label(
                dc,
                box_at(23, 51, 418, 23),
                if v.status.is_empty() {
                    v.hint()
                } else {
                    &v.status
                },
                px(14),
                MUTED,
                false,
                false,
            );
            label(
                dc,
                box_at(23, 81, 206, 22),
                tr("Source language", "Язык оригинала"),
                px(14),
                LILAC,
                true,
                false,
            );
            label(
                dc,
                box_at(23, 339, 417, 21),
                match v.settings.provider {
                    Provider::Qwen => tr(
                        "Qwen3 4B · Offline on GPU",
                        "Qwen3 4B · Без сети, на видеокарте",
                    ),
                    Provider::Opus => tr(
                        "OPUS-MT · Offline on CPU",
                        "OPUS-MT · Без сети, на процессоре",
                    ),
                    Provider::MyMemory => tr(
                        "MyMemory · Sends text online · 5,000 characters per day",
                        "MyMemory · Отправляет текст в сеть · 5 000 знаков в день",
                    ),
                },
                px(12),
                MUTED,
                false,
                false,
            );
        }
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
        let selected = v.selected(id);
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
pub fn valid_size(a: Area) -> bool {
    a.w >= 64 && a.h >= 40 && i64::from(a.w) * i64::from(a.h) <= 9_000_000
}

fn covered_by(area: Area, owner: HWND, windows: impl Iterator<Item = (HWND, Area)>) -> bool {
    for (hwnd, bounds) in windows {
        if hwnd == owner {
            return area.x >= bounds.x
                && area.y >= bounds.y
                && area.right() <= bounds.right()
                && area.bottom() <= bounds.bottom();
        }
        if area.overlaps(bounds) {
            return false;
        }
    }
    false
}

pub fn covers_area(area: Area, owner: HWND, overlay: HWND) -> bool {
    unsafe {
        // Walk from the top down. A narrow popup can miss all the hit-test points.
        let windows = std::iter::successors(Some(GetTopWindow(null_mut())), |&hwnd| {
            (!hwnd.is_null()).then(|| GetWindow(hwnd, GW_HWNDNEXT))
        })
        .take(1024)
        .take_while(|hwnd| !hwnd.is_null())
        .filter_map(|hwnd| {
            if hwnd == overlay || IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
                return None;
            }
            let mut r = RECT::default();
            if GetWindowRect(hwnd, &mut r) == 0 || r.left >= r.right || r.top >= r.bottom {
                return None;
            }
            let bounds = Area {
                x: r.left,
                y: r.top,
                w: r.right - r.left,
                h: r.bottom - r.top,
            };
            if !bounds.overlaps(area) {
                return None;
            }
            let mut cloaked = 0u32;
            DwmGetWindowAttribute(
                hwnd,
                DWMWA_CLOAKED as _,
                (&raw mut cloaked).cast(),
                size_of::<u32>() as _,
            );
            (cloaked == 0).then_some((hwnd, bounds))
        });
        if !covered_by(area, owner, windows) {
            return false;
        }
        for x in [area.x, area.x + area.w / 2, area.right() - 1] {
            for y in [area.y, area.y + area.h / 2, area.bottom() - 1] {
                if GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) != owner {
                    return false;
                }
            }
        }
        true
    }
}
#[test]
fn selection_must_be_contained_and_unobstructed() {
    let owner = std::ptr::dangling_mut();
    let other = null_mut();
    let a = selection(POINT { x: -40, y: 120 }, POINT { x: -390, y: 0 });
    let edge = Area {
        x: a.right(),
        w: 1,
        ..a
    };
    assert!(covered_by(
        a,
        owner,
        [(other, edge), (owner, a)].into_iter()
    ));
    assert!(covered_by(a, owner, [(owner, a), (other, a)].into_iter()));
    for (offset, w) in [(0, 1), (27, 23), (349, 1)] {
        let popup = Area {
            x: a.x + offset,
            w,
            ..a
        };
        assert!(!covered_by(
            a,
            owner,
            [(other, popup), (owner, a)].into_iter()
        ));
    }
    let shifted = Area { x: a.x + 1, ..a };
    assert!(!covered_by(a, owner, [(owner, shifted)].into_iter()));
    assert!(!covered_by(a, owner, std::iter::empty()));
    for (w, h, expected) in [
        (63, 40, false),
        (64, 39, false),
        (64, 40, true),
        (3000, 3000, true),
        (3001, 3000, false),
        (65536, 65536, false),
    ] {
        assert_eq!(valid_size(Area { w, h, ..a }), expected);
    }
}

fn layer(hwnd: HWND, dc: HDC, w: i32, h: i32, selecting: bool) {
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
                    tr(
                        "Drag to select a page. Esc to cancel",
                        "Выделите страницу мышью. Esc для отмены",
                    ),
                    px(24),
                    WHITE,
                    true,
                    true,
                );
            }
        } else {
            let shown = paint_dialogue(
                dc,
                &v.captions,
                w,
                h,
                v.settings.font,
                v.settings.mode,
                v.canvas.as_ref(),
            );
            let paging = v.canvas.as_ref().is_some_and(|c| c.parts.get() > 1);
            if let Some(c) = &v.canvas {
                c.part.set(c.part.get().min(c.parts.get() - 1));
                if !paging {
                    c.turn.borrow_mut().take();
                }
            }
            let width = px(if paging && v.note.is_empty() {
                272
            } else {
                415
            })
            .min(w - 8);
            let top = Area {
                x: 4,
                y: 4,
                w: width,
                h: px(32),
            };
            let right = w - width - 4;
            let bottom = h - top.h - 4;
            let banner = [
                top,
                Area { x: right, ..top },
                Area { y: bottom, ..top },
                Area {
                    x: right,
                    y: bottom,
                    ..top
                },
            ]
            .into_iter()
            .find(|a| {
                !v.captions
                    .iter()
                    .any(|c| c.ink.overlaps(*a) || c.rect.overlaps(*a))
            })
            .unwrap_or(top);
            let page_hint;
            let note = if let Some(c) = &v.canvas
                && c.parts.get() > 1
                && v.note.is_empty()
            {
                let mut turn = c.turn.borrow_mut();
                if turn.is_none() {
                    *turn = crate::hotkey::Registration::parts(hwnd);
                }
                let key = turn
                    .as_ref()
                    .map_or(tr("Zoom in", "Увеличьте масштаб"), |(_, key)| key.as_str());
                page_hint = format!(
                    "{} {}/{}    {}",
                    tr("Dialogue", "Реплика"),
                    c.part.get() + 1,
                    c.parts.get(),
                    key
                );
                page_hint.as_str()
            } else if shown < v.captions.len()
                && v.note.is_empty()
                && !v
                    .captions
                    .iter()
                    .any(|c| c.ink.overlaps(banner) || c.rect.overlaps(banner))
            {
                tr("Zoom in on the page", "Увеличьте масштаб страницы")
            } else {
                &v.note
            };
            if !note.is_empty() {
                rounded(dc, rect(banner.x, banner.y, width, px(32)), BASE, px(12));
                label(
                    dc,
                    rect(banner.x + 6, banner.y, width - 12, px(32)),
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
            WM_SHOWWINDOW if kind == 3 && wp == 0 => {
                view(|v| {
                    if let Some(c) = &v.canvas {
                        c.turn.borrow_mut().take();
                    }
                });
            }
            WM_ACTIVATEAPP if kind == 1 && wp == 0 => {
                PostMessageW(hwnd, DEACTIVATE, 0, 0);
            }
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
                    layer(hwnd, dc, r.right, r.bottom, kind == 2)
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
                tr("Could not create the window", "Не удалось создать окно")
            );
            SetLayeredWindowAttributes(picker, KEY, 160, LWA_COLORKEY | LWA_ALPHA);
            SetLayeredWindowAttributes(overlay, KEY, 255, LWA_COLORKEY);
            ensure!(
                SetWindowDisplayAffinity(overlay, WDA_EXCLUDEFROMCAPTURE) != 0,
                tr(
                    "Windows 10 version 2004 or later is required",
                    "Для перевода требуется Windows 10 2004 или новее"
                )
            );
            for (id, x, y, w, h) in [
                (SETTINGS, 330, 14, 110, 31),
                (APPEARANCE, 214, 14, 108, 31),
                (30, 22, 74, 134, 36),
                (31, 164, 74, 134, 36),
                (32, 306, 74, 134, 36),
                (33, 22, 167, 134, 36),
                (34, 164, 167, 134, 36),
                (35, 306, 167, 134, 36),
                (NEW_CHAPTER, 22, 305, 112, 38),
                (CHAPTER_KEY, 142, 305, 185, 38),
                (REREAD, 335, 305, 105, 38),
                (5, 235, 77, 205, 29),
                (1, 22, 112, 205, 38),
                (2, 235, 112, 205, 38),
                (3, 22, 158, 205, 38),
                (4, 235, 158, 205, 38),
                (SELECT, 22, 210, 418, 44),
                (PAUSE, 22, 262, 205, 36),
                (STOP, 235, 262, 205, 36),
                (AUTO, 22, 307, 92, 32),
                (MANUAL, 122, 307, 125, 32),
                (REBIND, 255, 307, 185, 32),
                (UPDATE, 180, 368, 260, 30),
                (20, 22, 74, 134, 36),
                (21, 164, 74, 134, 36),
                (22, 306, 74, 134, 36),
                (23, 22, 144, 205, 36),
                (24, 235, 144, 205, 36),
                (25, 22, 214, 134, 36),
                (QWEN, 164, 214, 134, 36),
                (26, 306, 214, 134, 36),
                (DOWNLOAD, 22, 286, 418, 34),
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
            for id in [
                1,
                2,
                3,
                4,
                5,
                SELECT,
                PAUSE,
                STOP,
                UPDATE,
                SETTINGS,
                AUTO,
                MANUAL,
                REBIND,
                20,
                21,
                22,
                23,
                24,
                25,
                QWEN,
                26,
                DOWNLOAD,
                APPEARANCE,
                30,
                31,
                32,
                33,
                34,
                35,
                NEW_CHAPTER,
                CHAPTER_KEY,
                REREAD,
            ] {
                let button = GetDlgItem(self.main, id as i32);
                let show = view(|v| match id {
                    APPEARANCE => v.preferences,
                    30..=35 | NEW_CHAPTER | REREAD | CHAPTER_KEY => v.preferences && v.typography,
                    20..=26 | QWEN => v.preferences && !v.typography,
                    DOWNLOAD => {
                        v.preferences
                            && !v.typography
                            && (v.settings.provider != Provider::MyMemory
                                || v.downloading.is_some())
                    }
                    UPDATE | SETTINGS => true,
                    _ => (id >= 20) == v.preferences,
                });
                ShowWindow(button, if show { SW_SHOWNA } else { SW_HIDE });
                let name = view(|v| title(id, v));
                SetWindowTextW(button, wide(&name).as_ptr());
                if matches!(id, PAUSE | STOP | REREAD) {
                    EnableWindow(button, view(|v| v.active) as _);
                }
                if id == DOWNLOAD {
                    EnableWindow(button, view(|v| v.downloading.is_none()) as _);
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
