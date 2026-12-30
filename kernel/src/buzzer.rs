//! Music through the buzzer, which was only made for clicks: a timer turns it
//! on and off 44100 times a second, and the part of the time that it is on
//! follows the wave. The interrupt takes the next value on its own.

use crate::hw::*;
use crate::mmu::UNCACHED;

const TIMER_A: u32 = 0x3C70_0000;
const CLOCK: u32 = 6_000_000;
const VIC: u32 = 0x38E0_0000;
const TIMER_LINE: u32 = 1 << 8;

/// Values waiting, one byte each, seen without cache. The word before them is
/// the place of the next one to be used. What has been used is cleared.
const RING: u32 = 0x09E8_0100 + UNCACHED;
const RING_SIZE: u32 = 0x1_0000;
/// Not more than this, 0.7 seconds, because the volume is already in them.
const FULL: u32 = 0x8000;
const POSITION: u32 = RING - 4;

/// From the crystal / 2, one wave after another, interrupt at the end of each.
const RUN: u32 = 1 << 13 | 1 << 6 | 1 << 4;
/// Marks the interrupts as seen.
const SEEN: u32 = 7 << 16;

core::arch::global_asm!(
    ".section .text.fiq, \"ax\", %progbits",
    ".global fiq_handler",
    ".arm",
    // r8-r12 are only for this kind of interrupt: they keep their values.
    // r8 = timer, r9 = ring, r10 = position, r11 = RUN | SEEN
    "fiq_handler:",
    "    str r11, [r8]",
    "    ldrb r12, [r9, r10]",
    "    str r12, [r8, #0x08]",
    "    add r10, r10, #1",
    "    bic r10, r10, #0x10000",
    "    str r10, [r9, #-4]",
    "    subs pc, lr, #4",
);

pub struct Buzzer {
    write: u32,
    pending: i32,
    play: u32,
    /// Length of a wave of the timer.
    period: i32,
    /// Times that each sample is used, for low rates.
    repeat: u32,
    volume: i32,
    /// The slow part of the sound, which the buzzer cannot follow.
    low: i32,
    paused: bool,
    pub late: u32,
}

const MARGIN: u32 = 512;

impl Buzzer {
    pub fn start(rate: u32, volume: i32) -> Buzzer {
        unsafe extern "C" {
            fn fiq_handler();
        }
        let repeat = if rate < 32_000 { 2 } else { 1 };
        let period = (CLOCK / (rate * repeat)).min(250) as i32;
        for i in 0..RING_SIZE / 4 {
            wr(RING + 4 * i, period as u32 / 2 * 0x0101_0101);
        }
        // Exceptions jump to address 0, which mmu.rs places here.
        for i in 0..8 {
            wr(0x2200_0000 + 4 * i, 0xEAFF_FFFE); // stop there
        }
        wr(0x2200_001C, 0xE51F_F004); // jump to the address that follows
        wr(0x2200_0020, fiq_handler as *const () as u32);
        wr(POSITION, 0);
        // SAFETY: r8-r12 of the interrupt mode are not used by anyone else.
        unsafe {
            core::arch::asm!(
                "msr cpsr_c, #0xd1",
                "mov r8, r0",
                "mov r9, r1",
                "mov r10, #0",
                "mov r11, r2",
                "msr cpsr_c, #0xd3",
                in("r0") TIMER_A,
                in("r1") RING,
                in("r2") RUN | SEEN,
                options(nostack),
            );
        }

        wr(GPIO, rd(GPIO) & 0x00FF_FFFF | 0x5300_0000); // the timer drives it
        wr(TIMER_A + 0x04, 1 << 1);
        wr(TIMER_A + 0x10, 0);
        wr(TIMER_A, RUN | SEEN);
        wr(TIMER_A + 0x08, period as u32 / 2);
        wr(TIMER_A + 0x0C, period as u32);
        wr(TIMER_A + 0x04, 1);
        wr(VIC + 0x0C, TIMER_LINE); // as a fast interrupt
        wr(VIC + 0x10, TIMER_LINE);
        fast_interrupts(true);
        Buzzer {
            write: MARGIN,
            pending: MARGIN as i32,
            play: 0,
            period,
            repeat,
            volume,
            low: 0,
            paused: false,
            late: 0,
        }
    }

    fn advance(&mut self) {
        let play = rd(POSITION) % RING_SIZE;
        self.pending -= ((play + RING_SIZE - self.play) % RING_SIZE) as i32;
        while self.play != play {
            put(self.play, (self.period / 2) as u8);
            self.play = (self.play + 1) % RING_SIZE;
        }
        if self.pending < 0 {
            self.write = (play + MARGIN) % RING_SIZE;
            self.pending = MARGIN as i32;
            self.late += 1;
        }
    }

    /// Samples that are still to be played.
    pub fn waiting(&mut self) -> u32 {
        self.advance();
        self.pending as u32 / self.repeat
    }

    /// Samples that can be written now.
    pub fn free(&mut self) -> u32 {
        self.advance();
        FULL.saturating_sub(self.pending as u32) / self.repeat
    }

    pub fn finished(&mut self) -> bool {
        self.advance();
        self.pending <= MARGIN as i32
    }

    pub fn write(&mut self, samples: &[[i16; 2]]) {
        for &[left, right] in samples {
            let value = self.shape((left as i32 + right as i32) / 2);
            for _ in 0..self.repeat {
                put(self.write, value);
                self.write = (self.write + 1) % RING_SIZE;
            }
        }
        self.pending += (samples.len() as u32 * self.repeat) as i32;
    }

    /// Takes out the bass, makes the rest louder and turns it into a time.
    fn shape(&mut self, sample: i32) -> u8 {
        self.low += (sample - self.low) >> 4; // about 450 Hz
        let loud = (sample - self.low) * 4 * self.volume / super::audio::MAX_VOLUME;
        let loud = loud.clamp(-60_000, 60_000); // so that the next product fits
        // Rounded at the top instead of cut.
        let soft = loud * 32767 / (32767 + loud.abs());
        let half = self.period / 2;
        (half + soft * (half - 3) / 32768) as u8
    }

    pub fn set_volume(&mut self, volume: i32) {
        self.volume = volume;
    }

    pub fn pause(&mut self, paused: bool) {
        if paused != self.paused {
            self.paused = paused;
            fast_interrupts(!paused);
            let mode = if paused { 0xEE00_0000 } else { 0x5300_0000 };
            wr(GPIO, rd(GPIO) & 0x00FF_FFFF | mode);
        }
    }
}

impl Drop for Buzzer {
    fn drop(&mut self) {
        fast_interrupts(false);
        wr(VIC + 0x14, TIMER_LINE);
        wr(TIMER_A + 0x04, 1 << 1);
        wr(TIMER_A, SEEN);
        wr(GPIO, rd(GPIO) & 0x00FF_FFFF | 0xEE00_0000);
    }
}

fn put(at: u32, value: u8) {
    // SAFETY: always inside the ring.
    unsafe { ((RING + at) as *mut u8).write_volatile(value) };
}

fn fast_interrupts(on: bool) {
    // SAFETY: their handler does not touch anything of the program.
    unsafe {
        core::arch::asm!(
            "mrs {t}, cpsr",
            "bic {t}, {t}, #0x40",
            "orr {t}, {t}, {off}",
            "msr cpsr_c, {t}",
            t = out(reg) _,
            off = in(reg) if on { 0 } else { 0x40 },
            options(nostack),
        );
    }
}
