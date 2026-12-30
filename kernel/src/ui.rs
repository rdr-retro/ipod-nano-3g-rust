//! The desktop: what colour every pixel has. No hardware access, so it can
//! also be compiled and checked on a PC.

use crate::battery::Battery;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}
pub const SCREEN: Rect = Rect { x: 0, y: 0, w: 320, h: 240 };

const BAR_HEIGHT: i32 = 20;

/// Battery icon: outline, then a terminal 2 pixels wide on its right.
pub const BATTERY: Rect = Rect { x: 287, y: 4, w: 27, h: 12 };
const BODY: i32 = 25;
/// Width of the charge level when full: 2 pixels of margin on each side.
const FULL: i32 = BODY - 4;

const BLACK: u16 = 0x0000;
const WHITE: u16 = 0xFFFF;
const GREEN: u16 = 0x3666;
const RED: u16 = 0xF9C6;
const BAR: u16 = 0x2124;
const LINE: u16 = 0x4A69;

/// Lightning bolt, 7 x 8, drawn over the battery while charging.
static BOLT: [u8; 8] = [
    0b0000110, 0b0001100, 0b0011000, 0b0111111, 0b1111110, 0b0001100, 0b0011000, 0b0110000,
];

/// `None` when the battery could not be read: the icon is empty.
pub fn pixel(battery: Option<Battery>, x: i32, y: i32) -> u16 {
    if y >= BAR_HEIGHT {
        return BLACK;
    }
    if y == BAR_HEIGHT - 1 {
        return LINE;
    }
    battery_pixel(battery, x - BATTERY.x, y - BATTERY.y).unwrap_or(BAR)
}

fn battery_pixel(battery: Option<Battery>, x: i32, y: i32) -> Option<u16> {
    let bottom = BATTERY.h - 1;
    if x < 0 || x >= BATTERY.w || y < 0 || y > bottom {
        return None;
    }
    if x >= BODY {
        return (4..=bottom - 4).contains(&y).then_some(WHITE);
    }
    let (edge_x, edge_y) = (x == 0 || x == BODY - 1, y == 0 || y == bottom);
    if edge_x && edge_y {
        return None; // rounded corners
    }
    if edge_x || edge_y {
        return Some(WHITE);
    }
    let Battery { percent, charging } = battery?;
    if charging {
        let (bx, by) = (x - 9, y - 2);
        if (0..7).contains(&bx) && (0..8).contains(&by) && BOLT[by as usize] >> (6 - bx) & 1 != 0 {
            return Some(WHITE);
        }
    }
    // Always at least one pixel, so that it does not look unreadable.
    let level = (percent as i32 * FULL / 100).max(1);
    let inside = (2..2 + level).contains(&x) && (2..=bottom - 2).contains(&y);
    inside.then_some(if percent <= 20 && !charging { RED } else { GREEN })
}
