//! Test screen: state, and the colour of every pixel. No hardware access,
//! so it can also be compiled and checked on a PC.

use crate::font;
use crate::wheel::{self, Buttons, Event, RightFix};

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}
const fn rect(x: i32, y: i32, w: i32, h: i32) -> Rect {
    Rect { x, y, w, h }
}
pub const SCREEN: Rect = rect(0, 0, 320, 240);

const MAX: i32 = 100;
const CLICKS_PER_STEP: i32 = 3;
const SEEN_MAX: usize = 10;
const SEEN_PER_LINE: usize = 5;

#[derive(Clone, Copy, PartialEq)]
pub struct State {
    pub buttons: Buttons,
    /// Finger position, 0..96 clockwise.
    pub finger: Option<u8>,
    pub value: i32,
    pub hold: bool,
    pub raw: u32,
    pub packets: u32,
    /// Every distinct kind of packet received so far, 0 = free slot.
    pub seen: [u32; SEEN_MAX],
    pub panel: u32,
    residue: i32,
    right_fix: RightFix,
}

impl State {
    pub fn new() -> Self {
        State {
            buttons: Buttons(0),
            finger: None,
            value: 50,
            hold: false,
            raw: 0,
            packets: 0,
            seen: [0; SEEN_MAX],
            panel: 0,
            residue: 0,
            right_fix: RightFix::new(),
        }
    }

    pub fn packet(&mut self, raw: u32) {
        self.raw = raw;
        self.packets = (self.packets + 1) & 0xFFFF;
        self.remember(raw);
        let (buttons, finger) = match wheel::decode(raw) {
            Some(Event::Change(buttons, finger)) => (buttons, finger),
            Some(Event::Answer(buttons)) => (buttons, self.finger),
            None => return,
        };
        let buttons = self.right_fix.apply(raw, buttons);

        if let (Some(old), Some(new)) = (self.finger, finger) {
            self.residue += wheel::delta(old, new);
            self.value += self.residue / CLICKS_PER_STEP;
            self.residue %= CLICKS_PER_STEP;
        } else {
            self.residue = 0;
        }
        let pressed = Buttons(buttons.0 & !self.buttons.0);
        if pressed.has(Buttons::RIGHT) {
            self.value += 1;
        }
        if pressed.has(Buttons::LEFT) {
            self.value -= 1;
        }
        if pressed.has(Buttons::SELECT) {
            self.value = 50;
        }
        self.value = self.value.clamp(0, MAX);
        self.buttons = buttons;
        self.finger = finger;
    }

    fn remember(&mut self, raw: u32) {
        // Ignore the finger in ordinary packets: only the buttons matter.
        let kind = if raw & 0x8000_00FF == 0x8000_001A { raw & 0x8000_FFFF } else { raw };
        for slot in &mut self.seen {
            if *slot == kind {
                return;
            }
            if *slot == 0 {
                *slot = kind;
                return;
            }
        }
    }

    pub fn set_hold(&mut self, hold: bool) {
        self.hold = hold;
        self.buttons = Buttons(0);
        self.finger = None;
        self.residue = 0;
        self.right_fix = RightFix::new();
    }
}

// ---- Layout ----

const CX: i32 = 105;
const CY: i32 = 105;
const R_OUT: i32 = 95;
const R_IN: i32 = 36;
const R_SELECT: i32 = 31;
const R_DOT: i32 = 8;

const NUMBER: Rect = rect(217, 60, 90, 35);
const BAR: Rect = rect(212, 110, 100, 12);
const HOLD: Rect = rect(212, 150, 100, 14);
const DEBUG: Rect = rect(10, 210, 300, 7);
const SEEN: Rect = rect(10, 220, 300, 17); // two lines, 10 pixels apart

const BUTTON_AREAS: [(u8, Rect); 5] = [
    (Buttons::MENU, rect(CX - 68, CY - 95, 137, 80)),
    (Buttons::PLAY, rect(CX - 68, CY + 16, 137, 80)),
    (Buttons::LEFT, rect(CX - 95, CY - 68, 80, 137)),
    (Buttons::RIGHT, rect(CX + 16, CY - 68, 80, 137)),
    (Buttons::SELECT, rect(CX - 31, CY - 31, 63, 63)),
];

const BLACK: u16 = 0x0000;
const WHITE: u16 = 0xFFFF;
const ORANGE: u16 = 0xFC00;
const RED: u16 = 0xF800;
const DARK: u16 = 0x2945;
const GREY: u16 = 0x8410;

/// 65 * sin(2 pi k / 96)
#[rustfmt::skip]
static SIN: [i8; 96] = [0, 4, 8, 13, 17, 21, 25, 29, 32, 36, 40, 43, 46, 49, 52, 54, 56, 58, 60, 62, 63, 64, 64, 65, 65, 65, 64, 64, 63, 62, 60, 58, 56, 54, 52, 49, 46, 43, 40, 36, 32, 29, 25, 21, 17, 13, 8, 4, 0, -4, -8, -13, -17, -21, -25, -29, -32, -36, -40, -43, -46, -49, -52, -54, -56, -58, -60, -62, -63, -64, -64, -65, -65, -65, -64, -64, -63, -62, -60, -58, -56, -54, -52, -49, -46, -43, -40, -36, -33, -29, -25, -21, -17, -13, -8, -4];

fn dot(finger: u8) -> (i32, i32) {
    let k = finger as usize % 96;
    (CX + SIN[k] as i32, CY - SIN[(k + 24) % 96] as i32)
}
fn dot_area(finger: Option<u8>) -> Option<Rect> {
    let (x, y) = dot(finger?);
    let d = 2 * R_DOT + 1;
    Some(rect(x - R_DOT, y - R_DOT, d, d))
}

/// What has to be redrawn to go from `old` to `new`.
pub fn changes(old: &State, new: &State) -> [Option<Rect>; 12] {
    let mut out = [None; 12];
    for (slot, (button, area)) in out.iter_mut().zip(BUTTON_AREAS) {
        if old.buttons.has(button) != new.buttons.has(button) {
            *slot = Some(area);
        }
    }
    if old.finger != new.finger {
        out[5] = dot_area(old.finger);
        out[6] = dot_area(new.finger);
    }
    if old.value != new.value {
        out[7] = Some(NUMBER);
        out[8] = Some(BAR);
    }
    if old.hold != new.hold {
        out[9] = Some(HOLD);
    }
    // The packet count alone is not worth a redraw on every packet.
    if old.raw != new.raw {
        out[10] = Some(DEBUG);
    }
    if old.seen != new.seen {
        out[11] = Some(SEEN);
    }
    out
}

// ---- Drawing ----

fn inside(r: Rect, x: i32, y: i32) -> bool {
    x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h
}

/// Is (x, y) a lit pixel of `text`, whose top left corner is (left, top)?
fn lit(text: &[u8], left: i32, top: i32, scale: i32, x: i32, y: i32) -> bool {
    let cell = font::ADVANCE * scale;
    let (dx, dy) = (x - left, y - top);
    dx >= 0
        && dy >= 0
        && dy < font::HEIGHT * scale
        && dx < cell * text.len() as i32
        && font::pixel(text[(dx / cell) as usize], dx % cell / scale, dy / scale)
}

fn digits(mut n: u32) -> [u8; 3] {
    let mut out = *b"   ";
    for (i, c) in out.iter_mut().enumerate().rev() {
        if n != 0 || i == 2 {
            *c = b'0' + (n % 10) as u8;
        }
        n /= 10;
    }
    out
}

fn put_hex(out: &mut [u8], n: u32) {
    let len = out.len();
    for (i, c) in out.iter_mut().enumerate() {
        *c = b"0123456789ABCDEF"[(n >> (4 * (len - 1 - i)) & 15) as usize];
    }
}

fn wheel_pixel(s: &State, x: i32, y: i32) -> u16 {
    let (dx, dy) = (x - CX, y - CY);
    let d2 = dx * dx + dy * dy;
    if let Some(finger) = s.finger {
        let (fx, fy) = dot(finger);
        if (x - fx) * (x - fx) + (y - fy) * (y - fy) <= R_DOT * R_DOT {
            return WHITE;
        }
    }
    let (button, label, left, top) = if d2 <= R_SELECT * R_SELECT {
        (Buttons::SELECT, &b"OK"[..], CX - 11, CY - 6)
    } else if d2 < R_IN * R_IN || d2 > R_OUT * R_OUT {
        return BLACK;
    } else if dx.abs() <= dy.abs() {
        if dy < 0 {
            (Buttons::MENU, &b"MENU"[..], CX - 23, CY - 85)
        } else {
            (Buttons::PLAY, &b"PLAY"[..], CX - 23, CY + 71)
        }
    } else if dx < 0 {
        (Buttons::LEFT, &b"<<"[..], CX - 88, CY - 6)
    } else {
        (Buttons::RIGHT, &b">>"[..], CX + 66, CY - 6)
    };
    let pressed = s.buttons.has(button);
    match (lit(label, left, top, 2, x, y), pressed) {
        (true, false) => WHITE,
        (true, true) => BLACK,
        (false, true) => ORANGE,
        (false, false) => DARK,
    }
}

fn debug_pixel(s: &State, x: i32, y: i32) -> u16 {
    let i = (x - DEBUG.x) / font::ADVANCE;
    let mut text = *b"RX 00000000 N 0000 LCD 00000000";
    if i < 11 {
        put_hex(&mut text[3..11], s.raw);
    } else if i < 18 {
        put_hex(&mut text[14..18], s.packets);
    } else {
        put_hex(&mut text[23..31], s.panel);
    }
    if lit(&text, DEBUG.x, DEBUG.y, 1, x, y) { GREY } else { BLACK }
}

fn seen_pixel(s: &State, x: i32, y: i32) -> u16 {
    let line = (y - SEEN.y) / 10;
    let column = (x - SEEN.x) / (9 * font::ADVANCE);
    if column >= SEEN_PER_LINE as i32 {
        return BLACK;
    }
    let kind = s.seen[line as usize * SEEN_PER_LINE + column as usize];
    if kind == 0 {
        return BLACK;
    }
    let mut text = [0; 8];
    put_hex(&mut text, kind);
    let left = SEEN.x + column * 9 * font::ADVANCE;
    if lit(&text, left, SEEN.y + line * 10, 1, x, y) { WHITE } else { BLACK }
}

pub fn pixel(s: &State, x: i32, y: i32) -> u16 {
    let on = |lit: bool, color: u16| if lit { color } else { BLACK };
    if x < 205 && y < 205 {
        wheel_pixel(s, x, y)
    } else if inside(NUMBER, x, y) {
        on(lit(&digits(s.value as u32), NUMBER.x, NUMBER.y, 5, x, y), WHITE)
    } else if inside(BAR, x, y) {
        if x - BAR.x < s.value { ORANGE } else { DARK }
    } else if inside(HOLD, x, y) {
        on(s.hold && lit(b"HOLD", HOLD.x + 27, HOLD.y, 2, x, y), RED)
    } else if inside(DEBUG, x, y) {
        debug_pixel(s, x, y)
    } else if inside(SEEN, x, y) {
        seen_pixel(s, x, y)
    } else {
        BLACK
    }
}
