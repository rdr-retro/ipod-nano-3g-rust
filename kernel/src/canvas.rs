//! Drawing into a 320 x 240 RGB565 image in memory, limited to one area.

use crate::font;
use crate::ui::Rect;

pub const WIDTH: i32 = 320;
pub const HEIGHT: i32 = 240;
pub const PIXELS: usize = (WIDTH * HEIGHT) as usize;

/// `part` / 32 of `b` over `a`. The three colours are worked out at once.
fn mix(a: u16, b: u16, part: u32) -> u16 {
    let apart = |c: u16| (c as u32 | (c as u32) << 16) & 0x07E0_F81F;
    let both = (apart(a) * (32 - part) + apart(b) * part) >> 5 & 0x07E0_F81F;
    (both | both >> 16) as u16
}

pub struct Canvas<'a> {
    pixels: &'a mut [u16; PIXELS],
    clip: Rect,
}

impl<'a> Canvas<'a> {
    /// Nothing outside `clip` is touched. `clip` must be inside the image.
    pub fn new(pixels: &'a mut [u16; PIXELS], clip: Rect) -> Self {
        Canvas { pixels, clip }
    }

    /// The part of `r` that can be drawn: x and y ranges, maybe empty.
    fn visible(&self, r: Rect) -> (i32, i32, i32, i32) {
        let c = self.clip;
        (r.x.max(c.x), (r.x + r.w).min(c.x + c.w), r.y.max(c.y), (r.y + r.h).min(c.y + c.h))
    }

    fn row(&mut self, x0: i32, x1: i32, y: i32, color: u16) {
        if x0 < x1 {
            let start = (y * WIDTH) as usize;
            if let Some(row) = self.pixels.get_mut(start + x0 as usize..start + x1 as usize) {
                row.fill(color);
            }
        }
    }

    pub fn fill(&mut self, r: Rect, color: u16) {
        let (x0, x1, y0, y1) = self.visible(r);
        for y in y0..y1 {
            self.row(x0, x1, y, color);
        }
    }

    /// One pixel of each colour, in turns, like a chessboard.
    pub fn dots(&mut self, r: Rect, a: u16, b: u16) {
        let (x0, x1, y0, y1) = self.visible(r);
        for y in y0..y1 {
            if let Some(row) = self.pixels.get_mut((y * WIDTH + x0) as usize..(y * WIDTH + x1.max(x0)) as usize) {
                row.iter_mut().zip(x0 + y..).for_each(|(pixel, i)| *pixel = if i & 1 == 0 { a } else { b });
            }
        }
    }

    /// Paints the pixels of `r` for which `ink` is true. It gets coordinates
    /// relative to the corner of `r`.
    pub fn shape(&mut self, r: Rect, color: u16, ink: impl Fn(i32, i32) -> bool) {
        let (x0, x1, y0, y1) = self.visible(r);
        for y in y0..y1 {
            for x in x0..x1 {
                if ink(x - r.x, y - r.y) {
                    self.row(x, x + 1, y, color);
                }
            }
        }
    }

    /// A bar with round ends. Only the ends take some work.
    pub fn round_bar(&mut self, r: Rect, color: u16) {
        let end = r.h / 2;
        self.fill(Rect { x: r.x + end, w: r.w - 2 * end, ..r }, color);
        // In eighths of a pixel, from the centre of each end
        let inside = |x: i32, y: i32| {
            let (dx, dy) = (2 * x + 1, 2 * y + 1 - 4 * r.h);
            dx * dx + dy * dy <= 16 * r.h * r.h
        };
        self.soft_shape(Rect { w: end, ..r }, color, |x, y| inside(x - 4 * end, y));
        self.soft_shape(Rect { x: r.x + r.w - end, w: end, ..r }, color, |x, y| inside(x, y));
    }

    /// Like shape(), with soft edges and little work: `ink` gets halves of a
    /// pixel, and is only asked more than once where there is an edge.
    pub fn half_shape(&mut self, r: Rect, color: u16, ink: impl Fn(i32, i32) -> bool) {
        let (x0, x1, y0, y1) = self.visible(r);
        for y in y0..y1 {
            let v = 2 * (y - r.y);
            let side = |x: i32| (ink(2 * (x - r.x), v), ink(2 * (x - r.x), v + 2));
            let mut left = side(x0);
            for x in x0..x1 {
                let right = side(x + 1);
                let u = 2 * (x - r.x);
                let part = match (left.0, left.1, right.0, right.1) {
                    (true, true, true, true) => 32,
                    (false, false, false, false) => 0,
                    corners => {
                        let inside = [(1, 1), (1, 0), (0, 1)].into_iter().filter(|&(i, j)| ink(u + i, v + j)).count();
                        8 * (inside as u32 + corners.0 as u32)
                    }
                };
                left = right;
                if part > 0 && let Some(pixel) = self.pixels.get_mut((y * WIDTH + x) as usize) {
                    *pixel = mix(*pixel, color, part);
                }
            }
        }
    }

    /// Like shape(), with soft edges: `ink` gets quarters of a pixel. It is
    /// asked 16 times for each one, so only for small things.
    pub fn soft_shape(&mut self, r: Rect, color: u16, ink: impl Fn(i32, i32) -> bool) {
        let (x0, x1, y0, y1) = self.visible(r);
        for y in y0..y1 {
            for x in x0..x1 {
                let (left, top) = (4 * (x - r.x), 4 * (y - r.y));
                let part = (0..16).filter(|i| ink(left + i % 4, top + i / 4)).count() as u32;
                if let Some(pixel) = self.pixels.get_mut((y * WIDTH + x) as usize) {
                    *pixel = mix(*pixel, color, 2 * part);
                }
            }
        }
    }

    pub fn text(&mut self, text: &[u8], mut x: i32, y: i32, color: u16) {
        for &c in text {
            let glyph = font::glyph(c);
            let (left, top, w, h) = glyph.place();
            let r = Rect { x: x + left, y: y + top, w, h };
            let (x0, x1, y0, y1) = self.visible(r);
            for py in y0..y1 {
                for px in x0..x1 {
                    let ink = glyph.ink(px - r.x, py - r.y);
                    if ink > 0 && let Some(pixel) = self.pixels.get_mut((py * WIDTH + px) as usize) {
                        *pixel = if ink == 15 { color } else { mix(*pixel, color, 2 * ink + 1) };
                    }
                }
            }
            x += glyph.width();
        }
    }

    /// Text centred on the screen.
    pub fn centred(&mut self, text: &[u8], y: i32, color: u16) {
        self.text(text, (WIDTH - font::width(text)) / 2, y, color);
    }
}
