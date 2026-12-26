use super::*;
use crate::{
    ocr::{Engine, Language},
    regions::Frame,
};
use windows_sys::Win32::Graphics::Gdi::*;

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
fn horizontal_ocr() {
    for (lang, expected) in [
        (Language::English, "WAIT"),
        (Language::Japanese, "こん"),
        (Language::Korean, "안녕"),
    ] {
        let gray = std::fs::read(format!("tests/fixtures/{}.gray", lang.code())).unwrap();
        let frame = Frame {
            gray,
            w: 350,
            h: 120,
        };
        let engine = Engine::new(lang).unwrap();
        let lines = frame
            .bubbles()
            .iter()
            .filter_map(|b| engine.recognize(&frame.crop(b)))
            .collect::<Vec<_>>();
        assert!(lines.join("").contains(expected), "{lang:?} {lines:?}");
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
        picking: false,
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
        assert!(app.reading.as_ref().unwrap().visible());
        let dc = CreateCompatibleDC(null_mut());
        let old = SelectObject(dc, bitmap);
        view(|v| {
            println!("Status {} {}", v.status, v.note);
            for c in &v.captions {
                println!("{:?} {}", c.rect, c.text);
                assert!(draw::caption(dc, c));
            }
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
            w: 1200,
            h: 1698,
            gray,
        };
        let id = worker.cancel();
        assert!(worker.submit(Job {
            id,
            frame,
            lang: Language::Vertical,
        }));
        let mut panels = Vec::new();
        let mut count = 0;
        loop {
            let (page, event) = worker.events.recv_timeout(Duration::from_secs(22)).unwrap();
            assert_eq!(page, id);
            match event {
                Progress::Caption(c) => {
                    assert!(!panels.iter().any(|a: &Area| a.overlaps(c.rect)));
                    assert!(
                        c.rect.x >= 0
                            && c.rect.y >= 0
                            && c.rect.right() <= 1200
                            && c.rect.bottom() <= 1698
                    );
                    panels.push(c.rect);
                    if draw::caption(dc, &c) {
                        count += 1;
                    }
                }
                Progress::Done(res) => {
                    if let Err(e) = res {
                        println!("Page {n}: {e}");
                    }
                    break;
                }
            }
        }
        rendered += count;
        println!("Page {n}: {count}/{} fit", panels.len());
    }
    unsafe {
        DeleteDC(dc);
    }
    println!("{rendered} captions");
    assert!(rendered >= 30);
}
