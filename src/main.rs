#![windows_subsystem = "windows"]
mod draw;
mod locale;
use locale::{Target, tr};
mod ocr;
mod regions;
mod scan;
mod scene;
mod translate;
mod ui;
mod update;
use draw::{capture, repaint, wide};
use regions::Area;
use std::{
    ptr::null_mut,
    time::{Duration, Instant},
};
use translate::{Job, Progress, Worker};
use ui::*;
use windows_sys::{
    Win32::{
        Foundation::*,
        UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::w,
};

#[derive(Default)]
struct Change {
    last: Vec<u8>,
    stable: u8,
}
impl Change {
    fn sample(&mut self, data: Vec<u8>) -> bool {
        let moving = self.last.len() != data.len()
            || self
                .last
                .iter()
                .zip(&data)
                .filter(|(a, b)| a.abs_diff(**b) > 24)
                .take(16)
                .count()
                >= 16;
        if moving {
            self.last = data;
            self.stable = 0;
        } else {
            self.stable = self.stable.saturating_add(1);
        }
        moving
    }
}

struct Reading {
    area: Area,
    owner: HWND,
    change: Change,
    submitted: bool,
    clear: Option<Instant>,
}
impl Reading {
    fn visible(&self) -> bool {
        unsafe {
            if GetForegroundWindow() != self.owner || IsIconic(self.owner) != 0 {
                return false;
            }
            self.covers_area()
        }
    }
    fn covers_area(&self) -> bool {
        unsafe {
            let a = self.area;
            for x in [a.x + 1, a.x + a.w / 2, a.right() - 2] {
                for y in [a.y + 1, a.y + a.h / 2, a.bottom() - 2] {
                    if GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) != self.owner {
                        return false;
                    }
                }
            }
            true
        }
    }
}

struct App {
    win: Windows,
    worker: Worker,
    epoch: u64,
    reading: Option<Reading>,
    picking: bool,
    update: update::Updater,
}

impl App {
    fn clear(&mut self) {
        self.epoch = self.worker.cancel();
        if let Some(read) = &mut self.reading {
            read.submitted = false;
            read.clear = None;
            read.change = Change::default();
        }
        edit(|v| {
            v.captions.clear();
            v.note.clear()
        });
        unsafe {
            ShowWindow(self.win.overlay, SW_HIDE);
        }
    }
    fn stop(&mut self, status: &str) {
        self.clear();
        self.picking = false;
        self.reading = None;
        edit(|v| {
            v.active = false;
            v.paused = false;
            v.drag = None;
            v.status = status.into();
        });
        unsafe {
            ReleaseCapture();
            ShowWindow(self.win.picker, SW_HIDE);
            ShowWindow(self.win.main, SW_RESTORE);
            SetForegroundWindow(self.win.main);
            SetFocus(GetDlgItem(self.win.main, SELECT as _));
        }
        self.win.refresh();
    }
    fn action(&mut self, id: usize) {
        match id {
            SETTINGS => {
                edit(|v| {
                    v.preferences = !v.preferences;
                    v.status.clear();
                });
                unsafe {
                    SetFocus(GetDlgItem(self.win.main, SETTINGS as i32));
                }
            }
            1..=4 | 20..=24 => {
                self.clear();
                edit(|v| {
                    v.status.clear();
                    match id {
                        1..=4 => {
                            v.settings.source = id - 1;
                            if id == 1 && v.settings.target == Target::English {
                                v.settings.target = Target::Russian;
                                v.status = tr(
                                    "English source selected. Output switched to Russian.",
                                    "Для английского оригинала выбран перевод на русский.",
                                )
                                .into();
                            }
                        }
                        20..=22 => {
                            v.settings.interface = id - 20;
                            v.settings.apply();
                            v.update.clear();
                        }
                        23 => {
                            v.settings.target = Target::English;
                            if v.settings.source == 0 {
                                v.settings.source = 1;
                                v.status = tr(
                                    "Source switched to Japanese.",
                                    "Язык оригинала изменён на японский.",
                                )
                                .into();
                            }
                        }
                        24 => v.settings.target = Target::Russian,
                        _ => unreachable!(),
                    }
                    if v.settings.save().is_err() {
                        v.status = tr(
                            "Could not save your settings",
                            "Не удалось сохранить настройки",
                        )
                        .into();
                    }
                });
                self.update.refresh_label();
            }
            SELECT => {
                self.clear();
                self.worker.prepare();
                self.reading = None;
                self.picking = true;
                edit(|v| {
                    v.preferences = false;
                    v.active = false;
                    v.paused = false;
                    v.drag = None
                });
                unsafe {
                    ShowWindow(self.win.main, SW_SHOWMINNOACTIVE);
                    let d = self.win.desktop;
                    SetWindowPos(
                        self.win.picker,
                        HWND_TOPMOST,
                        d.x,
                        d.y,
                        d.w,
                        d.h,
                        SWP_SHOWWINDOW,
                    );
                    SetForegroundWindow(self.win.picker);
                    SetFocus(self.win.picker);
                    repaint(self.win.picker);
                }
            }
            PAUSE if self.reading.is_some() => {
                self.clear();
                edit(|v| {
                    v.paused = !v.paused;
                    v.status.clear()
                });
                if !view(|v| v.paused) {
                    unsafe {
                        ShowWindow(self.win.main, SW_SHOWMINNOACTIVE);
                    }
                }
            }
            STOP => self.stop(tr("Translation stopped", "Перевод остановлен")),
            UPDATE => self.update.start(true),
            _ => {}
        }
        self.win.refresh();
    }
    fn mouse(&mut self, msg: &MSG) {
        let p = POINT {
            x: msg.pt.x - self.win.desktop.x,
            y: msg.pt.y - self.win.desktop.y,
        };
        match msg.message {
            WM_LBUTTONDOWN => {
                unsafe {
                    SetCapture(self.win.picker);
                }
                edit(|v| v.drag = Some((p, p)));
            }
            WM_MOUSEMOVE => {
                if view(|v| v.drag.is_none()) {
                    return;
                }
                edit(|v| v.drag.as_mut().unwrap().1 = p);
            }
            WM_LBUTTONUP => {
                let Some((from, _)) = view(|v| v.drag) else {
                    return;
                };
                let mut area = selection(from, p);
                area.x += self.win.desktop.x;
                area.y += self.win.desktop.y;
                if area.w < 64 || area.h < 40 || i64::from(area.w) * i64::from(area.h) > 9_000_000 {
                    self.stop(tr(
                        "Select at least 64 × 40 and up to 9 million pixels",
                        "Выберите от 64 × 40 до 9 млн пикселей",
                    ));
                    return;
                }
                self.picking = false;
                unsafe {
                    ReleaseCapture();
                    SetWindowPos(self.win.picker, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOACTIVATE);
                    let center = POINT {
                        x: area.x + area.w / 2,
                        y: area.y + area.h / 2,
                    };
                    let owner = GetAncestor(WindowFromPoint(center), GA_ROOT);
                    if owner.is_null()
                        || owner == self.win.main
                        || owner == GetDesktopWindow()
                        || owner == GetShellWindow()
                    {
                        self.stop(tr(
                            "Select an area inside the reader",
                            "Выберите область внутри окна читалки",
                        ));
                        return;
                    }
                    SetForegroundWindow(owner);
                    let read = Reading {
                        area,
                        owner,
                        change: Change::default(),
                        submitted: false,
                        clear: None,
                    };
                    ShowWindow(self.win.picker, SW_HIDE);
                    if !read.covers_area() {
                        self.stop(tr(
                            "Keep the selection inside a single window",
                            "Выделите страницу внутри одного окна",
                        ));
                        return;
                    }
                    self.reading = Some(read);
                    SetWindowPos(
                        self.win.overlay,
                        HWND_TOPMOST,
                        area.x,
                        area.y,
                        area.w,
                        area.h,
                        SWP_NOACTIVATE,
                    );
                }
                edit(|v| {
                    v.active = true;
                    v.drag = None;
                    v.status.clear()
                });
                self.win.refresh();
                return;
            }
            WM_RBUTTONDOWN => {
                self.stop(tr("Selection cancelled", "Выбор отменён"));
                return;
            }
            _ => return,
        }
        repaint(self.win.picker);
    }
    fn tick(&mut self) {
        if self.update.poll() {
            self.win.refresh()
        }
        if self.picking {
            if unsafe { GetForegroundWindow() } != self.win.picker {
                self.stop(tr("Selection cancelled", "Выбор отменён"))
            }
            return;
        }
        if unsafe { IsIconic(self.win.main) } == 0 {
            self.win.hover()
        }
        let Some(read) = &mut self.reading else {
            return;
        };
        if view(|v| v.paused) {
            return;
        }
        if !read.visible() {
            if !read.change.last.is_empty() {
                self.clear()
            }
            return;
        }
        let Some(sample) = capture(read.area, true) else {
            self.stop(tr(
                "Unable to capture this area",
                "Не удалось прочитать область экрана",
            ));
            return;
        };
        if read.change.sample(sample.gray) {
            self.epoch = self.worker.cancel();
            read.submitted = false;
            read.clear = None;
            edit(|v| {
                v.captions.clear();
                v.note.clear()
            });
            unsafe {
                ShowWindow(self.win.overlay, SW_HIDE);
            }
            return;
        }
        if read.change.stable >= 2 && !read.submitted {
            let Some(frame) = capture(read.area, false) else {
                return;
            };
            if !read.visible() {
                self.clear();
                return;
            }
            let job = Job {
                id: self.epoch,
                frame,
                lang: view(|v| LANGS[v.settings.source]),
                target: view(|v| v.settings.target),
            };
            if self.worker.submit(job) {
                read.submitted = true;
                edit(|v| {
                    v.note = tr(
                        "Reading text…    Ctrl + Alt + Z  ·  Pause",
                        "Распознаю текст…    Ctrl + Alt + Z  ·  Пауза",
                    )
                    .into()
                });
                unsafe {
                    ShowWindow(self.win.overlay, SW_SHOWNOACTIVATE);
                }
                repaint(self.win.overlay);
            }
        }
        while let Ok((id, event)) = self.worker.events.try_recv() {
            if id != self.epoch {
                continue;
            }
            edit(|v| match event {
                Progress::Caption(c) => {
                    v.captions.push(c);
                    v.note.clear()
                }
                Progress::Done(res) => {
                    v.note = match res {
                        Err(e) => e.to_string(),
                        Ok(_) if v.captions.is_empty() => tr(
                            "No text found. Zoom in on the page",
                            "Текст не найден. Увеличьте масштаб страницы",
                        )
                        .into(),
                        _ => String::new(),
                    };
                    if !v.note.is_empty() {
                        read.clear = Some(Instant::now() + Duration::from_secs(4));
                    }
                }
            });
            repaint(self.win.overlay);
        }
        if read.clear.is_some_and(|t| Instant::now() > t) {
            read.clear = None;
            edit(|v| v.note.clear());
            repaint(self.win.overlay);
        }
    }
    fn run(&mut self) {
        unsafe {
            let main = self.win.main;
            for (id, key) in [(SELECT, b'S'), (PAUSE, b'Z'), (STOP, b'X')] {
                if RegisterHotKey(
                    main,
                    id as _,
                    MOD_CONTROL | MOD_ALT | MOD_NOREPEAT,
                    key as _,
                ) == 0
                {
                    edit(|v| {
                        v.status = tr(
                            "Some shortcuts are in use. Use the buttons instead",
                            "Часть сочетаний занята. Используйте кнопки",
                        )
                        .into()
                    });
                }
            }
            SetTimer(main, 1, 145, None);
            ShowWindow(main, SW_SHOW);
            SetFocus(GetDlgItem(main, SELECT as _));
            if !cfg!(debug_assertions) {
                self.update.start(false)
            }
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                match msg.message {
                    WM_TIMER if msg.hwnd == main => self.tick(),
                    ACTION | WM_HOTKEY => self.action(msg.wParam),
                    WM_KEYDOWN if msg.wParam == VK_ESCAPE as usize => {
                        if view(|v| v.preferences) {
                            self.action(SETTINGS)
                        } else {
                            self.stop(tr("Translation stopped", "Перевод остановлен"))
                        }
                    }
                    WM_KEYDOWN if msg.wParam == VK_RETURN as usize && !self.picking => {
                        let id = GetDlgCtrlID(GetFocus());
                        self.action(if id > 0 { id as usize } else { SELECT })
                    }
                    WM_DISPLAYCHANGE => self.stop(tr(
                        "Display changed. Select the area again",
                        "Изменились параметры экрана. Выберите область заново",
                    )),
                    WM_LBUTTONDOWN | WM_LBUTTONUP | WM_MOUSEMOVE | WM_RBUTTONDOWN
                        if self.picking =>
                    {
                        self.mouse(&msg)
                    }
                    _ => {
                        if !self.picking && IsDialogMessageW(main, &msg) != 0 {
                            continue;
                        }
                        TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }
            }
            self.clear();
            DestroyWindow(self.win.overlay);
            DestroyWindow(self.win.picker);
            DestroyWindow(self.win.main);
        }
    }
}

fn main() {
    view(|_| ());
    unsafe {
        std::env::set_var("OMP_THREAD_LIMIT", "1");
    }
    match Windows::create() {
        Ok(win) => App {
            win,
            worker: Worker::spawn(),
            epoch: 0,
            reading: None,
            picking: false,
            update: update::Updater::default(),
        }
        .run(),
        Err(e) => unsafe {
            MessageBoxW(
                null_mut(),
                wide(&e.to_string()).as_ptr(),
                w!("RustTranslate"),
                MB_ICONERROR,
            );
        },
    }
}

#[test]
fn ignores_noise_but_resets_on_scroll() {
    let mut c = Change::default();
    assert!(c.sample(vec![0; 64]));
    for _ in 0..3 {
        assert!(!c.sample(vec![10; 64]))
    }
    assert_eq!(c.stable, 3);
    assert!(c.sample(vec![255; 64]));
    assert_eq!(c.stable, 0);
}

#[cfg(test)]
mod checks;
