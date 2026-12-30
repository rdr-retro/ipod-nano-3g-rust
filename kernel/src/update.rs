//! Changes the system for the one in a file of the disk.
//!
//! The file, made by tools/pack.py: "N3GSYS1\0", kind (0 = a system like
//! this one, 1 = a copy of the boot slot of this iPod), size and CRC-32 of
//! what follows, 12 bytes for later, a name of 32, and the contents.

use crate::fat::File;
use crate::flash;
use crate::mmu::UNCACHED;
use crate::nor::{Change, HEADER, ROOM};
use crate::port::Name;
use crate::storage::{Code, Mounted};

pub const FILE: &[u8] = b"Sistema.n3g";
const START: usize = 64;

/// Memory of the ports, that are not running now.
const NEW: u32 = 0x0840_0000;
const OLD: u32 = NEW + ROOM as u32;
const AGAIN: u32 = OLD + ROOM as u32;
const PLACE: u32 = AGAIN + ROOM as u32;

/// Codes for the screen, apart from those of the storage and nor::Fault.
const DAMAGED: Code = 20;

/// What there is to install.
#[derive(Clone, Copy, PartialEq)]
pub enum Found {
    Nothing,
    /// It is the one that is already there.
    Same(Name),
    Ready(Name),
}

fn area(at: u32) -> &'static mut [u8; ROOM] {
    // SAFETY: memory apart from the system. Each area is borrowed once in
    // each function of this file, and nothing else uses them meanwhile.
    unsafe { &mut *((at + UNCACHED) as *mut [u8; ROOM]) }
}

fn change() -> Change<'static> {
    Change { new: area(NEW), old: area(OLD), place: PLACE }
}

/// Looks for the file and checks it, and the boot chip too. Writes nothing.
pub fn find(memory: &mut Mounted) -> Result<Found, Code> {
    let Some(entry) = memory.find(&[FILE])?.filter(|entry| !entry.folder) else { return Ok(Found::Nothing) };
    // A port may have left something in the cache for these addresses.
    flash::forget_cache(NEW, 4 * ROOM);
    let mut file = File::new(&entry);
    let mut start = [0; START];
    if memory.read(&mut file, 0, &mut start)? != START || !start.starts_with(b"N3GSYS1\0") {
        return Err(DAMAGED);
    }
    let word = |at: usize| u32::from_le_bytes([start[at], start[at + 1], start[at + 2], start[at + 3]]);
    let (kind, size, crc) = (word(8), word(12) as usize, word(16));
    let mut name = [0; 32];
    name.copy_from_slice(&start[32..64]);
    let whole = kind == 1;
    let from = if whole { 0 } else { HEADER };
    if kind > 1 || size == 0 || size > ROOM - from || whole && size != ROOM || entry.size as usize != START + size {
        return Err(DAMAGED);
    }
    let mut change = change();
    let body = &mut change.new[from..from + size];
    for (i, part) in body.chunks_mut(flash::PAGE).enumerate() {
        if memory.read(&mut file, (START + i * flash::PAGE) as u32, part)? != part.len() {
            return Err(DAMAGED);
        }
    }
    if crc32(body) != crc {
        return Err(DAMAGED);
    }
    match change.prepare(size, whole) {
        Ok(true) => Ok(Found::Ready(name)),
        Ok(false) => Ok(Found::Same(name)),
        Err(fault) => Err(30 + fault as Code),
    }
}

/// Installs what find() left ready.
pub fn install() -> Result<(), Code> {
    if !flash::WRITE {
        return Err(29);
    }
    change().commit(area(AGAIN)).map_err(|fault| 30 + fault as Code)
}

fn crc32(data: &[u8]) -> u32 {
    !data.iter().fold(!0, |crc, &b| {
        (0..8).fold(crc ^ b as u32, |crc, _| crc >> 1 ^ if crc & 1 != 0 { 0xEDB8_8320 } else { 0 })
    })
}
