use super::*;
use crate::{art::Canvas, scan::Style};

struct Line {
    area: Area,
    text: String,
}
struct Plan {
    pages: Vec<Vec<Line>>,
    size: i32,
    average: i32,
    bold: bool,
    rotated: bool,
}

#[derive(Default)]
pub(crate) struct Cache(std::collections::HashMap<Area, (Face, String, Option<Plan>)>);

fn split_word(dc: HDC, word: &str, limit: i32) -> Option<(&str, &str)> {
    let vowel = |c: char| "аеиоуыэюяёАЕИОУЫЭЮЯЁaeiouyAEIOUY".contains(c);
    let core = word.trim_end_matches(|c: char| !c.is_alphabetic());
    for (i, _) in core.rmatch_indices('-') {
        if i > 0 && width(dc, &word[..=i]) <= limit {
            return Some(word.split_at(i + 1));
        }
    }
    let mut best = None;
    for (index, c) in core.char_indices().skip(2) {
        let (left, right) = core.split_at(index);
        if !left.contains(vowel)
            || !right.contains(vowel)
            || right.chars().count() < 2
            || matches!(c, 'ь' | 'ъ' | 'й')
            || !c.is_alphabetic()
        {
            continue;
        }
        if width(dc, &format!("{left}-")) > limit {
            break;
        }
        let score = (!vowel(c), left.ends_with(vowel), index);
        if best.is_none_or(|old| score > old) {
            best = Some(score);
        }
    }
    best.map(|(_, _, i)| word.split_at(i))
}

fn pack<'a>(dc: HDC, text: &'a str, slots: &[Area], allow_break: bool) -> (Vec<Line>, &'a str) {
    let mut left = text;
    let mut lines = Vec::new();
    for (index, slot) in slots.iter().enumerate() {
        if left.is_empty() {
            break;
        }
        let mut end = 0;
        for (i, _) in left
            .match_indices(' ')
            .chain(std::iter::once((left.len(), "")))
        {
            if width(dc, &left[..i]) > slot.w {
                break;
            }
            end = i;
        }
        let value = if end > 0 {
            let s = left[..end].to_string();
            left = left[end..].trim_start();
            s
        } else if allow_break
            && (index + 1 < slots.len() || index == 0)
            && let Some((a, _)) = split_word(dc, left.split_whitespace().next().unwrap(), slot.w)
        {
            left = &left[a.len()..];
            if a.ends_with('-') {
                a.to_string()
            } else {
                format!("{a}-")
            }
        } else {
            break;
        };
        let w = width(dc, &value);
        if w > slot.w {
            return (Vec::new(), text);
        }
        lines.push(Line {
            area: Area {
                x: slot.x + (slot.w - w) / 2,
                w,
                ..*slot
            },
            text: value,
        });
    }
    (lines, left)
}

fn slots(rows: &[(i32, i32, i32)], step: usize, count: usize) -> Vec<Area> {
    let top = (rows.len() - step * count) / 2;
    rows[top..top + step * count]
        .chunks_exact(step)
        .map(|strip| {
            let l = strip.iter().map(|r| r.1).max().unwrap();
            let r = strip.iter().map(|r| r.2).min().unwrap();
            Area {
                x: l,
                y: strip[0].0,
                w: r - l,
                h: step as i32,
            }
        })
        .collect()
}

fn plan(dc: HDC, cap: &Caption, face: Face, canvas: &Canvas) -> Option<Plan> {
    let a = cap.ink;
    let bubble = cap.style == Style::Bubble;
    let rotated = !bubble && a.h > 2 * a.w && a.w < 76;
    let rows: Vec<_> = if bubble {
        canvas
            .interior(cap)
            .into_iter()
            .map(|(y, l, r)| {
                let cx = a.x + a.w / 2;
                let half = ((r - l) / 2).max(0);
                let mid = ((l + r) / 2).clamp(cx - a.w / 3 - 4, cx + a.w / 3 + 4);
                let radius = half.min(mid - l).min(r - mid);
                (y, mid - radius + 1, mid + radius - 1)
            })
            .collect()
    } else if rotated {
        (0..a.w).map(|y| (y, 3, a.h - 3)).collect()
    } else {
        (a.y..a.bottom())
            .map(|y| (y, a.x + 3, a.right() - 3))
            .collect()
    };
    let text = cap.text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() || rows.len() < 10 {
        return None;
    }
    let min = if bubble {
        13
    } else if rows.len() < 19 {
        10
    } else {
        13
    };
    let max = match cap.style {
        Style::Bubble => 22,
        Style::Title => 23,
        _ => 16,
    };
    for size in (min..=max).rev() {
        let bold = size >= 15 && text.chars().count() < 36;
        let mut average = 0;
        let fit = font(dc, face, size, bold, || {
            let mut metrics = TEXTMETRICW::default();
            unsafe {
                GetTextMetricsW(dc, &mut metrics);
            }
            let step = metrics.tmHeight.max(1) as usize;
            let count = (rows.len().saturating_sub(if bubble { 6 } else { 2 }) / step).min(24);
            let mut best = None::<(&str, Vec<Line>)>;
            for n in 1..=count {
                let spaces = slots(&rows, step, n);
                let (lines, rest) = pack(dc, &text, &spaces, false);
                if rest.is_empty() && lines.len() == n {
                    return Some(vec![lines]);
                }
            }
            if size != min {
                return None;
            }
            if bubble && metrics.tmAveCharWidth >= 6 {
                average = metrics.tmAveCharWidth - 1;
            }
            sized_font(dc, face, size, bold, average, || {
                let mut remaining = text.as_str();
                let mut pages = Vec::new();
                while !remaining.is_empty() {
                    for n in 1..=count {
                        let spaces = slots(&rows, step, n);
                        let (lines, rest) = pack(dc, remaining, &spaces, true);
                        if !lines.is_empty()
                            && lines.len() == n
                            && best.as_ref().is_none_or(|(old, _)| rest.len() < old.len())
                        {
                            best = Some((rest, lines));
                            if rest.is_empty() {
                                break;
                            }
                        }
                    }
                    let (rest, lines) = best.take()?;
                    pages.push(lines);
                    remaining = rest;
                }
                Some(pages)
            })
        });
        if let Some(pages) = fit {
            return Some(Plan {
                pages,
                size,
                average,
                bold,
                rotated,
            });
        }
    }
    None
}

pub(super) fn paint(
    dc: HDC,
    cap: &Caption,
    face: Face,
    canvas: &Canvas,
    reserved: &[Area],
) -> Option<Area> {
    let mut cache = canvas.typeset.borrow_mut();
    let entry = cache
        .0
        .entry(cap.ink)
        .or_insert_with(|| (face, cap.text.clone(), plan(dc, cap, face, canvas)));
    if entry.0 != face || entry.1 != cap.text {
        *entry = (face, cap.text.clone(), plan(dc, cap, face, canvas));
    }
    let plan = entry.2.as_ref()?;
    let a = cap.ink;
    let mut bounds = a;
    for line in plan.pages.iter().flatten() {
        let r = line.area;
        let physical = if plan.rotated {
            Area {
                x: a.right() - r.bottom(),
                y: a.y + r.x,
                w: r.h,
                h: r.w,
            }
        } else {
            r
        };
        if reserved.iter().any(|area| area.overlaps(physical)) {
            return None;
        }
        bounds = bounds.union(physical);
    }
    let lines = &plan.pages[canvas.part.get().min(plan.pages.len() - 1)];
    let save = unsafe { SaveDC(dc) };
    if save == 0 {
        return None;
    }
    let light = canvas.erase(dc, cap).unwrap_or(!cap.dark);
    if plan.rotated {
        let transform = XFORM {
            eM11: 0.,
            eM12: 1.,
            eM21: -1.,
            eM22: 0.,
            eDx: a.right() as f32,
            eDy: a.y as f32,
        };
        unsafe {
            if SetGraphicsMode(dc, GM_ADVANCED) == 0 || SetWorldTransform(dc, &transform) == 0 {
                RestoreDC(dc, save);
                return None;
            }
        }
    }
    canvas.parts.set(canvas.parts.get().max(plan.pages.len()));
    sized_font(dc, face, plan.size, plan.bold, plan.average, || unsafe {
        for line in lines {
            let r = line.area;
            let value = wide(&line.text);
            for (dx, dy) in [
                (-1, -1),
                (0, -1),
                (1, -1),
                (-1, 0),
                (1, 0),
                (-1, 1),
                (0, 1),
                (1, 1),
                (0, 0),
            ] {
                let ink = (dx, dy) == (0, 0);
                SetTextColor(dc, if light == ink { 0x101010 } else { 0xffffff });
                let mut at = rect(r.x + dx, r.y + dy, r.w + 1, r.h);
                DrawTextW(
                    dc,
                    value.as_ptr(),
                    -1,
                    &mut at,
                    DT_SINGLELINE | DT_NOPREFIX | DT_CENTER,
                );
            }
        }
    });
    unsafe {
        RestoreDC(dc, save);
    }
    Some(bounds)
}

#[test]
fn long_dialogue_keeps_every_letter_inside_the_original_box() {
    let dc = unsafe { CreateCompatibleDC(null_mut()) };
    for ellipse in [false, true] {
        let inside = |x: i32, y: i32| {
            if ellipse {
                (x - 122).pow(2) * 4 + (y - 74).pow(2) < 72 * 72
            } else {
                (86..159).contains(&x) && (15..134).contains(&y)
            }
        };
        let mut data = vec![0; 200 * 150 * 4];
        for y in 0..150 {
            for x in 0..200 {
                if inside(x, y) {
                    let start = (y * 200 + x) as usize * 4;
                    data[start..start + 3].fill(255);
                }
            }
        }
        let source = Canvas::new(&Frame::from_pixels(200, 150, &data, true));
        let cap=Caption{ink:Area{x:116,y:41,w:13,h:67},rect:Area{x:23,y:19,w:125,h:110},style:Style::Bubble,dark:false,
            text:"Пожалуйста, подожди меня у ворот. Я обязательно вернусь, когда закончу все свои дела.".into()};
        for face in Face::ALL {
            let fit = plan(dc, &cap, face, &source).unwrap();
            assert!(fit.size >= 13 && fit.pages.len() > 1);
            let mut read = String::new();
            for line in fit.pages.iter().flatten() {
                if read.ends_with('-') {
                    read.pop();
                } else if !read.is_empty() {
                    read.push(' ');
                }
                read.push_str(&line.text);
                let a = line.area;
                for x in [a.x - 1, a.right() + 1] {
                    for y in [a.y - 1, a.bottom()] {
                        assert!(inside(x, y), "{x},{y} {a:?}");
                    }
                }
            }
            assert_eq!(read, cap.text);
        }
    }
    unsafe {
        DeleteDC(dc);
    }
}
