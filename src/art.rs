use crate::{
    regions::{Area, Frame},
    scan::Style,
    translate::Caption,
};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
};
use windows_sys::Win32::Graphics::Gdi::*;

pub struct Canvas {
    pub typeset: RefCell<crate::draw::clean::Cache>,
    pub part: Cell<usize>,
    pub parts: Cell<usize>,
    pub turn: RefCell<Option<(crate::hotkey::Registration, String)>>,
    frame: Frame,
    patches: RefCell<HashMap<Area, Patch>>,
}

struct Patch {
    area: Area,
    pixels: Vec<[u8; 4]>,
    light: bool,
}

impl Canvas {
    pub fn next_part(&self) {
        self.part.set((self.part.get() + 1) % self.parts.get());
    }

    pub fn new(frame: &Frame) -> Self {
        Self {
            typeset: RefCell::default(),
            part: Cell::new(0),
            parts: Cell::new(1),
            turn: RefCell::default(),
            frame: frame.clone(),
            patches: RefCell::default(),
        }
    }

    pub fn erase(&self, dc: HDC, cap: &Caption) -> Option<bool> {
        let mut patches = self.patches.borrow_mut();
        let patch = match patches.entry(cap.ink) {
            std::collections::hash_map::Entry::Occupied(p) => p.into_mut(),
            std::collections::hash_map::Entry::Vacant(p) => {
                p.insert(Patch::restore(&self.frame, cap)?)
            }
        };
        let a = patch.area;
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: a.w,
                biHeight: -a.h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        let ok = unsafe {
            SetDIBitsToDevice(
                dc,
                a.x,
                a.y,
                a.w as _,
                a.h as _,
                0,
                0,
                0,
                a.h as _,
                patch.pixels.as_ptr().cast(),
                &info,
                DIB_RGB_COLORS,
            )
        };
        (ok != 0).then_some(patch.light)
    }

    pub fn interior(&self, cap: &Caption) -> Vec<(i32, i32, i32)> {
        let frame = &self.frame;
        let a = cap.ink;
        let cx = a.x + a.w / 2;
        let cy = a.y + a.h / 2;
        let blank = |x: i32, y: i32| {
            if x < 0 || x >= frame.w as i32 || y < 0 || y >= frame.h as i32 {
                return false;
            }
            if (a.x - 1..=a.right()).contains(&x) && (a.y - 1..=a.bottom()).contains(&y) {
                return true;
            }
            let value = frame.gray[y as usize * frame.w + x as usize];
            if cap.dark { value < 65 } else { value > 190 }
        };
        let mut top = cy;
        let mut bottom = cy;
        while top > a.y - 32 && blank(cx, top - 1) {
            top -= 1;
        }
        while bottom < a.bottom() + 32 && blank(cx, bottom + 1) {
            bottom += 1;
        }
        (top..=bottom)
            .map(|y| {
                let mut left = cx;
                let mut right = cx;
                while left > a.x - 72 && blank(left - 1, y) {
                    left -= 1;
                }
                while right < a.right() + 72 && blank(right + 1, y) {
                    right += 1;
                }
                (y, left + 3, right - 2)
            })
            .collect()
    }
}

impl Patch {
    fn restore(frame: &Frame, cap: &Caption) -> Option<Self> {
        let ink = cap.ink;
        let x = (ink.x - 3).max(0);
        let y = (ink.y - 3).max(0);
        let area = Area {
            x,
            y,
            w: (ink.right() + 3).min(frame.w as i32) - x,
            h: (ink.bottom() + 3).min(frame.h as i32) - y,
        };
        if area.w < 4 || area.h < 4 || area.w as i64 * area.h as i64 > 750000 {
            return None;
        }
        let (w, h) = (area.w as usize, area.h as usize);
        let mut pixels = Vec::with_capacity(w * h);
        let mut histogram = [0usize; 512];
        let mut border = 0usize;
        for row in y..area.bottom() {
            for col in x..area.right() {
                let index = row as usize * frame.w + col as usize;
                let [b, g, r] = frame
                    .bgr
                    .get(index)
                    .copied()
                    .unwrap_or([frame.gray[index]; 3]);
                pixels.push([b, g, r, 0]);
                if row == y || row == area.bottom() - 1 || col == x || col == area.right() - 1 {
                    border += frame.gray[index] as usize;
                }
                if cap.style == Style::Title
                    && r.max(g).max(b) > 150
                    && r.max(g).max(b) - r.min(g).min(b) > 70
                {
                    histogram[(r as usize / 32) * 64 + (g as usize / 32) * 8 + b as usize / 32] +=
                        1;
                }
            }
        }
        let light = border >= (2 * w + 2 * h - 4) * 136;
        let key = histogram.iter().enumerate().max_by_key(|(_, n)| **n)?.0;
        let pigment = [key % 8, key / 8 % 8, key / 64].map(|v| (v * 32 + 16) as u8);
        let mut mask = vec![false; w * h];
        for j in 1..h - 1 {
            for i in 1..w - 1 {
                let (cx, cy) = (x + i as i32, y + j as i32);
                if cx < ink.x || cx >= ink.right() || cy < ink.y || cy >= ink.bottom() {
                    continue;
                }
                let k = j * w + i;
                let p = pixels[k];
                let gray = frame.gray[cy as usize * frame.w + cx as usize];
                let erase = match cap.style {
                    Style::Bubble => {
                        if cap.dark {
                            gray > 45
                        } else {
                            gray < 220
                        }
                    }
                    Style::Band(c) => {
                        let bg = [(c >> 16) as u8, (c >> 8) as u8, c as u8];
                        (0..3).any(|n| p[n].abs_diff(bg[n]) > 54)
                    }
                    Style::Title => {
                        histogram[key] > 0 && (0..3).all(|n| p[n].abs_diff(pigment[n]) < 54)
                    }
                    Style::Label => {
                        if light {
                            gray < 230
                                && ((1..=4).any(|d| {
                                    let white = |n: usize| pixels[n][..3].iter().all(|&c| c > 235);
                                    (i >= d && i + d < w && white(k - d) && white(k + d))
                                        || (j >= d
                                            && j + d < h
                                            && white(k - d * w)
                                            && white(k + d * w))
                                }) || (gray < 145 && p[0].abs_diff(p[2]) < 20))
                        } else {
                            gray > 165
                        }
                    }
                };
                if erase {
                    for dy in j.saturating_sub(1).max(1)..=(j + 1).min(h - 2) {
                        mask[dy * w + (i - 1).max(1)..=dy * w + (i + 1).min(w - 2)].fill(true);
                    }
                }
            }
        }
        if !mask.contains(&true) {
            return None;
        }
        interpolate(&mut pixels, &mask, w, h);
        Some(Self {
            area,
            pixels,
            light,
        })
    }
}

fn interpolate(pixels: &mut [[u8; 4]], mask: &[bool], w: usize, h: usize) {
    let mut spans = vec![0u16; pixels.len()];
    for (count, len, stride, offset) in [(h, w, 1, w), (w, h, w, 1)] {
        for line in 0..count {
            let at = |x| line * offset + x * stride;
            let mut i = 1;
            while i < len - 1 {
                if !mask[at(i)] {
                    i += 1;
                    continue;
                }
                let left = i - 1;
                while i < len - 1 && mask[at(i)] {
                    i += 1;
                }
                let distance = i - left;
                let a = pixels[at(left)];
                let b = pixels[at(i)];
                for k in left + 1..i {
                    let index = at(k);
                    let prev = spans[index] as usize;
                    for channel in 0..3 {
                        let value = (a[channel] as usize * (i - k)
                            + b[channel] as usize * (k - left))
                            / distance;
                        let old = pixels[index][channel] as usize;
                        pixels[index][channel] = if prev == 0 {
                            value
                        } else {
                            (old * distance + value * prev) / (distance + prev)
                        } as u8;
                    }
                    spans[index] = distance as u16;
                }
            }
        }
    }
}

#[test]
fn clean_keeps_art_and_reconstructs_the_gradient_behind_a_stroke() {
    let mut pixels: Vec<_> = (0..100).map(|i| [i % 10 * 20; 4]).collect();
    let mut mask = vec![false; 100];
    for row in 2..8 {
        mask[row * 10 + 4] = true;
        pixels[row * 10 + 4] = [255; 4];
    }
    interpolate(&mut pixels, &mask, 10, 10);
    for (i, p) in pixels.iter().enumerate() {
        assert_eq!(p[0], (i % 10 * 20) as u8);
    }
}
