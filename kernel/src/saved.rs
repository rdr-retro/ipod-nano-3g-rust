//! Small things that stay after turning off, in files of the disk.
//!
//! Each file has two copies, written in turns: if the power goes off
//! halfway, the other one is still there. A copy is a page with a mark, a
//! number that grows, the size and CRC-32 of the data, and then the data.

use crate::fat::{Entry, Fat, File, Reader};
use crate::flash::{Error, Flash, PAGE, Page, Result};

const MARK: &[u8; 4] = b"N3GG";

/// Name for the short entries of a folder: "NAME    EXT".
pub type Short = [u8; 11];

/// Pages in a copy.
fn pages(size: usize) -> u32 {
    1 + size.div_ceil(PAGE) as u32
}

fn open<N: Flash>(ftl: &mut N, fat: &Fat, folder: u32, name: &Short, page: &mut Page) -> Result<Option<Entry>> {
    let mut found = None;
    fat.visit(ftl, folder, page, |entry| {
        if entry.short == *name {
            found = Some(*entry);
        }
        found.is_none()
    })?;
    Ok(found)
}

/// Number of the copy that is good and newest, and which one it is.
fn newest<N: Flash>(file: &mut Reader<N>, out: &mut [u8]) -> Option<(u32, u32)> {
    let mut read = |which: u32, out: &mut [u8]| {
        let start = which * pages(out.len()) * PAGE as u32;
        let mut head = [0; 16];
        file.bytes(start, &mut head).ok()?;
        let word = |at: usize| u32::from_le_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
        if !head.starts_with(MARK) || word(8) as usize != out.len() {
            return None;
        }
        file.bytes(start + PAGE as u32, out).ok()?;
        (crc32(out) == word(12)).then_some((word(4), which))
    };
    let (a, b) = (read(0, out), read(1, out));
    match (a, b) {
        // The second one is what is in `out` now.
        (Some(a), Some(b)) if a.0 > b.0 => read(0, out),
        (Some(_), None) => read(0, out),
        _ => b,
    }
}

/// Reads what was saved. False if there is nothing good: `out` is not to be used.
pub fn load<N: Flash>(ftl: &mut N, fat: &Fat, folder: u32, name: &Short, out: &mut [u8], page: &mut Page) -> bool {
    let Ok(Some(entry)) = open(ftl, fat, folder, name, page) else { return false };
    newest(&mut Reader::new(ftl, fat, &mut File::new(&entry), page), out).is_some()
}

/// Saves `data`, always of the same size for each file. `old` is room of
/// that same size.
pub fn store<N: Flash>(
    ftl: &mut N,
    fat: &Fat,
    folder: u32,
    name: &Short,
    data: &[u8],
    old: &mut [u8],
    page: &mut Page,
) -> Result {
    let size = 2 * pages(data.len()) * PAGE as u32;
    let entry = match open(ftl, fat, folder, name, page)? {
        Some(entry) => entry,
        None => {
            fat.create(ftl, folder, name, size, page)?;
            open(ftl, fat, folder, name, page)?.ok_or(Error::NotFound)?
        }
    };
    if entry.size != size || entry.folder {
        return Err(Error::BadContext(8)); // it is not ours
    }
    let mut file = File::new(&entry);
    let mut file = Reader::new(ftl, fat, &mut file, page);
    let (number, which) = newest(&mut file, old).map_or((1, 0), |(number, which)| (number + 1, 1 - which));
    let start = which * pages(data.len());
    let mut buffer = [0; PAGE];
    for (i, part) in data.chunks(PAGE).enumerate() {
        buffer[..part.len()].copy_from_slice(part);
        buffer[part.len()..].fill(0);
        file.write(start + 1 + i as u32, &buffer)?;
    }
    // This page goes last: with it the copy is good.
    buffer.fill(0);
    buffer[..4].copy_from_slice(MARK);
    for (i, word) in [number, data.len() as u32, crc32(data)].into_iter().enumerate() {
        buffer[4 + 4 * i..][..4].copy_from_slice(&word.to_le_bytes());
    }
    file.write(start, &buffer)
}

/// The usual CRC-32, four bits at a time.
pub fn crc32(bytes: &[u8]) -> u32 {
    let table: [u32; 16] = core::array::from_fn(|i| {
        (0..4).fold(i as u32, |c, _| c >> 1 ^ if c & 1 != 0 { 0xEDB8_8320 } else { 0 })
    });
    !bytes.iter().fold(!0, |mut c, &b| {
        c ^= b as u32;
        c = c >> 4 ^ table[(c & 15) as usize];
        c >> 4 ^ table[(c & 15) as usize]
    })
}
