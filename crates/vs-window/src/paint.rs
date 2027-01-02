//! A picture in memory and what can be drawn into it.

use ab_glyph::{Font, FontVec, PxScale, ScaleFont};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub type Colour = u32;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Area {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w: w.max(0.0), h: h.max(0.0) }
    }

    pub fn has(&self, p: (f32, f32)) -> bool {
        p.0 >= self.x && p.1 >= self.y && p.0 < self.x + self.w && p.1 < self.y + self.h
    }

    /// The part that both share.
    pub fn within(&self, o: Self) -> Self {
        let (x, y) = (self.x.max(o.x), self.y.max(o.y));
        Self::new(x, y, (self.x + self.w).min(o.x + o.w) - x, (self.y + self.h).min(o.y + o.h) - y)
    }

    pub fn shrink(&self, x: f32, y: f32) -> Self {
        Self::new(self.x + x, self.y + y, self.w - 2.0 * x, self.h - 2.0 * y)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Face {
    Text,
    Bold,
    Code,
}

struct Glyph {
    left: i32,
    top: i32,
    width: usize,
    cover: Vec<u8>,
    step: f32,
}

/// The fonts of the computer, so none has to be shipped.
pub struct Fonts {
    faces: [FontVec; 3],
    seen: HashMap<(Face, u32, char), Glyph>,
}

impl Fonts {
    pub fn find() -> Option<Self> {
        let text = first(&["segoeui.ttf", "DejaVuSans.ttf", "LiberationSans-Regular.ttf", "NotoSans-Regular.ttf", "Ubuntu-R.ttf", "Cantarell-Regular.otf", "FreeSans.ttf"])?;
        let bold = first(&["segoeuib.ttf", "DejaVuSans-Bold.ttf", "LiberationSans-Bold.ttf", "NotoSans-Bold.ttf", "Ubuntu-B.ttf", "FreeSansBold.ttf"]);
        let code = first(&["consola.ttf", "DejaVuSansMono.ttf", "LiberationMono-Regular.ttf", "NotoSansMono-Regular.ttf", "UbuntuMono-R.ttf", "FreeMono.ttf"]);
        let read = |p: &Path| FontVec::try_from_vec(std::fs::read(p).ok()?).ok();
        let faces = [read(&text)?, read(bold.as_deref().unwrap_or(&text))?, read(code.as_deref().unwrap_or(&text))?];
        Some(Self { faces, seen: HashMap::new() })
    }

    fn glyph(&mut self, face: Face, size: f32, c: char) -> &Glyph {
        let faces = &self.faces;
        self.seen.entry((face, size.to_bits(), c)).or_insert_with(|| {
            let mut font = &faces[face as usize];
            if font.glyph_id(c).0 == 0 && faces[0].glyph_id(c).0 != 0 {
                font = &faces[0];
            }
            let scale = font.pt_to_px_scale(size * 0.75).unwrap_or(PxScale::from(size));
            let id = font.glyph_id(c);
            let step = font.as_scaled(scale).h_advance(id);
            let none = Glyph { left: 0, top: 0, width: 0, cover: Vec::new(), step };
            let Some(o) = font.outline_glyph(id.with_scale(scale)) else { return none };
            let b = o.px_bounds();
            let (width, high) = (b.width() as usize, b.height() as usize);
            let mut cover = vec![0; width * high];
            o.draw(|x, y, v| {
                if let Some(p) = cover.get_mut(y as usize * width + x as usize) {
                    *p = (v * 255.0) as u8;
                }
            });
            Glyph { left: b.min.x as i32, top: b.min.y as i32, width, cover, step }
        })
    }

    pub fn width(&mut self, face: Face, size: f32, text: &str) -> f32 {
        text.chars().map(|c| self.glyph(face, size, c).step).sum()
    }
}

/// The first of these files that some font folder has.
fn first(names: &[&str]) -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let mut folders = vec![PathBuf::from("/usr/share/fonts"), "/usr/local/share/fonts".into()];
    folders.extend(std::env::var_os("WINDIR").map(|w| PathBuf::from(w).join("Fonts")));
    folders.extend(home.into_iter().flat_map(|h| [h.join(".local/share/fonts"), h.join(".fonts")]));
    let mut best: Option<(usize, PathBuf)> = None;
    while let Some(f) = folders.pop() {
        if let Some(n) = names.iter().position(|n| f.join(n).is_file()).filter(|n| best.as_ref().is_none_or(|b| *n < b.0)) {
            best = Some((n, f.join(names[n])));
        }
        // The folder of Windows has no folders inside, and thousands of files.
        if !cfg!(windows) {
            folders.extend(std::fs::read_dir(&f).into_iter().flatten().filter_map(|e| e.ok().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.path())));
        }
    }
    best.map(|b| b.1)
}

pub fn mix(a: Colour, b: Colour, part: f32) -> Colour {
    let p = (part.clamp(0.0, 1.0) * 256.0) as u32;
    let one = |s: u32| (((a >> s & 255) * (256 - p) + (b >> s & 255) * p) >> 8) << s;
    one(16) | one(8) | one(0)
}

pub struct Canvas<'a> {
    pub dots: &'a mut [u32],
    pub w: usize,
    pub h: usize,
    pub clip: Area,
}

impl<'a> Canvas<'a> {
    pub fn new(dots: &'a mut [u32], w: usize, h: usize) -> Self {
        Self { dots, w, h, clip: Area::new(0.0, 0.0, w as f32, h as f32) }
    }

    /// The dots of an area that are inside the picture and the clip.
    fn span(&self, a: Area) -> (std::ops::Range<usize>, std::ops::Range<usize>) {
        let c = self.clip;
        let range = |lo: f32, hi: f32, clo: f32, chi: f32, max: usize| (lo.max(clo).floor().max(0.0) as usize).min(max)..(hi.min(chi).ceil().max(0.0) as usize).min(max);
        (range(a.x, a.x + a.w, c.x, c.x + c.w, self.w), range(a.y, a.y + a.h, c.y, c.y + c.h, self.h))
    }

    /// A box with round corners.
    pub fn round(&mut self, a: Area, r: f32, c: Colour) {
        let (xs, ys) = self.span(a);
        let r = r.min(a.w / 2.0).min(a.h / 2.0);
        let (mx, my) = (a.x + a.w / 2.0, a.y + a.h / 2.0);
        let lo = ((a.x + r).ceil().max(0.0) as usize).clamp(xs.start, xs.end.max(xs.start));
        let flat = lo..((a.x + a.w - r).floor().max(0.0) as usize).clamp(lo, xs.end.max(lo));
        for y in ys {
            let dy = (y as f32 + 0.5 - my).abs() - (a.h / 2.0 - r);
            // Between the corners all dots are alike.
            let level = if dy <= r - 0.5 { flat.clone() } else { xs.start..xs.start };
            let row = y * self.w;
            self.dots[row + level.start..row + level.end].fill(c);
            for x in (xs.start..level.start).chain(level.end..xs.end) {
                let dx = (x as f32 + 0.5 - mx).abs() - (a.w / 2.0 - r);
                let far = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - r;
                let cover = 0.5 - far;
                if cover > 0.0 {
                    let d = &mut self.dots[y * self.w + x];
                    *d = if cover >= 1.0 { c } else { mix(*d, c, cover) };
                }
            }
        }
    }

    /// Makes everything darker.
    pub fn shade(&mut self, part: f32) {
        self.dots.iter_mut().for_each(|d| *d = mix(*d, 0, part));
    }

    pub fn fill(&mut self, a: Area, c: Colour) {
        self.round(a, 0.0, c);
    }

    /// Writes from `x`, with the baseline at `y`. Returns where the text ends.
    pub fn text(&mut self, f: &mut Fonts, face: Face, size: f32, at: (f32, f32), c: Colour, text: &str) -> f32 {
        let (mut x, y) = at;
        let (cx, cy) = (self.clip.x as i32..(self.clip.x + self.clip.w) as i32, self.clip.y as i32..(self.clip.y + self.clip.h) as i32);
        for ch in text.chars() {
            let g = f.glyph(face, size, ch);
            let (left, top) = (x.round() as i32 + g.left, y.round() as i32 + g.top);
            for (i, v) in g.cover.iter().enumerate().filter(|v| *v.1 > 0) {
                let (px, py) = (left + (i % g.width) as i32, top + (i / g.width) as i32);
                if cx.contains(&px) && cy.contains(&py) && (px as usize) < self.w && (py as usize) < self.h {
                    let d = &mut self.dots[py as usize * self.w + px as usize];
                    *d = mix(*d, c, *v as f32 / 255.0);
                }
            }
            x += g.step;
        }
        x
    }

    /// A line through points from left to right, with a wash below it down to `floor`.
    pub fn curve(&mut self, points: &[(f32, f32)], floor: f32, thick: f32, c: Colour, wash: f32) {
        let (Some(first), Some(last)) = (points.first(), points.last()) else { return };
        let a = Area::new(first.0 - thick, 0.0, last.0 - first.0 + 2.0 * thick, self.h as f32);
        let (xs, ys) = self.span(a);
        let mut from = 0;
        for x in xs {
            let px = x as f32 + 0.5;
            while from + 2 < points.len() && points[from + 1].0 < px - thick {
                from += 1;
            }
            let near: Vec<_> = points[from..].windows(2).take_while(|s| s[0].0 <= px + thick).collect();
            // Where the line is in this column.
            let level = near.iter().find(|s| s[0].0 <= px && px <= s[1].0).map(|s| s[0].1 + (s[1].1 - s[0].1) * ((px - s[0].0) / (s[1].0 - s[0].0).max(0.001)));
            for y in ys.clone() {
                let py = y as f32 + 0.5;
                let far = near.iter().map(|s| away((px, py), s[0], s[1])).fold(f32::MAX, f32::min);
                let line = (thick / 2.0 + 0.5 - far).clamp(0.0, 1.0);
                let under = level.is_some_and(|l| py > l && py < floor);
                if line > 0.0 || under {
                    let d = &mut self.dots[y * self.w + x];
                    if under {
                        *d = mix(*d, c, wash);
                    }
                    *d = mix(*d, c, line);
                }
            }
        }
    }

    /// A square picture of `side` dots, made smaller or larger.
    pub fn picture(&mut self, rgba: &[u8], side: usize, a: Area) {
        let (xs, ys) = self.span(a);
        let step = side as f32 / a.w;
        for y in ys {
            for x in xs.clone() {
                let (sx, sy) = ((x as f32 - a.x) * step, (y as f32 - a.y) * step);
                let (mut sum, mut n) = ([0.0f32; 4], 0.0);
                for v in sy as usize..((sy + step).ceil() as usize).min(side) {
                    for u in sx as usize..((sx + step).ceil() as usize).min(side) {
                        let p = &rgba[(v * side + u) * 4..][..4];
                        let o = p[3] as f32 / 255.0;
                        (0..3).for_each(|i| sum[i] += p[i] as f32 * o);
                        (sum[3], n) = (sum[3] + o, n + 1.0);
                    }
                }
                if sum[3] > 0.0 {
                    let c = (0..3).fold(0, |c, i| c << 8 | (sum[i] / sum[3]) as u32);
                    let d = &mut self.dots[y * self.w + x];
                    *d = mix(*d, c, sum[3] / n);
                }
            }
        }
    }
}

/// How far a point is from a piece of line.
fn away(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / (dx * dx + dy * dy).max(1e-6)).clamp(0.0, 1.0);
    (p.0 - a.0 - t * dx).hypot(p.1 - a.1 - t * dy)
}
