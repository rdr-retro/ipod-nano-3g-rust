//! The iPod seen as a USB disk: the "bulk-only" way of giving orders to a
//! disk, and the few SCSI orders that computers use. If the memory cannot be
//! written, computers are told that the disk is protected.
//!
//! No hardware access, so it can also be run on a PC.

pub const BLOCK: usize = 4096;
/// Pages of the internal memory in a block.
const PAGES: u32 = 2;
const PAGE: usize = BLOCK / PAGES as usize;
/// Bytes sent at a time, a multiple of any packet.
pub const CHUNK: usize = 16 * 1024;

/// The two ways of a USB connection for data.
pub trait Pipe {
    /// Bytes in a full packet.
    fn packet(&self) -> usize;
    /// One of two places of CHUNK bytes for what is going to be sent.
    fn place(&mut self, slot: usize) -> &mut [u8];
    fn send(&mut self, slot: usize, size: usize);
    /// The last thing sent has arrived.
    fn sent(&mut self) -> bool;
    /// Gets ready for one packet.
    fn listen(&mut self);
    /// The packet, once it is here.
    fn heard(&mut self) -> Option<&[u8]>;
    /// Gets ready for `size` bytes, that go to one of the places.
    fn collect(&mut self, slot: usize, size: usize);
    /// How many of those `size` bytes came, once it is over.
    fn collected(&mut self, size: usize) -> Option<usize>;
}

/// Where the data comes from.
pub trait Pages {
    /// False if it could not be read.
    fn read(&mut self, page: u32, out: &mut [u8]) -> bool;
    fn writable(&self) -> bool;
    /// Writes one or more whole pages. False if it could not.
    fn write(&mut self, page: u32, data: &[u8]) -> bool;
    /// The computer has finished for now.
    fn sync(&mut self) -> bool;
}

/// What went wrong, for the computer: kind, code and detail.
type Sense = [u8; 3];
const FINE: Sense = [0, 0, 0];
const NO_DISK: Sense = [2, 0x3A, 0];
const UNREADABLE: Sense = [3, 0x11, 0];
const NOT_WRITTEN: Sense = [3, 0x0C, 0];
const UNKNOWN: Sense = [5, 0x20, 0];
const OUT_OF_RANGE: Sense = [5, 0x21, 0];
const BAD_FIELD: Sense = [5, 0x24, 0];
const PROTECTED: Sense = [7, 0x27, 0];

#[derive(Clone, Copy, PartialEq, Debug)]
enum Stage {
    Start,
    /// Waiting for an order.
    Order,
    /// Sending pages.
    Read,
    /// Receiving pages.
    Write,
    /// Throwing away what arrives.
    Discard,
    /// The data is over: an empty packet to say so, if it is needed.
    Close,
    Status,
    Finish,
}

pub struct Disk {
    /// Name of the model that the computer sees.
    pub model: [u8; 16],
    pub maker: [u8; 8],
    blocks: u32,
    ejected: bool,
    stage: Stage,
    tag: [u8; 4],
    /// Bytes that the computer expects, and those moved so far.
    expected: u32,
    moved: u32,
    /// The computer is the one that sends.
    from_computer: bool,
    result: Sense,
    /// That of the order before, to be asked for.
    sense: Sense,
    // Next page, bytes that remain to be read or asked for, and the two places.
    page: u32,
    left: u32,
    filled: [usize; 2],
    ready: [bool; 2],
    filling: usize,
    sending: usize,
    on_the_way: bool,
}

const fn be32(b: &[u8]) -> u32 {
    (b[0] as u32) << 24 | (b[1] as u32) << 16 | (b[2] as u32) << 8 | b[3] as u32
}

impl Disk {
    pub const fn new(blocks: u32) -> Disk {
        Disk {
            model: *b"nano 3G Rust    ",
            maker: *b"iPod    ",
            blocks,
            ejected: false,
            stage: Stage::Start,
            tag: [0; 4],
            expected: 0,
            moved: 0,
            from_computer: false,
            result: FINE,
            sense: FINE,
            page: 0,
            left: 0,
            filled: [0; 2],
            ready: [false; 2],
            filling: 0,
            sending: 0,
            on_the_way: false,
        }
    }

    /// The computer starts again. The connection has forgotten everything.
    pub fn reset(&mut self) {
        self.stage = Stage::Start;
        self.on_the_way = false;
    }

    /// Does a small part of what is pending. False if there is nothing to do.
    pub fn step(&mut self, pipe: &mut impl Pipe, memory: &mut impl Pages) -> bool {
        match self.stage {
            Stage::Start => {
                pipe.listen();
                self.stage = Stage::Order;
            }
            Stage::Order => {
                let Some(packet) = pipe.heard() else { return false };
                let mut order = [0; 31];
                // Anything else is not for us: go on listening.
                if packet.len() != 31 || !packet.starts_with(b"USBC") {
                    pipe.listen();
                    return true;
                }
                order.copy_from_slice(packet);
                self.obey(&order, pipe, memory);
            }
            Stage::Read => return self.read(pipe, memory),
            Stage::Write => return self.write(pipe, memory),
            Stage::Discard => {
                let Some(packet) = pipe.heard() else { return false };
                self.moved = self.moved.saturating_add(packet.len() as u32);
                if self.moved < self.expected {
                    pipe.listen();
                } else {
                    self.moved = 0; // none has been used
                    self.stage = Stage::Status;
                }
            }
            Stage::Close => {
                if !pipe.sent() {
                    return false;
                }
                if !self.from_computer && self.moved < self.expected && self.moved % pipe.packet() as u32 == 0 {
                    pipe.send(0, 0);
                }
                self.stage = Stage::Status;
            }
            Stage::Status => {
                if !pipe.sent() {
                    return false;
                }
                let place = pipe.place(0);
                place[..4].copy_from_slice(b"USBS");
                place[4..8].copy_from_slice(&self.tag);
                place[8..12].copy_from_slice(&(self.expected - self.moved).to_le_bytes());
                place[12] = (self.result != FINE) as u8;
                pipe.send(0, 13);
                // Orders can come before we know that this has arrived.
                pipe.listen();
                self.sense = self.result;
                self.stage = Stage::Finish;
            }
            Stage::Finish => {
                if !pipe.sent() {
                    return false;
                }
                self.stage = Stage::Order;
            }
        }
        true
    }

    fn obey(&mut self, order: &[u8; 31], pipe: &mut impl Pipe, memory: &mut impl Pages) {
        self.tag.copy_from_slice(&order[4..8]);
        self.expected = u32::from_le_bytes([order[8], order[9], order[10], order[11]]);
        self.from_computer = order[12] & 0x80 == 0 && self.expected > 0;
        self.moved = 0;
        self.result = FINE;
        self.stage = Stage::Close;
        let scsi = &order[15..31];
        let mut answer = [0u8; 36];
        let mut size = 0;
        let last = self.blocks - 1;
        let present = !self.ejected;
        let protected = if memory.writable() { 0 } else { 0x80 };
        match scsi[0] {
            // Sense: what went wrong
            0x03 => {
                let [kind, code, detail] = self.sense;
                answer[..14].copy_from_slice(&[0x70, 0, kind, 0, 0, 0, 0, 10, 0, 0, 0, 0, code, detail]);
                size = scsi[4].min(18) as usize;
            }
            // Who are you
            0x12 => {
                let allowed = scsi[4] as usize | (scsi[3] as usize) << 8;
                if scsi[1] & 1 == 0 {
                    // A disk, that can be taken out
                    answer[..8].copy_from_slice(&[0, 0x80, 4, 2, 31, 0, 0, 0]);
                    answer[8..16].copy_from_slice(&self.maker);
                    answer[16..32].copy_from_slice(&self.model);
                    // The version without points: 0.9.1 is "0091"
                    answer[32..36].fill(b' ');
                    let version = option_env!("CARGO_PKG_VERSION").unwrap_or("0.0.0").as_bytes();
                    let digits = version.iter().filter(|c| c.is_ascii_digit()).rev();
                    answer[32..36].iter_mut().rev().zip(digits.chain(&[b'0'; 4])).for_each(|(to, &c)| *to = c);
                    size = 36;
                } else {
                    match scsi[2] {
                        0x00 => {
                            answer[..6].copy_from_slice(&[0, 0, 0, 2, 0x00, 0x80]);
                            size = 6;
                        }
                        0x80 => {
                            answer[..4].copy_from_slice(&[0, 0x80, 0, 12]);
                            answer[4..16].copy_from_slice(SERIAL);
                            size = 16;
                        }
                        _ => self.result = BAD_FIELD,
                    }
                }
                size = size.min(allowed);
            }
            0x00 if present => {} // are you ready
            // Start or stop, with or without the disk
            0x1B => {
                if scsi[4] & 2 != 0 {
                    self.ejected = scsi[4] & 1 == 0;
                    if self.ejected && !memory.sync() {
                        self.result = NOT_WRITTEN;
                    }
                }
            }
            // Do not let it out, save, check: nothing to do. What has been
            // written is safe before saying so.
            0x1E | 0x35 | 0x2F => {}
            // Settings, short and long: only if it is protected
            0x1A => {
                answer[..4].copy_from_slice(&[3, 0, protected, 0]);
                size = scsi[4].min(4) as usize;
            }
            0x5A => {
                answer[..8].copy_from_slice(&[0, 6, 0, protected, 0, 0, 0, 0]);
                size = (scsi[7] as usize) << 8 | scsi[8] as usize;
                size = size.min(8);
            }
            // Size, in the two ways of asking
            0x25 if present => {
                answer[..4].copy_from_slice(&last.to_be_bytes());
                answer[4..8].copy_from_slice(&(BLOCK as u32).to_be_bytes());
                size = 8;
            }
            0x23 if present => {
                answer[3] = 8;
                answer[4..8].copy_from_slice(&self.blocks.to_be_bytes());
                answer[8..12].copy_from_slice(&(2 << 24 | BLOCK as u32).to_be_bytes());
                size = ((scsi[7] as usize) << 8 | scsi[8] as usize).min(12);
            }
            // Read, in two sizes
            0x28 | 0xA8 if present => {
                let block = be32(&scsi[2..6]);
                let count = if scsi[0] == 0x28 {
                    (scsi[7] as u32) << 8 | scsi[8] as u32
                } else {
                    be32(&scsi[6..10])
                };
                if block > self.blocks || count > self.blocks - block {
                    self.result = OUT_OF_RANGE;
                } else if !self.from_computer {
                    let whole = count.checked_mul(BLOCK as u32).unwrap_or(u32::MAX & !(BLOCK as u32 - 1));
                    self.left = whole.min(self.expected);
                    self.page = block * PAGES;
                    self.filled = [0; 2];
                    self.ready = [false; 2];
                    (self.filling, self.sending, self.on_the_way) = (0, 0, false);
                    if self.left > 0 {
                        self.stage = Stage::Read;
                    }
                    return;
                } else {
                    self.result = BAD_FIELD;
                }
            }
            // Write, in two sizes
            0x2A | 0xAA if present && protected == 0 => {
                let block = be32(&scsi[2..6]);
                let count = if scsi[0] == 0x2A {
                    (scsi[7] as u32) << 8 | scsi[8] as u32
                } else {
                    be32(&scsi[6..10])
                };
                if block > self.blocks || count > self.blocks - block {
                    self.result = OUT_OF_RANGE;
                } else if count.checked_mul(BLOCK as u32) != Some(self.expected)
                    || count > 0 && !self.from_computer
                {
                    self.result = BAD_FIELD; // half a block would damage the rest
                } else if count > 0 {
                    self.page = block * PAGES;
                    self.left = self.expected;
                    self.filling = 0;
                    self.collect(pipe);
                    self.stage = Stage::Write;
                    return;
                }
            }
            0x0A | 0x2A | 0xAA | 0x2E | 0x04 | 0x42 | 0x41 => self.result = PROTECTED,
            0x00 | 0x23 | 0x25 | 0x28 | 0xA8 => self.result = NO_DISK,
            _ => self.result = UNKNOWN,
        }
        if self.from_computer {
            pipe.listen();
            self.stage = Stage::Discard;
        } else if self.result == FINE && size > 0 {
            let size = size.min(self.expected as usize);
            if size > 0 {
                pipe.place(0)[..size].copy_from_slice(&answer[..size]);
                pipe.send(0, size);
                self.moved = size as u32;
            }
        }
    }

    /// Asks for what fits in the next place.
    fn collect(&mut self, pipe: &mut impl Pipe) {
        let size = (self.left as usize).min(CHUNK);
        self.filled[self.filling] = size;
        self.left -= size as u32;
        pipe.collect(self.filling, size);
    }

    /// One place is filled by the computer while the other is written.
    fn write(&mut self, pipe: &mut impl Pipe, memory: &mut impl Pages) -> bool {
        let slot = self.filling;
        let size = self.filled[slot];
        let Some(came) = pipe.collected(size) else { return false };
        if came != size {
            self.result = NOT_WRITTEN; // it has stopped halfway
            self.stage = Stage::Status;
            return true;
        }
        let last = self.left == 0;
        if !last {
            self.filling ^= 1;
            self.collect(pipe);
        }
        // After an error the rest is thrown away.
        if self.result == FINE {
            if memory.write(self.page, &pipe.place(slot)[..size]) {
                self.moved += size as u32;
            } else {
                self.result = NOT_WRITTEN;
            }
        }
        self.page += (size / PAGE) as u32;
        if last {
            self.stage = Stage::Status;
        }
        true
    }

    /// One place is filled while the other is on its way.
    fn read(&mut self, pipe: &mut impl Pipe, memory: &mut impl Pages) -> bool {
        let mut busy = false;
        if self.on_the_way && pipe.sent() {
            self.on_the_way = false;
            self.moved += self.filled[self.sending] as u32;
            self.filled[self.sending] = 0;
            self.ready[self.sending] = false;
            self.sending ^= 1;
            busy = true;
        }
        if !self.on_the_way && self.ready[self.sending] {
            pipe.send(self.sending, self.filled[self.sending]);
            self.on_the_way = true;
            busy = true;
        }
        let slot = self.filling;
        if self.left > 0 && !self.ready[slot] {
            let at = self.filled[slot];
            let out = &mut pipe.place(slot)[at..at + PAGE];
            if !memory.read(self.page, out) {
                out.fill(0);
                self.result = UNREADABLE;
            }
            self.page += 1;
            let size = self.left.min(PAGE as u32);
            self.left -= size;
            self.filled[slot] += size as usize;
            if self.left == 0 || self.filled[slot] == CHUNK {
                self.ready[slot] = true;
                self.filling ^= 1;
            }
            busy = true;
        }
        if self.left == 0 && !self.on_the_way && self.ready == [false; 2] {
            self.stage = Stage::Close;
            busy = true;
        }
        busy
    }
}

/// What the computer sees is not the real disk: like Apple's system, only the
/// partition with the music, behind GAP pages with a table of its own. The
/// other one has Apple's system.
pub const GAP: u32 = 128;

/// Writes one of those pages. The partition has `pages`, and this `kind`.
pub fn gap(page: u32, pages: u32, kind: u8, out: &mut [u8]) {
    out.fill(0);
    if page == 0 {
        out[446..462].copy_from_slice(&[0, 0xFE, 0xFF, 0xFF, kind, 0xFE, 0xFF, 0xFF, 0, 0, 0, 0, 0, 0, 0, 0]);
        out[454..458].copy_from_slice(&(GAP / PAGES).to_le_bytes());
        out[458..462].copy_from_slice(&(pages / PAGES).to_le_bytes());
        out[510..512].copy_from_slice(&[0x55, 0xAA]);
    }
}

/// At least 12 characters, digits and letters up to F.
pub const SERIAL: &[u8; 12] = b"3A0000000003";
