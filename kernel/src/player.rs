//! Plays a file: reads it little by little, decodes it and keeps the sound
//! output full.

use crate::audio::Output;
use crate::fat::File;
use crate::mp3::{Decoded, Decoder, GUARD};
use crate::storage::{Code, Mounted};

const BUFFER: usize = 16 * 1024;
/// Longer than any frame.
const LOW: usize = 4 * 1024;

/// Working memory: one song at a time.
pub struct Work {
    decoder: Decoder,
    input: [u8; BUFFER + GUARD],
}

impl Work {
    pub const fn new() -> Self {
        Work { decoder: Decoder::new(), input: [0; BUFFER + GUARD] }
    }
}

pub struct Player {
    file: File,
    /// Next byte of the file to read.
    position: u32,
    /// Part of `input` in use.
    start: usize,
    end: usize,
    output: Option<Output>,
    volume: i32,
    rate: u32,
    /// Samples decoded so far.
    samples: u32,
    /// There is nothing more to decode.
    ended: bool,
    /// The silence after the end has been written.
    closed: bool,
}

/// Errors apart from those of the storage.
const NO_SOUND_CHIP: Code = 50;
const NOT_MP3: Code = 51;

impl Player {
    pub fn new(mut file: File, volume: i32, work: &mut Work, memory: &mut Mounted) -> Result<Player, Code> {
        work.decoder.reset();
        // Skip the label at the start: it can have a big picture.
        let mut label = [0; 10];
        let mut position = 0;
        if memory.read(&mut file, 0, &mut label)? == 10 && label.starts_with(b"ID3") {
            position = label[6..].iter().fold(0, |size, &b| size << 7 | b as u32 & 0x7F) + 10;
        }
        Ok(Player {
            file,
            position,
            start: 0,
            end: 0,
            output: None,
            volume,
            rate: 44100,
            samples: 0,
            ended: false,
            closed: false,
        })
    }

    pub fn seconds(&self) -> u32 {
        self.samples / self.rate
    }

    pub fn set_volume(&mut self, volume: i32) {
        self.volume = volume;
        if self.output.is_some() {
            let _ = crate::audio::set_volume(volume);
        }
    }

    pub fn pause(&mut self, paused: bool) {
        if let Some(output) = &mut self.output {
            output.pause(paused);
        }
    }

    /// To be called often: a few times each second at least. Does a small part
    /// of the work each time. False when the song is over.
    pub fn work(&mut self, work: &mut Work, memory: &mut Mounted) -> Result<bool, Code> {
        for _ in 0..4 {
            if self.output.as_mut().is_some_and(|output| output.free() < 1152 * 4) {
                break;
            }
            if self.ended {
                return self.finish();
            }
            if self.end - self.start < LOW {
                self.fill(work, memory)?;
            }
            let (used, decoded) = work.decoder.decode(&work.input[self.start..self.end + GUARD]);
            self.start += used;
            match decoded {
                Decoded::Sound(samples, rate) => {
                    self.samples += samples.len() as u32;
                    // The first frame says the rate. It should not change.
                    if self.output.is_none() {
                        let output = Output::start(rate, self.volume).map_err(|_| NO_SOUND_CHIP)?;
                        self.output = Some(output);
                        self.rate = rate;
                    }
                    if let Some(output) = &mut self.output {
                        output.write(samples);
                    }
                }
                // There was a whole frame if there were any left.
                Decoded::NeedsMore if used == 0 || self.start >= self.end => self.ended = true,
                Decoded::NeedsMore | Decoded::Nothing => {}
                Decoded::Failed => self.ended = true,
            }
        }
        Ok(true)
    }

    /// Lets the end sound, with silence behind.
    fn finish(&mut self) -> Result<bool, Code> {
        let Some(output) = &mut self.output else { return Err(NOT_MP3) };
        if !self.closed {
            self.closed = true;
            output.write(&[[0; 2]; 1152]); // more than finished() leaves
        }
        Ok(!output.finished())
    }

    fn fill(&mut self, work: &mut Work, memory: &mut Mounted) -> Result<(), Code> {
        work.input.copy_within(self.start..self.end, 0);
        self.end -= self.start;
        self.start = 0;
        // Up to the end of a page of the file, so that none is read twice.
        let room = (BUFFER - self.end).min(8192 - self.position as usize % 2048);
        let read = memory.read(&mut self.file, self.position, &mut work.input[self.end..][..room])?;
        self.position += read as u32;
        self.end += read;
        work.input[self.end..][..GUARD].fill(0);
        Ok(())
    }
}
