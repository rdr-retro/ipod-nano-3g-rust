//! Sound: headphones through the Wolfson WM1870, or else the buzzer. This model
//! has no speaker. After Rockbox (GPLv2 or later).

use crate::buzzer::Buzzer;
use crate::hw::*;
use crate::mmu::UNCACHED;
use crate::pmu;

const I2S: u32 = 0x3CA0_0000;
const DMA: u32 = 0x3820_0000;
const CHANNEL: u32 = DMA + 0x100 + 2 * 0x20;
const MCLK: u32 = 12_000_000;

unsafe extern "C" {
    static mut _blocks: u8; // linker.ld
}

/// Sound waiting to be played, used in circles by the DMA controller.
/// 512 KB: 3 seconds at 44.1 kHz. What has been played is cleared, so that
/// being late gives silence and not old sound.
const RING: u32 = 0x09E0_0000;
const RING_SIZE: u32 = 0x8_0000;
const BLOCK: u32 = 4096;
/// Distance kept with the point being played.
const MARGIN: u32 = 4096;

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

/// Where the sound goes. Dropping it turns everything off.
pub enum Output {
    Headphones(Headphones),
    Buzzer(Buzzer),
}

impl Output {
    pub fn start(headphones: bool, rate: u32, volume: i32) -> Result<Output> {
        Ok(if headphones {
            Output::Headphones(Headphones::start(rate, volume)?)
        } else {
            Output::Buzzer(Buzzer::start(rate, volume))
        })
    }

    /// Pairs of samples that are still to be played.
    pub fn waiting(&mut self) -> u32 {
        match self {
            Output::Headphones(output) => output.waiting() / 4,
            Output::Buzzer(output) => output.waiting(),
        }
    }

    /// Times that the sound was not ready when it was needed.
    pub fn late(&self) -> u32 {
        match self {
            Output::Headphones(output) => output.late,
            Output::Buzzer(output) => output.late,
        }
    }

    pub fn doubts(&self) -> u32 {
        match self {
            Output::Headphones(output) => output.doubts,
            Output::Buzzer(_) => 0,
        }
    }

    /// Pairs of samples that can be written now.
    pub fn free(&mut self) -> u32 {
        match self {
            Output::Headphones(output) => output.free() / 4,
            Output::Buzzer(output) => output.free(),
        }
    }

    /// Everything written has been played. The rest must be silence.
    pub fn finished(&mut self) -> bool {
        match self {
            Output::Headphones(output) => output.finished(),
            Output::Buzzer(output) => output.finished(),
        }
    }

    /// Left and right. There must be room for them.
    pub fn write(&mut self, samples: &[[i16; 2]]) {
        match self {
            Output::Headphones(output) => output.write(samples),
            Output::Buzzer(output) => output.write(samples),
        }
    }

    pub fn pause(&mut self, paused: bool) {
        match self {
            Output::Headphones(output) => output.pause(paused),
            Output::Buzzer(output) => output.pause(paused),
        }
    }

    pub fn set_volume(&mut self, volume: i32) {
        match self {
            Output::Headphones(_) => _ = set_volume(volume),
            Output::Buzzer(output) => output.set_volume(volume),
        }
    }
}

pub struct Headphones {
    /// Where the next sound goes, from the start of the ring.
    write: u32,
    /// Bytes written and not yet played.
    pending: i32,
    /// Where the DMA controller was the last time.
    play: u32,
    paused: bool,
    late: u32,
    /// When `play` was read, and how long the whole ring lasts.
    time: u32,
    ring_ms: u32,
    rate: u32,
    /// Answers of the controller that were not believed.
    doubts: u32,
}

impl Headphones {
    /// Silence first: the sound comes with write().
    fn start(rate: u32, volume: i32) -> Result<Headphones> {
        (0..RING_SIZE / 4).for_each(|i| wr(RING + UNCACHED + 4 * i, 0));

        wr(PWRCON0, rd(PWRCON0) & !(1 << 25)); // DMA
        wr(PWRCON1, rd(PWRCON1) & !(1 << 7)); // I2S
        wr(CHANNEL + 0x10, 0);
        wr(I2S, 1);
        wr(I2S + 0x04, 0x0B10_0001);
        wr(I2S + 0x40, MCLK / rate);
        wr(I2S + 0x30, 0x1000);
        // From here on, dropping it cleans up.
        let mut output = Headphones {
            write: MARGIN,
            pending: MARGIN as i32,
            play: 0,
            paused: false,
            late: 0,
            time: now_us(),
            ring_ms: RING_SIZE / 4 * 1000 / rate,
            rate,
            doubts: 0,
        };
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
        output.time = now_us();
        codec(0x05, 0)?; // not muted any more
        Ok(output)
    }

    /// Updates `pending` with what has been played since the last time.
    fn advance(&mut self) {
        let elapsed = now_us().wrapping_sub(self.time);
        if self.paused || elapsed < 5000 {
            return;
        }
        // After too long it has gone all the way round, and more.
        let lost = elapsed / 1000 > self.ring_ms * 7 / 8;
        let mut played = RING_SIZE;
        if !lost {
            // The controller can answer nonsense while it changes of block. It
            // is only believed if it agrees with the clock, within 12 ms. If
            // not, the next time will do: nothing has been changed yet.
            let expected = 4 * (elapsed / 8 * (self.rate / 25) / 5000);
            let Some(good) = (0..3).find_map(|_| {
                let played = (position() + RING_SIZE - self.play) % RING_SIZE;
                (played.abs_diff(expected) < 2048).then_some(played)
            }) else {
                self.doubts += 1;
                return;
            };
            played = good;
        }
        self.time = self.time.wrapping_add(elapsed);
        // Some distance behind, in case the answer was a bit too far ahead.
        let behind = self.play + RING_SIZE - 2048;
        for i in (0..played).step_by(4) {
            wr(RING + UNCACHED + (behind + i) % RING_SIZE, 0);
        }
        self.pending -= played as i32;
        self.play = if lost { position() } else { (self.play + played) % RING_SIZE };
        if self.pending < 0 {
            // Late: go on a bit after the point being played.
            self.write = (self.play + MARGIN) % RING_SIZE;
            self.pending = MARGIN as i32;
            self.late += 1;
        }
    }

    fn waiting(&mut self) -> u32 {
        self.advance();
        self.pending as u32
    }

    /// Bytes that can be written now.
    fn free(&mut self) -> u32 {
        self.advance();
        (RING_SIZE - MARGIN).saturating_sub(self.pending as u32)
    }

    fn finished(&mut self) -> bool {
        self.advance();
        self.pending <= MARGIN as i32
    }

    fn write(&mut self, samples: &[[i16; 2]]) {
        for &[left, right] in samples {
            wr(RING + UNCACHED + self.write, left as u16 as u32 | (right as u16 as u32) << 16);
            self.write = (self.write + 4) % RING_SIZE;
        }
        self.pending += 4 * samples.len() as i32;
    }

    fn pause(&mut self, paused: bool) {
        if paused != self.paused {
            self.advance();
            // The time in pause does not count. While paused, `time` is how
            // long had passed since `play` was read.
            self.time = now_us().wrapping_sub(self.time);
            self.paused = paused;
            let _ = codec(0x05, if paused { 1 << 3 } else { 0 });
            wr(I2S + 0x08, if paused { 0xA } else { 6 });
        }
    }
}

/// Where the DMA controller is, from the start of the ring.
///
/// Its source address cannot be used: Rockbox found that it can be wrong if it
/// is read while the block changes. The next block and the count are always
/// right, and belong together if the next block is the same before and after.
fn position() -> u32 {
    let next = rd(CHANNEL + 0x08);
    let mut control = rd(CHANNEL + 0x0C);
    let again = rd(CHANNEL + 0x08);
    if again != next {
        control = rd(CHANNEL + 0x0C);
    }
    let count = RING_SIZE / BLOCK;
    let block = (again.wrapping_sub(&raw const _blocks as u32) / 16 + count - 1) % count;
    let left = 2 * (control & 0xFFF);
    ((block + 1) * BLOCK - left.min(BLOCK)) % RING_SIZE & !3
}

impl Drop for Headphones {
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
fn set_volume(volume: i32) -> Result {
    // The codec goes from -73 dB (0x30) to +6; here from -58 to 0.
    let level = if volume <= 0 { 0 } else { (2 * (volume - MAX_VOLUME) + 73 + 0x30) as u32 };
    codec(0x02, 1 << 7 | level)?;
    codec(0x03, 1 << 8 | 1 << 7 | level)
}
