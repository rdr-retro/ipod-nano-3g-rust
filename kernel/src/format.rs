//! Leaves the whole internal memory as one empty FAT32 disk. Only in builds
//! with the feature `format`, that are for this and nothing else.

use crate::disk::GAP;
use crate::flash::{Chips, Flash, PAGE, Page, Result};

/// Disks count in sectors of two pages.
const SECTOR: u32 = 2 * PAGE as u32;
/// First sector of the partition: the same that the computer sees.
const START: u32 = GAP / 2;
const RESERVED: u32 = 32;
/// Sectors in a cluster: 16 KB.
const CLUSTER: u32 = 4;
const LABEL: &[u8; 11] = b"IPOD       ";

fn put(page: &mut Page, at: usize, bytes: &[u8]) {
    page.0[at..at + bytes.len()].copy_from_slice(bytes);
}
fn put32(page: &mut Page, at: usize, value: u32) {
    put(page, at, &value.to_le_bytes());
}

/// Fills a range of pages with zeros.
fn clear(chips: &mut Chips, from: u32, to: u32) -> Result {
    // Not a constant: that would take room in the program.
    static mut ZEROS: [u8; 8 * PAGE] = [0; 8 * PAGE];
    // SAFETY: nobody writes there.
    let zeros = unsafe { &*(&raw const ZEROS) };
    let mut at = from;
    while at < to {
        let count = (to - at).min(8 - at % 8);
        chips.write(at, &zeros[..count as usize * PAGE])?;
        at += count;
    }
    Ok(())
}

/// Everything new goes where Apple's system was, and the table that says
/// where the partition is goes last: until then the disk is the one before.
pub fn format(chips: &mut Chips, page: &mut Page) -> Result {
    let total = chips.pages() / 2;
    let size = total - START;
    let fat = (size - RESERVED) / (CLUSTER * SECTOR / 4 + 2) + 1;
    let data = START + RESERVED + 2 * fat;
    let clusters = (START + size - data) / CLUSTER;

    // From the first page after the table to the partition there was, or at
    // least to the end of the main folder.
    chips.read(0, page)?;
    let old = (446..510).step_by(16).filter(|&at| matches!(page.0[at + 4], 0x0B | 0x0C)).map(|at| page.u32(at + 8)).next();
    let end = old.unwrap_or(0).clamp(data + CLUSTER, total);
    clear(chips, 2, 2 * end)?;

    page.0.fill(0);
    put(page, 0, b"\xEB\x58\x90MSWIN4.1");
    put(page, 11, &(SECTOR as u16).to_le_bytes());
    page.0[13] = CLUSTER as u8;
    page.0[14] = RESERVED as u8;
    page.0[16] = 2; // tables
    page.0[21] = 0xF8;
    put(page, 24, &[63, 0, 255, 0]);
    put32(page, 28, START);
    put32(page, 32, size);
    put32(page, 36, fat);
    page.0[44] = 2; // main folder
    page.0[48] = 1; // counts
    page.0[50] = 6; // copy of this
    page.0[64] = 0x80;
    page.0[66] = 0x29;
    put32(page, 67, crate::hw::now_us());
    put(page, 71, LABEL);
    put(page, 82, b"FAT32   ");
    put(page, 510, &[0x55, 0xAA]);
    chips.write(2 * START, &page.0)?;
    chips.write(2 * (START + 6), &page.0)?;

    page.0.fill(0);
    put32(page, 0, 0x4161_5252);
    put32(page, 484, 0x6141_7272);
    put32(page, 488, clusters - 1);
    put32(page, 492, 3);
    put(page, 510, &[0x55, 0xAA]);
    chips.write(2 * (START + 1), &page.0)?;
    chips.write(2 * (START + 7), &page.0)?;

    page.0.fill(0);
    for (i, value) in [0x0FFF_FFF8, 0x0FFF_FFFF, 0x0FFF_FFFF].into_iter().enumerate() {
        put32(page, 4 * i, value);
    }
    chips.write(2 * (START + RESERVED), &page.0)?;
    chips.write(2 * (START + RESERVED + fat), &page.0)?;

    page.0.fill(0);
    put(page, 0, LABEL);
    page.0[11] = 0x08;
    chips.write(2 * data, &page.0)?;
    chips.sync()?;

    page.0.fill(0);
    put(page, 446, &[0, 0xFE, 0xFF, 0xFF, 0x0C, 0xFE, 0xFF, 0xFF]);
    put32(page, 454, START);
    put32(page, 458, size);
    put(page, 510, &[0x55, 0xAA]);
    chips.write(0, &page.0)?;
    chips.sync()
}
