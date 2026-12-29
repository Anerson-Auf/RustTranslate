use crate::{
    ocr::{Engine, Language},
    regions::{Area, Bubble, Frame},
    scene::{self, Scene},
    translate::{Caption, Job},
};
use anyhow::{Result, ensure};
use std::{
    collections::VecDeque,
    hash::{DefaultHasher, Hash, Hasher},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    Bubble,
    Band(u32),
    Label,
    Title,
}

#[derive(Default)]
pub struct Scanner {
    engine: Option<Engine>,
    probe: Option<Engine>,
    crops: VecDeque<(u64, String)>,
    scene: Option<Scene>,
    recent: VecDeque<(u64, Language, Vec<Caption>)>,
}

fn identify(
    f: &Frame,
    bubbles: &[Bubble],
    detected: &[Area],
    bands: &[Area],
    probe: &mut Option<Engine>,
    active: &impl Fn() -> bool,
) -> Result<Language> {
    let tall = |a: &Area| a.h >= a.w * 2 && a.h >= 32;
    let columns = detected.iter().filter(|a| tall(a)).count();
    let vertical = bubbles.iter().filter(|b| tall(&b.ink)).count();
    if (columns > 0 && columns * 2 >= detected.len())
        || (vertical > 0 && vertical * 2 >= bubbles.len() && columns * 3 >= detected.len())
        || bands.len() >= 2
    {
        return Ok(Language::Vertical);
    }
    let mut candidates: Vec<_> = detected
        .iter()
        .copied()
        .filter(|a| a.w >= a.h && a.w >= 20 && a.h >= 8)
        .collect();
    candidates.sort_by_key(|a| std::cmp::Reverse(a.w.min(400) * a.h.min(60)));
    candidates.extend(bubbles.iter().map(|b| b.ink).filter(|a| a.w >= a.h));
    if candidates.is_empty() && f.w <= 600 && f.h <= 240 {
        candidates.push(Area {
            x: 0,
            y: 0,
            w: f.w as i32,
            h: f.h as i32,
        });
    }
    let mut votes = [0usize; 3];
    for ink in candidates.into_iter().take(3) {
        if !active() {
            return Ok(Language::Auto);
        }
        if probe.is_none() {
            *probe = Some(Engine::new(Language::Auto)?);
        }
        let sample = f.crop(&Bubble {
            ink,
            bounds: ink,
            dark: f.is_dark(ink),
        });
        if let Some(text) = probe.as_ref().unwrap().recognize(&sample)? {
            for c in text.chars() {
                if Language::Korean.accepts(c) {
                    votes[2] += 3
                } else if Language::Japanese.accepts(c) {
                    votes[1] += 2
                } else if Language::English.accepts(c) {
                    votes[0] += 1
                }
            }
            if votes.iter().copied().max().unwrap() >= 10 {
                break;
            }
        }
    }
    Ok(if votes[2] >= 6 && votes[2] >= votes[1].max(votes[0]) {
        Language::Korean
    } else if votes[1] >= 4 && votes[1] >= votes[0] {
        Language::Japanese
    } else if votes[0] >= 2 {
        Language::English
    } else if vertical > 0 || columns > 0 || !bands.is_empty() {
        Language::Vertical
    } else {
        Language::Auto
    })
}

fn recognize(
    engine: &Engine,
    frame: &Frame,
    b: &Bubble,
    crops: &mut VecDeque<(u64, String)>,
) -> Result<Option<String>> {
    let a = b.ink;
    let smooth = engine.lang == Language::Vertical && a.h >= 60 && a.w >= 22 && a.h > a.w;
    let crop = frame.scaled_crop(b, smooth);
    let mut hash = DefaultHasher::new();
    (engine.lang, crop.w, crop.h, &crop.gray).hash(&mut hash);
    let key = hash.finish();
    if let Some((_, text)) = crops.iter().find(|(k, _)| *k == key) {
        return Ok(Some(text.clone()));
    }
    let text = engine.recognize(&crop)?;
    if let Some(line) = &text {
        if crops.len() == 192 {
            crops.pop_front();
        }
        crops.push_back((key, line.clone()));
    }
    Ok(text)
}

fn valid(lang: Language, text: &str) -> bool {
    lang.valid_text(text, 3)
}

impl Scanner {
    pub fn prepare(&mut self) -> Result<()> {
        if self.scene.is_none() {
            self.scene = Some(Scene::new()?);
        }
        Ok(())
    }

    #[cfg(test)]
    pub fn scan(&mut self, job: &Job, active: impl Fn() -> bool) -> Result<Vec<Caption>> {
        self.scan_with(job, active, || {}, false)
            .map(|(_, lines)| lines)
    }

    pub fn scan_with(
        &mut self,
        job: &Job,
        active: impl Fn() -> bool,
        on_miss: impl FnOnce(),
        deep: bool,
    ) -> Result<(Language, Vec<Caption>)> {
        let f = &job.frame;
        ensure!(
            f.w != 0
                && f.h != 0
                && f.w.checked_mul(f.h) == Some(f.gray.len())
                && (f.bgr.is_empty() || f.bgr.len() == f.gray.len()),
            "Incomplete OCR frame"
        );
        let lang = job.lang;
        let mut hash = DefaultHasher::new();
        (lang, f.w, f.h, &f.gray, &f.bgr).hash(&mut hash);
        let key = hash.finish();
        if deep {
            self.recent.retain(|(k, ..)| *k != key);
            self.crops.clear();
            self.engine = None;
        }
        if let Some((_, source, cached)) = self.recent.iter().find(|(k, ..)| *k == key) {
            return Ok((*source, cached.clone()));
        }
        on_miss();
        let mut out = Vec::new();
        let auto = lang == Language::Auto;
        let bubbles = f.bubbles();
        let mut bands = if auto || lang.code() == "ja" {
            scene::bands(f)
        } else {
            Vec::new()
        };
        let lang = if auto
            && bubbles.iter().filter(|b| b.ink.h > 2 * b.ink.w).count() * 2 >= bubbles.len().max(1)
        {
            Language::Vertical
        } else {
            lang
        };
        let small = !deep
            && lang == Language::Vertical
            && bands.is_empty()
            && bubbles.len() >= 4
            && f.w.max(f.h) <= 1600
            && f.bgr
                .iter()
                .step_by(53)
                .filter(|[b, g, r]| b.abs_diff(*g).max(g.abs_diff(*r)) > 45)
                .take(300)
                .count()
                < 300;
        let mut early = vec![None; bubbles.len()];
        let scene = &mut self.scene;
        let mut detected = std::thread::scope(|scope| -> Result<Vec<Area>> {
            let detect = scope.spawn(|| -> Result<Vec<Area>> {
                use windows_sys::Win32::System::Threading::*;
                unsafe {
                    SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
                }
                if scene.is_none() {
                    *scene = Some(Scene::new()?);
                }
                let model = scene.as_mut().unwrap();
                let areas = model.detect(f, if small { 672. } else { 896. })?;
                if small && areas.is_empty() {
                    model.detect(f, 896.)
                } else {
                    Ok(areas)
                }
            });
            if lang != Language::Auto && self.engine.as_ref().map(|e| e.lang) != Some(lang) {
                self.engine = Some(Engine::new(lang)?);
            }
            for (i, b) in bubbles.iter().enumerate() {
                if detect.is_finished() || !active() {
                    break;
                }
                let a = b.ink;
                if !small || a.w > a.h * 2 || has_long_vowel(f, b) || a.w * a.h > 24000 {
                    continue;
                }
                early[i] = Some(recognize(
                    self.engine.as_ref().unwrap(),
                    f,
                    b,
                    &mut self.crops,
                )?);
            }
            detect
                .join()
                .map_err(|_| anyhow::anyhow!("Detection stopped"))?
        })?;
        if !active() {
            return Ok((lang, out));
        }
        let lang = if auto {
            identify(f, &bubbles, &detected, &bands, &mut self.probe, &active)?
        } else {
            lang
        };
        if !active() || lang == Language::Auto {
            return Ok((lang, out));
        }
        if lang != Language::Vertical {
            early.fill(None);
        }
        let japanese = lang.code() == "ja";
        if !japanese {
            bands.clear();
        }
        if self.engine.as_ref().map(|e| e.lang) != Some(lang) {
            self.engine = Some(Engine::new(lang)?);
        }
        let engine = self.engine.as_ref().unwrap();
        let model = self.scene.as_mut().unwrap();
        let mut used = Vec::new();
        let mut title = None;
        if japanese && !f.bgr.is_empty() {
            for &a in detected.iter().take(5) {
                if !active() {
                    return Ok((lang, out));
                }
                if let Some((ink, text)) = model.title(f, a)? {
                    title = Some(ink);
                    let rect = ink.centered(f, ink.w.clamp(130, 320), 68);
                    place(
                        &mut out,
                        &mut used,
                        Caption {
                            ink,
                            rect,
                            text,
                            dark: true,
                            style: Style::Title,
                        },
                    );
                    break;
                }
            }
        }
        for band in bands {
            if !active() {
                return Ok((lang, out));
            }
            if title.is_some_and(|a| a.contains_center(band)) {
                continue;
            }
            let clean = scene::isolate(f, band);
            let aligned = scene::horizontal(&clean);
            let (mut text, score) = model.read(&aligned, aligned.area(), false)?;
            if score < 0.7 || !valid(lang, &text) {
                let b = Bubble {
                    ink: clean.area(),
                    bounds: clean.area(),
                    dark: false,
                };
                if let Some(other) = engine.recognize(&clean.crop(&b))? {
                    text = other
                } else if score < 0.58 {
                    continue;
                }
            }
            if !valid(lang, &text) {
                continue;
            }
            text = text
                .replace("||", "—")
                .replace('|', "—")
                .replace("、,", "、");
            let rect = band.centered(
                f,
                if text.chars().count() > 7 { 108 } else { 88 },
                band.h.clamp(70, 148),
            );
            let color = f.band_color(band);
            place(
                &mut out,
                &mut used,
                Caption {
                    ink: Area {
                        x: band.x + 1,
                        w: band.w - 2,
                        ..band
                    },
                    rect,
                    text,
                    dark: true,
                    style: Style::Band(color),
                },
            );
        }
        let mut retries = if deep { 20 } else { 4 };
        let mut singles = 4;
        for (i, b) in bubbles.into_iter().enumerate() {
            if !active() {
                return Ok((lang, out));
            }
            let a = b.ink;
            if used.iter().any(|r| a.overlaps(*r)) || title.is_some_and(|r| a.overlaps(r)) {
                continue;
            }
            if lang == Language::Vertical && a.w > a.h * 2 {
                continue;
            }
            let interjection = if japanese && singles > 0 && has_long_vowel(f, &b) {
                singles -= 1;
                let top = Area {
                    x: a.x - 2,
                    y: a.y - 2,
                    w: a.w + 4,
                    h: a.h / 2 + 3,
                };
                let (s, confidence) = model.read(f, top, false)?;
                (confidence >= 0.85
                    && matches!(s.as_str(), "え" | "あ" | "お" | "エ" | "ア" | "オ"))
                .then(|| format!("{s}〜"))
            } else {
                None
            };
            let missed = interjection.is_none()
                && !detected.is_empty()
                && !detected
                    .iter()
                    .any(|d| a.contains_center(*d) || d.contains_center(a));
            if missed {
                if retries == 0 || (!deep && !compact_dialogue(&b)) {
                    continue;
                }
                retries -= 1;
            }
            let text = match interjection {
                Some(text) => Some(text),
                None => match early[i].take() {
                    Some(text) => text,
                    None => recognize(engine, f, &b, &mut self.crops)?,
                },
            };
            if let Some(text) = text {
                if missed && !valid(lang, &text) {
                    continue;
                }
                let mut rect = f.panel(&b);
                if used.iter().any(|r| rect.overlaps(*r)) {
                    rect = a
                }
                place(
                    &mut out,
                    &mut used,
                    Caption {
                        ink: a,
                        rect,
                        text,
                        dark: b.dark,
                        style: Style::Bubble,
                    },
                );
            }
        }
        detected.retain(|a| {
            a.w.max(a.h) >= 32
                && (a.w.max(a.h) * 2 >= a.w.min(a.h) * 3)
                && !title.is_some_and(|r| r.contains_center(*a))
        });
        detected.sort_by_key(|r| (r.y, -r.x));
        for a in detected {
            if !active() {
                return Ok((lang, out));
            }
            if used
                .iter()
                .any(|r| a.contains_center(*r) || r.contains_center(a))
            {
                continue;
            }
            let text = if lang == Language::Korean {
                let b = Bubble {
                    ink: a,
                    bounds: a,
                    dark: f.is_dark(a),
                };
                let Some(t) = engine.recognize(&f.crop(&b))? else {
                    continue;
                };
                t
            } else {
                let (t, score) = model.read(f, a, a.h > a.w)?;
                if score < 0.65
                    || !valid(lang, &t)
                    || (japanese && t.chars().count() <= 2 && a.w > 3 * a.h)
                {
                    continue;
                }
                t
            };
            let rect = a.centered(f, a.w.clamp(86, 420), a.h.clamp(56, 150));
            place(
                &mut out,
                &mut used,
                Caption {
                    ink: a,
                    rect,
                    text,
                    dark: true,
                    style: Style::Label,
                },
            );
        }
        if active() && !out.is_empty() {
            if self.recent.len() == 6 {
                self.recent.pop_front();
            }
            self.recent.push_back((key, lang, out.clone()));
        }
        Ok((lang, out))
    }
}
#[test]
fn punctuated_short_reply_can_reach_the_local_dictionary() {
    let lang = Language::Vertical;
    let target = crate::locale::Target::Russian;
    assert_eq!(
        crate::translate::short_reply(lang, target, "え！").as_deref(),
        Some("А!")
    );
    assert!(valid(lang, "え！"));
    assert!(Language::Japanese.valid_text("え?", 4));
    assert!(!valid(lang, "え"));
    assert!(!valid(lang, "えa"));
    assert!(!valid(Language::English, "A!"));
}

#[test]
fn elongated_replies_survive_both_ocr_filters() {
    for text in ["え〜？", "エ〜", "え～", "あ〜", "ア〜", "お〜", "オ〜"] {
        for lang in [Language::Japanese, Language::Vertical] {
            assert!(
                crate::translate::short_reply(lang, crate::locale::Target::Russian, text).is_some()
            );
            assert!(valid(lang, text), "scene OCR discarded {text}");
            assert!(lang.valid_text(text, 4), "Tesseract discarded {text}");
        }
    }
    for noise in ["〜", "あ", "えA〜", "か〜", "あ〜a"] {
        assert!(!valid(Language::Japanese, noise));
    }
    assert!(!valid(Language::English, "え〜"));
}

#[test]
fn remembers_six_complete_scans_by_frame_and_source() {
    let mut scanner = Scanner::default();
    let mut job = Job {
        provider: crate::locale::Provider::MyMemory,
        id: 1,
        frame: Frame {
            w: 350,
            h: 120,
            gray: include_bytes!("../tests/fixtures/en.gray").to_vec(),
            bgr: Vec::new(),
        },
        lang: Language::English,
        target: crate::locale::Target::Russian,
    };
    for pixel in 0..7 {
        job.frame.gray[0] = pixel;
        assert!(
            scanner
                .scan(&job, || true)
                .unwrap()
                .iter()
                .any(|c| c.text.contains("WAIT"))
        );
    }
    assert_eq!(scanner.recent.len(), 6);
    // On a miss, the cancellation guard stops recognition before it can populate the cache.
    job.frame.gray[0] = 0;
    assert!(scanner.scan(&job, || false).unwrap().is_empty());
    job.frame.gray[0] = 1;
    assert!(!scanner.scan(&job, || false).unwrap().is_empty());
    job.lang = Language::Japanese;
    assert!(scanner.scan(&job, || false).unwrap().is_empty());
    assert_eq!(scanner.recent.len(), 6);
}

fn has_long_vowel(f: &Frame, b: &Bubble) -> bool {
    let a = b.ink;
    let r = b.bounds;
    if b.dark
        || !(7..=32).contains(&a.w)
        || a.h < a.w * 2
        || a.h > a.w * 4
        || a.x < 2
        || a.y < 2
        || a.right() + 2 > f.w as i32
        || (a.x + a.right() - r.x - r.right()).abs() * 4 > r.w
        || (a.y + a.bottom() - r.y - r.bottom()).abs() * 4 > r.h
        || a.h * 5 < r.h
        || a.w * 10 < r.w
    {
        return false;
    }
    let mut occupied = 0;
    for y in a.y + a.h * 3 / 5..a.bottom() {
        let start = y as usize * f.w + a.x as usize;
        let n = f.gray[start..start + a.w as usize]
            .iter()
            .filter(|&&v| v < 155)
            .count() as i32;
        if n * 2 > a.w {
            return false;
        }
        occupied += i32::from(n > 0);
    }
    occupied * 3 >= a.h
}

fn compact_dialogue(b: &Bubble) -> bool {
    let a = b.ink;
    let outer = b.bounds;
    a.w.max(a.h) <= 144
        && outer.w.max(outer.h) <= 220
        && a.w * 4 <= outer.w * 3
        && a.h * 4 <= outer.h * 3
        && a.w * a.h * 16 >= outer.w * outer.h
        && (a.x + a.right() - outer.x - outer.right()).abs() * 3 <= outer.w
        && (a.y + a.bottom() - outer.y - outer.bottom()).abs() * 3 <= outer.h
}

#[test]
fn fallback_requires_a_compact_centered_region() {
    let mut b = Bubble {
        ink: Area {
            x: 17,
            y: 16,
            w: 36,
            h: 57,
        },
        bounds: Area {
            x: 0,
            y: 0,
            w: 69,
            h: 82,
        },
        dark: false,
    };
    assert!(compact_dialogue(&b));
    b.ink.x = 1;
    assert!(!compact_dialogue(&b));
    b.bounds.w = 360;
    assert!(!compact_dialogue(&b));
}

fn place(out: &mut Vec<Caption>, used: &mut Vec<Area>, c: Caption) {
    if out.len() >= 24
        || used.iter().any(|a| {
            a.overlaps(c.rect)
                || (c.style == Style::Bubble && a.overlaps(c.ink))
                || (matches!(c.style, Style::Band(_))
                    && a.overlaps(c.ink)
                    && a.right().min(c.ink.right()) - a.x.max(c.ink.x) > 3)
        })
    {
        return;
    }
    used.push(c.rect);
    if c.style != Style::Title {
        used.push(c.ink);
    }
    out.push(c);
}

impl Area {
    fn contains_center(self, b: Self) -> bool {
        let (x, y) = (b.x + b.w / 2, b.y + b.h / 2);
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
    fn centered(self, f: &Frame, w: i32, h: i32) -> Self {
        let w = w.min(f.w as i32);
        let h = h.min(f.h as i32);
        Self {
            x: (self.x + (self.w - w) / 2).clamp(0, f.w as i32 - w),
            y: (self.y + (self.h - h) / 2).clamp(0, f.h as i32 - h),
            w,
            h,
        }
    }
}
impl Frame {
    fn is_dark(&self, a: Area) -> bool {
        let mut dark = 0;
        for y in a.y..a.bottom() {
            let i = y as usize * self.w + a.x as usize;
            dark += self.gray[i..i + a.w as usize]
                .iter()
                .filter(|&&p| p < 128)
                .count();
        }
        dark * 2 > (a.w * a.h) as usize
    }
    fn band_color(&self, a: Area) -> u32 {
        let mut values = [0usize; 3];
        let mut count = 0;
        for y in a.y..a.bottom() {
            for x in a.x..a.right() {
                let p = self.bgr[y as usize * self.w + x as usize];
                if *p.iter().min().unwrap() < 70 {
                    for i in 0..3 {
                        values[i] += p[i] as usize
                    }
                    count += 1;
                }
            }
        }
        let [b, g, r] = values.map(|v| (v / count.max(1)) as u32);
        r | (g << 8) | (b << 16)
    }
}
