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
    headphones: bool,
    volume: i32,
    rate: u32,
    /// Samples decoded so far.
    samples: u32,
    /// Places of the file to go back to: samples before them and position.
    /// One each second or so, for longer than any output can hold.
    marks: [(u32, u32); 8],
    /// Pieces that could not be decoded.
    pub damaged: u32,
    /// Late sound in outputs that are closed.
    late: u32,
    /// There is nothing more to decode.
    ended: bool,
    /// The silence after the end has been written.
    closed: bool,
}

/// Errors apart from those of the storage.
const NO_SOUND_CHIP: Code = 50;
const NOT_MP3: Code = 51;

impl Player {
    pub fn new(
        mut file: File,
        headphones: bool,
        volume: i32,
        work: &mut Work,
        memory: &mut Mounted,
    ) -> Result<Player, Code> {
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
            headphones,
            volume,
            rate: 44100,
            samples: 0,
            marks: [(0, position); 8],
            damaged: 0,
            late: 0,
            ended: false,
            closed: false,
        })
    }

    /// Samples that have been heard.
    fn heard(&mut self) -> u32 {
        let waiting = self.output.as_mut().map_or(0, |output| output.waiting());
        self.samples.saturating_sub(waiting)
    }

    pub fn seconds(&mut self) -> u32 {
        self.heard() / self.rate
    }

    /// Times that the sound was not ready when it was needed.
    pub fn late(&self) -> u32 {
        self.late + self.output.as_ref().map_or(0, |output| output.late())
    }

    pub fn set_volume(&mut self, volume: i32) {
        self.volume = volume;
        if let Some(output) = &mut self.output {
            output.set_volume(volume);
        }
    }

    /// Answers of the sound controller that made no sense.
    pub fn doubts(&self) -> u32 {
        self.output.as_ref().map_or(0, |output| output.doubts())
    }

    /// Changes between the headphones and the buzzer.
    pub fn plug(&mut self, headphones: bool, work: &mut Work) {
        // What was waiting is lost: go back to decode it again.
        let heard = self.heard();
        let mark = self.marks.into_iter().filter(|mark| mark.0 <= heard).max_by_key(|mark| mark.0);
        if let Some((samples, position)) = mark {
            (self.samples, self.position) = (samples, position);
            (self.start, self.end) = (0, 0);
            (self.ended, self.closed) = (false, false);
            self.marks = [(samples, position); 8];
            work.decoder.reset();
        }
        self.late = self.late();
        self.headphones = headphones;
        self.output = None; // work() starts the other one
    }

    pub fn pause(&mut self, paused: bool) {
        if let Some(output) = &mut self.output {
            output.pause(paused);
        }
    }

    /// To be called often: a few times each second at least. Does a small part
    /// of the work each time. False when the song is over.
    pub fn work(&mut self, work: &mut Work, memory: &mut Mounted) -> Result<bool, Code> {
        // More when there is little left.
        let waiting = self.output.as_mut().map_or(0, |output| output.waiting());
        let frames = if waiting < self.rate / 2 { 12 } else { 4 };
        for _ in 0..frames {
            if self.output.as_mut().is_some_and(|output| output.free() < 1152) {
                break;
            }
            if self.ended {
                return self.finish();
            }
            if self.end - self.start < LOW {
                self.fill(work, memory)?;
            }
            let newest = self.marks[7].0;
            if self.samples >= newest + self.rate {
                self.marks.rotate_left(1);
                let left = (self.end - self.start) as u32;
                self.marks[7] = (self.samples, self.position - left);
            }
            let (used, decoded) = work.decoder.decode(&work.input[self.start..self.end + GUARD]);
            self.start += used;
            match decoded {
                Decoded::Sound(samples, rate) => {
                    self.samples += samples.len() as u32;
                    // The first frame says the rate. It should not change.
                    if self.output.is_none() {
                        let output = Output::start(self.headphones, rate, self.volume).map_err(|_| NO_SOUND_CHIP)?;
                        self.output = Some(output);
                        self.rate = rate;
                    }
                    if let Some(output) = &mut self.output {
                        output.write(samples);
                    }
                }
                // There was a whole frame if there were any left.
                Decoded::NeedsMore if used == 0 || self.start >= self.end => self.ended = true,
                Decoded::NeedsMore => {}
                Decoded::Nothing => self.damaged += 1,
                Decoded::Failed => self.ended = true,
            }
        }
        Ok(true)
    }

    /// Lets the end sound, with silence behind.
    fn finish(&mut self) -> Result<bool, Code> {
        let Some(output) = &mut self.output else {
            return if self.samples > 0 { Ok(false) } else { Err(NOT_MP3) };
        };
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
