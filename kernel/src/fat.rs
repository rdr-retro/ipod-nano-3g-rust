//! FAT32, read only, on top of the flash translation layer.

use crate::ftl::{Error, Ftl, Nand, PAGE, Page, Result};

/// Names are cut to this length.
pub const NAME: usize = 40;
const ENTRY: usize = 32;

#[derive(Clone, Copy, PartialEq)]
pub struct Entry {
    /// Latin-1, `len` bytes.
    name: [u8; NAME],
    len: u8,
    pub folder: bool,
    pub cluster: u32,
    pub size: u32,
}

impl Entry {
    pub const EMPTY: Entry = Entry { name: [0; NAME], len: 0, folder: false, cluster: 0, size: 0 };

    pub fn name(&self) -> &[u8] {
        &self.name[..self.len as usize]
    }
}

/// Where things are, in pages of the disk.
#[derive(Clone, Copy)]
pub struct Fat {
    table: u32,
    data: u32,
    cluster_pages: u32,
    pub root: u32,
}

impl Fat {
    /// Finds the first FAT32 partition.
    pub fn open<N: Nand>(ftl: &mut Ftl<N>, page: &mut Page) -> Result<Fat> {
        let error = Err(Error::BadContext(6));
        ftl.read(0, page)?;
        let partition = (446..510).step_by(16).find(|&at| matches!(page.0[at + 4], 0x0B | 0x0C));
        let Some(at) = partition else { return error };
        // iPods with 2 KB pages count in sectors of 4 KB.
        let start = page.u32(at + 8) * 2;

        ftl.read(start, page)?;
        let sector_pages = page_u16(page, 11) / PAGE as u32;
        let cluster_sectors = page.0[13] as u32;
        if page.u16(510) != 0xAA55 || sector_pages == 0 || cluster_sectors == 0 {
            return error;
        }
        let table = start + page_u16(page, 14) * sector_pages;
        Ok(Fat {
            table,
            data: table + page.0[16] as u32 * page.u32(36) * sector_pages,
            cluster_pages: cluster_sectors * sector_pages,
            root: page.u32(44),
        })
    }

    fn next<N: Nand>(&self, ftl: &mut Ftl<N>, cluster: u32, page: &mut Page) -> Result<Option<u32>> {
        let entries = PAGE as u32 / 4;
        ftl.read(self.table + cluster / entries, page)?;
        let next = page.u32(4 * (cluster % entries) as usize) & 0x0FFF_FFFF;
        Ok((2..0x0FFF_FFF7).contains(&next).then_some(next))
    }

    /// Copies to `out` the entries of a folder after the first `skip`, and
    /// returns how many it has. Hidden ones are included: the music is there.
    pub fn list<N: Nand>(
        &self,
        ftl: &mut Ftl<N>,
        folder: u32,
        skip: usize,
        out: &mut [Entry],
        page: &mut Page,
    ) -> Result<usize> {
        let mut found = 0;
        let mut entry = Entry::EMPTY; // its long name comes before it
        let mut cluster = Some(folder);
        // The limit is against a damaged chain that never ends.
        for _ in 0..1000 {
            let Some(at) = cluster.filter(|&at| at >= 2) else { break };
            for i in 0..self.cluster_pages {
                ftl.read(self.data + (at - 2) * self.cluster_pages + i, page)?;
                for raw in page.0.chunks_exact(ENTRY) {
                    match (raw[0], raw[11]) {
                        (0, _) => return Ok(found),
                        (0xE5, _) => entry = Entry::EMPTY,
                        (_, 0x0F) => long_name(&mut entry, raw),
                        (_, attributes) => {
                            // Neither the volume name, nor "." and ".."
                            if attributes & 0x08 == 0 && raw[0] != b'.' {
                                finish(&mut entry, raw);
                                if let Some(slot) = found.checked_sub(skip).and_then(|i| out.get_mut(i)) {
                                    *slot = entry;
                                }
                                found += 1;
                            }
                            entry = Entry::EMPTY;
                        }
                    }
                }
            }
            cluster = self.next(ftl, at, page)?;
        }
        Ok(found)
    }
}

/// For fields that are not aligned.
fn page_u16(page: &Page, at: usize) -> u32 {
    page.u16(at) as u32
}

/// Adds a piece of 13 UTF-16 characters to the name.
fn long_name(entry: &mut Entry, raw: &[u8]) {
    let start = ((raw[0] & 0x1F).max(1) as usize - 1) * 13;
    let places = (1..11).step_by(2).chain((14..26).step_by(2)).chain((28..32).step_by(2));
    for (i, at) in places.enumerate() {
        let c = u16::from_le_bytes([raw[at], raw[at + 1]]);
        if c == 0 || c == 0xFFFF || start + i >= NAME {
            break;
        }
        entry.name[start + i] = if c < 256 { c as u8 } else { b'?' };
        entry.len = entry.len.max((start + i + 1) as u8);
    }
}

/// Fills in the rest from the main entry, and the short name if there is no other.
fn finish(entry: &mut Entry, raw: &[u8]) {
    if entry.len == 0 {
        let mut push = |c: u8| {
            entry.name[entry.len as usize] = c;
            entry.len += 1;
        };
        raw[..8].iter().filter(|&&c| c != b' ').for_each(|&c| push(c));
        if raw[8] != b' ' {
            push(b'.');
            raw[8..11].iter().filter(|&&c| c != b' ').for_each(|&c| push(c));
        }
    }
    let half = |at: usize| u16::from_le_bytes([raw[at], raw[at + 1]]) as u32;
    entry.folder = raw[11] & 0x10 != 0;
    entry.cluster = half(20) << 16 | half(26);
    entry.size = half(30) << 16 | half(28);
}
