//! Click wheel controller. It delivers 32-bit packets with the buttons and
//! the finger position; we poll its interrupt flags instead of using the VIC.

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Buttons(pub u8);

impl Buttons {
    pub const SELECT: u8 = 1 << 0;
    pub const RIGHT: u8 = 1 << 1;
    #[allow(dead_code)]
    pub const LEFT: u8 = 1 << 2;
    #[allow(dead_code)]
    pub const PLAY: u8 = 1 << 3;
    pub const MENU: u8 = 1 << 4;

    pub fn has(self, button: u8) -> bool {
        self.0 & button != 0
    }
}

pub enum Event {
    /// Sent by the wheel on every change. Finger: 0..96, increasing clockwise.
    Change(Buttons, Option<u8>),
    /// Answer to `ask()`. It says nothing about the finger.
    Answer(Buttons),
}

const POSITIONS: i32 = 96;

pub fn decode(raw: u32) -> Option<Event> {
    if raw & 0x8000_00FF == 0x8000_001A {
        let finger = (raw & 0x4000_0000 != 0).then_some((raw >> 16 & 0x7F) as u8);
        Some(Event::Change(Buttons((raw >> 8 & 0x1F) as u8), finger))
    } else if raw & 0x8000_FFFF == 0x8000_023A {
        Some(Event::Answer(Buttons((raw >> 16 & 0x1F) as u8)))
    } else {
        None
    }
}

/// Packets waiting to be handled, oldest first. Drops the newest when full.
pub struct Queue {
    items: [u32; 32],
    first: usize,
    len: usize,
}

impl Queue {
    pub fn new() -> Self {
        Queue { items: [0; 32], first: 0, len: 0 }
    }
    pub fn push(&mut self, raw: u32) {
        if self.len < 32 {
            self.items[(self.first + self.len) % 32] = raw;
            self.len += 1;
        }
    }
    pub fn pop(&mut self) -> Option<u32> {
        if self.len == 0 {
            return None;
        }
        let raw = self.items[self.first % 32];
        self.first = (self.first + 1) % 32;
        self.len -= 1;
        Some(raw)
    }
}

/// Tells `>>` from the centre button. On the test unit pressing `>>` sets the
/// SELECT bit, never its own, but with the finger on the right of the wheel.
#[derive(Clone, Copy, PartialEq)]
pub struct RightFix {
    position: u8,
    pressed: bool,
    is_right: bool,
}

impl RightFix {
    const RIGHT_SIDE: core::ops::RangeInclusive<u8> = 17..=31; // 24 = right

    pub fn new() -> Self {
        RightFix { position: 0, pressed: false, is_right: false }
    }

    /// Returns the buttons of `raw`, already decoded as `buttons`, corrected.
    pub fn apply(&mut self, raw: u32, buttons: Buttons) -> Buttons {
        let pressed = buttons.has(Buttons::SELECT);
        let mut touching = false;
        if raw & 0x8000_00FF == 0x8000_001A {
            // The position stays after lifting the finger. A new one means that
            // the wheel was touched, even if the finger flag is already off.
            let position = (raw >> 16 & 0x7F) as u8;
            touching = raw & 0x4000_0000 != 0 || position != self.position;
            self.position = position;
        }
        // Decide when the press starts and keep it until the release.
        if pressed && !self.pressed {
            self.is_right = touching && Self::RIGHT_SIDE.contains(&self.position);
        }
        self.pressed = pressed;
        if pressed && self.is_right {
            Buttons(buttons.0 & !Buttons::SELECT | Buttons::RIGHT)
        } else {
            buttons
        }
    }
}

/// Shortest signed movement between two positions, across the 95 -> 0 seam.
pub fn delta(old: u8, new: u8) -> i32 {
    let d = new as i32 - old as i32;
    if d > POSITIONS / 2 {
        d - POSITIONS
    } else if d < -POSITIONS / 2 {
        d + POSITIONS
    } else {
        d
    }
}

#[cfg(target_os = "none")]
mod controller {
    use crate::hw::*;

    const WHEEL: u32 = 0x3C20_0000;
    const WHEELINT: u32 = WHEEL + 0x14;
    const WHEELRX: u32 = WHEEL + 0x18;
    const WHEELTX: u32 = WHEEL + 0x1C;
    const PCON14: u32 = GPIO + 14 * 0x20;
    const GATE: u32 = 1 << 1; // in PWRCON1

    pub fn start() {
        wr(PWRCON1, rd(PWRCON1) & !GATE);
        wr(PCON14, rd(PCON14) & !0x00FF_FF00 | 0x0022_2200);
        wr(WHEEL, 0);
        wr(WHEELINT, 7);
        wr(WHEEL + 0x10, 1);
        wr(WHEEL, 0x38_0000);
        wr(WHEEL + 0x08, 0x2_0000);
        ask();
    }

    /// Asks for the current buttons. Must not be called while stopped.
    pub fn ask() {
        wr(WHEELTX, 0x8000_023A);
        wr(WHEEL + 0x04, rd(WHEEL + 0x04) | 1);
    }

    pub fn stop() {
        wr(WHEEL, 0);
        wr(PCON14, rd(PCON14) & !0x00FF_FF00 | 0x000E_0E00);
        wr(PWRCON1, rd(PWRCON1) | GATE);
    }

    /// Must not be called while stopped: the controller has no clock then.
    fn flags() -> u32 {
        if rd(PWRCON1) & GATE != 0 { 0 } else { rd(WHEELINT) & 7 }
    }

    pub fn poll() -> Option<u32> {
        let pending = flags();
        if pending == 0 {
            return None;
        }
        wr(WHEELINT, pending);
        Some(rd(WHEELRX))
    }
}
#[cfg(target_os = "none")]
pub use controller::*;
