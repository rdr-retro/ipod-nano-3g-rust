//! The list of songs, from the iPod's own database (iTunesDB). Read only and
//! without hardware access, so it also builds on a PC.
//!
//! The file is a tree of blocks. Each one starts with four letters, the size
//! of its header and, except for lists, its size with everything inside:
//! mhbd (all) > mhsd (section) > mhlt (list) > mhit (song) > mhod (text).

use crate::fat::Reader;
use crate::ftl::{Error, Nand, Result};

/// More songs than this are left out.
pub const MAX: usize = 1000;
const TEXT: usize = 40;
const KEY: usize = 12;

/// A text in Latin-1, cut if it is too long.
#[derive(Clone, Copy)]
pub struct Name {
    bytes: [u8; TEXT],
    len: u8,
}

impl Name {
    pub const EMPTY: Name = Name { bytes: [0; TEXT], len: 0 };

    pub fn get(&self) -> &[u8] {
        &self.bytes[..self.len as usize]
    }
}

#[derive(Clone, Copy)]
pub struct Song {
    pub title: Name,
    pub artist: Name,
    pub album: Name,
    pub seconds: u32,
}

impl Song {
    pub const EMPTY: Song = Song { title: Name::EMPTY, artist: Name::EMPTY, album: Name::EMPTY, seconds: 0 };
}

/// Where a song is in the file, and the start of its title to sort it.
#[derive(Clone, Copy)]
struct Key {
    at: u32,
    text: [u8; KEY],
}

/// Songs in alphabetical order. Zeros are a valid, empty value.
pub struct Songs {
    keys: [Key; MAX],
    count: usize,
}

impl Songs {
    /// Goes through the whole database.
    pub fn load<N: Nand>(&mut self, file: &mut Reader<N>) -> Result {
        self.count = 0;
        let all = Block::read(file, 0, b"mhbd")?;
        let mut at = all.header;
        for _ in 0..file.u32(0x14)?.min(20) {
            let section = Block::read(file, at, b"mhsd")?;
            if file.u32(at + 0x0C)? == 1 {
                return self.load_list(file, at + section.header);
            }
            at = at.saturating_add(section.size);
        }
        Err(Error::NotFound)
    }

    fn load_list<N: Nand>(&mut self, file: &mut Reader<N>, list: u32) -> Result {
        // The size of a list is its number of songs.
        let block = Block::read(file, list, b"mhlt")?;
        let mut at = list + block.header;
        for _ in 0..block.size {
            let size = Block::read(file, at, b"mhit")?.size;
            if self.count < MAX {
                let title = read_song(file, at)?.title;
                self.insert(at, &title);
            }
            at = at.saturating_add(size);
        }
        Ok(())
    }

    fn insert(&mut self, at: u32, title: &Name) {
        let mut text = [0; KEY];
        for (to, &from) in text.iter_mut().zip(title.get()) {
            *to = plain(from);
        }
        let place = self.keys[..self.count].iter().position(|key| key.text > text);
        let place = place.unwrap_or(self.count);
        self.keys.copy_within(place..self.count, place + 1);
        self.keys[place] = Key { at, text };
        self.count += 1;
    }

    /// Copies to `out` the songs after the first `skip`. Returns how many there are.
    pub fn list<N: Nand>(&self, file: &mut Reader<N>, skip: usize, out: &mut [Song]) -> Result<usize> {
        for (key, song) in self.keys[..self.count].iter().skip(skip).zip(out) {
            *song = read_song(file, key.at)?;
        }
        Ok(self.count)
    }
}

impl Songs {
    /// Path of the sound file, with the folders after colons.
    pub fn path<N: Nand>(&self, file: &mut Reader<N>, index: usize) -> Result<Name> {
        let song = self.keys[..self.count].get(index).ok_or(Error::NotFound)?.at;
        let mut path = Name::EMPTY;
        each_text(file, song, |file, kind, at| {
            if kind == 2 {
                path = read_text(file, at)?;
            }
            Ok(())
        })?;
        Ok(path)
    }
}

struct Block {
    header: u32,
    size: u32,
}

impl Block {
    /// Reads the start of a block, which must be of that kind.
    fn read<N: Nand>(file: &mut Reader<N>, at: u32, kind: &[u8; 4]) -> Result<Block> {
        let block = Block { header: file.u32(at.saturating_add(4))?, size: file.u32(at.saturating_add(8))? };
        let sane = (12..0x1_0000).contains(&block.header)
            && block.size < 0x1000_0000
            && (block.size >= block.header || kind == b"mhlt");
        if file.u32(at)? != u32::from_le_bytes(*kind) || !sane {
            return Err(Error::BadContext(7));
        }
        Ok(block)
    }
}

fn read_song<N: Nand>(file: &mut Reader<N>, at: u32) -> Result<Song> {
    let mut song = Song { seconds: file.u32(at.saturating_add(0x28))? / 1000, ..Song::EMPTY };
    each_text(file, at, |file, kind, at| {
        let to = match kind {
            1 => &mut song.title,
            3 => &mut song.album,
            4 => &mut song.artist,
            _ => return Ok(()),
        };
        *to = read_text(file, at)?;
        Ok(())
    })?;
    Ok(song)
}

/// Calls `each` with the kind and the place of every text of a song.
fn each_text<N: Nand>(
    file: &mut Reader<N>,
    song: u32,
    mut each: impl FnMut(&mut Reader<N>, u32, u32) -> Result,
) -> Result {
    let block = Block::read(file, song, b"mhit")?;
    let texts = file.u32(song + 0x0C)?;
    let mut at = song + block.header;
    for _ in 0..texts.min(50) {
        let size = Block::read(file, at, b"mhod")?.size;
        let kind = file.u32(at + 0x0C)?;
        each(file, kind, at)?;
        at = at.saturating_add(size);
    }
    Ok(())
}

/// Text of an mhod block: UTF-16, or UTF-8 in some databases.
fn read_text<N: Nand>(file: &mut Reader<N>, at: u32) -> Result<Name> {
    let wide = file.u32(at + 0x18)? != 2;
    let bytes = file.u32(at + 0x1C)? as usize;
    let mut raw = [0; 2 * TEXT];
    let raw = &mut raw[..bytes.min(2 * TEXT) & !1];
    file.bytes(at + 0x28, raw)?;

    let mut name = Name::EMPTY;
    let mut push = |c: u32| {
        if let Some(slot) = name.bytes.get_mut(name.len as usize) {
            *slot = latin1(c);
            name.len += 1;
        }
    };
    if wide {
        raw.chunks_exact(2).for_each(|c| push(u16::from_le_bytes([c[0], c[1]]) as u32));
    } else {
        // Enough for the Spanish letters: characters of one or two bytes.
        let mut first = 0;
        for &c in raw.iter().take(bytes) {
            match c {
                0..0x80 => push(c as u32),
                0xC0.. => first = c as u32 & 0x1F,
                _ => push(first << 6 | c as u32 & 0x3F),
            }
        }
    }
    Ok(name)
}

fn latin1(c: u32) -> u8 {
    match c {
        0..0x100 => c as u8,
        0x2018 | 0x2019 => b'\'',
        0x201C | 0x201D => b'"',
        0x2013 | 0x2014 => b'-',
        _ => b'?',
    }
}

/// Capital letter without accent, only to sort: Ñ goes between N and O, so the
/// letters from O on move one place.
fn plain(c: u8) -> u8 {
    let c = if c.is_ascii_lowercase() || (0xE0..=0xFE).contains(&c) { c - 0x20 } else { c };
    match c {
        0xC0..=0xC5 => b'A',
        0xC7 => b'C',
        0xC8..=0xCB => b'E',
        0xCC..=0xCF => b'I',
        0xD1 => b'N' + 1,
        0xD2..=0xD6 => b'O' + 1,
        0xD9..=0xDC => b'U' + 1,
        b'O'..=b'Z' => c + 1,
        _ => c,
    }
}
