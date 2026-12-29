use super::*;
use crate::{scan::Style, translate::Caption};
use std::sync::mpsc;

struct Reader {
    app: App,
    jobs: mpsc::Receiver<Option<Job>>,
    replies: mpsc::Sender<(u64, Progress)>,
}

impl Reader {
    fn new() -> Self {
        let (submit, jobs) = mpsc::sync_channel(1);
        let (replies, events) = mpsc::channel();
        let area = Area {
            x: -350,
            y: 30,
            w: 350,
            h: 120,
        };
        let app = App {
            win: Windows {
                main: null_mut(),
                picker: null_mut(),
                overlay: null_mut(),
                desktop: area,
            },
            worker: Worker::from_channels(submit, events),
            epoch: 0,
            reading: Some(Reading {
                area,
                owner: null_mut(),
                change: Change::default(),
                submitted: None,
                clear: None,
            }),
            picking: None,
            download: None,
            update: update::Updater::default(),
        };
        Self { app, jobs, replies }
    }

    fn tick(&mut self, pixel: [u8; 4]) -> Display {
        self.app
            .advance(
                |_| true,
                |_| Some(Frame::from_pixels(192, 120, &pixel.repeat(192 * 120), false).gray),
                |area, for_ocr| {
                    assert_eq!(area.x, -350);
                    Some(Snapshot::from_pixels(
                        350,
                        120,
                        &pixel.repeat(350 * 120),
                        for_ocr,
                    ))
                },
            )
            .unwrap()
    }

    fn settle(&mut self, pixel: [u8; 4]) -> u64 {
        assert_eq!(self.tick(pixel), Display::Hide);
        assert_eq!(self.tick(pixel), Display::Idle);
        assert!(self.jobs.try_recv().is_err());
        assert_eq!(self.tick(pixel), Display::Show);
        let job = self.jobs.try_recv().unwrap().unwrap();
        assert_eq!(job.frame.bgr[0], pixel[..3]);
        job.id
    }

    fn no_capture(&mut self, visible: bool) -> Display {
        self.app
            .advance(
                |_| visible,
                |_| panic!("unexpected thumbnail"),
                |_, _| panic!("unexpected capture"),
            )
            .unwrap()
    }

    fn caption(&self, id: u64, text: &str) {
        let rect = Area {
            x: 30,
            y: 20,
            w: 150,
            h: 70,
        };
        let cap = Caption {
            ink: rect,
            rect,
            text: text.into(),
            dark: false,
            style: Style::Bubble,
        };
        self.replies.send((id, Progress::Caption(cap))).unwrap();
    }
}

const WHITE: [u8; 4] = [255; 4];
const BLACK: [u8; 4] = [0; 4];

#[test]
fn auto_reads_a_small_new_line_outside_existing_dialogue() {
    let mut r = Reader::new();
    let area = &mut r.app.reading.as_mut().unwrap().area;
    (area.w, area.h) = (768, 640);
    let mut pixels = WHITE.repeat(768 * 640);
    for row in pixels.chunks_exact_mut(768 * 4).skip(92).take(40) {
        row[80 * 4..160 * 4].fill(0);
    }
    let tick = |r: &mut Reader, data: &[u8]| {
        r.app
            .advance(
                |_| true,
                |_| {
                    let thumb: Vec<_> = data
                        .chunks_exact(768 * 4)
                        .step_by(4)
                        .flat_map(|row| row.chunks_exact(4).step_by(4).flatten().copied())
                        .collect();
                    Some(Frame::from_pixels(192, 160, &thumb, false).gray)
                },
                |_, ocr| Some(Snapshot::from_pixels(768, 640, data, ocr)),
            )
            .unwrap()
    };
    for _ in 0..3 {
        tick(&mut r, &pixels);
    }
    let first = r.jobs.try_recv().unwrap().unwrap().id;
    r.caption(first, "Первая");
    assert_eq!(tick(&mut r, &pixels), Display::Repaint);

    for value in 0..8 {
        pixels[0] = value;
        pixels[16 * 4] = value;
        assert_eq!(tick(&mut r, &pixels), Display::Idle);
    }
    pixels[0] = 255;
    pixels[16 * 4] = 255;
    assert!(r.jobs.try_recv().is_err());

    // A 48 x 32 "HI" below the previous line.
    for y in 0..32 {
        for x in 0..48 {
            if x < 5
                || (17..22).contains(&x)
                || (x < 22 && (13..18).contains(&y))
                || (35..40).contains(&x)
                || (x >= 27 && !(5..27).contains(&y))
            {
                let offset = ((96 + y) * 768 + 96 + x) * 4;
                pixels[offset..offset + 4].copy_from_slice(&WHITE);
            }
        }
    }
    for _ in 0..12 {
        tick(&mut r, &pixels);
    }
    let next = r
        .jobs
        .try_recv()
        .expect("new text should trigger OCR")
        .unwrap();
    assert!(next.id > first);
    let bubble = &next.frame.bubbles()[0];
    assert_eq!((bubble.ink.w, bubble.ink.h), (48, 32));
    let engine = Engine::new(Language::English).unwrap();
    assert_eq!(
        engine
            .recognize(&next.frame.crop(bubble))
            .unwrap()
            .as_deref(),
        Some("HI")
    );
    r.caption(first, "Запоздалая");
    r.caption(next.id, "Привет");
    tick(&mut r, &pixels);
    assert!(view(
        |v| v.captions.len() == 1 && v.captions[0].text == "Привет"
    ));
}

#[test]
fn shortcut_reads_once_and_keeps_results_through_popups_and_page_changes() {
    let mut r = Reader::new();
    edit(|v| v.settings.manual = true);
    for _ in 0..10 {
        assert_eq!(r.no_capture(true), Display::Idle);
    }
    r.app.request_reread();
    assert_eq!(r.tick(WHITE), Display::Show);
    let id = r.jobs.try_recv().unwrap().unwrap().id;
    assert_eq!(r.no_capture(false), Display::Hide);
    r.caption(id, "Первая");
    assert_eq!(r.no_capture(false), Display::Idle);
    assert_eq!(r.no_capture(true), Display::Show);
    for _ in 0..12 {
        assert_eq!(r.no_capture(true), Display::Idle);
    }
    assert_eq!(r.tick(BLACK), Display::Idle);
    assert_eq!(view(|v| v.captions[0].text.clone()), "Первая");
    r.app.toggle_pause();
    assert_eq!(r.no_capture(true), Display::Idle);
    r.app.toggle_pause();
    assert_eq!(r.no_capture(true), Display::Show);
    assert!(r.jobs.try_recv().is_err());
    r.app.request_reread();
    r.caption(id, "Старый ответ");
    assert_eq!(r.tick(BLACK), Display::Show);
    let new = r.jobs.try_recv().unwrap().unwrap();
    assert!(new.id > id && new.frame.gray[0] == 0);
    r.caption(new.id, "Вторая");
    assert_eq!(r.no_capture(true), Display::Repaint);
    assert!(view(
        |v| v.captions.len() == 1 && v.captions[0].text == "Вторая"
    ));
}

#[test]
fn manual_retry_after_failure_needs_a_key_even_after_pause() {
    let mut r = Reader::new();
    edit(|v| v.settings.manual = true);
    r.app.request_reread();
    assert_eq!(r.tick(WHITE), Display::Show);
    let first = r.jobs.try_recv().unwrap().unwrap().id;
    r.replies
        .send((first, Progress::Done(Err(anyhow::anyhow!("failed")))))
        .unwrap();
    assert_eq!(r.no_capture(true), Display::Repaint);
    r.app.toggle_pause();
    assert_eq!(r.no_capture(true), Display::Idle);
    r.app.toggle_pause();
    assert_eq!(r.no_capture(true), Display::Show);
    assert!(r.jobs.try_recv().is_err());
    r.app.request_reread();
    assert_eq!(r.tick(BLACK), Display::Show);
    let retry = r.jobs.try_recv().unwrap().unwrap();
    assert!(retry.id > first && retry.frame.gray[0] == 0);
    r.caption(retry.id, "Готово");
    assert_eq!(r.no_capture(true), Display::Repaint);
    assert!(view(|v| v.note.is_empty() && v.captions[0].text == "Готово"));
}

#[test]
fn busy_worker_preserves_the_requested_snapshot_and_empty_result_waits_for_a_key() {
    let mut r = Reader::new();
    edit(|v| v.settings.manual = true);
    r.app.worker.prepare(Provider::Opus);
    r.app.request_reread();
    assert_eq!(r.tick(WHITE), Display::Idle);
    assert!(r.jobs.try_recv().unwrap().is_none());
    assert_eq!(r.no_capture(true), Display::Show);
    let job = r.jobs.try_recv().unwrap().unwrap();
    assert_eq!(job.frame.gray[0], 255);
    r.replies.send((job.id, Progress::Done(Ok(())))).unwrap();
    assert_eq!(r.no_capture(true), Display::Repaint);
    assert!(r.app.reading.as_ref().unwrap().change.retry_at.is_none());
    assert!(r.jobs.try_recv().is_err());
}

#[test]
fn auto_rechecks_the_returning_page_before_showing_a_hidden_translation() {
    let mut r = Reader::new();
    let id = r.settle(WHITE);
    r.app.reading.as_mut().unwrap().change.hidden = true;
    r.caption(id, "Готово");
    assert_eq!(r.tick(WHITE), Display::Show);
    assert_eq!(view(|v| v.captions.len()), 1);
    r.app.reading.as_mut().unwrap().change.hidden = true;
    assert_eq!(r.tick(BLACK), Display::Hide);
    assert!(view(|v| v.captions.is_empty()));
}

#[test]
fn scroll_pause_and_focus_changes_drop_stale_captions_and_errors() {
    let mut r = Reader::new();
    let old = r.settle(WHITE);
    r.caption(old, "Первая");
    assert_eq!(r.tick(WHITE), Display::Repaint);
    assert_eq!(view(|v| v.captions.len()), 1);
    let next = r.settle(BLACK);
    assert!(next > old && view(|v| v.captions.is_empty()));
    r.caption(old, "Запоздалая");
    r.caption(next, "Вторая");
    r.replies
        .send((old, Progress::Done(Err(anyhow::anyhow!("old")))))
        .unwrap();
    assert_eq!(r.tick(BLACK), Display::Repaint);
    view(|v| {
        assert_eq!(v.captions.len(), 1);
        assert_eq!(v.captions[0].text, "Вторая");
        assert!(v.note.is_empty());
        let dc = unsafe { CreateCompatibleDC(null_mut()) };
        assert_eq!(draw::captions(dc, &v.captions, 350, 120), 1);
        unsafe {
            DeleteDC(dc);
        }
    });

    r.app.toggle_pause();
    assert!(view(|v| v.paused
        && v.captions.is_empty()
        && v.note.is_empty()));
    r.caption(next, "На паузе");
    assert_eq!(
        r.app.advance(|_| panic!(), |_| panic!(), |_, _| panic!()),
        Some(Display::Idle)
    );
    r.app.toggle_pause();
    let resumed = r.settle(BLACK);
    assert!(resumed > next);
    r.caption(resumed, "После паузы");
    assert_eq!(r.tick(BLACK), Display::Repaint);
    assert_eq!(view(|v| v.captions.len()), 1);
    assert_eq!(
        r.app.advance(|_| false, |_| panic!(), |_, _| panic!()),
        Some(Display::Hide)
    );
    assert!(view(|v| v.captions.is_empty() && v.note.is_empty()));
    r.caption(resumed, "Старое окно");
    let returned = r.settle(BLACK);
    assert!(returned > resumed);
    r.replies.send((returned, Progress::Done(Ok(())))).unwrap();
    assert_eq!(r.tick(BLACK), Display::Repaint);
    assert!(view(|v| v.captions.is_empty() && !v.note.is_empty()));
}

#[test]
fn identical_gray_thumbnails_do_not_authorize_an_old_reply() {
    let mut r = Reader::new();
    let blue = [255, 0, 0, 0];
    let red = [0, 0, 96, 0];
    let id = r.settle(blue);
    r.caption(id, "Старый кадр");
    assert_eq!(r.tick(red), Display::Hide);
    assert!(r.app.epoch > id && view(|v| v.captions.is_empty() && v.note.is_empty()));
    let id = r.settle(red);
    r.caption(id, "Здесь");
    assert_eq!(r.tick(red), Display::Repaint);
    assert_eq!(r.tick(blue), Display::Hide);
    assert!(view(|v| v.captions.is_empty()));
}

#[test]
fn focus_loss_during_capture_prevents_submission_or_display() {
    let mut r = Reader::new();
    for submitting in [true, false] {
        if submitting {
            assert_eq!(r.tick(WHITE), Display::Hide);
            assert_eq!(r.tick(WHITE), Display::Idle);
        } else {
            let id = r.settle(WHITE);
            r.caption(id, "Не показывать");
        }
        let visible = std::cell::Cell::new(true);
        let lost = r.app.advance(
            |_| visible.get(),
            |_| Some(vec![255; 192 * 120]),
            |_, for_ocr| {
                assert_eq!(for_ocr, submitting);
                visible.set(false);
                Some(Snapshot::from_pixels(
                    350,
                    120,
                    &WHITE.repeat(350 * 120),
                    for_ocr,
                ))
            },
        );
        assert_eq!(lost, Some(Display::Hide));
        assert!(view(|v| v.captions.is_empty()));
        assert!(r.jobs.try_recv().is_err());
    }
}

#[test]
fn error_note_expires_without_removing_translated_dialogue_or_resubmitting() {
    let mut r = Reader::new();
    let id = r.settle(WHITE);
    r.caption(id, "Переведено");
    r.replies
        .send((id, Progress::Done(Err(anyhow::anyhow!("offline")))))
        .unwrap();
    assert_eq!(r.tick(WHITE), Display::Repaint);
    assert!(view(|v| v.note == "offline" && v.captions.len() == 1));
    r.app.reading.as_mut().unwrap().clear = Some(Instant::now());
    assert_eq!(r.tick(WHITE), Display::Repaint);
    assert!(view(|v| v.note.is_empty() && v.captions.len() == 1));
    assert!(r.jobs.try_recv().is_err());
}

#[test]
fn manual_reread_survives_the_first_sample_and_a_busy_worker() {
    let mut r = Reader::new();
    let id = r.settle(WHITE);
    r.app.request_reread();
    r.app.worker.prepare(Provider::Opus);
    assert_eq!(r.tick(WHITE), Display::Hide);
    assert_eq!(r.tick(WHITE), Display::Idle);
    assert_eq!(r.tick(WHITE), Display::Idle);
    assert!(r.jobs.try_recv().unwrap().is_none());
    assert_eq!(r.tick(WHITE), Display::Show);
    let next = r.jobs.try_recv().unwrap().unwrap();
    assert!(next.id > id);
    assert_eq!(next.id, r.app.worker.retry_epoch());
    r.caption(next.id, "Готово");
    assert_eq!(r.tick(WHITE), Display::Repaint);
    assert_eq!(view(|v| v.captions.len()), 1);
}

#[test]
fn blank_page_is_retried_once_without_changing_pages() {
    let mut r = Reader::new();
    let id = r.settle(WHITE);
    r.replies.send((id, Progress::Done(Ok(())))).unwrap();
    assert_eq!(r.tick(WHITE), Display::Repaint);
    let read = r.app.reading.as_mut().unwrap();
    assert!(read.change.retry_at.is_some());
    read.change.retry_at = Some(Instant::now());
    assert_eq!(r.tick(WHITE), Display::Hide);
    assert_eq!(r.tick(WHITE), Display::Show);
    let next = r.jobs.try_recv().unwrap().unwrap();
    assert!(next.id > id);
    assert_eq!(next.id, r.app.worker.retry_epoch());
    r.replies.send((next.id, Progress::Done(Ok(())))).unwrap();
    assert_eq!(r.tick(WHITE), Display::Repaint);
    assert!(r.app.reading.as_ref().unwrap().change.retry_at.is_none());
    for _ in 0..12 {
        assert_eq!(r.tick(WHITE), Display::Idle);
    }
    assert!(r.jobs.try_recv().is_err());
}
