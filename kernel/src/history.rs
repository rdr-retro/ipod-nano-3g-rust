//! How the battery goes, written every few minutes in the file BATERIA.N3G of
//! the disk. tools/battery.py reads it.

use crate::storage::{Code, Mounted};

const FILE: &crate::saved::Short = b"BATERIA N3G";
const SIZE: usize = 4096;
const RECORD: usize = 8;
const RECORDS: usize = SIZE / RECORD - 1;

/// First eight bytes: how many records there have been. Then the last ones,
/// each in its place, by its number.
pub struct History {
    data: [u8; SIZE],
    old: [u8; SIZE],
}

pub const LIGHT: u8 = 1;
pub const MUSIC: u8 = 2;
/// The first one since it was turned on.
pub const START: u8 = 4;

/// Why the music stopped, or nearly, since the last record.
pub mod why {
    pub const UNPLUGGED: u8 = 1;
    pub const BUTTON: u8 = 2;
    pub const UNREADABLE: u8 = 4;
    pub const SOUND_STUCK: u8 = 8;
    pub const COMPUTER: u8 = 16;
    pub const LIST_OVER: u8 = 32;
    pub const READ_AGAIN: u8 = 64;
}

impl History {
    pub const fn new() -> History {
        History { data: [0; SIZE], old: [0; SIZE] }
    }

    pub fn load(&mut self, memory: &mut Mounted) {
        if !memory.load(false, FILE, &mut self.data) {
            self.data.fill(0);
        }
    }

    /// `asleep`: part of the time that the processor was stopped, in percent.
    pub fn add(&mut self, memory: &mut Mounted, minutes: u32, millivolts: u32, asleep: u8, flags: u8, why: u8) -> Result<(), Code> {
        let count = u32::from_le_bytes([self.data[0], self.data[1], self.data[2], self.data[3]]);
        let at = (1 + count as usize % RECORDS) * RECORD;
        let record = &mut self.data[at..at + RECORD];
        record[..2].copy_from_slice(&(minutes as u16).to_le_bytes());
        record[2..4].copy_from_slice(&(millivolts as u16).to_le_bytes());
        record[4] = asleep;
        record[5] = flags;
        record[6] = why;
        self.data[..4].copy_from_slice(&count.wrapping_add(1).to_le_bytes());
        memory.store_open(false, FILE, &self.data, &mut self.old)
    }
}
