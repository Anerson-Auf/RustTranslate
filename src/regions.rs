#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Area {
    pub fn right(self) -> i32 {
        self.x + self.w
    }
    pub fn bottom(self) -> i32 {
        self.y + self.h
    }
    pub fn overlaps(self, other: Self) -> bool {
        self.x < other.right()
            && self.right() > other.x
            && self.y < other.bottom()
            && self.bottom() > other.y
    }
}

#[derive(Clone)]
pub struct Frame {
    pub w: usize,
    pub h: usize,
    pub gray: Vec<u8>,
    pub bgr: Vec<[u8; 3]>,
}

#[derive(Debug)]
pub struct Bubble {
    pub ink: Area,
    pub bounds: Area,
    pub dark: bool,
}

impl Frame {
    pub fn from_pixels(w: usize, h: usize, data: &[u8], color: bool) -> Self {
        assert_eq!(data.len(), w * h * 4);
        let pixels = data.as_chunks::<4>().0;
        let gray = pixels
            .iter()
            .map(|p| ((p[0] as u16 * 29 + p[1] as u16 * 150 + p[2] as u16 * 77) >> 8) as u8)
            .collect();
        let bgr = if color {
            pixels.iter().map(|p| [p[0], p[1], p[2]]).collect()
        } else {
            Vec::new()
        };
        Self { w, h, gray, bgr }
    }
    pub fn bubbles(&self) -> Vec<Bubble> {
        let w = self.w;
        let mut found = Vec::new();
        let mut seen = vec![false; self.gray.len()];
        let mut points = Vec::new();
        for start in 0..self.gray.len() {
            if seen[start] {
                continue;
            }
            let dark = self.gray[start] < 42;
            if !dark && self.gray[start] < 212 {
                continue;
            }
            points.clear();
            points.push(start);
            seen[start] = true;
            let (mut l, mut r, mut t, mut b) = (w, 0, self.h, 0);
            let mut cursor = 0;
            while cursor < points.len() {
                let i = points[cursor];
                cursor += 1;
                let (x, y) = (i % w, i / w);
                l = l.min(x);
                r = r.max(x);
                t = t.min(y);
                b = b.max(y);
                let mut visit = |j: usize| {
                    if !seen[j]
                        && if dark {
                            self.gray[j] < 42
                        } else {
                            self.gray[j] >= 212
                        }
                    {
                        seen[j] = true;
                        points.push(j);
                    }
                };
                if x > 0 {
                    visit(i - 1)
                }
                if x + 1 < w {
                    visit(i + 1)
                }
                if y > 0 {
                    visit(i - w)
                }
                if y + 1 < self.h {
                    visit(i + w)
                }
            }
            if r - l < 27
                || b - t < 19
                || points.len() < 700
                || points.len() * 3 < (r - l) * (b - t)
                || r - l > 1100
                || b - t > 1250
            {
                continue;
            }
            let stride = r - l + 1;
            let mut mask = vec![false; stride * (b - t + 1)];
            for &i in &points {
                mask[(i / w - t) * stride + i % w - l] = true;
            }
            let mut glyphs = Vec::new();
            let mut island = Vec::new();
            for seed in 0..mask.len() {
                if mask[seed] {
                    continue;
                }
                island.clear();
                island.push(seed);
                mask[seed] = true;
                let mut outside = false;
                let mut index = 0;
                let (mut x0, mut x1, mut y0, mut y1) = (w, 0, self.h, 0);
                let mut ink = 0;
                while index < island.len() {
                    let i = island[index];
                    index += 1;
                    let (x, y) = (i % stride + l, i / stride + t);
                    let value = self.gray[y * w + x];
                    if if dark { value > 155 } else { value < 130 } {
                        x0 = x0.min(x);
                        x1 = x1.max(x);
                        y0 = y0.min(y);
                        y1 = y1.max(y);
                        ink += 1;
                    }
                    outside |= x == l || x == r || y == t || y == b;
                    let mut add = |j: usize| {
                        if !mask[j] {
                            mask[j] = true;
                            island.push(j)
                        }
                    };
                    if x > l {
                        add(i - 1)
                    }
                    if x < r {
                        add(i + 1)
                    }
                    if y > t {
                        add(i - stride)
                    }
                    if y < b {
                        add(i + stride)
                    }
                }
                if outside || ink < 3 || x1 - x0 > 90 || y1 - y0 > 90 {
                    continue;
                }
                glyphs.push((x0, y0, x1, y1, ink));
            }
            if glyphs.len() > 1400 {
                continue;
            }
            while let Some((mut left, mut top, mut right, mut bottom, mut count)) = glyphs.pop() {
                loop {
                    let before = glyphs.len();
                    glyphs.retain(|&(x0, y0, x1, y1, n)| {
                        if x0 > right + 18 || x1 + 18 < left || y0 > bottom + 14 || y1 + 14 < top {
                            return true;
                        }
                        left = left.min(x0);
                        right = right.max(x1);
                        top = top.min(y0);
                        bottom = bottom.max(y1);
                        count += n;
                        false
                    });
                    if before == glyphs.len() {
                        break;
                    }
                }
                let small_column = (6..=24).contains(&(right - left))
                    && (14..=56).contains(&(bottom - top))
                    && (left + right).abs_diff(l + r) * 4 <= r - l
                    && (top + bottom).abs_diff(t + b) * 4 <= b - t;
                let min_ink = if small_column { 20 } else { 40 };
                if count < min_ink || right - left < 6 || bottom - top < 6 {
                    continue;
                }
                let pixels = (right - left + 1) * (bottom - top + 1);
                if count * 22 < pixels || count * 2 > pixels || count * 2 > points.len() {
                    continue;
                }
                let ink = Area {
                    x: left as _,
                    y: top as _,
                    w: (right - left + 1) as _,
                    h: (bottom - top + 1) as _,
                };
                let bounds = Area {
                    x: l as _,
                    y: t as _,
                    w: (r - l + 1) as _,
                    h: (b - t + 1) as _,
                };
                if (!small_column && ink.w * ink.h < 220)
                    || ink.w * ink.h > 105000
                    || ink.w * ink.h * 110 < bounds.w * bounds.h
                {
                    continue;
                }
                found.push(Bubble { ink, bounds, dark });
            }
        }
        found.sort_by_key(|s| std::cmp::Reverse(s.ink.w * s.ink.h));
        let mut out: Vec<Bubble> = Vec::new();
        for bubble in found {
            if !out.iter().any(|b| b.ink.overlaps(bubble.ink)) {
                out.push(bubble);
                if out.len() == 20 {
                    break;
                }
            }
        }
        out
    }

    pub fn crop(&self, bubble: &Bubble) -> Self {
        self.scaled_crop(bubble, false)
    }

    pub fn scaled_crop(&self, bubble: &Bubble, smooth: bool) -> Self {
        let a = bubble.ink;
        let scale = if a.w.max(a.h) > 360 { 1 } else { 2 };
        let w = a.w as usize * scale + 24;
        let h = a.h as usize * scale + 24;
        let mut gray = vec![255; w * h];
        for y in 0..h - 24 {
            for x in 0..w - 24 {
                let i = a.x as usize + x / scale;
                let j = a.y as usize + y / scale;
                let value = if smooth && scale == 2 {
                    let u = if x % 2 == 0 {
                        i.saturating_sub(1)
                    } else {
                        (i + 1).min(self.w - 1)
                    };
                    let v = if y % 2 == 0 {
                        j.saturating_sub(1)
                    } else {
                        (j + 1).min(self.h - 1)
                    };
                    let row = |r: usize| {
                        3 * u16::from(self.gray[r * self.w + i])
                            + u16::from(self.gray[r * self.w + u])
                    };
                    ((3 * row(j) + row(v)) / 16) as u8
                } else {
                    self.gray[j * self.w + i]
                };
                gray[(y + 12) * w + x + 12] = if bubble.dark { 255 - value } else { value };
            }
        }
        Frame {
            w,
            h,
            gray,
            bgr: Vec::new(),
        }
    }

    pub fn panel(&self, b: &Bubble) -> Area {
        let a = b.ink;
        let score = |r: Area| r.w * r.h.min(r.w * 2);
        let mut best = a;
        for inset in [0, a.h / 12, a.h / 6, a.h / 4] {
            let mut panel = Area {
                y: a.y + inset,
                h: a.h - 2 * inset,
                ..a
            };
            let blank = |x: i32, y: i32| {
                if x >= a.x && x < a.right() && y >= a.y && y < a.bottom() {
                    return true;
                }
                let value = self.gray[y as usize * self.w + x as usize];
                if b.dark { value < 65 } else { value > 190 }
            };
            for _ in 0..58 {
                let x = panel.x - 1;
                if x > b.bounds.x && (panel.y..panel.bottom()).all(|y| blank(x, y)) {
                    panel.x -= 1;
                    panel.w += 1;
                }
                let x = panel.right();
                if x < b.bounds.right() - 1 && (panel.y..panel.bottom()).all(|y| blank(x, y)) {
                    panel.w += 1;
                }
            }
            for _ in 0..20 {
                let y = panel.y - 1;
                if y > b.bounds.y && (panel.x..panel.right()).all(|x| blank(x, y)) {
                    panel.y -= 1;
                    panel.h += 1;
                }
                let y = panel.bottom();
                if y < b.bounds.bottom() - 1 && (panel.x..panel.right()).all(|x| blank(x, y)) {
                    panel.h += 1;
                }
            }
            if score(panel) > score(best) {
                best = panel
            }
        }
        best
    }
}

impl Frame {
    pub fn area(&self) -> Area {
        Area {
            x: 0,
            y: 0,
            w: self.w as i32,
            h: self.h as i32,
        }
    }
}
impl Area {
    pub fn union(self, b: Self) -> Self {
        let x = self.x.min(b.x);
        let y = self.y.min(b.y);
        Self {
            x,
            y,
            w: self.right().max(b.right()) - x,
            h: self.bottom().max(b.bottom()) - y,
        }
    }
}
