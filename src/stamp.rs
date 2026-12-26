use crate::regions::Area;
use std::hash::{DefaultHasher, Hasher};

const TILE: usize = 16;
pub struct Stamp {
    w: usize,
    h: usize,
    tiles: Vec<u64>,
}

impl Stamp {
    pub fn new(w: usize, h: usize, pixels: &[u8]) -> Self {
        let mut tiles = Vec::with_capacity(w.div_ceil(TILE) * h.div_ceil(TILE));
        for rows in pixels.chunks(w * TILE * 4) {
            for x in (0..w).step_by(TILE) {
                let end = (x + TILE).min(w);
                let mut hash = DefaultHasher::new();
                for row in rows.chunks_exact(w * 4) {
                    hash.write(&row[x * 4..end * 4]);
                }
                tiles.push(hash.finish());
            }
        }
        Self { w, h, tiles }
    }

    pub fn matches(&self, other: &Self, mut protected: impl Iterator<Item = Area>) -> bool {
        if self.w != other.w || self.h != other.h {
            return false;
        }
        let cols = self.w.div_ceil(TILE);
        let mut changed = None::<Area>;
        let mut count = 0;
        for (i, (a, b)) in self.tiles.iter().zip(&other.tiles).enumerate() {
            if a == b {
                continue;
            }
            count += 1;
            if count > 24 || count * 100 > self.tiles.len() {
                return false;
            }
            let tile = Area {
                x: (i % cols * TILE) as i32,
                y: (i / cols * TILE) as i32,
                w: TILE as i32,
                h: TILE as i32,
            };
            let area = changed.map_or(tile, |r| r.union(tile));
            if area.w > 96 || area.h > 96 {
                return false;
            }
            changed = Some(area);
        }
        changed.is_none_or(|area| !protected.any(|a| area.overlaps(a)))
    }
}

#[test]
fn small_animation_is_tolerated_only_outside_dialogue() {
    let mut px = vec![0u8; 512 * 256 * 4];
    let page = Stamp::new(512, 256, &px);
    px[0] = 1;
    let animation = Stamp::new(512, 256, &px);
    let text = Area {
        x: 160,
        y: 95,
        w: 30,
        h: 60,
    };
    assert!(page.matches(&animation, [text].into_iter()));
    px[(96 * 512 + 164) * 4] = 255;
    assert!(!animation.matches(&Stamp::new(512, 256, &px), [text].into_iter()));
    assert!(!page.matches(&Stamp::new(512, 256, &px), std::iter::empty()));
}
