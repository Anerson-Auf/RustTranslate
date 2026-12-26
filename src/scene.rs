use crate::regions::{Area, Frame};
use anyhow::{Result, ensure};
use ort::{session::Session, value::Tensor};
use std::path::PathBuf;

pub struct Scene {
    detector: Session,
    reader: Session,
    alphabet: Vec<String>,
}

fn runtime() -> Result<PathBuf> {
    Ok(if cfg!(debug_assertions) || cfg!(test) {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("runtime")
    } else {
        std::env::current_exe()?.with_file_name("runtime")
    })
}

impl Scene {
    pub fn new() -> Result<Self> {
        let dir = runtime()?;
        let library = dir.join("onnxruntime.dll");
        ensure!(library.is_file(), "ONNX Runtime is missing");
        ort::init_from(library.to_string_lossy())
            .with_telemetry(false)
            .commit()?;
        let load = |name: &str| {
            Session::builder()?
                .with_intra_threads(1)?
                .with_inter_threads(1)?
                .with_intra_op_spinning(false)?
                .with_inter_op_spinning(false)?
                .commit_from_file(dir.join(name))
        };
        let config = std::fs::read_to_string(dir.join("rec.yml"))?;
        let mut alphabet = vec![String::new()];
        for line in config
            .lines()
            .skip_while(|line| line.trim() != "character_dict:")
            .skip(1)
        {
            if let Some(s) = line.strip_prefix("  - ") {
                alphabet.push(if s == "''''" {
                    "'".into()
                } else {
                    s.trim_matches('\'').to_owned()
                });
            }
        }
        alphabet.push(" ".into());
        ensure!(alphabet.len() == 18385, "Unexpected character dictionary");
        Ok(Self {
            detector: load("det.onnx")?,
            reader: load("rec.onnx")?,
            alphabet,
        })
    }

    pub fn detect(&mut self, f: &Frame, limit: f32) -> Result<Vec<Area>> {
        let scale = (limit / f.w.max(f.h) as f32).min(1.5);
        let dim = |n: usize| ((n as f32 * scale / 32.).round() as usize).max(1) * 32;
        let (w, h) = (dim(f.w), dim(f.h));
        let mut data = vec![0f32; 3 * w * h];
        let mul = [
            1. / (255. * 0.229),
            1. / (255. * 0.224),
            1. / (255. * 0.225),
        ];
        let offset = [0.485 / 0.229, 0.456 / 0.224, 0.406 / 0.225];
        for y in 0..h {
            for x in 0..w {
                let p = sample(
                    f,
                    (x as f32 + 0.5) * f.w as f32 / w as f32 - 0.5,
                    (y as f32 + 0.5) * f.h as f32 / h as f32 - 0.5,
                );
                for i in 0..3 {
                    data[(i * h + y) * w + x] = p[i] * mul[i] - offset[i];
                }
            }
        }
        let input = Tensor::from_array(([1usize, 3, h, w], data))?;
        let output = self.detector.run(ort::inputs![input])?;
        let (_, map) = output[0].try_extract_tensor::<f32>()?;
        ensure!(map.len() == w * h, "Invalid detection map");
        Ok(components(map, w, h, f))
    }

    pub fn read(&mut self, f: &Frame, a: Area, vertical: bool) -> Result<(String, f32)> {
        let (length, height) = if vertical { (a.h, a.w) } else { (a.w, a.h) };
        let line = (length * 48 / height).clamp(16, 1440) as usize;
        let width = line.max(320);
        let mut data = vec![0f32; width * 48 * 3];
        for y in 0..48 {
            for x in 0..line {
                let u = (x as f32 + 0.5) * length as f32 / line as f32;
                let v = (y as f32 + 0.5) * height as f32 / 48.;
                let (dx, dy) = if vertical {
                    (a.w as f32 - v, u)
                } else {
                    (u, v)
                };
                let p = sample(f, a.x as f32 + dx - 0.5, a.y as f32 + dy - 0.5);
                for i in 0..3 {
                    data[(i * 48 + y) * width + x] = p[i] / 127.5 - 1.;
                }
            }
        }
        let input = Tensor::from_array(([1usize, 3, 48, width], data))?;
        let output = self.reader.run(ort::inputs![input])?;
        let (shape, values) = output[0].try_extract_tensor::<f32>()?;
        ensure!(
            shape.last() == Some(&(self.alphabet.len() as i64)),
            "Invalid OCR output {shape:?}"
        );
        let mut text = String::new();
        let mut previous = 0;
        let mut score = 0.;
        let mut count = 0;
        for row in values.chunks_exact(self.alphabet.len()) {
            let mut max = 0;
            for (i, &prob) in row.iter().enumerate() {
                if prob > row[max] {
                    max = i;
                }
            }
            if max != 0 && previous != max {
                text.push_str(&self.alphabet[max]);
                score += row[max];
                count += 1;
            }
            previous = max;
        }
        Ok((text.trim().to_owned(), score / count.max(1) as f32))
    }
}

fn sample(f: &Frame, x: f32, y: f32) -> [f32; 3] {
    let x = x.clamp(0., (f.w - 1) as f32);
    let y = y.clamp(0., (f.h - 1) as f32);
    let (a, b) = (x as usize, y as usize);
    let px = |u: usize, v: usize| {
        let i = u + v * f.w;
        f.bgr.get(i).copied().unwrap_or([f.gray[i]; 3])
    };
    let (r, d) = ((a + 1).min(f.w - 1), (b + 1).min(f.h - 1));
    let (p, q, s, t) = (px(a, b), px(r, b), px(a, d), px(r, d));
    let (fx, fy) = (x.fract(), y.fract());
    std::array::from_fn(|i| {
        (p[i] as f32 * (1. - fx) + q[i] as f32 * fx) * (1. - fy)
            + (s[i] as f32 * (1. - fx) + t[i] as f32 * fx) * fy
    })
}

fn components(map: &[f32], w: usize, h: usize, f: &Frame) -> Vec<Area> {
    let mut unvisited = map.iter().map(|&v| v > 0.3).collect::<Vec<_>>();
    let mut out = Vec::new();
    let mut queue = Vec::new();
    for start in 0..map.len() {
        if !unvisited[start] {
            continue;
        }
        unvisited[start] = false;
        queue.clear();
        queue.push(start);
        let (mut l, mut r, mut t, mut b) = (w, 0, h, 0);
        let mut cursor = 0;
        let mut confidence = 0.;
        while cursor < queue.len() {
            let i = queue[cursor];
            cursor += 1;
            confidence += map[i];
            let (x, y) = (i % w, i / w);
            l = l.min(x);
            r = r.max(x);
            t = t.min(y);
            b = b.max(y);
            for ny in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                for nx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                    let j = ny * w + nx;
                    if unvisited[j] {
                        unvisited[j] = false;
                        queue.push(j)
                    }
                }
            }
        }
        let (dx, dy) = (r + 1 - l, b + 1 - t);
        if dx.min(dy) < 3 || dx.max(dy) < 11 || confidence < 0.58 * cursor as f32 {
            continue;
        }
        let pad = (0.75 * (dx * dy) as f32 / (dx + dy) as f32).round() as usize;
        let x = (l.saturating_sub(pad) * f.w / w) as i32;
        let y = (t.saturating_sub(pad) * f.h / h) as i32;
        let right = ((r + 1 + pad).min(w) * f.w).div_ceil(w) as i32;
        let bottom = ((b + 1 + pad).min(h) * f.h).div_ceil(h) as i32;
        out.push((
            confidence,
            Area {
                x,
                y,
                w: right - x,
                h: bottom - y,
            },
        ));
    }
    out.sort_by(|a, b| b.0.total_cmp(&a.0));
    out.into_iter().take(32).map(|p| p.1).collect()
}

fn primary(p: [u8; 3]) -> bool {
    let high = *p.iter().max().unwrap();
    let low = *p.iter().min().unwrap();
    high > 190 && high - low >= 125
}

pub fn bands(f: &Frame) -> Vec<Area> {
    if f.bgr.is_empty() || f.h < 56 {
        return Vec::new();
    }
    let w = f.w;
    let n = f.h / 8;
    let mut density = vec![0u8; w * n];
    for (index, row) in f.bgr.chunks_exact(w * 8).enumerate() {
        for values in row.chunks_exact(w) {
            for (counter, &p) in density[index * w..(index + 1) * w].iter_mut().zip(values) {
                *counter += u8::from(primary(p));
            }
        }
    }
    let mut areas = Vec::new();
    for x in 0..w {
        let mut start = 0;
        for y in 0..=n {
            if y < n && density[y * w + x] >= 5 {
                continue;
            }
            if y >= start + 7 {
                let t = start * 8;
                let b = y * 8;
                let mut axis = Vec::new();
                for j in (t..b).step_by(4) {
                    let row = &f.bgr[j * w..(j + 1) * w];
                    if !primary(row[x]) {
                        continue;
                    }
                    let mut l = x;
                    let mut r = x + 1;
                    while l > 0 && x - l < 84 && primary(row[l - 1]) {
                        l -= 1
                    }
                    while r < w && r - x < 84 && primary(row[r]) {
                        r += 1
                    }
                    if r - l >= 10 {
                        axis.push((l, r))
                    }
                }
                if axis.len() * 12 >= b - t {
                    axis.sort_unstable_by_key(|e| e.0);
                    let l = axis[axis.len() / 2].0;
                    axis.sort_unstable_by_key(|e| e.1);
                    let r = axis[axis.len() / 2].1;
                    if r >= l + 12 && (r - l) * 3 <= b - t {
                        let anchor = (t..b)
                            .map(|j| f.bgr[j * w + x])
                            .filter(|&p| primary(p))
                            .nth((b - t) / 3)
                            .unwrap();
                        let same = |j: usize| {
                            f.bgr[j * w + l..j * w + r]
                                .iter()
                                .filter(|&&p| {
                                    primary(p) && (0..3).all(|k| p[k].abs_diff(anchor[k]) < 110)
                                })
                                .count()
                                * 2
                                >= r - l
                        };
                        let mut top = t;
                        let mut bottom = b;
                        while top > 0 && same(top - 1) {
                            top -= 1
                        }
                        while bottom < f.h && same(bottom) {
                            bottom += 1
                        }
                        while top < bottom && !same(top) {
                            top += 1
                        }
                        while bottom > top && !same(bottom - 1) {
                            bottom -= 1
                        }
                        areas.push(Area {
                            x: l as i32,
                            y: top as i32,
                            w: (r - l) as i32,
                            h: (bottom - top) as i32,
                        });
                    }
                }
            }
            start = y + 1;
        }
    }
    areas.sort_by_key(|a| std::cmp::Reverse(a.h * a.w));
    let mut out: Vec<Area> = Vec::new();
    for a in areas {
        if out.len() == 12 {
            break;
        }
        if a.h >= 65
            && a.h <= a.w * 17
            && !out.iter().any(|b| {
                b.x < a.x + a.w / 2
                    && b.right() > a.x + a.w / 2
                    && b.y < a.y + a.h / 2
                    && b.bottom() > a.y + a.h / 2
            })
        {
            out.push(a)
        }
    }
    out
}

pub fn isolate(f: &Frame, a: Area) -> Frame {
    let (w, h) = (a.w as usize, a.h as usize);
    let mut gray = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            let p = f.bgr[(y + a.y as usize) * f.w + x + a.x as usize];
            let brightness = *p.iter().min().unwrap();
            let edge = x.min(w - 1 - x) < w / 8 || y.min(h - 1 - y) < 2;
            gray.push(if edge {
                255
            } else {
                255 - brightness.saturating_sub(30).saturating_mul(2)
            });
        }
    }
    Frame {
        w,
        h,
        gray,
        bgr: Vec::new(),
    }
}

pub fn horizontal(f: &Frame) -> Frame {
    let mut lines = Vec::new();
    let mut gap = 0;
    for y in 0..f.h {
        if f.gray[y * f.w..(y + 1) * f.w].iter().any(|&p| p < 165) {
            if gap < 2 && !lines.is_empty() {
                let (_, b) = lines.last_mut().unwrap();
                *b = y + 1;
            } else {
                lines.push((y, y + 1));
            }
            gap = 0;
        } else {
            gap += 1;
        }
    }
    let h = f.w;
    let w = h * lines.len().max(1);
    let mut gray = vec![255; h * w];
    for (i, (a, b)) in lines.iter().copied().enumerate() {
        let len = (b - a).min(h);
        for y in 0..len {
            let j = ((h - len) / 2 + y) * w + i * h;
            gray[j..j + h].copy_from_slice(&f.gray[(a + y) * h..(a + y + 1) * h]);
        }
    }
    Frame {
        w,
        h,
        gray,
        bgr: Vec::new(),
    }
}

fn spans(counts: &[usize], min: usize, bridge: usize) -> Vec<(usize, usize)> {
    let mut groups: Vec<(usize, usize)> = Vec::new();
    for (i, &v) in counts.iter().enumerate() {
        if v < min {
            continue;
        }
        if let Some((_, end)) = groups.last_mut()
            && i <= *end + bridge
        {
            *end = i + 1
        } else {
            groups.push((i, i + 1))
        }
    }
    groups
}

impl Scene {
    pub fn title(&mut self, f: &Frame, seed: Area) -> Result<Option<(Area, String)>> {
        if seed.w < 135 || seed.h < 58 || seed.w < seed.h || f.bgr.is_empty() {
            return Ok(None);
        }
        let mut hist = [0usize; 512];
        for j in seed.y..seed.bottom() {
            for i in seed.x..seed.right() {
                let [b, g, r] = f.bgr[j as usize * f.w + i as usize].map(usize::from);
                let high = b.max(g).max(r);
                if high > 160 && high - b.min(g).min(r) > 90 {
                    hist[(b / 32) * 64 + (g / 32) * 8 + r / 32] += 1;
                }
            }
        }
        let (key, &count) = hist.iter().enumerate().max_by_key(|(_, n)| *n).unwrap();
        if count * 80 < (seed.w * seed.h) as usize || count * 3 > (seed.w * seed.h) as usize {
            return Ok(None);
        }
        let color = [key / 64, key / 8 % 8, key % 8].map(|v| (v * 32 + 16) as u8);
        let x = seed.x.saturating_sub(seed.w / 10).max(0);
        let y = (seed.y - seed.w / 16).max(0);
        let width = ((seed.right() + seed.w / 10).min(f.w as i32) - x) as usize;
        let height = ((seed.y + seed.w * 3 / 2).min(f.h as i32) - y) as usize;
        let mut cols = vec![0; width];
        let mut pixels = vec![255; width * height];
        for (row, data) in pixels.chunks_exact_mut(width).enumerate() {
            for (col, pixel) in data.iter_mut().enumerate() {
                let p = f.bgr[(y as usize + row) * f.w + x as usize + col];
                if (0..3).all(|k| color[k].abs_diff(p[k]) < 55) {
                    *pixel = 0;
                    cols[col] += 1;
                }
            }
        }
        let mut columns = spans(&cols, (seed.h / 22) as usize, 4);
        columns.retain(|(l, r)| r - l > width / 6);
        if columns.len() != 2 {
            return Ok(None);
        }
        let mut area = Area::default();
        let mut title = String::new();
        for (l, r) in columns.into_iter().rev() {
            let counts = pixels
                .chunks_exact(width)
                .map(|row| row[l..r].iter().filter(|&&c| c == 0).count())
                .collect::<Vec<_>>();
            let runs = spans(&counts, ((r - l) / 32).max(2), (r - l) / 3);
            let Some(&(top, bottom)) = runs.iter().max_by_key(|(t, b)| b - t) else {
                return Ok(None);
            };
            if bottom - top < (r - l) * 3 / 2 {
                return Ok(None);
            }
            let block = Area {
                x: x + l as i32,
                y: y + top as i32,
                w: (r - l) as _,
                h: (bottom - top) as _,
            };
            let mut gray = vec![255; (r - l + 16) * (bottom - top + 16)];
            for j in top..bottom {
                let k = (j - top + 8) * (r - l + 16) + 8;
                gray[k..k + r - l].copy_from_slice(&pixels[j * width + l..j * width + r]);
            }
            let col = Frame {
                w: r - l + 16,
                h: bottom - top + 16,
                gray,
                bgr: Vec::new(),
            };
            let (s, confidence) = self.read(&col, col.area(), true)?;
            if confidence < 0.72
                || s.chars()
                    .filter(|&c| crate::ocr::Language::Japanese.accepts(c))
                    .count()
                    < 2
            {
                return Ok(None);
            }
            title.push_str(s.trim_matches(['“', '”']));
            area = if area.w == 0 {
                block
            } else {
                area.union(block)
            };
        }
        Ok(Some((area, title)))
    }
}
