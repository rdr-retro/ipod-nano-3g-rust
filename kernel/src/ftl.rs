//! Apple's flash translation layer (Whimory), read only: finds where the
//! NAND keeps each logical page. After Rockbox's `ftl-nano3g.c`
//! (C) 2009 Michael Sparmann, (C) 2026 Andrew Rice, GPLv2 or later.
//!
//! No hardware access, so it can also be run on a PC. Only for the 4 GB unit
//! with four A514D3AD chips.

pub const PAGE: usize = 2048;
pub const BANKS: u32 = 4;
/// Physical blocks in each bank, and pages in each block.
pub const BLOCKS: u32 = 4096;
pub const BLOCK_PAGES: u32 = 128;

/// A virtual block joins two physical blocks ("planes") of every bank.
const PLANES: u32 = 2;
/// Reserved virtual blocks in each plane, to replace bad ones.
const SPARES: u32 = 89;
const REMAP: usize = (PLANES * SPARES) as usize;
const VBLOCKS: u32 = BLOCKS / PLANES - SPARES;
const VBLOCK_PAGES: u32 = BLOCK_PAGES * PLANES * BANKS;
const LOGICAL_BLOCKS: usize = 1936;
const LOGS: usize = 17;
const NO_PAGE: u16 = 0xFFFF;

// Page types, in the spare area.
const DATA: u32 = 0x40;
/// Closes a virtual block written in order.
const DATA_LAST: u32 = 0x41;
const FTL_CONTEXT: u32 = 0x43;
const FTL_MAP: u32 = 0x44;
const FTL_LOG: u32 = 0x45;
const VFL_CONTEXT: u32 = 0x80;
const ERASED: u32 = 0xFF;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Error {
    /// The chip did not answer, or the data could not be corrected.
    Nand,
    /// No bad-block table in this bank.
    NoVfl(u32),
    /// No context, or a page that is not what it should be.
    BadContext(u8),
    /// The page belongs to another place of the disk.
    WrongPage,
    OutOfRange,
    /// No such file, or nothing useful in it.
    NotFound,
}

pub type Result<T = ()> = core::result::Result<T, Error>;

#[repr(C, align(32))]
pub struct Page(pub [u8; PAGE]);

impl Page {
    pub fn u16(&self, at: usize) -> u16 {
        u16::from_le_bytes([self.0[at], self.0[at + 1]])
    }
    pub fn u32(&self, at: usize) -> u32 {
        self.u16(at) as u32 | (self.u16(at + 2) as u32) << 16
    }
}

pub type Spare = [u32; 3];

/// The chips. There is no way to write on purpose.
pub trait Nand {
    fn read(&mut self, bank: u32, page: u32, data: &mut Page, spare: &mut Spare) -> Result;
}

/// Pages of a logical block written after its main copy.
#[derive(Clone, Copy)]
struct Log {
    usn: u32,
    vblock: u16,
    logical: u16,
    /// For each page of the logical block, where it is in `vblock`.
    pages: [u16; VBLOCK_PAGES as usize],
}

/// About 52 KB: meant for a fixed place in memory.
pub struct Ftl<N> {
    nand: N,
    spare: Spare,
    remap: [[u16; REMAP]; BANKS as usize],
    map: [u16; LOGICAL_BLOCKS],
    /// Two more than the disk can have, to choose among them in rebuild().
    logs: [Log; LOGS + 2],
    used_logs: usize,
    /// Used by rebuild(): when each block of `map` was written.
    map_usn: [u32; LOGICAL_BLOCKS],
}

impl<N: Nand> Ftl<N> {
    #[allow(dead_code)] // the iPod starts from zeroed memory, see storage.rs
    pub const fn new(nand: N) -> Self {
        const LOG: Log = Log { usn: 0, vblock: 0, logical: 0, pages: [NO_PAGE; VBLOCK_PAGES as usize] };
        Ftl {
            nand,
            spare: [0; 3],
            remap: [[0; REMAP]; BANKS as usize],
            map: [0; LOGICAL_BLOCKS],
            logs: [LOG; LOGS + 2],
            used_logs: 0,
            map_usn: [0; LOGICAL_BLOCKS],
        }
    }

    /// Reads a physical page and returns its type.
    fn physical(&mut self, bank: u32, page: u32, data: &mut Page) -> Result<u32> {
        // Like Apple's system, try again before giving up.
        if self.nand.read(bank, page, data, &mut self.spare).is_err() {
            self.nand.read(bank, page, data, &mut self.spare)?;
        }
        Ok(self.spare[2] >> 8 & 0xFF)
    }

    /// Reads page `page` of virtual block `vblock` and returns its type.
    fn virtual_page(&mut self, vblock: u32, page: u32, data: &mut Page) -> Result<u32> {
        let bank = page % BANKS;
        let plane = page / BANKS % PLANES;
        let mut block = PLANES * vblock + plane;
        // A bad block is replaced by the reserved one of the slot naming it.
        if let Some(slot) = self.remap[bank as usize].iter().position(|&b| b as u32 == block) {
            let slot = slot as u32;
            block = PLANES * (VBLOCKS + slot % SPARES) + slot / SPARES;
        }
        self.physical(bank, block * BLOCK_PAGES + page / (BANKS * PLANES), data)
    }

    pub fn mount(&mut self, data: &mut Page) -> Result {
        let mut newest = 0;
        let mut control = [0u32; 3];
        for bank in 0..BANKS {
            self.open_bank(bank, data)?;
            for (i, slot) in self.remap[bank as usize].iter_mut().enumerate() {
                *slot = data.u16(0x2C + 2 * i);
            }
            if bank == 0 || data.u32(0) > newest {
                newest = data.u32(0);
                control = [4, 6, 8].map(|at| data.u16(at) as u32);
            }
        }
        self.load_context(control, data)
    }

    /// One of the 8 copies of a bad-block table, starting at `page`.
    fn vfl_context(&mut self, bank: u32, block: u32, page: u32, data: &mut Page) -> bool {
        (page..page + 8).any(|page| {
            self.physical(bank, block * BLOCK_PAGES + page, data) == Ok(VFL_CONTEXT)
                && self.spare[2] & 0xFF == 0
                && checksum_ok(data)
        })
    }

    /// Leaves in `data` the newest bad-block table of a bank.
    fn open_bank(&mut self, bank: u32, data: &mut Page) -> Result {
        let error = Err(Error::NoVfl(bank));
        // Any table says which four blocks the tables are in.
        if !(1..200).any(|block| self.vfl_context(bank, block, 0, data)) {
            return error;
        }
        let ring = [0x694, 0x696, 0x698, 0x69A].map(|at| data.u16(at) as u32);

        // The newest block has the lowest count.
        let mut best: Option<(u32, u32)> = None;
        for block in ring {
            if block < BLOCKS && self.vfl_context(bank, block, 0, data) {
                let count = self.spare[0];
                if count != 0 && best.is_none_or(|(least, _)| count <= least) {
                    best = Some((count, block));
                }
            }
        }
        let Some((_, block)) = best else { return error };
        let mut last = 0;
        while last + 8 < BLOCK_PAGES && self.vfl_context(bank, block, last + 8, data) {
            last += 8;
        }
        if self.vfl_context(bank, block, last, data) { Ok(()) } else { error }
    }

    fn load_context(&mut self, control: [u32; 3], data: &mut Page) -> Result {
        // The newest control block is the one starting with the lowest count.
        let mut best: Option<(u32, u32)> = None;
        for vblock in control {
            if vblock >= VBLOCKS {
                continue;
            }
            if let Ok(FTL_CONTEXT..=0x4F) = self.virtual_page(vblock, 0, data) {
                if best.is_none_or(|(least, _)| self.spare[0] < least) {
                    best = Some((self.spare[0], vblock));
                }
            }
        }
        let (_, vblock) = best.ok_or(Error::BadContext(0))?;

        // It is written in order: look for the last written page.
        let (mut written, mut erased) = (0, VBLOCK_PAGES);
        while erased - written > 1 {
            let middle = (written + erased) / 2;
            if self.virtual_page(vblock, middle, data) == Ok(ERASED) {
                erased = middle;
            } else {
                written = middle;
            }
        }
        // Anything after the context means that the disk changed since, for
        // example because the iPod was reset without shutting it down.
        if self.virtual_page(vblock, written, data)? != FTL_CONTEXT {
            return self.rebuild(control, data);
        }

        let map_pages = [0x38, 0x3C].map(|at| data.u32(at));
        let mut log_pages = [0u32; LOGS];
        for (i, page) in log_pages.iter_mut().enumerate() {
            *page = data.u32(0x110 + 4 * i);
        }
        let mut slots = [None; LOGS];
        for (i, slot) in slots.iter_mut().enumerate() {
            let at = 0x1A4 + 20 * i;
            let vblock = data.u16(at + 4);
            if vblock != 0xFFFF {
                *slot = Some((data.u32(at), vblock, data.u16(at + 6)));
            }
        }

        for (i, page) in map_pages.into_iter().enumerate() {
            self.table_page(page, FTL_MAP, i, data)?;
            for (j, entry) in self.map.iter_mut().skip(i * PAGE / 2).take(PAGE / 2).enumerate() {
                *entry = data.u16(2 * j);
                if *entry as u32 >= VBLOCKS {
                    return Err(Error::BadContext(1));
                }
            }
        }

        // The table of each log takes exactly one page.
        self.used_logs = 0;
        for (i, slot) in slots.into_iter().enumerate() {
            let Some((usn, vblock, logical)) = slot else { continue };
            if vblock as u32 >= VBLOCKS || logical as usize >= LOGICAL_BLOCKS {
                return Err(Error::BadContext(2));
            }
            self.table_page(log_pages[i], FTL_LOG, i, data)?;
            let log = &mut self.logs[self.used_logs];
            (log.usn, log.vblock, log.logical) = (usn, vblock, logical);
            for (j, page) in log.pages.iter_mut().enumerate() {
                *page = data.u16(2 * j);
            }
            self.used_logs += 1;
        }
        Ok(())
    }

    /// Works out the tables from the data itself, like Apple's system does
    /// after an unclean shutdown, but only in memory.
    fn rebuild(&mut self, control: [u32; 3], data: &mut Page) -> Result {
        // Blocks written out of order. Apart from the main copies there are
        // only the 20 of the free pool and the 3 of control.
        let mut candidates = [(0u16, 0u16, 0u32); 64];
        let mut count = 0;
        let mut max_usn = 0;
        self.map.fill(NO_PAGE);
        for vblock in (0..VBLOCKS).filter(|vblock| !control.contains(vblock)) {
            let main = match self.virtual_page(vblock, VBLOCK_PAGES - 1, data) {
                Ok(DATA_LAST) => true,
                Ok(DATA) => false,
                Err(_) | Ok(ERASED) if self.virtual_page(vblock, 0, data) == Ok(DATA) => false,
                _ => continue,
            };
            let (logical, usn) = ((self.spare[0] / VBLOCK_PAGES) as usize, self.spare[1]);
            if logical >= LOGICAL_BLOCKS {
                continue;
            }
            max_usn = usn.max(max_usn);
            if !main {
                let slot = candidates.get_mut(count).ok_or(Error::BadContext(3))?;
                *slot = (vblock as u16, logical as u16, usn);
                count += 1;
            } else if self.map[logical] == NO_PAGE || usn > self.map_usn[logical] {
                self.map[logical] = vblock as u16;
                self.map_usn[logical] = usn;
            }
        }

        // At most one log for each logical block, newer than its main copy.
        self.used_logs = 0;
        for &(vblock, logical, usn) in &candidates[..count] {
            let place = logical as usize;
            if self.map[place] == NO_PAGE {
                self.scan_log(LOGS + 1, vblock, logical, usn, data);
                let pages = &self.logs[LOGS + 1].pages;
                if pages.iter().enumerate().all(|(i, &at)| at == NO_PAGE || at as usize == i) {
                    self.map[place] = vblock;
                    self.map_usn[place] = usn;
                    continue;
                }
            } else if usn < self.map_usn[place] {
                continue;
            }
            let same = self.logs[..self.used_logs].iter().position(|log| log.logical == logical);
            let Some(slot) = same else {
                if self.used_logs > LOGS {
                    return Err(Error::BadContext(4));
                }
                self.scan_log(self.used_logs, vblock, logical, usn, data);
                self.used_logs += 1;
                continue;
            };
            // Two logs: the newer one, unless it was being written when the
            // power went and does not have yet all that the other has.
            self.scan_log(LOGS + 1, vblock, logical, usn, data);
            let (old, new) = (&self.logs[slot], &self.logs[LOGS + 1]);
            let (late, early) = if new.usn > old.usn { (new, old) } else { (old, new) };
            let complete = late.usn != max_usn
                || early.pages.iter().zip(&late.pages).all(|(e, l)| *e == NO_PAGE || *l != NO_PAGE);
            if complete == (new.usn > old.usn) {
                self.logs.copy_within(LOGS + 1..LOGS + 2, slot);
            }
        }
        // One too many: the one being written last is left out.
        if self.used_logs > LOGS {
            let last = self.logs[..self.used_logs].iter().position(|log| log.usn == max_usn);
            self.logs.copy_within(LOGS..LOGS + 1, last.ok_or(Error::BadContext(5))?);
            self.used_logs = LOGS;
        }
        Ok(())
    }

    /// Fills a log with what is written in its virtual block.
    fn scan_log(&mut self, slot: usize, vblock: u16, logical: u16, usn: u32, data: &mut Page) {
        let log = &mut self.logs[slot];
        (log.usn, log.vblock, log.logical) = (usn, vblock, logical);
        log.pages.fill(NO_PAGE);
        for at in 0..VBLOCK_PAGES {
            match self.virtual_page(vblock as u32, at, data) {
                Ok(ERASED) => break, // it is written in order
                Ok(_) => {
                    let index = (self.spare[0] % VBLOCK_PAGES) as usize;
                    self.logs[slot].pages[index] = at as u16;
                }
                Err(_) => {}
            }
        }
    }

    /// Reads page `index` of a table that the context keeps at `at`.
    fn table_page(&mut self, at: u32, kind: u32, index: usize, data: &mut Page) -> Result {
        let vblock = at / VBLOCK_PAGES;
        if vblock >= VBLOCKS
            || self.virtual_page(vblock, at % VBLOCK_PAGES, data)? != kind
            || self.spare[1] as usize & 0xFFFF != index
        {
            return Err(Error::BadContext(kind as u8));
        }
        Ok(())
    }

    /// Reads a logical page of the disk.
    pub fn read(&mut self, page: u32, data: &mut Page) -> Result {
        let logical = page / VBLOCK_PAGES;
        let index = page % VBLOCK_PAGES;
        let Some(&vblock) = self.map.get(logical as usize) else { return Err(Error::OutOfRange) };
        // The newest log that has the page wins over the main copy.
        let (vblock, index) = self.logs[..self.used_logs]
            .iter()
            .filter(|log| log.logical as u32 == logical)
            .map(|log| (log.usn, log.vblock, log.pages[index as usize]))
            .filter(|log| (log.2 as u32) < VBLOCK_PAGES)
            .max_by_key(|log| log.0)
            .map_or((vblock, index), |log| (log.1, log.2 as u32));
        if vblock == NO_PAGE {
            data.0.fill(0xFF); // never written
            return Ok(());
        }
        match self.virtual_page(vblock as u32, index, data)? {
            DATA | DATA_LAST if self.spare[0] != page => Err(Error::WrongPage),
            _ => Ok(()),
        }
    }
}

fn checksum_ok(data: &Page) -> bool {
    let (mut sum, mut xor) = (0xAABB_CCDDu32, 0xAABB_CCDDu32);
    for at in (0..0x7F8).step_by(4) {
        sum = sum.wrapping_add(data.u32(at));
        xor ^= data.u32(at);
    }
    sum == data.u32(0x7F8) && xor == data.u32(0x7FC)
}
