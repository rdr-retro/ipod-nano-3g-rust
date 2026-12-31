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
    /// There is nothing more to decode.
    ended: bool,
    /// The silence after the end has been written.
    closed: bool,
    /// There is nothing more to read.
    read: bool,
    /// Pieces that could not be read, one after another.
    skipped: u32,
    /// The sound had to be started again.
    pub restarted: bool,
}

/// Pieces of a page that can be missing before giving a song up.
const MAX_SKIPPED: u32 = 32;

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
            ended: false,
            closed: false,
            read: false,
            skipped: 0,
            restarted: false,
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

    pub fn set_volume(&mut self, volume: i32) {
        self.volume = volume;
        if let Some(output) = &mut self.output {
            output.set_volume(volume);
        }
    }

    /// Changes between the headphones and the buzzer.
    pub fn plug(&mut self, headphones: bool, work: &mut Work) {
        // What was waiting is lost: go back to decode it again.
        let heard = self.heard();
        let mark = self.marks.into_iter().filter(|mark| mark.0 <= heard).max_by_key(|mark| mark.0);
        if let Some((samples, position)) = mark {
            (self.samples, self.position) = (samples, position);
            (self.start, self.end) = (0, 0);
            (self.ended, self.closed, self.read) = (false, false, false);
            self.marks = [(samples, position); 8];
            work.decoder.reset();
        }
        self.headphones = headphones;
        self.output = None; // work() starts the other one
    }

    /// After a while in pause: turns the sound chip off. It goes on from
    /// the last second or so.
    pub fn rest(&mut self, work: &mut Work) {
        if self.output.is_some() {
            self.plug(self.headphones, work);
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
        // More when there is little left.
        let waiting = self.output.as_mut().map_or(0, |output| output.waiting());
        if self.output.as_ref().is_some_and(|output| output.stuck()) {
            self.restarted = true;
            self.rest(work);
        }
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
                Decoded::NeedsMore if self.read => self.ended = used == 0 || self.start >= self.end,
                // Not a frame, whatever it is: they are never this long.
                Decoded::NeedsMore if used == 0 && self.end - self.start >= LOW => self.start += 1,
                Decoded::NeedsMore => {}
                Decoded::Nothing => {} // a damaged piece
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
        let mut result = memory.read(&mut self.file, self.position, &mut work.input[self.end..][..room]);
        if result.is_err() {
            // Only one of the pages may be bad: this one alone.
            let page = room.min(2048 - self.position as usize % 2048);
            result = memory.read(&mut self.file, self.position, &mut work.input[self.end..][..page]);
        }
        let read = match result {
            Ok(read) => {
                self.skipped = 0;
                self.read = read == 0;
                read
            }
            Err(code) if self.skipped >= MAX_SKIPPED => return Err(code),
            Err(_) => {
                // Go on after it: a click is better than silence.
                self.skipped += 1;
                self.read = false;
                self.position = (self.position / 2048 + 1) * 2048;
                0
            }
        };
        self.position += read as u32;
        self.end += read;
        work.input[self.end..][..GUARD].fill(0);
        Ok(())
    }
}
