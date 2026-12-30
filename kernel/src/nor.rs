//! The boot chip (SST25VF080B, on SPI port 0): checks and changes the program
//! that starts when the iPod is turned on. After Rockbox's
//! `norboot-s5l8702.c`, `spi-s5l8702.c` and `crypto-s5l8702.c` (C) 2009
//! Michael Sparmann and others, GPLv2 or later.
//!
//! The rest of the chip is never written: before SLOT there are data unique
//! to each iPod, and behind it Apple's other programs.

use crate::hw::*;

/// Where the program is, and all the room it has.
const SLOT: u32 = 0x8000;
pub const ROOM: usize = 0x2_0000;
/// Every program has this in front.
pub const HEADER: usize = 0x800;
const SECTOR: usize = 0x1000;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Fault {
    /// The chip does not answer as it should. Nothing was written.
    Chip = 1,
    /// The signature of the program there cannot be worked out. Nothing was written.
    Signature,
    /// Not a program for this iPod. Nothing was written.
    Foreign,
    /// It could not be written, and the one before is back.
    Restored,
    /// It could not be written, and the one before neither.
    Broken,
}
type Result<T = ()> = core::result::Result<T, Fault>;

// ---- SPI ----

const SPI: u32 = 0x3C30_0000;
const STATUS: u32 = SPI + 0x08;
const GATE: u32 = 1 << 2; // in PWRCON1
const PCON0: u32 = GPIO;
const GPIOCMD: u32 = GPIO + 0x200;

/// Gives the pins back when it is dropped.
struct Chip {
    pins: u32,
}

impl Chip {
    fn open() -> Chip {
        let pins = rd(PCON0);
        wr(PCON0, pins & !0xFFFF | 0x2222);
        select(false);
        wr(PWRCON1, rd(PWRCON1) & !GATE);
        wr(STATUS, 0xF);
        wr(SPI, rd(SPI) | 0xC);
        wr(SPI + 0x30, 4); // 54 MHz / 5
        wr(SPI + 0x0C, 6);
        wr(SPI + 0x04, 0x1_0618);
        wr(SPI, rd(SPI) | 0xC);
        wr(SPI, 1);
        Chip { pins }
    }

    fn byte(&mut self, out: u8) -> Result<u8> {
        wr(SPI + 0x34, 1);
        until(|| rd(STATUS) & 0x1F0 != 0x100)?;
        wr(SPI + 0x10, out as u32);
        until(|| rd(STATUS) & 0x3E00 != 0)?;
        Ok(rd(SPI + 0x20) as u8)
    }

    /// Sends an order. The answer to its last byte comes back.
    fn order(&mut self, bytes: &[u8]) -> Result<u8> {
        select(true);
        let result = bytes.iter().try_fold(0, |_, &b| self.byte(b));
        select(false);
        result
    }

    fn ready(&mut self) -> Result {
        let start = now_us();
        while self.order(&[0x05, 0xFF])? & 1 != 0 {
            if now_us().wrapping_sub(start) > 500_000 {
                return Err(Fault::Chip);
            }
        }
        Ok(())
    }

    fn read(&mut self, at: u32, out: &mut [u8]) -> Result {
        self.ready()?;
        select(true);
        let [_, a, b, c] = at.to_be_bytes();
        let result = [3, a, b, c].into_iter().try_for_each(|b| self.byte(b).map(drop)).and_then(|_| {
            out.iter_mut().try_for_each(|slot| {
                *slot = self.byte(0xFF)?;
                Ok(())
            })
        });
        select(false);
        result
    }

    /// Lets it be written for one operation, or protects it all again.
    fn unlock(&mut self, on: bool) -> Result {
        if !on {
            self.order(&[0x04])?;
        }
        self.order(&[0x50])?;
        self.order(&[0x01, if on { 0 } else { 0x1C }])?;
        if on {
            self.order(&[0x06])?;
        }
        Ok(())
    }

    /// Erases a sector of the slot.
    fn erase(&mut self, sector: usize) -> Result {
        assert!(sector < ROOM / SECTOR);
        let [_, a, b, c] = (SLOT + (sector * SECTOR) as u32).to_be_bytes();
        self.ready()?;
        self.unlock(true)?;
        self.order(&[0x20, a, b, c])?;
        self.ready()?;
        self.unlock(false)
    }

    /// Writes a sector of the slot, already erased.
    fn program(&mut self, sector: usize, data: &[u8]) -> Result {
        assert!(sector < ROOM / SECTOR && data.len() == SECTOR);
        let [_, a, b, c] = (SLOT + (sector * SECTOR) as u32).to_be_bytes();
        self.ready()?;
        self.unlock(true)?;
        for (i, pair) in data.chunks_exact(2).enumerate() {
            if i == 0 {
                self.order(&[0xAD, a, b, c, pair[0], pair[1]])?;
            } else {
                self.order(&[0xAD, pair[0], pair[1]])?;
            }
            self.ready()?;
        }
        self.unlock(false)?;
        self.ready()
    }

    /// The first sector goes last: if the power goes off halfway there is no
    /// valid program, and the iPod waits for one through USB.
    fn write(&mut self, image: &[u8]) -> Result {
        self.erase(0)?;
        for (i, data) in image.chunks_exact(SECTOR).enumerate().skip(1).chain([(0, &image[..SECTOR])]) {
            if i > 0 {
                self.erase(i)?;
            }
            if data.iter().any(|&b| b != 0xFF) {
                self.program(i, data)?;
            }
        }
        Ok(())
    }

    fn holds(&mut self, image: &[u8], buffer: &mut [u8]) -> Result<bool> {
        self.read(SLOT, buffer)?;
        Ok(image == buffer)
    }
}

impl Drop for Chip {
    fn drop(&mut self) {
        select(false);
        wr(PWRCON1, rd(PWRCON1) | GATE);
        wr(PCON0, self.pins);
    }
}

fn select(on: bool) {
    wr(GPIOCMD, 0xE | !on as u32);
}

fn until(cond: impl Fn() -> bool) -> Result {
    wait(cond).map_err(|_| Fault::Chip)
}

// ---- Signature: SHA-1, encrypted with a key that is inside this processor ----

const SHA: u32 = 0x3800_0000;
const AES: u32 = 0x38C0_0000;

fn sha1(data: &[u8]) -> Result<[u32; 5]> {
    wr(PWRCON0, rd(PWRCON0) & !1);
    wr(SHA + 0x04, 1);
    until(|| rd(SHA) & 1 == 0)?;
    wr(SHA + 0x04, 0);
    wr(SHA, 0);
    let block = |bytes: &[u8]| {
        for (i, word) in bytes.chunks_exact(4).enumerate() {
            wr(SHA + 0x40 + 4 * i as u32, u32::from_le_bytes([word[0], word[1], word[2], word[3]]));
        }
        wr(SHA, rd(SHA) | 1 << 1);
        until(|| rd(SHA) & 1 == 0)?;
        wr(SHA, rd(SHA) | 1 << 3);
        Ok(())
    };
    let blocks = data.chunks_exact(64);
    let rest = blocks.remainder();
    for bytes in blocks {
        block(bytes)?;
    }
    // The end: a one, zeros and the size in bits.
    let mut last = [0; 128];
    last[..rest.len()].copy_from_slice(rest);
    last[rest.len()] = 0x80;
    let size = if rest.len() < 56 { 64 } else { 128 };
    last[size - 4..size].copy_from_slice(&(data.len() as u32 * 8).to_be_bytes());
    for bytes in last[..size].chunks_exact(64) {
        block(bytes)?;
    }
    let hash = [0, 1, 2, 3, 4].map(|i| rd(SHA + 0x20 + 4 * i));
    wr(PWRCON0, rd(PWRCON0) | 1);
    Ok(hash)
}

/// `place`: 16 bytes that the AES unit can use, by their address without cache.
fn sign(data: &[u8], place: u32) -> Result<[u8; 16]> {
    use crate::mmu::UNCACHED;
    let hash = sha1(data)?;
    (0..4).for_each(|i| wr(place + UNCACHED + 4 * i as u32, hash[i]));
    wr(PWRCON0, rd(PWRCON0) & !(1 << 10));
    (0..4).for_each(|i| wr(AES + 0x74 + 4 * i, 0));
    let unique = 2u32;
    for (at, value) in [
        (0x08, 1),
        (0x08, 0),
        (0x00, 1),
        (0x10, 0),
        (0x6C, unique),
        (0x88, !unique),
        (0x8C, 0),
        (0x14, 9), // encrypt
        (0x18, 16),
        (0x20, place),
        (0x24, 16),
        (0x28, place),
        (0x2C, 16),
        (0x30, place),
        (0x34, 16),
        (0x04, 1),
    ] {
        wr(AES + at, value);
    }
    until(|| rd(AES + 0x0C) & 0xF != 0)?;
    wr(PWRCON0, rd(PWRCON0) | 1 << 10);
    let mut out = [0; 16];
    for (i, word) in out.chunks_exact_mut(4).enumerate() {
        word.copy_from_slice(&rd(place + UNCACHED + 4 * i as u32).to_le_bytes());
    }
    Ok(out)
}

// ---- Programs ----

/// The header: "8702", "1.0", kind of encryption, entry, size, signature of
/// the program, zeros, and at SIGNED the signature of all that.
const SIGNED: usize = 64;

/// What was in the slot, and what is going to be.
pub struct Change<'a> {
    pub new: &'a mut [u8; ROOM],
    pub old: &'a mut [u8; ROOM],
    /// Physical address of 16 bytes for the AES unit.
    pub place: u32,
}

impl Change<'_> {
    /// Reads the slot and leaves `new` ready. Writes nothing. False if there
    /// is nothing to change. `new` has a program of `size` bytes behind
    /// HEADER; or, if it is `whole`, a copy of the slot of this same iPod.
    pub fn prepare(&mut self, size: usize, whole: bool) -> Result<bool> {
        let mut chip = Chip::open();
        let mut start = [0; 4];
        chip.read(0, &mut start)?;
        if &start != b"gfCS" {
            return Err(Fault::Chip);
        }
        chip.read(SLOT, self.old)?;
        drop(chip);
        // If the signature of what is there comes out right, ours will too.
        if !self.signed(false)? {
            return Err(Fault::Signature);
        }
        if whole {
            if !self.signed(true)? {
                return Err(Fault::Foreign);
            }
            return Ok(self.new != self.old);
        }
        if size == 0 || size > ROOM - HEADER {
            return Err(Fault::Foreign);
        }
        let size = size.next_multiple_of(16);
        self.new[HEADER + size..].fill(0xFF);
        let signature = sign(&self.new[HEADER..HEADER + size], self.place)?;
        let header = &mut self.new[..HEADER];
        header.fill(0);
        header[..8].copy_from_slice(b"87021.0\x02"); // signed, not encrypted
        header[12..16].copy_from_slice(&(size as u32).to_le_bytes());
        header[16..32].copy_from_slice(&signature);
        let signature = sign(&header[..SIGNED], self.place)?;
        self.new[SIGNED..SIGNED + 16].copy_from_slice(&signature);
        Ok(self.new != self.old)
    }

    fn signed(&self, new: bool) -> Result<bool> {
        let image: &[u8; ROOM] = if new { self.new } else { self.old };
        Ok(image.starts_with(b"87021.0") && sign(&image[..SIGNED], self.place)? == image[SIGNED..SIGNED + 16])
    }

    /// Writes `new`, after prepare(). `buffer` is to read it again.
    pub fn commit(&mut self, buffer: &mut [u8; ROOM]) -> Result {
        let mut chip = Chip::open();
        for (image, tries, result) in [(&*self.new, 2, Ok(())), (&*self.old, 3, Err(Fault::Restored))] {
            for _ in 0..tries {
                if chip.write(image).is_ok() && chip.holds(image, buffer) == Ok(true) {
                    return result;
                }
            }
        }
        Err(Fault::Broken)
    }
}
