//! Click wheel controller. It delivers 32-bit packets with the buttons and
//! the finger position; we poll its interrupt flags instead of using the VIC.

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Buttons(pub u8);

impl Buttons {
    pub const SELECT: u8 = 1 << 0;
    pub const RIGHT: u8 = 1 << 1;
    pub const LEFT: u8 = 1 << 2;
    pub const PLAY: u8 = 1 << 3;
    pub const MENU: u8 = 1 << 4;

    pub fn has(self, button: u8) -> bool {
        self.0 & button != 0
    }
}

pub struct Event {
    pub buttons: Buttons,
    /// 0..96, increasing clockwise.
    pub finger: Option<u8>,
}

const POSITIONS: i32 = 96;

pub fn decode(raw: u32) -> Option<Event> {
    if raw & 0x8000_00FF == 0x8000_001A {
        // Sent on every change.
        Some(Event {
            buttons: Buttons((raw >> 8 & 0x1F) as u8),
            finger: (raw & 0x4000_0000 != 0).then_some((raw >> 16 & 0x7F) as u8),
        })
    } else if raw & 0x8000_FFFF == 0x8000_023A {
        // Answer to the query sent by start().
        Some(Event { buttons: Buttons((raw >> 16 & 0x1F) as u8), finger: None })
    } else {
        None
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
        wr(WHEELTX, 0x8000_023A); // ask for the current buttons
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
