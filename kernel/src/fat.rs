//! FAT32, on top of the flash translation layer.

use crate::flash::{Error, Flash, PAGE, Page, Result};

/// Names are cut to this length.
pub const NAME: usize = 40;
const ENTRY: usize = 32;

#[derive(Clone, Copy, PartialEq)]
pub struct Entry {
    /// Latin-1, `len` bytes.
    name: [u8; NAME],
    len: u8,
    /// The name may be cut; this one is always whole: "NAME    EXT".
    pub short: [u8; 11],
    pub folder: bool,
    pub cluster: u32,
    pub size: u32,
}

impl Entry {
    pub const EMPTY: Entry = Entry { name: [0; NAME], len: 0, short: [0; 11], folder: false, cluster: 0, size: 0 };

    pub fn name(&self) -> &[u8] {
        &self.name[..self.len as usize]
    }

    pub fn is_mp3(&self) -> bool {
        self.short[8..].eq_ignore_ascii_case(b"MP3")
    }
}

/// Where things are, in pages of the disk.
#[derive(Clone, Copy)]
pub struct Fat {
    table: u32,
    /// Copies of the table, and pages in each.
    tables: (u32, u32),
    /// Page with the count of free clusters.
    counts: u32,
    data: u32,
    cluster_pages: u32,
    pub root: u32,
    /// The partition: first page, pages and kind.
    pub partition: (u32, u32, u8),
}

impl Fat {
    /// Finds the first FAT32 partition.
    pub fn open<N: Flash>(ftl: &mut N, page: &mut Page) -> Result<Fat> {
        let error = Err(Error::BadContext(6));
        ftl.read(0, page)?;
        let partition = (446..510).step_by(16).find(|&at| matches!(page.0[at + 4], 0x0B | 0x0C));
        let Some(at) = partition else { return error };
        // iPods with 2 KB pages count in sectors of 4 KB.
        let start = page.u32(at + 8).wrapping_mul(2);
        let partition = (start, page.u32(at + 12).wrapping_mul(2), page.0[at + 4]);

        ftl.read(start, page)?;
        let sector_pages = page_u16(page, 11) / PAGE as u32;
        let cluster_sectors = page.0[13] as u32;
        if page.u16(510) != 0xAA55 || sector_pages == 0 || cluster_sectors == 0 {
            return error;
        }
        let table = start.wrapping_add(page_u16(page, 14) * sector_pages);
        let table_pages = page.u32(36).wrapping_mul(sector_pages);
        Ok(Fat {
            table,
            tables: (page.0[16] as u32, table_pages),
            counts: start.wrapping_add(page_u16(page, 48) * sector_pages),
            data: table_pages.wrapping_mul(page.0[16] as u32).wrapping_add(table),
            cluster_pages: cluster_sectors * sector_pages,
            root: page.u32(44),
            partition,
        })
    }

    fn next<N: Flash>(&self, ftl: &mut N, cluster: u32, page: &mut Page) -> Result<Option<u32>> {
        let entries = PAGE as u32 / 4;
        ftl.read(self.table.wrapping_add(cluster / entries), page)?;
        let next = page.u32(4 * (cluster % entries) as usize) & 0x0FFF_FFFF;
        Ok((2..0x0FFF_FFF7).contains(&next).then_some(next))
    }

    /// Calls `each` with every entry of a folder until it returns false.
    /// Hidden ones are included: the music is there.
    pub fn visit<N: Flash>(
        &self,
        ftl: &mut N,
        folder: u32,
        page: &mut Page,
        mut each: impl FnMut(&Entry) -> bool,
    ) -> Result {
        let mut entry = Entry::EMPTY; // its long name comes before it
        let mut cluster = Some(folder);
        // The limit is against a damaged chain that never ends.
        for _ in 0..1000 {
            let Some(at) = cluster.filter(|&at| at >= 2) else { break };
            for i in 0..self.cluster_pages {
                ftl.read(self.place(at).wrapping_add(i), page)?;
                for raw in page.0.chunks_exact(ENTRY) {
                    match (raw[0], raw[11]) {
                        (0, _) => return Ok(()),
                        (0xE5, _) => entry = Entry::EMPTY,
                        (_, 0x0F) => long_name(&mut entry, raw),
                        (_, attributes) => {
                            // Neither the volume name, nor "." and ".."
                            if attributes & 0x08 == 0 && raw[0] != b'.' {
                                finish(&mut entry, raw);
                                if !each(&entry) {
                                    return Ok(());
                                }
                            }
                            entry = Entry::EMPTY;
                        }
                    }
                }
            }
            cluster = self.next(ftl, at, page)?;
        }
        Ok(())
    }

    /// Makes a file of zeros or whatever was there, with a name like
    /// "NAME    EXT", in a folder that does not have it. The computer must
    /// not be using the disk. If the power goes off halfway some room is
    /// lost, and nothing else.
    pub fn create<N: Flash>(&self, ftl: &mut N, folder: u32, name: &[u8; 11], size: u32, page: &mut Page) -> Result {
        const ENTRIES: u32 = PAGE as u32 / 4;
        let count = size.div_ceil(self.cluster_pages * PAGE as u32);
        let end = self.end();
        // Free clusters in a row
        let (mut first, mut found) = (0, 0);
        for cluster in 2..end.min(self.tables.1.saturating_mul(ENTRIES)) {
            if cluster == 2 || cluster % ENTRIES == 0 {
                ftl.read(self.table.wrapping_add(cluster / ENTRIES), page)?;
            }
            if page.u32(4 * (cluster % ENTRIES) as usize) & 0x0FFF_FFFF != 0 {
                found = 0;
                continue;
            }
            if found == 0 {
                first = cluster;
            }
            found += 1;
            if found == count {
                break;
            }
        }
        // And a free place in the folder, looked for before writing
        let (at, place) = self.free_entry(ftl, folder, page)?;
        if found < count || count == 0 {
            return Err(Error::OutOfRange);
        }
        // How many are free is not known any more: the computer counts them.
        ftl.read(self.counts, page)?;
        if page.u32(484) == 0x6141_7272 {
            page.0[488..496].fill(0xFF);
            ftl.write(self.counts, &page.0)?;
        }
        for index in first / ENTRIES..=(first + count - 1) / ENTRIES {
            ftl.read(self.table.wrapping_add(index), page)?;
            for cluster in first.max(index * ENTRIES)..(first + count).min((index + 1) * ENTRIES) {
                let next = if cluster + 1 == first + count { 0x0FFF_FFFF } else { cluster + 1 };
                page.0[4 * (cluster % ENTRIES) as usize..][..4].copy_from_slice(&next.to_le_bytes());
            }
            for copy in 0..self.tables.0 {
                ftl.write(self.table.wrapping_add(copy * self.tables.1 + index), &page.0)?;
            }
        }
        ftl.read(at, page)?;
        let entry = &mut page.0[place..place + ENTRY];
        entry.fill(0);
        entry[..11].copy_from_slice(name);
        entry[11] = 0x20;
        entry[20..22].copy_from_slice(&((first >> 16) as u16).to_le_bytes());
        entry[26..28].copy_from_slice(&(first as u16).to_le_bytes());
        entry[28..32].copy_from_slice(&size.to_le_bytes());
        // 1 January 2027
        for date in [16, 18, 24] {
            entry[date..date + 2].copy_from_slice(&(47u16 << 9 | 1 << 5 | 1).to_le_bytes());
        }
        ftl.write(at, &page.0)
    }

    /// Room for files, and how much of it is free, in KB.
    pub fn space<N: Flash>(&self, ftl: &mut N, page: &mut Page) -> Result<(u32, u32)> {
        const ENTRIES: u32 = PAGE as u32 / 4;
        let end = self.end().min(self.tables.1.saturating_mul(ENTRIES));
        let mut free = 0;
        for index in 0..end.div_ceil(ENTRIES) {
            ftl.read(self.table.wrapping_add(index), page)?;
            let from = if index == 0 { 2 } else { 0 };
            let to = (end - index * ENTRIES).min(ENTRIES);
            free += (from..to).filter(|&i| page.u32(4 * i as usize) & 0x0FFF_FFFF == 0).count() as u32;
        }
        let size = self.cluster_pages * (PAGE as u32 / 1024);
        Ok((end.saturating_sub(2).saturating_mul(size), free.saturating_mul(size)))
    }

    /// Number of the cluster after the last one.
    fn end(&self) -> u32 {
        2 + (self.partition.0.wrapping_add(self.partition.1).wrapping_sub(self.data)) / self.cluster_pages
    }

    /// Page and place in it.
    fn free_entry<N: Flash>(&self, ftl: &mut N, folder: u32, page: &mut Page) -> Result<(u32, usize)> {
        let mut cluster = Some(folder);
        for _ in 0..1000 {
            let Some(now) = cluster.filter(|&at| at >= 2) else { break };
            for i in 0..self.cluster_pages {
                let at = self.place(now).wrapping_add(i);
                ftl.read(at, page)?;
                if let Some(place) = (0..PAGE).step_by(ENTRY).find(|&place| matches!(page.0[place], 0 | 0xE5)) {
                    return Ok((at, place));
                }
            }
            cluster = self.next(ftl, now, page)?;
        }
        Err(Error::OutOfRange)
    }

    /// First page of a cluster.
    fn place(&self, cluster: u32) -> u32 {
        // On a damaged disk it can be anything: flash.rs checks it.
        (cluster - 2).wrapping_mul(self.cluster_pages).wrapping_add(self.data)
    }

    /// Copies to `out` the entries of a folder after the first `skip`, and
    /// returns how many it has.
    pub fn list<N: Flash>(
        &self,
        ftl: &mut N,
        folder: u32,
        skip: usize,
        out: &mut [Entry],
        page: &mut Page,
    ) -> Result<usize> {
        let mut found = 0usize;
        self.visit(ftl, folder, page, |entry| {
            if let Some(slot) = found.checked_sub(skip).and_then(|i| out.get_mut(i)) {
                *slot = *entry;
            }
            found += 1;
            true
        })?;
        Ok(found)
    }

    /// Finds a file or folder by its path from the root.
    pub fn find<N: Flash>(&self, ftl: &mut N, path: &[&[u8]], page: &mut Page) -> Result<Entry> {
        let mut at = Entry { cluster: self.root, folder: true, ..Entry::EMPTY };
        for name in path {
            let mut found = None;
            self.visit(ftl, at.cluster, page, |entry| {
                if entry.name().eq_ignore_ascii_case(name) {
                    found = Some(*entry);
                }
                found.is_none()
            })?;
            at = found.ok_or(Error::NotFound)?;
        }
        Ok(at)
    }
}

/// An open file. Remembers the last cluster used, to go on from there.
#[derive(Clone, Copy)]
pub struct File {
    start: u32,
    size: u32,
    /// Position in the chain, and the cluster there.
    last: (u32, u32),
}

impl File {
    pub fn new(entry: &Entry) -> File {
        File::at(entry.cluster, entry.size)
    }
    pub fn at(cluster: u32, size: u32) -> File {
        File { start: cluster, size, last: (0, cluster) }
    }
}

/// Reads any part of a file.
pub struct Reader<'a, N> {
    ftl: &'a mut N,
    fat: &'a Fat,
    file: &'a mut File,
    page: &'a mut Page,
    /// Page of the file that is in `page`.
    loaded: Option<u32>,
}

impl<'a, N: Flash> Reader<'a, N> {
    pub fn new(ftl: &'a mut N, fat: &'a Fat, file: &'a mut File, page: &'a mut Page) -> Self {
        Reader { ftl, fat, file, page, loaded: None }
    }

    fn load(&mut self, wanted: u32) -> Result {
        if self.loaded == Some(wanted) {
            return Ok(());
        }
        let at = self.locate(wanted)?;
        self.ftl.read(at, self.page)?;
        self.loaded = Some(wanted);
        Ok(())
    }

    /// Writes a page of the file, that must be inside it.
    pub fn write(&mut self, index: u32, data: &[u8; PAGE]) -> Result {
        if index >= self.file.size / PAGE as u32 {
            return Err(Error::OutOfRange);
        }
        let at = self.locate(index)?;
        self.ftl.write(at, data)
    }

    /// Page of the disk where a page of the file is.
    fn locate(&mut self, wanted: u32) -> Result<u32> {
        self.loaded = None;
        let position = wanted / self.fat.cluster_pages;
        if position < self.file.last.0 {
            self.file.last = (0, self.file.start);
        }
        while self.file.last.0 < position {
            let (at, cluster) = self.file.last;
            let next = self.fat.next(self.ftl, cluster, self.page)?;
            self.file.last = (at + 1, next.ok_or(Error::OutOfRange)?);
        }
        let cluster = self.file.last.1;
        if cluster < 2 {
            return Err(Error::OutOfRange);
        }
        let first = self.fat.place(cluster);
        Ok(first.wrapping_add(wanted % self.fat.cluster_pages))
    }

    pub fn bytes(&mut self, at: u32, out: &mut [u8]) -> Result {
        if at.checked_add(out.len() as u32).is_none_or(|end| end > self.file.size) {
            return Err(Error::OutOfRange);
        }
        let mut at = at as usize;
        let mut out = out;
        while !out.is_empty() {
            self.load((at / PAGE) as u32)?;
            let count = out.len().min(PAGE - at % PAGE);
            let (now, later) = out.split_at_mut(count);
            now.copy_from_slice(&self.page.0[at % PAGE..][..count]);
            at += count;
            out = later;
        }
        Ok(())
    }

    /// Like bytes(), but stops at the end of the file. Returns how many there were.
    pub fn read(&mut self, at: u32, out: &mut [u8]) -> Result<usize> {
        let count = out.len().min(self.file.size.saturating_sub(at) as usize);
        self.bytes(at, &mut out[..count])?;
        Ok(count)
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
    entry.short.copy_from_slice(&raw[..11]);
    entry.folder = raw[11] & 0x10 != 0;
    entry.cluster = half(20) << 16 | half(26);
    entry.size = half(30) << 16 | half(28);
}
