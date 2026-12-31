//! USB device controller (Synopsys DesignWare) and what every USB device has
//! to answer. After Rockbox's `usb-designware.c` (C) 2009-2014 Michael
//! Sparmann, Amaury Pouly, Marcin Bukat, Castor Munoz, GPLv2 or later.
//! It is attended to by asking, without interrupts.

use crate::disk::{CHUNK, Disk, Pages, Pipe, SERIAL};
use crate::hw::*;
use crate::mmu::UNCACHED;

const OTG: u32 = 0x3840_0000;
const PHY: u32 = 0x3C40_0000;
const GAHBCFG: u32 = OTG + 0x08;
const GUSBCFG: u32 = OTG + 0x0C;
const GRSTCTL: u32 = OTG + 0x10;
const GINTSTS: u32 = OTG + 0x14;
const DCFG: u32 = OTG + 0x800;
const DCTL: u32 = OTG + 0x804;
const DSTS: u32 = OTG + 0x808;
const DAINTMSK: u32 = OTG + 0x81C;
const PCGCCTL: u32 = OTG + 0xE00;

/// Registers of an endpoint: IN is what goes to the computer.
const IN: u32 = OTG + 0x900;
const OUT: u32 = OTG + 0xB00;
const CTL: u32 = 0x00;
const INT: u32 = 0x08;
const SIZE: u32 = 0x10;
const ADDRESS: u32 = 0x14;
const fn ep(side: u32, number: u32, register: u32) -> u32 {
    side + number * 0x20 + register
}

const ENABLE: u32 = 1 << 31;
const DISABLE: u32 = 1 << 30;
const FIRST: u32 = 1 << 28; // starts again with packets of type 0
const SET_NAK: u32 = 1 << 27;
const CLEAR_NAK: u32 = 1 << 26;
const STALL: u32 = 1 << 21;
const DONE: u32 = 1 << 0;
const SETUP: u32 = 1 << 3;

const RESET: u32 = 1 << 12;
const SPEED_KNOWN: u32 = 1 << 13;

/// Reserved memory, apart from the system. The controller reads and writes it.
const MEMORY: u32 = 0x0838_0000;
const CONTROL_IN: u32 = MEMORY;
const CONTROL_OUT: u32 = MEMORY + 0x400;
const PACKET: u32 = MEMORY + 0x800;
const PLACES: u32 = MEMORY + 0x1000;

/// Of pid.codes, for tests. Computers know a disk by its class.
const VENDOR: u16 = 0x1209;
const PRODUCT: u16 = 0x0001;

/// What is being answered.
#[derive(Clone, Copy, PartialEq)]
enum Control {
    Nothing,
    /// Data on its way: next byte and how many are left.
    Data(u32, u32),
    /// An empty packet that ends it.
    Status,
}

pub struct Usb {
    on: bool,
    control: Control,
    /// A full answer of whole packets needs an empty one behind.
    empty_after: bool,
    /// The computer has accepted us.
    configured: bool,
    fast: bool,
    ep_in: u32,
    ep_out: u32,
    disk: Disk,
    /// See Disk::model.
    pub model: [u8; 16],
    pub maker: [u8; 8],
    /// Somebody at the other side has asked something.
    host: bool,
}

/// To change bits of a register.
fn set(register: u32, bits: u32) {
    wr(register, rd(register) | bits);
}

impl Usb {
    pub const fn new() -> Usb {
        Usb {
            on: false,
            control: Control::Nothing,
            empty_after: false,
            configured: false,
            fast: false,
            ep_in: 1,
            ep_out: 2,
            disk: Disk::new(1),
            model: *b"nano 3G Rust    ",
            maker: *b"iPod    ",
            host: false,
        }
    }

    pub fn connected(&self) -> bool {
        self.configured
    }

    /// There is a computer, even if it has not accepted us. A charger never
    /// asks anything.
    pub fn host(&self) -> bool {
        self.host
    }

    /// Turns the controller on and shows up in the computer.
    /// The disk has `blocks`.
    pub fn start(&mut self, blocks: u32) -> Result {
        self.stop();
        self.disk = Disk::new(blocks);
        (self.disk.model, self.disk.maker) = (self.model, self.maker);
        self.host = false;
        wr(PWRCON0, rd(PWRCON0) & !(1 << 2));
        wr(PWRCON1, rd(PWRCON1) & !(1 << 3));
        wr(PHY, 0);
        delay_us(10);
        wr(PHY + 0x1C, 1);
        wr(PHY + 0x44, 0xE3F);
        wr(PHY + 0x08, 1);
        delay_us(10);
        wr(PHY + 0x08, 0);
        delay_us(10);
        wr(PHY + 0x18, 0x600);
        wr(PHY + 0x04, 0);
        delay_us(400);
        wr(PCGCCTL, 0);
        // It has to count the packets of a whole CHUNK.
        if rd(OTG + 0x4C) >> 4 & 7 < 3 || rd(OTG + 0x4C) & 0xF < 4 {
            return Err(Timeout);
        }

        const LINK: u32 = 1 << 3 | 5 << 10; // 16 bits to the PHY, and its delay
        wr(GUSBCFG, LINK);
        delay_us(100);
        wait(|| rd(GRSTCTL) & 1 << 31 != 0)?;
        wr(GRSTCTL, 1);
        wait(|| rd(GRSTCTL) & 1 == 0)?;
        wait(|| rd(GRSTCTL) & 1 << 31 != 0)?;

        // Its memory: to receive, to answer orders and to send data.
        const RECEIVE: u32 = 0x360;
        const ANSWER: u32 = 0x40;
        const SEND: u32 = 0x180;
        wr(OTG + 0x24, RECEIVE);
        wr(OTG + 0x28, ANSWER << 16 | RECEIVE);
        wr(OTG + 0x104, SEND << 16 | (RECEIVE + ANSWER));
        flush(0x10)?;
        wr(GRSTCTL, 1 << 4);
        wait(|| rd(GRSTCTL) & 1 << 4 == 0)?;
        wr(GUSBCFG, LINK);
        wr(OTG + 0x18, 0); // no interrupts: only flags
        wr(GAHBCFG, 5 << 1 | 1 << 5); // DMA, 8 words at a time
        wr(DCFG, 1 << 2); // any speed
        wr(OTG + 0x830, 1 << 27 | 8 << 17 | 1 << 16);
        wr(OTG + 0x814, SETUP | DONE);
        wr(OTG + 0x810, SETUP | DONE);
        wr(DAINTMSK, !0);

        // The first endpoints that work in each direction.
        let kinds = rd(OTG + 0x44);
        let find = |other: u32, usual: u32| (1..6).find(|i| kinds >> (2 * i) & 3 != other).unwrap_or(usual);
        self.ep_in = find(2, 1);
        self.ep_out = (1..6)
            .find(|&i| kinds >> (2 * i) & 3 != 1 && i != self.ep_in)
            .unwrap_or(2);

        self.on = true;
        self.forget();
        wr(GINTSTS, !0);
        wr(DCTL, 1 << 1);
        delay_us(3000);
        wr(DCTL, rd(DCTL) & !(1 << 1));
        Ok(())
    }

    /// Goes away from the computer.
    pub fn stop(&mut self) {
        if self.on {
            wr(DCTL, 1 << 1);
            delay_us(3000);
            wr(PCGCCTL, 1);
            wr(PHY, 0xF);
            delay_us(10);
            wr(PHY + 0x08, 7);
            delay_us(10);
            wr(PWRCON0, rd(PWRCON0) | 1 << 2);
            wr(PWRCON1, rd(PWRCON1) | 1 << 3);
        }
        self.on = false;
        self.configured = false;
        self.control = Control::Nothing;
    }

    /// To be called often. Answers the computer and moves some data; not for
    /// longer than a few milliseconds.
    pub fn poll(&mut self, memory: &mut impl Pages) {
        if !self.on {
            return;
        }
        let start = now_us();
        loop {
            self.attend();
            if !self.configured {
                return;
            }
            let mut pipe = Bulk { ep_in: self.ep_in, ep_out: self.ep_out, fast: self.fast };
            if !self.disk.step(&mut pipe, memory) || now_us().wrapping_sub(start) > 6000 {
                return;
            }
        }
    }

    /// Stops everything, as after a reset.
    fn forget(&mut self) {
        self.configured = false;
        self.control = Control::Nothing;
        for i in 0..6 {
            halt(i);
            let _ = halt_out(i);
        }
        self.disk.reset();
    }

    fn attend(&mut self) {
        let flags = rd(GINTSTS);
        if flags & RESET != 0 {
            wr(GINTSTS, RESET);
            wr(DCFG, rd(DCFG) & !0x7F0);
            self.forget();
        }
        if flags & SPEED_KNOWN != 0 {
            wr(GINTSTS, SPEED_KNOWN);
            self.fast = rd(DSTS) >> 1 & 3 == 0;
            await_setup();
        }
        let sent = rd(ep(IN, 0, INT));
        wr(ep(IN, 0, INT), sent);
        let came = rd(ep(OUT, 0, INT));
        wr(ep(OUT, 0, INT), came);
        if came & SETUP != 0 {
            self.host = true;
            // It cancels whatever was going on.
            let mut request = [0u8; 8];
            for i in 0..2 {
                request[4 * i..][..4].copy_from_slice(&rd(CONTROL_OUT + UNCACHED + 4 * i as u32).to_le_bytes());
            }
            halt(0);
            self.control = Control::Nothing;
            await_setup();
            self.request(request);
            return;
        }
        if came & DONE != 0 && came & 1 << 15 == 0 {
            // The computer has got our data.
            await_setup();
        }
        if sent & DONE != 0 {
            self.go_on();
        }
    }

    fn answer(&mut self, data: &[u8], asked: usize) {
        let size = data.len().min(asked);
        for (i, piece) in data[..size].chunks(4).enumerate() {
            let mut word = [0; 4];
            word[..piece.len()].copy_from_slice(piece);
            wr(CONTROL_IN + UNCACHED + 4 * i as u32, u32::from_le_bytes(word));
        }
        self.empty_after = size < asked && size % 64 == 0;
        self.control = Control::Data(0, size as u32);
        self.go_on();
    }

    /// Sends the next packet of an answer, or ends it.
    fn go_on(&mut self) {
        match self.control {
            Control::Data(at, left) if left > 0 || self.empty_after => {
                let size = left.min(64);
                self.empty_after &= left > 0;
                self.control = Control::Data(at + size, left - size);
                transmit(0, CONTROL_IN + at, size, 1);
            }
            Control::Data(..) => {
                // All sent: let the empty packet of the computer in.
                self.control = Control::Nothing;
                set(ep(OUT, 0, CTL), ENABLE | CLEAR_NAK);
            }
            Control::Status | Control::Nothing => self.control = Control::Nothing,
        }
    }

    fn accept(&mut self) {
        self.control = Control::Status;
        transmit(0, CONTROL_IN, 0, 1);
    }

    fn refuse(&mut self) {
        // The next request clears it.
        set(ep(IN, 0, CTL), STALL);
        set(ep(OUT, 0, CTL), STALL);
    }

    fn request(&mut self, r: [u8; 8]) {
        let value = u16::from_le_bytes([r[2], r[3]]);
        let index = u16::from_le_bytes([r[4], r[5]]);
        let asked = u16::from_le_bytes([r[6], r[7]]) as usize;
        match (r[0], r[1]) {
            (0x80, 6) => {
                let mut buffer = [0; 64];
                match self.describe(r[3], r[2], &mut buffer) {
                    Some(size) => self.answer(&buffer[..size], asked),
                    None => self.refuse(),
                }
            }
            // The address is used from the end of this request on; the
            // controller sees to that.
            (0x00, 5) => {
                wr(DCFG, rd(DCFG) & !0x7F0 | (value as u32 & 0x7F) << 4);
                self.accept();
            }
            (0x00, 9) if value <= 1 => {
                self.configure(value == 1);
                self.accept();
            }
            (0x80, 8) => self.answer(&[self.configured as u8], asked),
            (0x81, 10) => self.answer(&[0], asked),
            (0x01, 11) if value == 0 => {
                self.configure(true);
                self.accept();
            }
            (0x80, 0) => self.answer(&[1, 0], asked),
            (0x81, 0) => self.answer(&[0, 0], asked),
            (0x82, 0) => {
                let control = ep(if index & 0x80 != 0 { IN } else { OUT }, (index as u32 & 0xF).min(5), CTL);
                self.answer(&[(rd(control) & STALL != 0) as u8, 0], asked);
            }
            // Clears a stall
            (0x02, 1) if value == 0 => {
                let control = ep(if index & 0x80 != 0 { IN } else { OUT }, (index as u32 & 0xF).min(5), CTL);
                if index & 0xF != 0 {
                    wr(control, rd(control) & !(STALL | ENABLE | DISABLE) | FIRST);
                }
                self.accept();
            }
            (0x00, 1 | 3) => self.accept(),
            // How many disks there are, minus one
            (0xA1, 0xFE) => self.answer(&[0], asked),
            // Start again
            (0x21, 0xFF) => {
                self.configure(true);
                self.accept();
            }
            _ => self.refuse(),
        }
    }

    fn configure(&mut self, on: bool) {
        halt(self.ep_in);
        let _ = halt_out(self.ep_out);
        self.disk.reset();
        self.configured = on;
        if on {
            let bulk = FIRST | SET_NAK | 2 << 18 | 1 << 15 | if self.fast { 512 } else { 64 };
            wr(ep(IN, self.ep_in, CTL), bulk | 1 << 22); // with the first memory to send
            wr(ep(OUT, self.ep_out, CTL), bulk);
        } else {
            wr(ep(IN, self.ep_in, CTL), 0);
            wr(ep(OUT, self.ep_out, CTL), 0);
        }
    }

    /// Writes a description of the device and returns its size.
    fn describe(&self, kind: u8, index: u8, out: &mut [u8; 64]) -> Option<usize> {
        let [v0, v1] = VENDOR.to_le_bytes();
        let [p0, p1] = PRODUCT.to_le_bytes();
        match kind {
            1 => out[..18].copy_from_slice(&[18, 1, 0, 2, 0, 0, 0, 64, v0, v1, p0, p1, 1, 0, 1, 2, 3, 1]),
            6 => out[..10].copy_from_slice(&[10, 6, 0, 2, 0, 0, 0, 64, 1, 0]),
            // The other speed is asked for with 7.
            2 | 7 => {
                let [s0, s1] = if self.fast == (kind == 2) { 512u16 } else { 64 }.to_le_bytes();
                out[..32].copy_from_slice(&[
                    9, kind, 32, 0, 1, 1, 0, 0x80, 250, // up to 500 mA
                    9, 4, 0, 0, 2, 8, 6, 0x50, 0, // disk, SCSI, bulk-only
                    7, 5, 0x80 | self.ep_in as u8, 2, s0, s1, 0,
                    7, 5, self.ep_out as u8, 2, s0, s1, 0,
                ]);
            }
            3 => {
                let text: &[u8] = match index {
                    0 => {
                        out[..4].copy_from_slice(&[4, 3, 0x09, 0x04]);
                        return Some(4);
                    }
                    1 => b"ipod-nano-3g-rust",
                    2 => b"iPod nano 3G",
                    3 => SERIAL,
                    _ => return None,
                };
                out[0] = 2 + 2 * text.len() as u8;
                out[1] = 3;
                text.iter().enumerate().for_each(|(i, &c)| out[2 + 2 * i] = c);
            }
            _ => return None,
        }
        Some(if matches!(kind, 2 | 7) { 32 } else { out[0] as usize })
    }
}

/// Empties a memory to send.
fn flush(number: u32) -> Result {
    wait(|| rd(GRSTCTL) & 1 << 31 != 0)?;
    wr(GRSTCTL, number << 6 | 1 << 5);
    wait(|| rd(GRSTCTL) & 1 << 5 == 0)?;
    delay_us(1);
    Ok(())
}

/// Short waits, as in Linux: a computer that goes away must not stop us.
fn soon(cond: impl Fn() -> bool) {
    for _ in 0..100 {
        if cond() {
            return;
        }
        delay_us(1);
    }
}

/// Cancels what an endpoint was sending.
fn halt(number: u32) {
    let control = ep(IN, number, CTL);
    if rd(control) & ENABLE != 0 {
        set(control, SET_NAK);
        soon(|| rd(control) & ENABLE == 0 || rd(ep(IN, number, INT)) & 1 << 6 != 0);
        set(control, DISABLE);
        soon(|| rd(control) & DISABLE == 0);
        let _ = flush(if number == 0 { 0 } else { 1 });
    }
    set(control, SET_NAK);
    wr(ep(IN, number, INT), rd(ep(IN, number, INT)));
}

/// Cancels what an endpoint was waiting for. Number 0 cannot be cancelled.
fn halt_out(number: u32) -> Result {
    let control = ep(OUT, number, CTL);
    if number != 0 && rd(control) & ENABLE != 0 {
        set(DCTL, 1 << 9); // nothing more from the computer
        soon(|| rd(GINTSTS) & 1 << 7 != 0);
        set(control, DISABLE | SET_NAK);
        soon(|| rd(control) & DISABLE == 0);
        set(DCTL, 1 << 10);
    }
    set(control, SET_NAK);
    wr(ep(OUT, number, INT), rd(ep(OUT, number, INT)));
    Ok(())
}

/// Gets ready for a request. They come in even if the rest is not let in.
fn await_setup() {
    wr(ep(OUT, 0, ADDRESS), CONTROL_OUT);
    wr(ep(OUT, 0, SIZE), 1 << 29 | 1 << 19 | 64);
    set(ep(OUT, 0, CTL), ENABLE | SET_NAK);
}

fn transmit(number: u32, address: u32, size: u32, packets: u32) {
    wr(ep(IN, number, ADDRESS), address);
    wr(ep(IN, number, SIZE), packets << 19 | size);
    set(ep(IN, number, CTL), ENABLE | CLEAR_NAK);
}

/// The two endpoints for data.
struct Bulk {
    ep_in: u32,
    ep_out: u32,
    fast: bool,
}

impl Pipe for Bulk {
    fn packet(&self) -> usize {
        if self.fast { 512 } else { 64 }
    }
    fn place(&mut self, slot: usize) -> &mut [u8] {
        let at = PLACES + UNCACHED + (slot * CHUNK) as u32;
        // SAFETY: reserved memory, and one borrow of the pipe at a time.
        unsafe { core::slice::from_raw_parts_mut(at as *mut u8, CHUNK) }
    }
    fn send(&mut self, slot: usize, size: usize) {
        let packets = size.div_ceil(self.packet()).max(1);
        transmit(self.ep_in, PLACES + (slot * CHUNK) as u32, size as u32, packets as u32);
    }
    fn sent(&mut self) -> bool {
        // The controller turns the endpoint off by itself at the end.
        rd(ep(IN, self.ep_in, CTL)) & ENABLE == 0
    }
    fn listen(&mut self) {
        wr(ep(OUT, self.ep_out, INT), DONE);
        wr(ep(OUT, self.ep_out, ADDRESS), PACKET);
        wr(ep(OUT, self.ep_out, SIZE), 1 << 19 | self.packet() as u32);
        set(ep(OUT, self.ep_out, CTL), ENABLE | CLEAR_NAK);
    }
    fn collect(&mut self, slot: usize, size: usize) {
        let packets = size.div_ceil(self.packet()) as u32;
        wr(ep(OUT, self.ep_out, INT), DONE);
        wr(ep(OUT, self.ep_out, ADDRESS), PLACES + (slot * CHUNK) as u32);
        wr(ep(OUT, self.ep_out, SIZE), packets << 19 | packets * self.packet() as u32);
        set(ep(OUT, self.ep_out, CTL), ENABLE | CLEAR_NAK);
    }
    fn collected(&mut self, size: usize) -> Option<usize> {
        let flags = ep(OUT, self.ep_out, INT);
        if rd(flags) & DONE == 0 {
            return None;
        }
        wr(flags, DONE);
        let asked = size.div_ceil(self.packet()) * self.packet();
        Some(asked.saturating_sub(rd(ep(OUT, self.ep_out, SIZE)) as usize & 0x7FFFF))
    }
    fn heard(&mut self) -> Option<&[u8]> {
        let flags = ep(OUT, self.ep_out, INT);
        if rd(flags) & DONE == 0 {
            return None;
        }
        wr(flags, DONE);
        let left = rd(ep(OUT, self.ep_out, SIZE)) as usize & 0x7FFFF;
        let size = self.packet().saturating_sub(left);
        // SAFETY: reserved memory, and nothing arrives until listen().
        Some(unsafe { core::slice::from_raw_parts((PACKET + UNCACHED) as *const u8, size) })
    }
}
