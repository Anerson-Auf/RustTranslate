#![windows_subsystem = "windows"]
mod art;
mod chapter;
mod draw;
mod hotkey;
mod local;
mod locale;
mod stamp;
use locale::{Face, Mode, Provider, Target, tr};
mod ocr;
mod qwen;
mod regions;
mod scan;
mod scene;
mod translate;
mod ui;
mod update;
use draw::{Snapshot, repaint, wide};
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
    stable: u32,
    retry_at: Option<Instant>,
    retried: bool,
    force: bool,
    requested: Option<Instant>,
    pending: Option<Snapshot>,
    hidden: bool,
}
impl Change {
    fn sample(&mut self, data: Vec<u8>) -> bool {
        let threshold = (data.len() / 150).clamp(16, 180);
        let moving = self.last.len() != data.len()
            || self
                .last
                .iter()
                .zip(&data)
                .filter(|(a, b)| a.abs_diff(**b) > 24)
                .take(threshold)
                .count()
                >= threshold;
        if moving {
            self.last = data;
            self.stable = 0;
            self.retry_at = None;
            self.retried = false;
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
    submitted: Option<crate::stamp::Stamp>,
    clear: Option<Instant>,
}
impl Reading {
    fn visible(&self, overlay: HWND) -> bool {
        unsafe {
            if GetForegroundWindow() != self.owner || IsIconic(self.owner) != 0 {
                return false;
            }
            covers_area(self.area, self.owner, overlay)
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Display {
    Idle,
    Hide,
    Show,
    Repaint,
}

struct App {
    win: Windows,
    worker: Worker,
    epoch: u64,
    reading: Option<Reading>,
    picking: Option<bool>,
    download: Option<std::sync::mpsc::Receiver<Option<u64>>>,
    update: update::Updater,
}

impl App {
    fn set_shortcut(&self, key: Option<hotkey::Shortcut>) {
        edit(|v| {
            v.recording = false;
            let Some(key) = key else {
                v.status = tr(
                    "Use an F-key or a combination with Ctrl or Alt",
                    "Выберите F-клавишу или сочетание с Ctrl или Alt",
                )
                .into();
                return;
            };
            let chapter = v.typography;
            let (current, other, slot) = if chapter {
                (
                    v.settings.chapter_key,
                    v.settings.shortcut,
                    &mut v.chapter_binding,
                )
            } else {
                (v.settings.shortcut, v.settings.chapter_key, &mut v.binding)
            };
            if key == other {
                v.status = tr(
                    "Already assigned to the other action",
                    "Клавиша уже назначена другому действию",
                )
                .into();
                return;
            }
            if key == current && slot.is_some() {
                v.status.clear();
                return;
            }
            let register = if chapter {
                hotkey::Registration::chapter
            } else {
                hotkey::Registration::bind
            };
            let binding = match register(self.win.main, key, slot.as_ref()) {
                Ok(binding) => binding,
                Err(message) => {
                    v.status = message.into();
                    return;
                }
            };
            let mut settings = v.settings;
            if chapter {
                settings.chapter_key = key;
            } else {
                settings.shortcut = key;
            }
            if settings.save().is_err() {
                v.status = tr(
                    "Could not save this shortcut",
                    "Не удалось сохранить сочетание",
                )
                .into();
                return;
            }
            v.settings = settings;
            *slot = v.active.then_some(binding);
            v.status = format!(
                "{}  {}",
                if chapter {
                    tr("New chapter", "Новая глава")
                } else {
                    tr("Translation shortcut", "Клавиша перевода")
                },
                key.name()
            );
        });
        self.win.refresh();
    }
    fn cancel_recording(&self) {
        edit(|v| v.recording = false);
        self.win.refresh();
    }
    fn reset_page(&mut self, change: Change) {
        self.epoch = self.worker.cancel();
        if let Some(read) = &mut self.reading {
            read.submitted = None;
            read.clear = None;
            read.change = change;
        }
        edit(|v| {
            v.captions.clear();
            v.canvas = None;
            v.note.clear()
        });
    }
    fn clear(&mut self) {
        self.reset_page(Change::default());
        unsafe {
            ShowWindow(self.win.overlay, SW_HIDE);
        }
    }
    fn request_reread(&mut self) {
        let manual = view(|v| v.settings.manual);
        self.reset_page(Change {
            force: !manual,
            requested: manual.then(Instant::now),
            ..Default::default()
        });
        edit(|v| {
            v.paused = false;
            v.status.clear()
        });
    }
    fn toggle_pause(&mut self) {
        if view(|v| v.settings.manual) {
            if let Some(read) = &mut self.reading {
                read.change.hidden = true;
                read.change.requested = None;
                read.change.pending = None;
            }
        } else {
            self.worker.stop_gpu_load();
            self.reset_page(Change::default());
        }
        edit(|v| {
            v.paused = !v.paused;
            v.status.clear()
        });
    }
    fn stop(&mut self, status: &str) {
        self.worker.stop_gpu_load();
        self.clear();
        self.worker.new_chapter();
        self.picking = None;
        self.reading = None;
        edit(|v| {
            v.binding = None;
            v.chapter_binding = None;
            v.detected = None;
            v.recording = false;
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
        if !matches!(id, REBIND | CHAPTER_KEY) {
            edit(|v| v.recording = false);
        }
        match id {
            REBIND | CHAPTER_KEY => {
                edit(|v| {
                    v.status.clear();
                    v.recording = !v.recording;
                });
                unsafe {
                    SetFocus(GetDlgItem(self.win.main, id as i32));
                }
            }
            AUTO | MANUAL => {
                let manual = id == MANUAL;
                if view(|v| v.settings.manual != manual) {
                    self.clear();
                    if manual {
                        self.worker.stop_gpu_load();
                    }
                    edit(|v| {
                        v.settings.manual = manual;
                        v.status.clear();
                        if v.settings.save().is_err() {
                            v.status =
                                tr("Could not save settings", "Не удалось сохранить настройки")
                                    .into();
                        }
                    });
                }
            }
            SETTINGS => {
                edit(|v| {
                    v.preferences = !v.preferences;
                    v.typography = false;
                    v.status.clear();
                });
                unsafe {
                    SetFocus(GetDlgItem(self.win.main, SETTINGS as i32));
                }
            }
            APPEARANCE => {
                edit(|v| {
                    v.typography = !v.typography;
                    v.status.clear();
                });
            }
            30..=35 => {
                let mode_changed = id <= 32 && view(|v| v.settings.mode != Mode::ALL[id - 30]);
                if mode_changed {
                    self.clear();
                }
                edit(|v| {
                    v.status.clear();
                    if id <= 32 {
                        v.settings.mode = Mode::ALL[id - 30];
                    } else {
                        v.settings.font = Face::ALL[id - 33];
                    }
                    if v.settings.save().is_err() {
                        v.status = tr(
                            "Could not save your settings",
                            "Не удалось сохранить настройки",
                        )
                        .into();
                    }
                });
            }
            DOWNLOAD if self.download.is_none() => {
                let s = view(|v| v.settings);
                let (tx, rx) = std::sync::mpsc::channel();
                self.download = Some(rx);
                edit(|v| {
                    v.downloading = Some(0);
                    v.status.clear()
                });
                std::thread::spawn(move || {
                    let mut last = None;
                    let result =
                        local::install(s.provider, LANGS[s.source], s.target, |n, total| {
                            let percent = n * 100 / total.max(1);
                            if last == Some(percent) {
                                return true;
                            }
                            last = Some(percent);
                            tx.send(last).is_ok()
                        });
                    if result.is_ok() {
                        let _ = tx.send(None);
                    }
                });
            }
            1..=5 | 20..=26 | QWEN => {
                if matches!(id, 25 | 26) {
                    self.worker.stop_gpu_load();
                }
                self.clear();
                edit(|v| {
                    v.status.clear();
                    match id {
                        1..=5 => {
                            v.detected = None;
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
                        25 => v.settings.provider = Provider::Opus,
                        26 => v.settings.provider = Provider::MyMemory,
                        QWEN => v.settings.provider = Provider::Qwen,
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
                if self.picking.is_some() {
                    self.stop(tr("Selection cancelled", "Выбор отменён"));
                }
                let s = view(|v| v.settings);
                if !(s.source == 4 && s.provider == Provider::Opus)
                    && local::missing(s.provider, LANGS[s.source], s.target) > 0
                {
                    self.stop(tr(
                        "Download the language pack to start",
                        "Для начала скачайте языковой пакет",
                    ));
                    edit(|v| {
                        v.preferences = true;
                        v.typography = false;
                    });
                    self.win.refresh();
                    unsafe {
                        SetFocus(GetDlgItem(self.win.main, DOWNLOAD as _));
                    }
                    return;
                }
                self.clear();
                if !s.manual {
                    self.worker.prepare(s.provider);
                }
                self.reading = None;
                self.picking = Some(false);
                edit(|v| {
                    v.binding = None;
                    v.chapter_binding = None;
                    v.detected = None;
                    v.preferences = false;
                    v.typography = false;
                    v.active = false;
                    v.paused = false;
                    v.drag = None;
                    v.status.clear()
                });
                unsafe {
                    ReleaseCapture();
                    ShowWindow(self.win.picker, SW_HIDE);
                    if IsIconic(self.win.picker) != 0 {
                        ShowWindow(self.win.picker, SW_RESTORE);
                    }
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
                    ShowWindow(self.win.main, SW_SHOWMINNOACTIVE);
                    repaint(self.win.picker);
                }
            }
            PAUSE if self.reading.is_some() => {
                self.toggle_pause();
                unsafe {
                    ShowWindow(self.win.overlay, SW_HIDE);
                    if !view(|v| v.paused) {
                        ShowWindow(self.win.main, SW_SHOWMINNOACTIVE);
                    }
                }
            }
            REREAD if self.reading.is_some() => {
                self.request_reread();
                unsafe {
                    ShowWindow(self.win.overlay, SW_HIDE);
                    if GetForegroundWindow() == self.win.main {
                        SetForegroundWindow(self.reading.as_ref().unwrap().owner);
                    }
                    ShowWindow(self.win.main, SW_SHOWMINNOACTIVE);
                }
            }
            NEW_CHAPTER => {
                self.clear();
                self.worker.new_chapter();
                edit(|v| v.status = tr("Chapter memory cleared", "Память главы очищена").into());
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
                    SetForegroundWindow(self.win.picker);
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
                if !valid_size(area) {
                    self.stop(tr(
                        "Select at least 64 × 40 and up to 9 million pixels",
                        "Выберите от 64 × 40 до 9 млн пикселей",
                    ));
                    return;
                }
                self.picking = None;
                unsafe {
                    ReleaseCapture();
                    let d = self.win.desktop;
                    SetWindowPos(
                        self.win.picker,
                        HWND_TOPMOST,
                        d.right(),
                        d.bottom(),
                        1,
                        1,
                        SWP_NOACTIVATE,
                    );
                    let center = POINT {
                        x: area.x + area.w / 2,
                        y: area.y + area.h / 2,
                    };
                    let owner = GetAncestor(WindowFromPoint(center), GA_ROOT);
                    if owner.is_null()
                        || owner == self.win.main
                        || owner == self.win.picker
                        || owner == self.win.overlay
                        || owner == GetDesktopWindow()
                        || owner == GetShellWindow()
                    {
                        self.stop(tr(
                            "Select an area inside the reader",
                            "Выберите область внутри окна читалки",
                        ));
                        return;
                    }
                    let read = Reading {
                        area,
                        owner,
                        change: Change::default(),
                        submitted: None,
                        clear: None,
                    };
                    if !covers_area(area, owner, self.win.overlay) {
                        self.stop(tr(
                            "Keep the selection inside a single window",
                            "Выделите страницу внутри одного окна",
                        ));
                        return;
                    }
                    SetForegroundWindow(owner);
                    ShowWindow(self.win.picker, SW_HIDE);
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
                    v.status.clear();
                    match hotkey::Registration::bind(self.win.main, v.settings.shortcut, None) {
                        Ok(binding) => v.binding = Some(binding),
                        Err(message) => v.status = message.into(),
                    }
                    match hotkey::Registration::chapter(self.win.main, v.settings.chapter_key, None)
                    {
                        Ok(binding) => v.chapter_binding = Some(binding),
                        Err(_) => {
                            v.status = tr(
                                "New chapter shortcut unavailable",
                                "Клавиша новой главы занята",
                            )
                            .into()
                        }
                    }
                });
                self.win.refresh();
                if let Some(read) = &mut self.reading
                    && (unsafe { GetForegroundWindow() } != read.owner
                        || view(|v| v.settings.manual || v.binding.is_none()))
                {
                    read.clear = Some(Instant::now() + Duration::from_secs(3));
                    edit(|v| {
                        v.note = if v.binding.is_none() {
                            tr(
                                "Shortcut busy. Change it in RustTranslate",
                                "Клавиша занята. Смените её в RustTranslate",
                            )
                            .into()
                        } else if v.settings.manual {
                            format!(
                                "{}   {}",
                                tr("Translate in the reader", "Перевести в читалке"),
                                v.settings.shortcut.name()
                            )
                        } else {
                            tr(
                                "Click your reader to begin",
                                "Щёлкните в окне читалки для начала",
                            )
                            .into()
                        };
                    });
                    unsafe {
                        ShowWindow(self.win.overlay, SW_SHOWNOACTIVATE);
                    }
                    repaint(self.win.overlay);
                }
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
        self.poll_download();
        if self.update.poll() {
            self.win.refresh()
        }
        if let Some(had_focus) = self.picking {
            if unsafe { GetForegroundWindow() } == self.win.picker {
                self.picking = Some(true);
            } else if had_focus || unsafe { IsIconic(self.win.picker) } != 0 {
                self.stop(tr("Selection cancelled", "Выбор отменён"))
            }
            return;
        }
        if unsafe { IsIconic(self.win.main) } == 0 {
            self.win.hover()
        }
        if self
            .reading
            .as_ref()
            .is_some_and(|r| unsafe { IsWindow(r.owner) == 0 })
        {
            self.stop(tr(
                "Reader closed. Select a new area",
                "Читалка закрыта. Выберите область заново",
            ));
            return;
        }
        if self.reading.is_some() && self.worker.stopped() {
            self.stop(tr(
                "Reading failed. Restart RustTranslate",
                "Сбой чтения. Перезапустите RustTranslate",
            ));
            return;
        }
        let overlay = self.win.overlay;
        let detected = view(|v| v.detected);
        match self.advance(
            |read| read.visible(overlay),
            draw::thumbnail,
            draw::snapshot,
        ) {
            Some(Display::Idle) => {}
            Some(Display::Hide) => unsafe {
                ShowWindow(overlay, SW_HIDE);
            },
            Some(Display::Show) => unsafe {
                ShowWindow(overlay, SW_SHOWNOACTIVATE);
                repaint(overlay);
            },
            Some(Display::Repaint) => repaint(overlay),
            None => self.stop(tr(
                "Unable to capture this area",
                "Не удалось прочитать область экрана",
            )),
        }
        if detected != view(|v| v.detected) {
            self.win.refresh();
        }
    }

    fn advance(
        &mut self,
        visible: impl Fn(&Reading) -> bool,
        thumbnail: impl FnOnce(Area) -> Option<Vec<u8>>,
        snapshot: impl FnOnce(Area, bool) -> Option<Snapshot>,
    ) -> Option<Display> {
        let Some(read) = &mut self.reading else {
            return Some(Display::Idle);
        };
        let manual = view(|v| v.settings.manual);
        if manual && read.submitted.is_none() && read.change.requested.is_none() {
            if read.clear.is_some_and(|time| Instant::now() >= time) {
                read.clear = None;
                edit(|v| v.note.clear());
                return Some(Display::Hide);
            }
            return Some(Display::Idle);
        }
        if view(|v| v.paused) || !visible(read) {
            if manual
                || (read.submitted.is_some()
                    && !read.owner.is_null()
                    && unsafe { GetForegroundWindow() == read.owner && IsIconic(read.owner) == 0 })
            {
                if read
                    .change
                    .requested
                    .is_some_and(|start| start.elapsed() >= Duration::from_secs(2))
                {
                    read.change.requested = None;
                    read.change.pending = None;
                    edit(|v| {
                        v.status = tr(
                            "Uncover the reader and try again",
                            "Откройте читалку и повторите",
                        )
                        .into()
                    });
                }
                return Some(if std::mem::replace(&mut read.change.hidden, true) {
                    Display::Idle
                } else {
                    Display::Hide
                });
            }
            if read.change.last.is_empty() && read.clear.is_none_or(|t| Instant::now() <= t) {
                return Some(Display::Idle);
            }
            self.reset_page(Change::default());
            return Some(Display::Hide);
        }
        if !manual && read.change.sample(thumbnail(read.area)?) {
            let change = std::mem::take(&mut read.change);
            self.reset_page(change);
            return Some(Display::Hide);
        }
        if !manual && read.change.stable < 2 {
            return Some(Display::Idle);
        }

        if read.change.retry_at.is_some_and(|t| Instant::now() >= t) {
            read.change.retry_at = None;
            read.change.retried = true;
            read.change.force = true;
            let change = std::mem::take(&mut read.change);
            self.reset_page(change);
            return Some(Display::Hide);
        }

        // Freeze the batch before verification. Later arrivals need their own check.
        let events: Vec<_> = self
            .worker
            .events
            .try_iter()
            .filter_map(|(id, event)| (id == self.epoch).then_some(event))
            .collect();
        let submitting = read.submitted.is_none();
        let returning = read.change.hidden;
        if submitting
            || (!manual
                && (returning || !events.is_empty() || read.change.stable.is_multiple_of(4)))
        {
            let mut current = if let Some(pending) = read.change.pending.take() {
                pending
            } else {
                snapshot(read.area, submitting)?
            };
            if !visible(read)
                || read.submitted.as_mut().is_some_and(|stamp| {
                    !view(|v| {
                        let ink = v
                            .captions
                            .iter()
                            .map(|c| c.ink)
                            .chain(events.iter().filter_map(|e| match e {
                                Progress::Caption(c) => Some(c.ink),
                                _ => None,
                            }));
                        stamp.matches(&current.stamp, ink)
                    })
                })
            {
                if manual {
                    read.change.hidden = true;
                    return Some(Display::Hide);
                }
                self.reset_page(Change::default());
                return Some(Display::Hide);
            }
            if submitting {
                let job = Job {
                    provider: view(|v| v.settings.provider),
                    id: self.epoch,
                    frame: current.frame.take()?,
                    lang: view(|v| LANGS[v.settings.source]),
                    target: view(|v| v.settings.target),
                };
                let canvas = (view(|v| v.settings.mode) != Mode::Overlay)
                    .then(|| art::Canvas::new(&job.frame));
                if read.change.force {
                    self.worker.reread(self.epoch);
                }
                if let Err(job) = self.worker.enqueue(job) {
                    if manual {
                        current.frame = Some(job.frame);
                        read.change.pending = Some(current);
                    }
                    return Some(Display::Idle);
                }
                read.change.requested = None;
                read.change.hidden = false;
                read.clear = None;
                read.change.force = false;
                read.submitted = Some(current.stamp);
                edit(|v| {
                    v.canvas = canvas;
                    v.detected = None;
                    v.note = if v.settings.provider == Provider::Qwen && self.worker.starting_gpu()
                    {
                        tr("Loading Qwen3…", "Загружаю Qwen3…")
                    } else {
                        tr(
                            "Reading text…    Ctrl + Alt + Z to pause",
                            "Распознаю текст…    Ctrl + Alt + Z для паузы",
                        )
                    }
                    .into()
                });
                return Some(Display::Show);
            }
        }

        let mut display = Display::Idle;
        for event in events {
            edit(|v| match event {
                Progress::Source(lang) => v.detected = Some(lang),
                Progress::Caption(c) => {
                    v.captions.push(c);
                    v.note.clear()
                }
                Progress::Done(res) => {
                    let retry = !manual
                        && v.captions.is_empty()
                        && !read.change.retried
                        && (res.is_ok()
                            || (v.settings.provider != Provider::MyMemory
                                && v.settings.source != 4));
                    if retry {
                        read.change.retry_at = Some(Instant::now() + Duration::from_millis(550));
                        v.note =
                            tr("Checking the page again…", "Проверяю страницу ещё раз…").into();
                        return;
                    }
                    v.note = match res {
                        Err(e) => e.to_string(),
                        Ok(_) if v.captions.is_empty() => format!(
                            "{}   {}",
                            tr(
                                "No text. Zoom in and retry",
                                "Нет текста. Увеличьте и повторите"
                            ),
                            v.settings.shortcut.name()
                        ),
                        _ => String::new(),
                    };
                    if !v.note.is_empty() {
                        read.clear = Some(Instant::now() + Duration::from_secs(4));
                    }
                }
            });
            display = Display::Repaint;
        }
        if read.clear.is_some_and(|t| Instant::now() > t) {
            read.clear = None;
            edit(|v| v.note.clear());
            display = Display::Repaint;
        }
        read.change.hidden = false;
        Some(if returning { Display::Show } else { display })
    }
    fn poll_download(&mut self) {
        use std::sync::mpsc::TryRecvError;
        let Some(rx) = &self.download else { return };
        let mut changed = false;
        loop {
            match rx.try_recv() {
                Ok(Some(n)) => {
                    edit(|v| v.downloading = Some(n));
                    changed = true;
                }
                Err(TryRecvError::Empty) => break,
                result => {
                    self.download = None;
                    edit(|v| {
                        v.downloading = None;
                        v.status = if result.is_ok() {
                            tr("Language pack ready", "Языковой пакет готов")
                        } else {
                            tr(
                                "Download failed. Check the connection and retry",
                                "Ошибка загрузки. Проверьте сеть и повторите",
                            )
                        }
                        .into()
                    });
                    changed = true;
                    break;
                }
            }
        }
        if changed {
            self.win.refresh()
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
            SetTimer(main, 1, 100, None);
            ShowWindow(main, SW_SHOW);
            SetFocus(GetDlgItem(main, SELECT as _));
            if !cfg!(debug_assertions) {
                self.update.start(false)
            }
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                if view(|v| v.recording) {
                    match msg.message {
                        DEACTIVATE => {
                            self.cancel_recording();
                            continue;
                        }
                        WM_HOTKEY => {
                            self.set_shortcut(hotkey::Shortcut::new(
                                (msg.lParam as u32) & 0xffff,
                                (msg.lParam as u32 >> 16) as u16,
                            ));
                            continue;
                        }
                        WM_KEYDOWN | WM_SYSKEYDOWN => {
                            let key = msg.wParam as u16;
                            if msg.lParam & (1 << 30) != 0
                                || matches!(
                                    key,
                                    VK_SHIFT | VK_CONTROL | VK_MENU | VK_LWIN | VK_RWIN
                                )
                            {
                                continue;
                            }
                            if key == VK_ESCAPE {
                                self.cancel_recording();
                            } else {
                                self.set_shortcut(hotkey::Shortcut::new(
                                    hotkey::Shortcut::current_modifiers(),
                                    key,
                                ));
                            }
                            continue;
                        }
                        WM_LBUTTONDOWN | WM_RBUTTONDOWN
                            if !matches!(GetDlgCtrlID(msg.hwnd) as usize, REBIND | CHAPTER_KEY) =>
                        {
                            self.cancel_recording()
                        }
                        _ => {}
                    }
                }
                match msg.message {
                    WM_TIMER if msg.hwnd == main => self.tick(),
                    WM_HOTKEY if matches!(msg.wParam, hotkey::SLOT_A | hotkey::SLOT_B) => {
                        if view(|v| v.binding.as_ref().is_some_and(|b| b.accepts(msg.wParam)))
                            && self.reading.as_ref().is_some_and(|r| {
                                GetForegroundWindow() == r.owner || GetForegroundWindow() == main
                            })
                        {
                            self.action(REREAD);
                        }
                    }
                    WM_HOTKEY if matches!(msg.wParam, hotkey::CHAPTER_A | hotkey::CHAPTER_B) => {
                        if view(|v| {
                            v.chapter_binding
                                .as_ref()
                                .is_some_and(|b| b.accepts(msg.wParam))
                        }) && self.reading.as_ref().is_some_and(|r| {
                            GetForegroundWindow() == r.owner || GetForegroundWindow() == main
                        }) {
                            self.action(NEW_CHAPTER);
                        }
                    }
                    WM_HOTKEY if msg.wParam == hotkey::NEXT_PART => {
                        if self
                            .reading
                            .as_ref()
                            .is_some_and(|read| read.visible(self.win.overlay))
                            && !view(|v| v.paused)
                        {
                            view(|v| {
                                if let Some(c) = &v.canvas
                                    && c.parts.get() > 1
                                {
                                    c.next_part();
                                }
                            });
                            repaint(self.win.overlay);
                        }
                    }
                    ACTION | WM_HOTKEY => self.action(msg.wParam),
                    WM_KEYDOWN if msg.wParam == VK_ESCAPE as usize => {
                        if view(|v| v.preferences && v.typography) {
                            self.action(APPEARANCE)
                        } else if view(|v| v.preferences) {
                            self.action(SETTINGS)
                        } else {
                            self.stop(tr("Translation stopped", "Перевод остановлен"))
                        }
                    }
                    WM_KEYDOWN if msg.wParam == VK_RETURN as usize && self.picking.is_none() => {
                        let id = GetDlgCtrlID(GetFocus());
                        self.action(if id > 0 { id as usize } else { SELECT })
                    }
                    WM_DISPLAYCHANGE => self.stop(tr(
                        "Display changed. Select the area again",
                        "Изменились параметры экрана. Выберите область заново",
                    )),
                    WM_LBUTTONDOWN | WM_LBUTTONUP | WM_MOUSEMOVE | WM_RBUTTONDOWN
                        if self.picking.is_some() && msg.hwnd == self.win.picker =>
                    {
                        self.mouse(&msg)
                    }
                    _ => {
                        if self.picking.is_none() && IsDialogMessageW(main, &msg) != 0 {
                            continue;
                        }
                        TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }
            }
            self.clear();
            edit(|v| {
                v.binding = None;
                v.chapter_binding = None;
            });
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
            picking: None,
            download: None,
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
