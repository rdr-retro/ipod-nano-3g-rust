//! The list of songs: every MP3 file of the disk, wherever it is, with what
//! its label (ID3) says. No hardware access, so it also builds on a PC.

use crate::fat::{Entry, Fat, File, Reader};
use crate::flash::{Flash, Page, Result};

/// More songs or folders than this are left out.
pub const MAX: usize = 2000;
const MAX_FOLDERS: usize = 500;
const TEXT: usize = 40;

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

    fn push(&mut self, c: u8) {
        if let Some(slot) = self.bytes.get_mut(self.len as usize) {
            *slot = c;
            self.len += 1;
        }
    }

    fn from(text: &[u8]) -> Name {
        let mut name = Name::EMPTY;
        text.iter().for_each(|&c| name.push(c));
        name
    }

    /// Without spaces at the end.
    fn trim(mut self) -> Name {
        while self.len > 0 && matches!(self.bytes[self.len as usize - 1], 0 | b' ') {
            self.len -= 1;
        }
        self
    }
}

#[derive(Clone, Copy)]
pub struct Song {
    pub title: Name,
    pub artist: Name,
    pub album: Name,
    pub seconds: u32,
    /// The file: first cluster and size.
    cluster: u32,
    size: u32,
}

impl Song {
    pub const EMPTY: Song =
        Song { title: Name::EMPTY, artist: Name::EMPTY, album: Name::EMPTY, seconds: 0, cluster: 0, size: 0 };

    /// What tells the file from the others, whatever its place in the list.
    pub fn mark(&self) -> (u32, u32) {
        (self.cluster, self.size)
    }

    pub fn file(&self) -> File {
        File::at(self.cluster, self.size)
    }
}

/// Songs in alphabetical order. It is big: meant for a static.
pub struct Songs {
    songs: [Song; MAX],
    /// Places in `songs`, sorted.
    order: [u16; MAX],
    count: usize,
    folders: [u32; MAX_FOLDERS],
}

impl Songs {
    pub const fn new() -> Songs {
        Songs { songs: [Song::EMPTY; MAX], order: [0; MAX], count: 0, folders: [0; MAX_FOLDERS] }
    }

    /// Goes through all the folders and then through the songs.
    pub fn load<N: Flash>(&mut self, ftl: &mut N, fat: &Fat, page: &mut Page) -> Result {
        self.count = 0;
        self.folders[0] = fat.root;
        let (mut next, mut known) = (0, 1);
        while next < known {
            let folder = self.folders[next];
            next += 1;
            let found = fat.visit(ftl, folder, page, |entry| {
                // The Mac leaves "._name" next to each file, and the bins of
                // Windows and Linux start with "$" and ".".
                if matches!(entry.name(), [] | [b'.' | b'$', ..]) {
                } else if entry.folder {
                    if known < MAX_FOLDERS && entry.cluster >= 2 {
                        self.folders[known] = entry.cluster;
                        known += 1;
                    }
                } else if entry.is_mp3() && entry.size > 0 && self.count < MAX {
                    self.songs[self.count] = Song {
                        title: file_title(entry),
                        cluster: entry.cluster,
                        size: entry.size,
                        ..Song::EMPTY
                    };
                    self.count += 1;
                }
                true
            });
            // Without the main folder there is nothing; a damaged one is skipped.
            if next == 1 {
                found?;
            }
        }
        for i in 0..self.count {
            let song = &mut self.songs[i];
            let mut file = song.file();
            // What cannot be read stays as it is, with the name of the file.
            let _ = read_label(&mut Reader::new(ftl, fat, &mut file, page), song);
            self.insert(i);
        }
        Ok(())
    }

    /// Puts the song number `i` in its place among those before it.
    fn insert(&mut self, i: usize) {
        let Songs { songs, order, .. } = self;
        let key = |song: &Song| song.title;
        let new = key(&songs[i]);
        let place = order[..i].partition_point(|&at| {
            let other = key(&songs[at as usize]);
            other.get().iter().map(|&c| plain(c)).le(new.get().iter().map(|&c| plain(c)))
        });
        order.copy_within(place..i, place + 1);
        order[place] = i as u16;
    }

    pub fn get(&self, index: usize) -> Option<&Song> {
        self.order[..self.count].get(index).map(|&at| &self.songs[at as usize])
    }

    pub fn find(&self, mark: (u32, u32)) -> Option<usize> {
        self.order[..self.count].iter().position(|&at| self.songs[at as usize].mark() == mark)
    }

    /// Copies to `out` the songs after the first `skip`. Returns how many there are.
    pub fn list(&self, skip: usize, out: &mut [Song]) -> usize {
        for (i, song) in out.iter_mut().enumerate() {
            let Some(found) = self.get(skip + i) else { break };
            *song = *found;
        }
        self.count
    }
}

/// Name of the file without ".mp3".
fn file_title(entry: &Entry) -> Name {
    let name = entry.name();
    let end = name.len().saturating_sub(4);
    Name::from(if name[end..].eq_ignore_ascii_case(b".mp3") { &name[..end] } else { name })
}

const fn be32(b: &[u8]) -> u32 {
    (b[0] as u32) << 24 | (b[1] as u32) << 16 | (b[2] as u32) << 8 | b[3] as u32
}
/// Numbers of the label: 7 bits in each byte.
fn seven(b: &[u8]) -> u32 {
    b.iter().fold(0, |n, &b| n << 7 | b as u32 & 0x7F)
}

/// Fills in what the file says of itself.
fn read_label<N: Flash>(file: &mut Reader<N>, song: &mut Song) -> Result {
    let mut head = [0; 10];
    file.read(0, &mut head)?;
    let mut sound = 0;
    let labelled = head.starts_with(b"ID3");
    if labelled {
        sound = seven(&head[6..10]).saturating_add(10);
        // If it is damaged, the length can still be found.
        let _ = frames(file, &head, sound, song);
    }
    let _ = read_length(file, sound, song);
    if !labelled && song.size >= 128 {
        old_label(file, song)?;
    }
    Ok(())
}

/// The pieces of an ID3v2 label, versions 2 to 4.
fn frames<N: Flash>(file: &mut Reader<N>, head: &[u8; 10], end: u32, song: &mut Song) -> Result {
    let version = head[3];
    let mut at = 10;
    if head[5] & 0x40 != 0 && version > 2 {
        let mut size = [0; 4];
        file.bytes(at, &mut size)?;
        at = at.saturating_add(if version == 4 { seven(&size) } else { be32(&size).saturating_add(4) });
    }
    let header = if version == 2 { 6 } else { 10 };
    for _ in 0..100 {
        if at.saturating_add(header) >= end {
            break;
        }
        let mut raw = [0; 10];
        file.bytes(at, &mut raw[..header as usize])?;
        let size = match version {
            2 => be32(&[0, raw[3], raw[4], raw[5]]),
            4 => seven(&raw[4..8]),
            _ => be32(&raw[4..8]),
        };
        if raw[0] == 0 || size > end - at {
            break;
        }
        let to = match &raw[..if version == 2 { 3 } else { 4 }] {
            b"TIT2" | b"TT2" => Some(&mut song.title),
            b"TPE1" | b"TP1" => Some(&mut song.artist),
            b"TALB" | b"TAL" => Some(&mut song.album),
            _ => None,
        };
        if let Some(to) = to {
            let mut text = [0; 4 + 2 * TEXT];
            // Version 4 can have the size again in front.
            let skip = if version == 4 && raw[9] & 1 != 0 { 4 } else { 0 };
            let length = (size.saturating_sub(skip) as usize).min(text.len());
            file.bytes(at + header + skip, &mut text[..length])?;
            let name = read_text(&text[..length], head[5] & 0x80 != 0);
            if !name.get().is_empty() {
                *to = name;
            }
        }
        at = at.saturating_add(header + size);
    }
    Ok(())
}

/// Text of a label: the first byte says how it is written.
fn read_text(raw: &[u8], unsynchronised: bool) -> Name {
    let mut name = Name::EMPTY;
    let Some((&kind, text)) = raw.split_first() else { return name };
    // Some labels put a zero behind each 0xFF.
    let mut before = 0;
    let mut bytes = text.iter().copied().filter(|&b| {
        let extra = unsynchronised && before == 0xFF && b == 0;
        before = b;
        !extra
    });
    if kind == 1 || kind == 2 {
        let mut big = kind == 2;
        while let (Some(a), Some(b)) = (bytes.next(), bytes.next()) {
            match (a, b) {
                (0xFF, 0xFE) => big = false,
                (0xFE, 0xFF) => big = true,
                (0, 0) => break,
                // The second half of a rare character
                _ if (if big { a } else { b }) & 0xFC == 0xDC => {}
                _ => name.push(latin1(if big { (a as u32) << 8 | b as u32 } else { (b as u32) << 8 | a as u32 })),
            }
        }
        return name.trim();
    }
    let (mut c, mut left) = (0, 0);
    for b in bytes.take_while(|&b| b != 0) {
        if kind != 3 {
            name.push(b);
            continue;
        }
        // UTF-8
        match b {
            0..0x80 => name.push(b),
            0xC0..0xE0 => (c, left) = (b as u32 & 0x1F, 1),
            0xE0..0xF0 => (c, left) = (b as u32 & 0xF, 2),
            0xF0.. => (c, left) = (b as u32 & 7, 3),
            _ if left > 0 => {
                (c, left) = (c << 6 | b as u32 & 0x3F, left - 1);
                if left == 0 {
                    name.push(latin1(c));
                }
            }
            _ => {}
        }
    }
    name.trim()
}

/// The label of the oldest files, at the end.
fn old_label<N: Flash>(file: &mut Reader<N>, song: &mut Song) -> Result {
    let mut raw = [0; 128];
    file.bytes(song.size - 128, &mut raw)?;
    if raw.starts_with(b"TAG") {
        for (to, at) in [(&mut song.title, 3), (&mut song.artist, 33), (&mut song.album, 63)] {
            let text = &raw[at..at + 30];
            let end = text.iter().position(|&b| b == 0).unwrap_or(30);
            let name = Name::from(&text[..end]).trim();
            if !name.get().is_empty() {
                *to = name;
            }
        }
    }
    Ok(())
}

/// How long it lasts, from the first piece of sound.
fn read_length<N: Flash>(file: &mut Reader<N>, sound: u32, song: &mut Song) -> Result {
    const KBPS: [[u16; 15]; 2] = [
        [0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320],
        [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160],
    ];
    let mut raw = [0; 512];
    let mut at = sound;
    // There may be zeros between the label and the sound.
    for _ in 0..64 {
        let count = file.read(at, &mut raw)?;
        for i in 0..count.saturating_sub(3) {
            // Layer 3, with a bit rate and a sample rate that exist
            let h = &raw[i..i + 4];
            let (rate, bits) = ((h[2] >> 2 & 3) as usize, (h[2] >> 4) as usize);
            if h[0] != 0xFF || h[1] & 0xE6 != 0xE2 || h[1] >> 3 & 3 == 1 || rate == 3 || bits == 0 || bits == 15 {
                continue;
            }
            let first = h[1] >> 3 & 3 == 3; // MPEG 1
            let mono = h[3] >> 6 == 3;
            let hz = [44100, 48000, 32000][rate] >> match h[1] >> 3 & 3 { 3 => 0, 2 => 1, _ => 2 };
            let kbps = KBPS[!first as usize][bits] as u32;
            // Files of variable rate say how many pieces they have.
            let mut info = [0; 64];
            file.read(at + i as u32, &mut info)?;
            let side = 4 + match (first, mono) { (true, false) => 32, (false, true) => 9, _ => 17 };
            let pieces = match &info[side..side + 4] {
                b"Xing" | b"Info" if info[side + 7] & 1 != 0 => be32(&info[side + 8..]),
                _ if info[36..].starts_with(b"VBRI") => be32(&info[36 + 14..]),
                _ => 0,
            };
            song.seconds = if pieces > 0 {
                let samples = if first { 1152 } else { 576 };
                pieces.saturating_mul(samples) / hz
            } else {
                song.size.saturating_sub(at) / (kbps * 125)
            };
            return Ok(());
        }
        if count < raw.len() {
            break;
        }
        at += count as u32 - 3;
    }
    Ok(())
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
