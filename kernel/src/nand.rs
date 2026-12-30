//! NAND flash controller, read only: this file has no program or erase
//! commands. After Rockbox's `nand-nano3g.c` (C) 2009 Michael Sparmann,
//! (C) 2026 Andrew Rice, GPLv2 or later. Only for 2 KB page chips.

use crate::ftl::{BANKS, Error, Nand, Page, Result, Spare};
use crate::hw::*;

/// Hynix, 1 GB per bank: the only chip that ftl.rs knows.
const CHIP: u32 = 0xA514_D3AD;

const FMC: u32 = 0x38A0_0000;
const CTRL0: u32 = FMC;
const CTRL1: u32 = FMC + 0x04;
const CMD: u32 = FMC + 0x08;
const ADDR0: u32 = FMC + 0x0C;
const ADDR1: u32 = FMC + 0x10;
const ADDR2: u32 = FMC + 0x14;
const ANUM: u32 = FMC + 0x2C;
const DNUM: u32 = FMC + 0x30;
const STAT: u32 = FMC + 0x48;
const FIFO: u32 = FMC + 0x80;

const RESET: u32 = 0xFF;
const READ_ID: u32 = 0x90;
const READ_STATUS: u32 = 0x70;
const READ: u32 = 0x00;
const READ_START: u32 = 0x30;

const CMD_DONE: u32 = 1 << 1;
const ADDR_DONE: u32 = 1 << 2;
const DATA_DONE: u32 = 1 << 3;
const STORED: u32 = 1 << 20;
const STATUS_DONE: u32 = 1 << 23;
const ECC_ERRORS: u32 = 1 << 27;

fn wait_for(cond: impl Fn() -> bool) -> Result {
    wait(cond).map_err(|_| Error::Nand)
}
/// Waits for a flag of STAT and clears it.
fn done(flag: u32) -> Result {
    wait_for(|| rd(STAT) & flag != 0)?;
    wr(STAT, flag);
    Ok(())
}
fn command(cmd: u32) -> Result {
    wr(CMD, cmd);
    done(CMD_DONE)
}
fn select(bank: u32) {
    wr(CTRL0, 4 << 16 | 3 << 12 | 1 << 11 | 1 | 1 << (bank + 1));
}

/// Waits until the chip is ready, and leaves it sending its status.
fn wait_ready() -> Result {
    wr(ADDR2, 1);
    command(READ_STATUS)?;
    let start = now_us();
    loop {
        wr(CTRL1, 0xCA);
        if (0..10_000).any(|_| rd(FMC + 0x4C) & 1 << 6 != 0) {
            break;
        }
        if now_us().wrapping_sub(start) > 200_000 {
            return Err(Error::Nand);
        }
    }
    wr(STAT, STATUS_DONE);
    wr(CTRL1, 0x20);
    wr(ADDR2, 0);
    wr(CTRL1, 0xE0);
    Ok(())
}

fn identify(bank: u32) -> Result<u32> {
    select(bank);
    command(RESET)?;
    delay_us(5000);
    wait_ready()?;

    command(READ_ID)?;
    wr(ANUM, 0);
    wr(ADDR0, 0);
    wr(CTRL1, 1);
    done(ADDR_DONE)?;
    wr(DNUM, 7);
    wr(ADDR2, 1);
    wr(STAT, DATA_DONE);
    wr(CTRL1, 0x1C2);
    wait_for(|| rd(STAT) & DATA_DONE != 0)?;
    wr(ADDR2, 0x100);
    wr(CTRL1, 0x340);
    let id = rd(FIFO);
    let _ = rd(FIFO);
    wr(STAT, !0);
    Ok(id)
}

/// Turns the controller on and checks that the chips are the known ones.
/// The error carries the ID found, 0 if there was no answer.
pub fn init() -> core::result::Result<(), u32> {
    wr(PWRCON0, rd(PWRCON0) & !(1 << 8 | 1 << 12)); // NAND and its ECC
    let port = |n: u32| GPIO + n * 0x20;
    wr(port(10), rd(port(10)) & 0xFFFF_0000 | 0x2222);
    wr(port(9), rd(port(9)) & !0x000F_000F | 0x0002_0002);
    wr(port(8), 0x2222_2222);
    for bank in 0..BANKS {
        match identify(bank) {
            Ok(CHIP) => {}
            Ok(id) => return Err(id),
            Err(_) => return Err(0),
        }
    }
    Ok(())
}

/// To be used after init().
pub struct Chips;

impl Nand for Chips {
    fn read(&mut self, bank: u32, page: u32, data: &mut Page, spare: &mut Spare) -> Result {
        select(bank);
        command(READ)?;
        wr(ANUM, 4);
        wr(ADDR0, page << 16);
        wr(ADDR1, page >> 16 & 0xFF);
        wr(CTRL1, 1);
        done(ADDR_DONE)?;
        command(READ_START)?;
        wait_ready()?;
        command(READ)?; // from status back to data

        let mut failed = false;
        for (i, chunk) in data.0.chunks_exact_mut(512).enumerate() {
            failed |= !read_chunk(i as u32, chunk)?;
        }

        // Have the controller decode the spare area.
        wr(FMC + 0x78, 0x5140);
        wr(FMC + 0x7C, 2);
        wait_for(|| rd(FMC + 0x7C) & 2 == 0)?;
        *spare = [0x60, 0x64, 0x68].map(|at| rd(FMC + at));
        wr(STAT, !0); // stale flags would spoil the next read
        if failed { Err(Error::Nand) } else { Ok(()) }
    }
}

/// Moves 512 bytes to memory, correcting them. False if it could not.
fn read_chunk(chunk: u32, to: &mut [u8]) -> Result<bool> {
    const CORRECTION: u32 = FMC + 0x840;
    let (half, upper) = (chunk & 1, chunk >> 1);
    let sub = half + 4;
    let mut good = true;

    wr(STAT, ECC_ERRORS);
    wr(FMC + 0x24, if upper != 0 { 0x10 } else { 0 });
    wr(ADDR2, 1 << sub);
    wr(DNUM, 0xF);
    wr(CTRL1, 0x32);
    done(DATA_DONE)?;

    wr(DNUM, 0x1FF);
    wr(ADDR2, 1 << half);
    wr(FMC + 0x24, 0);
    wr(CTRL1, 0x22);
    done(DATA_DONE)?;
    if rd(STAT) & ECC_ERRORS != 0 {
        wr(CORRECTION, 0x7F);
        wr(FMC + 0x814, 0x0100_0180);
        wr(FMC + 0x80C, 1 << (sub + 8) | upper << 16 | 1 << (half + 8) | 1);
        wait_for(|| rd(CORRECTION) & 1 << 2 != 0)?;
        wr(CORRECTION, 1 << 2);
        good = rd(FMC + 0x810) & 1 == 0;
    }

    // The controller itself writes to memory. The data cache is off.
    wr(FMC + 0x34, to.as_mut_ptr() as u32);
    wr(FMC + 0x38, 7);
    wr(CTRL0, rd(CTRL0) & !(1 << 10) | 1 << 24 | 1);
    wr(ADDR2, 1 << (half + 8));
    wr(CTRL1, 0x1A0);
    done(STORED)?;
    // Tell the compiler that `to` has changed.
    unsafe { core::arch::asm!("/* {0} */", in(reg) to.as_mut_ptr(), options(nostack)) };
    Ok(good)
}
