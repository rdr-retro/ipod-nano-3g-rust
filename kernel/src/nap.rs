//! Stops the processor while there is nothing to do. It wakes up when any
//! interrupt is waiting, and timer F is there to be the one. They are not
//! let in: it only goes on with the program.

use crate::hw::*;

const TIMER_F: u32 = 0x3C70_00C0;
/// Flags of the timers E to H; these are those of F.
const FLAGS: u32 = 0x3C70_0118;
const OURS: u32 = 7 << 16;
const VIC: u32 = 0x38E0_0000;
const LINE: u32 = 1 << 7;

pub struct Naps {
    works: bool,
    /// Microseconds asleep, in all.
    pub slept: u32,
}

/// Rings once, after `us`.
fn set_alarm(us: u32) {
    wr(TIMER_F + 0x04, 0);
    wr(FLAGS, OURS);
    wr(TIMER_F, 1 << 12 | 4 << 8 | 1 << 6); // interrupt, from the crystal
    wr(TIMER_F + 0x10, 12 - 1);
    wr(TIMER_F + 0x08, us);
    wr(TIMER_F + 0x04, 1 << 1);
    wr(TIMER_F + 0x04, 1);
}

fn ringing() -> bool {
    rd(VIC + 0x08) & LINE != 0
}

fn stop_alarm() {
    wr(TIMER_F + 0x04, 0);
    wr(FLAGS, OURS);
}

impl Naps {
    /// Tries the alarm without sleeping. If it does not ring in time, or does
    /// not stop, there are no naps: it could sleep for ever.
    pub fn new() -> Naps {
        let mut works = true;
        for us in [1000, 3000] {
            set_alarm(us);
            let start = now_us();
            while !ringing() && now_us().wrapping_sub(start) < 20_000 {}
            let took = now_us().wrapping_sub(start);
            stop_alarm();
            delay_us(10);
            works &= (us - 200..us + 500).contains(&took) && !ringing();
        }
        wr(VIC + 0x0C, rd(VIC + 0x0C) & !LINE);
        wr(VIC + if works { 0x10 } else { 0x14 }, LINE);
        Naps { works, slept: 0 }
    }

    /// The long ones, with the clocks slowed down.
    pub fn nap(&mut self, us: u32) {
        if !self.works {
            return;
        }
        let start = now_us();
        let long = us >= 5000;
        if long {
            slow(true);
        }
        set_alarm(us);
        // The buzzer also wakes it up, all the time.
        while !ringing() {
            // SAFETY: the alarm is on, and it wakes it up even if it rings
            // just before this.
            unsafe {
                core::arch::asm!(
                    "mcr p15, 0, {zero}, c7, c10, 4", // end the writes
                    "mcr p15, 0, {zero}, c7, c0, 4",  // wait for an interrupt
                    zero = in(reg) 0,
                    options(nostack),
                );
            }
        }
        stop_alarm();
        if long {
            slow(false);
        }
        self.slept = self.slept.wrapping_add(now_us().wrapping_sub(start));
    }
}
