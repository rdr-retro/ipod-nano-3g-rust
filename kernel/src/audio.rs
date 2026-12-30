//! Sound: headphones through the Wolfson WM1870, and the buzzer that makes the
//! clicks. This model has no speaker. After Rockbox (GPLv2 or later).

use crate::hw::*;
use crate::mmu::UNCACHED;
use crate::pmu;

const I2S: u32 = 0x3CA0_0000;
const DMA: u32 = 0x3820_0000;
const CHANNEL: u32 = DMA + 0x100 + 2 * 0x20;
const MCLK: u32 = 12_000_000;

/// Sound waiting to be played, used in circles by the DMA controller.
/// 128 KB: 0.7 seconds at 44.1 kHz.
const RING: u32 = 0x09E0_0000;
const RING_SIZE: u32 = 0x2_0000;
const BLOCK: u32 = 2048;
/// Distance kept with the point being played.
const MARGIN: u32 = 2 * BLOCK;

/// Volume goes from 0 to this, in steps of 2 dB.
pub const MAX_VOLUME: i32 = 30;

/// Headphones plugged in.
pub fn headphones() -> bool {
    rd(GPIO + 7 * 0x20 + 4) & 1 != 0
}

/// Codec registers are 7 bits of number and 9 of value.
fn codec(reg: u32, value: u32) -> Result {
    pmu::write_to(0x34, (reg << 1 | value >> 8) as u8, value as u8)
}

/// Codes of the codec for a 12 MHz clock.
fn rate_code(rate: u32) -> Option<u32> {
    Some(match rate {
        8000 => 0x10D,
        11025 => 0x133,
        12000 => 0x111,
        16000 => 0x115,
        22050 => 0x137,
        24000 => 0x139,
        32000 => 0x119,
        44100 => 0x123,
        48000 => 0x081,
        _ => return None,
    })
}

/// Turns the codec on, muted.
fn codec_init(rate: u32) -> Result {
    codec(0x0F, 0)?; // reset
    codec(0x19, 1 << 7 | 1 << 6)?; // reference voltages
    codec(0x07, 1 << 6 | 2)?; // it makes the clocks; I2S, 16 bits
    codec(0x1A, 1 << 8 | 1 << 7 | 1 << 6 | 1 << 5)?; // converters and headphones
    codec(0x22, 1 << 8 | 2 << 4 | 3)?; // left converter to left output
    codec(0x25, 1 << 8 | 2 << 4)?; // and right to right
    codec(0x24, 3)?;
    codec(0x43, 0x008)?;
    codec(0x18, 2 << 7 | 1 << 2)?;
    codec(0x1B, 1 << 6)?;

    // Master clock: the 12 MHz crystal.
    let clock = CLK + 0x0C;
    wr(clock, rd(clock) & !0xFFFF | 0x8000);
    delay_us(100);
    wr(clock, rd(clock) & !0x8000);
    codec(0x08, rate_code(rate).ok_or(Timeout)?)
}

/// The output for headphones. Dropping it turns everything off.
pub struct Output {
    /// Where the next sound goes, from the start of the ring.
    write: u32,
    /// Bytes written and not yet played.
    pending: i32,
    /// Where the DMA controller was the last time.
    play: u32,
    paused: bool,
}

impl Output {
    /// Silence first: the sound comes with write().
    pub fn start(rate: u32, volume: i32) -> Result<Output> {
        unsafe extern "C" {
            static mut _blocks: u8; // linker.ld
        }
        (0..RING_SIZE / 4).for_each(|i| wr(RING + UNCACHED + 4 * i, 0));

        wr(PWRCON0, rd(PWRCON0) & !(1 << 25)); // DMA
        wr(PWRCON1, rd(PWRCON1) & !(1 << 7)); // I2S
        wr(CHANNEL + 0x10, 0);
        wr(I2S, 1);
        wr(I2S + 0x04, 0x0B10_0001);
        wr(I2S + 0x40, MCLK / rate);
        wr(I2S + 0x30, 0x1000);
        // From here on, dropping it cleans up.
        let output = Output { write: MARGIN, pending: MARGIN as i32, play: 0, paused: false };
        codec_init(rate)?;
        set_volume(volume)?;

        // A circle of blocks: source, target, next block, control.
        let blocks = &raw mut _blocks as u32;
        let count = RING_SIZE / BLOCK;
        let control = BLOCK / 2 | 2 << 12 | 1 << 15 | 1 << 18 | 1 << 21 | 1 << 26 | 7 << 28;
        for i in 0..count {
            let block = [RING + i * BLOCK, I2S + 0x10, blocks + (i + 1) % count * 16, control];
            for (j, word) in block.into_iter().enumerate() {
                wr(blocks + i * 16 + 4 * j as u32, word);
                if i == 0 {
                    wr(CHANNEL + 4 * j as u32, word);
                }
            }
        }
        wr(DMA + 0x30, 1);
        // From memory to peripheral 10, the I2S transmitter.
        wr(CHANNEL + 0x10, 1 << 11 | 10 << 6 | 1);
        wr(I2S + 0x08, 6);
        codec(0x05, 0)?; // not muted any more
        Ok(output)
    }

    /// Updates `pending` with what has been played since the last time.
    fn advance(&mut self) {
        let play = (rd(CHANNEL).wrapping_sub(RING) % RING_SIZE) & !3;
        self.pending -= ((play + RING_SIZE - self.play) % RING_SIZE) as i32;
        self.play = play;
        if self.pending < 0 {
            // Late: go on a bit after the point being played.
            self.write = (play + MARGIN) % RING_SIZE;
            self.pending = MARGIN as i32;
        }
    }

    /// Bytes that can be written now.
    pub fn free(&mut self) -> u32 {
        self.advance();
        (RING_SIZE - MARGIN).saturating_sub(self.pending as u32)
    }

    /// Everything written has been played. The rest must be silence.
    pub fn finished(&mut self) -> bool {
        self.advance();
        self.pending <= MARGIN as i32
    }

    /// Pairs of samples, left and right. There must be room for them.
    pub fn write(&mut self, samples: &[[i16; 2]]) {
        for &[left, right] in samples {
            wr(RING + UNCACHED + self.write, left as u16 as u32 | (right as u16 as u32) << 16);
            self.write = (self.write + 4) % RING_SIZE;
        }
        self.pending += 4 * samples.len() as i32;
    }

    pub fn pause(&mut self, paused: bool) {
        if paused != self.paused {
            self.paused = paused;
            let _ = codec(0x05, if paused { 1 << 3 } else { 0 });
            wr(I2S + 0x08, if paused { 0xA } else { 6 });
        }
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        let _ = codec(0x05, 1 << 3); // mute
        delay_ms(10);
        wr(CHANNEL + 0x10, 0);
        wr(I2S + 0x08, 0xA);
        let _ = codec(0x1A, 0);
        let _ = codec(0x19, 0);
        wr(PWRCON1, rd(PWRCON1) | 1 << 7);
    }
}

/// Both sides change at once. 0 is silence.
pub fn set_volume(volume: i32) -> Result {
    // The codec goes from -73 dB (0x30) to +6; here from -58 to 0.
    let level = if volume <= 0 { 0 } else { (2 * (volume - MAX_VOLUME) + 73 + 0x30) as u32 };
    codec(0x02, 1 << 7 | level)?;
    codec(0x03, 1 << 8 | 1 << 7 | level)
}

/// Notes on the buzzer: (hertz, milliseconds). Waits until the end.
pub fn beep(notes: &[(u32, u32)]) {
    const TIMER_A: u32 = 0x3C70_0000;
    let pins = |mode: u32| wr(GPIO, rd(GPIO) & 0x00FF_FFFF | mode);
    pins(0x5300_0000);
    for &(hertz, ms) in notes {
        let half = 100_000 / hertz / 2;
        wr(TIMER_A + 0x04, 1 << 1);
        wr(TIMER_A + 0x10, 30 - 1); // 100 kHz
        wr(TIMER_A, 1 << 8 | 1 << 6 | 1 << 4); // square wave
        wr(TIMER_A + 0x08, half);
        wr(TIMER_A + 0x0C, 2 * half);
        wr(TIMER_A + 0x04, 1);
        delay_ms(ms);
    }
    wr(TIMER_A + 0x04, 1 << 1);
    pins(0xEE00_0000);
}
