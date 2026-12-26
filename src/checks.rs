use super::*;
use crate::{
    ocr::{Engine, Language},
    regions::Frame,
};
use windows_sys::Win32::Graphics::Gdi::*;

mod reading;

#[test]
#[ignore = "Requires wave, short, 1 and 2 BGRA captures"]
fn reading_speed() {
    let dir = std::path::PathBuf::from(std::env::var_os("MANGA_PAGES").unwrap());
    let mut scanner = scan::Scanner::default();
    for (name, w, h) in [
        ("wave", 1109, 799),
        ("short", 1166, 795),
        ("1", 1191, 802),
        ("2", 1289, 791),
    ] {
        let bytes = std::fs::read(dir.join(format!("{name}.bgra"))).unwrap();
        let job = Job {
            provider: Provider::Opus,
            id: 1,
            frame: Frame::from_pixels(w, h, &bytes, true),
            lang: Language::Vertical,
            target: Target::Russian,
        };
        let start = Instant::now();
        let labels = scanner.scan(&job, || true).unwrap();
        println!("{name} {:?} {} lines", start.elapsed(), labels.len());
        for c in &labels {
            println!("{:?} {} {}", c.style, c.ink.x, c.text);
        }
    }
}

#[test]
fn separates_dialogue_and_inverts_dark_bubbles() {
    let mut gray = vec![255; 220 * 100];
    for y in 0..100 {
        gray[y * 220 + 110..(y + 1) * 220].fill(0);
        if (35..55).contains(&y) {
            for x in [32, 43, 54, 65] {
                gray[y * 220 + x..y * 220 + x + 4].fill(0);
                gray[y * 220 + x + 110..y * 220 + x + 114].fill(255);
            }
        }
    }
    let frame = Frame {
        bgr: Vec::new(),
        w: 220,
        h: 100,
        gray,
    };
    let parts = frame.bubbles();
    assert_eq!(parts.len(), 2);
    assert_ne!(parts[0].dark, parts[1].dark);
    assert!(!frame.panel(&parts[0]).overlaps(frame.panel(&parts[1])));
    assert_eq!(frame.crop(&parts[0]).gray, frame.crop(&parts[1]).gray);
}

#[test]
fn reversed_drag_on_negative_monitor() {
    assert_eq!(
        selection(POINT { x: 70, y: 20 }, POINT { x: -150, y: 4 }),
        Area {
            x: -150,
            y: 4,
            w: 220,
            h: 16
        }
    );
}

#[test]
fn scene_detects_text_and_reuses_the_page_across_targets() {
    let gray = std::fs::read("tests/fixtures/en.gray").unwrap();
    let mut job = Job {
        provider: Provider::MyMemory,
        id: 1,
        frame: Frame {
            gray,
            bgr: Vec::new(),
            w: 350,
            h: 120,
        },
        lang: Language::English,
        target: Target::Russian,
    };
    let mut scanner = scan::Scanner::default();
    let first = scanner.scan(&job, || true).unwrap();
    assert!(first.iter().any(|c| c.text.contains("WAIT")));
    job.target = Target::English;
    let cached = scanner.scan(&job, || false).unwrap();
    assert_eq!(cached[0].text, first[0].text);
}

#[test]
fn finds_saturated_ribbon_without_a_speech_bubble() {
    let mut frame = Frame {
        w: 100,
        h: 128,
        gray: vec![180; 12800],
        bgr: vec![[140, 170, 180]; 12800],
    };
    for row in frame.bgr.chunks_exact_mut(100).skip(8).take(112) {
        row[40..60].fill([5, 5, 236]);
    }
    let bands = scene::bands(&frame);
    assert_eq!(
        bands,
        vec![Area {
            x: 40,
            y: 8,
            w: 20,
            h: 112
        }]
    );
}

#[test]
fn vertical_japanese_from_the_fixture_glyphs() {
    let row = include_bytes!("../tests/fixtures/ja.gray");
    let mut gray = vec![255; 80 * 190];
    for i in 0..5 {
        for y in 0..30 {
            let src = (46 + y) * 350 + 112 + i * 25;
            let dst = (20 + i * 30 + y) * 80 + 27;
            gray[dst..dst + 25].copy_from_slice(&row[src..src + 25]);
        }
    }
    let job = Job {
        provider: Provider::MyMemory,
        id: 1,
        frame: Frame {
            gray,
            bgr: Vec::new(),
            w: 80,
            h: 190,
        },
        lang: Language::Vertical,
        target: Target::Russian,
    };
    let lines = scan::Scanner::default().scan(&job, || true).unwrap();
    assert!(lines.iter().any(|c| c.text.contains("こん")), "{lines:?}");
    let auto = Job {
        lang: Language::Auto,
        ..job
    };
    let (lang, lines) = scan::Scanner::default()
        .scan_with(&auto, || true, || {}, false)
        .unwrap();
    assert_eq!(lang, Language::Vertical);
    assert!(lines.iter().any(|c| c.text.contains("こん")));
}

#[test]
fn automatic_source_and_manual_correction_use_independent_cache_entries() {
    let mut scanner = scan::Scanner::default();
    for (lang, expected) in [
        (Language::English, "WAIT"),
        (Language::Japanese, "こん"),
        (Language::Korean, "안녕"),
    ] {
        let mut job = Job {
            lang: Language::Auto,
            provider: Provider::MyMemory,
            id: 1,
            target: Target::Russian,
            frame: Frame {
                bgr: vec![],
                w: 350,
                h: 120,
                gray: std::fs::read(format!("tests/fixtures/{}.gray", lang.code())).unwrap(),
            },
        };
        let (source, lines) = scanner.scan_with(&job, || true, || {}, false).unwrap();
        assert_eq!(source, lang, "{lines:?}");
        assert!(
            lines.iter().any(|line| line.text.contains(expected)),
            "{lang:?} {lines:?}"
        );
        assert_eq!(
            scanner
                .scan_with(&job, || true, || panic!("cache miss"), false)
                .unwrap()
                .0,
            lang
        );
        job.lang = if lang == Language::English {
            Language::Japanese
        } else {
            Language::English
        };
        assert_eq!(
            scanner.scan_with(&job, || true, || {}, false).unwrap().0,
            job.lang
        );
    }
}

#[test]
#[ignore = "Requires four BGRA captures"]
fn auto_pages() {
    let dir = std::path::PathBuf::from(std::env::var_os("MANGA_PAGES").unwrap());
    let mut scanner = scan::Scanner::default();
    for (name, w, h, count) in [
        ("wave", 1109, 799, 13),
        ("short", 1166, 795, 6),
        ("1", 1191, 802, 6),
        ("2", 1289, 791, 8),
    ] {
        let data = std::fs::read(dir.join(format!("{name}.bgra"))).unwrap();
        let job = Job {
            lang: Language::Auto,
            provider: Provider::MyMemory,
            id: 1,
            target: Target::Russian,
            frame: Frame::from_pixels(w, h, &data, true),
        };
        let (lang, labels) = scanner.scan_with(&job, || true, || {}, false).unwrap();
        println!("{name} {lang:?} {} lines", labels.len());
        assert_eq!(lang, Language::Vertical);
        assert!(labels.len() >= count);
    }
}

#[test]
fn horizontal_ocr() {
    for (lang, expected) in [
        (Language::English, "WAIT"),
        (Language::Japanese, "こん"),
        (Language::Korean, "안녕"),
    ] {
        let gray = std::fs::read(format!("tests/fixtures/{}.gray", lang.code())).unwrap();
        let frame = Frame {
            bgr: Vec::new(),
            gray,
            w: 350,
            h: 120,
        };
        let engine = Engine::new(lang).unwrap();
        let lines = frame
            .bubbles()
            .iter()
            .filter_map(|b| engine.recognize(&frame.crop(b)).unwrap())
            .collect::<Vec<_>>();
        assert!(lines.join("").contains(expected), "{lang:?} {lines:?}");
    }
}

#[test]
#[ignore = "Registers a temporary shortcut on a hidden RustTranslate overlay"]
fn clean_paging_shortcut() {
    let win = Windows::create().unwrap();
    let ink = Area {
        x: 120,
        y: 88,
        w: 75,
        h: 48,
    };
    edit(|v| {
        v.settings.mode = Mode::Clean;
        v.canvas = Some(art::Canvas::new(&Frame::from_pixels(
            400,
            225,
            &vec![255; 400 * 225 * 4],
            true,
        )));
        v.captions.push(translate::Caption {
            ink,
            rect: ink,
            style: scan::Style::Label,
            dark: false,
            text: "Это проверка длинной реплики в маленьком прямоугольнике.".into(),
        });
    });
    unsafe {
        SetWindowPos(
            win.overlay,
            null_mut(),
            0,
            0,
            400,
            225,
            SWP_NOACTIVATE | SWP_NOZORDER,
        );
        let dc = GetDC(win.overlay);
        SendMessageW(win.overlay, WM_PRINTCLIENT, dc as usize, 0);
        ReleaseDC(win.overlay, dc);
        view(|v| {
            let c = v.canvas.as_ref().unwrap();
            assert!(c.parts.get() > 1 && c.turn.borrow().is_some());
            for part in 1..=c.parts.get() {
                c.next_part();
                assert_eq!(c.part.get(), part % c.parts.get());
            }
        });
        SendMessageW(win.overlay, WM_SHOWWINDOW, 0, 0);
        edit(|v| {
            assert!(v.canvas.as_ref().unwrap().turn.borrow().is_none());
            v.canvas = None;
            v.captions.clear();
        });
        DestroyWindow(win.main);
        DestroyWindow(win.overlay);
        DestroyWindow(win.picker);
    }
}

#[test]
#[ignore = "Registers temporary shortcuts on a hidden RustTranslate window"]
fn rebind_selected_area() {
    let app = App {
        win: Windows::create().unwrap(),
        worker: Worker::spawn(),
        epoch: 0,
        reading: None,
        picking: None,
        download: None,
        update: update::Updater::default(),
    };
    edit(|v| v.active = true);
    let chord = |key| hotkey::Shortcut::new(MOD_CONTROL | MOD_SHIFT | MOD_ALT, key).unwrap();
    app.set_shortcut(Some(chord(VK_F19)));
    assert!(view(|v| v
        .binding
        .as_ref()
        .unwrap()
        .accepts(hotkey::SLOT_A)));
    let busy = hotkey::Registration::bind(app.win.picker, chord(VK_F20), None).unwrap();
    app.set_shortcut(Some(chord(VK_F20)));
    assert!(view(|v| v
        .binding
        .as_ref()
        .unwrap()
        .accepts(hotkey::SLOT_A)
        && v.settings.shortcut == chord(VK_F19)));
    drop(busy);
    app.set_shortcut(Some(chord(VK_F20)));
    assert!(view(|v| v
        .binding
        .as_ref()
        .unwrap()
        .accepts(hotkey::SLOT_B)
        && v.settings.shortcut == chord(VK_F20)));
    let freed = hotkey::Registration::bind(app.win.picker, chord(VK_F19), None).unwrap();
    drop(freed);
    edit(|v| v.typography = true);
    app.set_shortcut(Some(chord(VK_F19)));
    assert!(view(|v| v
        .chapter_binding
        .as_ref()
        .unwrap()
        .accepts(hotkey::CHAPTER_A)));
    app.set_shortcut(Some(chord(VK_F20)));
    assert!(view(
        |v| v.settings.chapter_key == chord(VK_F19) && v.settings.shortcut == chord(VK_F20)
    ));
    app.set_shortcut(Some(chord(VK_F18)));
    assert!(view(|v| v
        .chapter_binding
        .as_ref()
        .unwrap()
        .accepts(hotkey::CHAPTER_B)));
    edit(|v| {
        v.active = false;
        v.typography = false;
        v.chapter_binding = None;
        v.binding = None;
    });
    unsafe {
        DestroyWindow(app.win.main);
        DestroyWindow(app.win.overlay);
        DestroyWindow(app.win.picker);
    }
}

#[test]
#[ignore = "Uses a temporary native reader window"]
fn reselect_after_minimize() {
    let mut app = App {
        win: Windows::create().unwrap(),
        worker: Worker::spawn(),
        epoch: 0,
        reading: None,
        picking: None,
        download: None,
        update: update::Updater::default(),
    };
    edit(|v| v.settings.provider = Provider::MyMemory);
    unsafe {
        let host = CreateWindowExW(
            WS_EX_TOPMOST,
            w!("STATIC"),
            w!("RustTranslate selection test"),
            WS_POPUP | WS_VISIBLE | 0x100,
            70,
            70,
            480,
            300,
            null_mut(),
            null_mut(),
            null_mut(),
            std::ptr::null(),
        );
        assert!(!host.is_null());
        ShowWindow(host, SW_SHOW);
        let settle = || {
            let mut msg = MSG::default();
            for _ in 0..5 {
                while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                    DispatchMessageW(&msg);
                }
                std::thread::sleep(Duration::from_millis(12));
            }
        };
        for i in 0..4 {
            SetWindowPos(host, HWND_TOPMOST, 70, 70, 480, 300, SWP_SHOWWINDOW);
            SetForegroundWindow(host);
            UpdateWindow(host);
            assert_eq!(
                GetAncestor(WindowFromPoint(POINT { x: 260, y: 210 }), GA_ROOT),
                host
            );
            ShowWindow(app.win.main, SW_RESTORE);
            SetForegroundWindow(app.win.main);
            if i == 2 {
                app.action(SELECT);
                ShowWindow(app.win.picker, SW_MINIMIZE);
            }
            app.action(SELECT);
            settle();
            assert_ne!(IsWindowVisible(app.win.picker), 0);
            assert_eq!(IsIconic(app.win.picker), 0);
            app.mouse(&MSG {
                hwnd: app.win.picker,
                message: WM_LBUTTONDOWN,
                pt: POINT { x: 90, y: 100 },
                ..Default::default()
            });
            app.mouse(&MSG {
                hwnd: app.win.picker,
                message: WM_LBUTTONUP,
                pt: POINT { x: 500, y: 350 },
                ..Default::default()
            });
            assert_eq!(
                app.reading.as_ref().map(|r| r.owner),
                Some(host),
                "{}",
                view(|v| v.status.clone())
            );
            assert!(view(|v| v.active));
            assert_eq!(IsWindowVisible(app.win.picker), 0);
            settle();
            println!(
                "Foreground {}, area {}",
                GetForegroundWindow() == host,
                covers_area(app.reading.as_ref().unwrap().area, host, app.win.overlay)
            );
            if GetForegroundWindow() != host {
                assert!(!view(|v| v.note.is_empty()));
                assert!(!app.reading.as_ref().unwrap().visible(app.win.overlay));
                assert_ne!(IsWindowVisible(app.win.overlay), 0);
                app.clear();
            } else {
                assert!(app.reading.as_ref().unwrap().visible(app.win.overlay));
            }
            ShowWindow(host, SW_MINIMIZE);
            assert!(!app.reading.as_ref().unwrap().visible(app.win.overlay));
            ShowWindow(host, SW_RESTORE);
            let focus_granted = SetForegroundWindow(host) != 0;
            settle();
            assert!(covers_area(
                app.reading.as_ref().unwrap().area,
                host,
                app.win.overlay
            ));
            assert_eq!(
                app.reading.as_ref().unwrap().visible(app.win.overlay),
                focus_granted
            );
            println!("Cycle {} OK", i + 1);
        }
        app.clear();
        DestroyWindow(host);
        DestroyWindow(app.win.main);
        DestroyWindow(app.win.overlay);
        DestroyWindow(app.win.picker);
    }
}

#[test]
#[ignore = "Uses MyMemory and a visible test window containing page 14"]
fn live_overlay() {
    let dir = std::path::PathBuf::from(std::env::var_os("MANGA_PAGES").unwrap());
    let gray = std::fs::read(dir.join("14.gray")).unwrap();
    let mut app = App {
        win: Windows::create().unwrap(),
        worker: Worker::spawn(),
        epoch: 0,
        reading: None,
        picking: None,
        download: None,
        update: update::Updater::default(),
    };
    unsafe {
        let (w, h) = (505, 600);
        let x = (GetSystemMetrics(SM_CXSCREEN) - w) / 2;
        let y = (GetSystemMetrics(SM_CYSCREEN) - h) / 2;
        let host = CreateWindowExW(
            0,
            w!("STATIC"),
            w!("RustTranslate test page"),
            WS_POPUP | 14 | 0x100,
            x,
            y,
            w,
            h,
            null_mut(),
            null_mut(),
            null_mut(),
            std::ptr::null(),
        );
        assert!(!host.is_null());
        let mut pixels = null_mut();
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: 40,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let bitmap = CreateDIBSection(
            null_mut(),
            &info,
            DIB_RGB_COLORS,
            &mut pixels,
            null_mut(),
            0,
        );
        assert!(!bitmap.is_null());
        let data = std::slice::from_raw_parts_mut(pixels.cast::<u32>(), (w * h) as usize);
        for (i, p) in data.iter_mut().enumerate() {
            *p = gray[i / w as usize * 1200 + i % w as usize + 120] as u32 * 0x010101;
        }
        SendMessageW(host, STM_SETIMAGE, 0, bitmap as _);
        ShowWindow(host, SW_SHOW);
        SetWindowPos(host, HWND_TOPMOST, x, y, w, h, SWP_SHOWWINDOW);
        SetForegroundWindow(host);
        UpdateWindow(host);

        ShowWindow(app.win.main, SW_SHOW);
        SetForegroundWindow(app.win.main);
        app.action(2);
        app.action(SELECT);
        app.mouse(&MSG {
            message: WM_LBUTTONDOWN,
            pt: POINT { x, y },
            ..Default::default()
        });
        app.mouse(&MSG {
            message: WM_LBUTTONUP,
            pt: POINT { x: x + w, y: y + h },
            ..Default::default()
        });
        println!("result {}", view(|v| v.status.clone()));
        assert_eq!(app.reading.as_ref().map(|r| r.owner), Some(host));
        let mut msg = MSG::default();
        for _ in 0..55 {
            while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                DispatchMessageW(&msg);
            }
            if GetForegroundWindow() != host {
                break;
            }
            app.tick();
            UpdateWindow(app.win.overlay);
            if view(|v| v.captions.len() >= 2) {
                break;
            }
            std::thread::sleep(Duration::from_millis(145));
        }
        assert!(app.reading.as_ref().unwrap().visible(app.win.overlay));
        let dc = CreateCompatibleDC(null_mut());
        let old = SelectObject(dc, bitmap);
        view(|v| {
            println!("Status {} {}", v.status, v.note);
            for c in &v.captions {
                println!("{:?} {}", c.rect, c.text);
            }
            assert_eq!(draw::captions(dc, &v.captions, w, h), v.captions.len());
            assert!(v.captions.len() >= 2);
        });
        GdiFlush();
        let mut bytes = Vec::new();
        bytes.extend(b"BM");
        bytes.extend((54 + w * h * 4).to_le_bytes());
        bytes.extend([0; 4]);
        bytes.extend(54u32.to_le_bytes());
        bytes.extend(std::slice::from_raw_parts(
            (&info.bmiHeader as *const BITMAPINFOHEADER).cast::<u8>(),
            40,
        ));
        bytes.extend(std::slice::from_raw_parts(
            pixels.cast::<u8>(),
            (w * h * 4) as usize,
        ));
        std::fs::write(dir.join("proof.bmp"), bytes).unwrap();
        SelectObject(dc, old);
        DeleteDC(dc);
        let id = app.epoch;
        app.action(PAUSE);
        assert!(id < app.epoch && IsWindowVisible(app.win.overlay) == 0);
        DestroyWindow(host);
        DeleteObject(bitmap);
    }
}

#[test]
#[ignore = "Uses MyMemory and ten local manga test pages"]
fn chapter() {
    let dir = std::path::PathBuf::from(std::env::var_os("MANGA_PAGES").unwrap());
    let worker = Worker::spawn();
    let dc = unsafe { CreateCompatibleDC(null_mut()) };
    let mut rendered = 0;
    for n in 12..=21 {
        let gray = std::fs::read(dir.join(format!("{n}.gray"))).unwrap();
        let frame = Frame {
            bgr: Vec::new(),
            w: 1200,
            h: 1698,
            gray,
        };
        let id = worker.cancel();
        assert!(worker.submit(Job {
            provider: Provider::MyMemory,
            id,
            frame,
            lang: Language::Vertical,
            target: Target::Russian,
        }));
        let mut panels = Vec::new();
        let mut labels = Vec::new();
        loop {
            let (page, event) = worker.events.recv_timeout(Duration::from_secs(22)).unwrap();
            assert_eq!(page, id);
            match event {
                Progress::Source(_) => unreachable!(),
                Progress::Caption(c) => {
                    assert!(!panels.iter().any(|a: &Area| a.overlaps(c.rect)));
                    assert!(
                        c.rect.x >= 0
                            && c.rect.y >= 0
                            && c.rect.right() <= 1200
                            && c.rect.bottom() <= 1698
                    );
                    panels.push(c.rect);
                    labels.push(c);
                }
                Progress::Done(res) => {
                    if let Err(e) = res {
                        println!("Page {n}: {e}");
                    }
                    break;
                }
            }
        }
        let count = draw::captions(dc, &labels, 1200, 1698);
        rendered += count;
        println!("Page {n}: {count}/{} fit", panels.len());
    }
    unsafe {
        DeleteDC(dc);
    }
    println!("{rendered} captions");
    assert!(rendered >= 30);
}

#[test]
#[ignore = "Requires local wave.bgra"]
fn wave_dialogue() {
    let dir = std::path::PathBuf::from(std::env::var_os("MANGA_PAGES").unwrap());
    let data = std::fs::read(dir.join("wave.bgra")).unwrap();
    let frame = Frame::from_pixels(1109, 799, &data, true);
    let job = Job {
        provider: Provider::MyMemory,
        id: 1,
        frame,
        lang: Language::Vertical,
        target: Target::Russian,
    };
    let labels = scan::Scanner::default().scan(&job, || true).unwrap();
    let ink = Area {
        x: 636,
        y: 409,
        w: 14,
        h: 28,
    };
    let short = labels.iter().find(|c| c.ink.overlaps(ink)).unwrap();
    assert_eq!(short.text, "え〜");
    assert_eq!(
        translate::short_reply(job.lang, job.target, &short.text).as_deref(),
        Some("Э-э?")
    );
}
#[test]
#[ignore = "Requires local wave.bgra and OPUS models"]
fn offline_page() {
    check_local_page(Provider::Opus);
}
#[test]
#[ignore = "Requires wave.bgra, Qwen3 and an NVIDIA GPU"]
fn direct_page() {
    check_local_page(Provider::Qwen);
}
fn check_local_page(provider: Provider) {
    let dir = std::path::PathBuf::from(std::env::var_os("MANGA_PAGES").unwrap());
    let data = std::fs::read(dir.join("wave.bgra")).unwrap();
    let worker = Worker::spawn();
    for pass in 1..=2 {
        let id = worker.cancel();
        let now = Instant::now();
        assert!(worker.submit(Job {
            provider,
            id,
            frame: Frame::from_pixels(1109, 799, &data, true),
            lang: Language::Vertical,
            target: Target::Russian
        }));
        let mut labels = Vec::new();
        loop {
            let (generation, event) = worker.events.recv_timeout(Duration::from_secs(95)).unwrap();
            assert_eq!(id, generation);
            match event {
                Progress::Source(_) => unreachable!(),
                Progress::Caption(c) => {
                    println!("{:?} {}", now.elapsed(), c.text);
                    labels.push(c)
                }
                Progress::Done(res) => {
                    res.unwrap();
                    break;
                }
            }
        }
        let shown = render(
            &dir.join(format!("offline{pass}.bmp")),
            &data,
            1109,
            799,
            &labels,
        );
        println!("Shown {shown}/{}", labels.len());
        assert!(labels.iter().any(|c| c.text == "Э-э?"));
        assert!(shown >= 10);
        if pass == 1 && provider == Provider::Qwen {
            for (face, mode) in [
                (Face::Segoe, Mode::Overlay),
                (Face::Georgia, Mode::Native),
                (Face::Comic, Mode::Clean),
            ] {
                let shown = render_style(
                    &dir.join(format!("{mode:?}.bmp")),
                    &data,
                    1109,
                    799,
                    &labels,
                    face,
                    mode,
                );
                println!("{mode:?} {shown}/{}", labels.len());
                assert_eq!(shown, labels.len());
            }
        }
    }
}

#[test]
#[ignore = "Requires the 1289 x 791 cover capture"]
fn artwork() {
    let dir = std::path::PathBuf::from(std::env::var_os("MANGA_PAGES").unwrap());
    let data = std::fs::read(dir.join("2.bgra")).unwrap();
    let job = Job {
        provider: Provider::Opus,
        id: 1,
        frame: Frame::from_pixels(1289, 791, &data, true),
        lang: Language::Vertical,
        target: Target::Russian,
    };
    let mut labels = scan::Scanner::default().scan(&job, || true).unwrap();
    for cap in &mut labels {
        cap.text = match cap.style {
            scan::Style::Title => "Свадьба светлячков",
            scan::Style::Band(_) => "Ради семьи",
            _ => "Глава 1",
        }
        .into();
    }
    let shown = render_style(
        &dir.join("colorClean.bmp"),
        &data,
        1289,
        791,
        &labels,
        Face::Segoe,
        Mode::Clean,
    );
    assert!(shown >= 6);
    assert_eq!(shown, labels.len());
}

#[test]
#[ignore = "Requires a local 1166 x 795 capture with a two-column interjection"]
fn short_dialogue() {
    let dir = std::path::PathBuf::from(std::env::var_os("MANGA_PAGES").unwrap());
    let data = std::fs::read(dir.join("short.bgra")).unwrap();
    let frame = Frame::from_pixels(1166, 795, &data, true);
    let job = Job {
        provider: Provider::MyMemory,
        id: 1,
        frame,
        lang: Language::Vertical,
        target: Target::Russian,
    };
    let mut labels = scan::Scanner::default().scan(&job, || true).unwrap();
    let original = Area {
        x: 95,
        y: 130,
        w: 42,
        h: 62,
    };
    for l in &labels {
        println!("out {:?} {}", l.ink, l.text);
    }
    let short = labels
        .iter_mut()
        .find(|c| c.ink.overlaps(original))
        .unwrap();
    assert_eq!(short.style, scan::Style::Bubble);
    short.text = translate::short_reply(job.lang, job.target, &short.text).unwrap();
    assert_eq!(short.text, "Д-да…!");
    let shown = render(
        &dir.join("short.bmp"),
        &data,
        1166,
        795,
        std::slice::from_ref(short),
    );
    assert_eq!(shown, 1);
}

#[test]
#[ignore = "Requires two local BGRA captures"]
fn captures() {
    let dir = std::path::PathBuf::from(std::env::var_os("MANGA_PAGES").unwrap());
    let mut scanner = scan::Scanner::default();
    for (n, w, h) in [(1, 1191, 802), (2, 1289, 791)] {
        let data = std::fs::read(dir.join(format!("{n}.bgra"))).unwrap();
        let job = Job {
            provider: Provider::MyMemory,
            id: n,
            frame: Frame::from_pixels(w, h, &data, true),
            lang: Language::Vertical,
            target: Target::Russian,
        };
        let now = Instant::now();
        let list = scanner.scan(&job, || true).unwrap();
        println!("Page {n}: {} regions {:?}", list.len(), now.elapsed());
        println!("Color strips: {:?}", scene::bands(&job.frame));
        if n == 1 {
            assert!(
                list.iter()
                    .filter(|c| c.style == scan::Style::Bubble)
                    .count()
                    >= 4
            );
        } else {
            assert!(list.iter().any(|c| c.style == scan::Style::Title));
            assert!(
                list.iter()
                    .filter(|c| matches!(c.style, scan::Style::Band(_)))
                    .count()
                    >= 5
            );
        }
        for c in list {
            println!("{:?} {:?} {}", c.style, c.ink, c.text)
        }
        let now = Instant::now();
        scanner.scan(&job, || true).unwrap();
        println!("Cached {:?}", now.elapsed());
    }
}

#[test]
#[ignore = "Uses MyMemory on two local BGRA captures"]
fn render_captures() {
    let dir = std::path::PathBuf::from(std::env::var_os("MANGA_PAGES").unwrap());
    let worker = Worker::spawn();
    for (n, w, h) in [(1, 1191, 802), (2, 1289, 791)] {
        let data = std::fs::read(dir.join(format!("{n}.bgra"))).unwrap();
        let id = worker.cancel();
        let start = Instant::now();
        assert!(worker.submit(Job {
            provider: Provider::MyMemory,
            id,
            frame: Frame::from_pixels(w, h, &data, true),
            lang: Language::Vertical,
            target: Target::Russian
        }));
        let mut labels = Vec::new();
        loop {
            let (generation, event) = worker.events.recv_timeout(Duration::from_secs(30)).unwrap();
            assert_eq!(id, generation);
            match event {
                Progress::Source(_) => unreachable!(),
                Progress::Caption(c) => {
                    println!("{:?} {:?} {}", start.elapsed(), c.style, c.text);
                    labels.push(c)
                }
                Progress::Done(res) => {
                    res.unwrap();
                    break;
                }
            }
        }
        let shown = render(&dir.join(format!("{n}.bmp")), &data, w, h, &labels);
        println!("{n}: {shown}/{} drawn", labels.len());
        assert!(shown >= if n == 1 { 4 } else { 6 });
        assert_eq!(shown, labels.len());
    }
}

fn render(
    path: &std::path::Path,
    data: &[u8],
    w: usize,
    h: usize,
    labels: &[translate::Caption],
) -> usize {
    render_style(path, data, w, h, labels, Face::Segoe, Mode::Overlay)
}
fn render_style(
    path: &std::path::Path,
    data: &[u8],
    w: usize,
    h: usize,
    labels: &[translate::Caption],
    face: Face,
    mode: Mode,
) -> usize {
    let canvas =
        (mode != Mode::Overlay).then(|| art::Canvas::new(&Frame::from_pixels(w, h, data, true)));
    unsafe {
        let dc = CreateCompatibleDC(null_mut());
        let mut pixels = null_mut();
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: 40,
                biWidth: w as _,
                biHeight: -(h as i32),
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut pixels, null_mut(), 0);
        assert!(!bitmap.is_null());
        let old = SelectObject(dc, bitmap);
        let image = std::slice::from_raw_parts_mut(pixels.cast::<u8>(), w * h * 4);
        image.copy_from_slice(data);
        let shown = draw::paint_dialogue(dc, labels, w as _, h as _, face, mode, canvas.as_ref());
        GdiFlush();
        let mut bytes = Vec::new();
        bytes.extend(b"BM");
        bytes.extend(((54 + w * h * 4) as u32).to_le_bytes());
        bytes.extend([0; 4]);
        bytes.extend(54u32.to_le_bytes());
        bytes.extend(std::slice::from_raw_parts(
            (&info.bmiHeader as *const BITMAPINFOHEADER).cast::<u8>(),
            40,
        ));
        bytes.extend_from_slice(image);
        std::fs::write(path, &bytes).unwrap();
        if mode == Mode::Clean
            && let Some(source) = &canvas
        {
            println!("Clean parts {}", source.parts.get());
            for page in 1..source.parts.get() {
                source.part.set(page);
                image.copy_from_slice(data);
                let count =
                    draw::paint_dialogue(dc, labels, w as _, h as _, face, mode, canvas.as_ref());
                GdiFlush();
                assert_eq!(count, shown);
                bytes[54..].copy_from_slice(image);
                std::fs::write(path.with_extension(format!("{}.bmp", page + 1)), &bytes).unwrap();
            }
        }
        SelectObject(dc, old);
        DeleteObject(bitmap);
        DeleteDC(dc);

        shown
    }
}
