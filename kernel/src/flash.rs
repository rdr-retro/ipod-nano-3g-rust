//! The internal memory as a list of pages. The work is done by Rockbox's
//! driver and translation layer, in C (whimory/), which also know how to
//! write and to recover from a power cut.

use core::ffi::{c_char, c_void};

pub const PAGE: usize = 2048;

/// Builds without the feature `write` never erase nor program anything: the
/// driver looks at this before doing it.
#[unsafe(no_mangle)]
static flash_may_write: u8 = WRITE as u8;
pub const WRITE: bool = cfg!(feature = "write");

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Error {
    /// What the translation layer answered.
    Flash(i32),
    /// Not a disk that we know.
    BadContext(u8),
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

pub trait Flash {
    fn read(&mut self, page: u32, data: &mut Page) -> Result;
    /// Whole pages.
    fn write(&mut self, page: u32, data: &[u8]) -> Result;
}

/// Pages written at a time.
const RUN: usize = 8;
#[repr(C, align(32))]
struct Run([u8; RUN * PAGE]);
static mut RUN_BUFFER: Run = Run([0; RUN * PAGE]);

unsafe extern "C" {
    fn nand_init() -> i32;
    fn nand_get_id() -> u32;
    fn ftl_read(page: u32, count: u32, to: *mut c_void) -> i32;
    fn ftl_write(page: u32, count: u32, from: *const c_void) -> i32;
    fn ftl_sync() -> i32;
    #[cfg(feature = "format")]
    fn ftl_num_sectors() -> u32;
}

/// The last pages read: tables and folders are read again and again. Each
/// page has only one place where it can be.
const PLACES: usize = 64;
static mut CACHE: [Page; PLACES] = [const { Page([0; PAGE]) }; PLACES];
static mut CACHED: [u32; PLACES] = [u32::MAX; PLACES];
/// Pages read at once when they are asked for in order: the chips work at the
/// same time.
const AHEAD: usize = 16;

/// The mounted memory. There is only one.
pub struct Chips {
    /// The page after the last one that was not in the cache.
    next: u32,
    /// The clock of the controller can be stopped between uses.
    stops: bool,
    /// Times that something had to be read again.
    pub retries: u32,
}

fn check(result: i32) -> Result {
    if result == 0 { Ok(()) } else { Err(Error::Flash(result)) }
}

/// Does something with the chips, with their clock on only meanwhile.
macro_rules! working {
    ($self:ident, $what:expr) => {{
        clock(true);
        let result = $what;
        if $self.stops {
            clock(false);
        }
        result
    }};
}

/// The controller of the chips and its error correction.
#[cfg(target_arch = "arm")]
fn clock(on: bool) {
    use crate::hw::{PWRCON0, rd, wr};
    const GATES: u32 = 1 << 8 | 1 << 12;
    wr(PWRCON0, if on { rd(PWRCON0) & !GATES } else { rd(PWRCON0) | GATES });
}
#[cfg(not(target_arch = "arm"))]
fn clock(_: bool) {}

impl Chips {
    /// Reads the same with the clock always on and after stopping it. If it
    /// is not the same, it is never stopped.
    fn try_stops(&mut self) {
        // SAFETY: nobody else uses it yet.
        let buffer = unsafe { &mut *(&raw mut CACHE) };
        let (first, rest) = buffer.split_at_mut(1);
        let good = |page: &mut Page| unsafe { ftl_read(0, 1, page.0.as_mut_ptr().cast()) } == 0;
        self.stops = good(&mut first[0])
            && (0..3).all(|_| {
                clock(false);
                crate::hw::delay_us(300);
                clock(true);
                rest[0].0.fill(0x55);
                good(&mut rest[0]) && rest[0].0 == first[0].0
            });
        clock(!self.stops);
    }

    /// Starts the chips and works out the tables. To be called only once.
    /// The error is the number of the chip if it is not a known one.
    pub fn mount() -> core::result::Result<Chips, u32> {
        // SAFETY: called once, and nothing else uses the controller.
        match unsafe { nand_init() } {
            0 => {
                let mut chips = Chips { next: u32::MAX, stops: false, retries: 0 };
                chips.try_stops();
                Ok(chips)
            }
            -5 | -6 => Err(unsafe { nand_get_id() }),
            code => Err(1000 + code.unsigned_abs()),
        }
    }

    /// Once it returns they survive a power cut.
    fn write_pages(&mut self, page: u32, data: &[u8]) -> Result {
        // SAFETY: only used here and in read(), and `self` is unique.
        let cached = unsafe { &mut *(&raw mut CACHED) };
        let pages = page..page.saturating_add((data.len() / PAGE) as u32);
        cached.iter_mut().filter(|at| pages.contains(at)).for_each(|at| *at = u32::MAX);
        // SAFETY: only used here, and `self` is unique.
        let buffer = unsafe { &mut (*(&raw mut RUN_BUFFER)).0 };
        for (i, part) in data.chunks_exact(buffer.len()).enumerate() {
            buffer.copy_from_slice(part);
            let at = page.wrapping_add((i * RUN) as u32);
            check(working!(self, unsafe { ftl_write(at, RUN as u32, buffer.as_ptr().cast()) }))?;
        }
        let rest = data.chunks_exact(buffer.len()).remainder();
        if !rest.is_empty() {
            buffer[..rest.len()].copy_from_slice(rest);
            let at = page.wrapping_add(((data.len() - rest.len()) / PAGE) as u32);
            check(working!(self, unsafe { ftl_write(at, (rest.len() / PAGE) as u32, buffer.as_ptr().cast()) }))?;
        }
        Ok(())
    }

    /// How many there are.
    #[cfg(feature = "format")]
    pub fn pages(&self) -> u32 {
        unsafe { ftl_num_sectors() }
    }

    /// Leaves the tables as after turning off properly.
    pub fn sync(&mut self) -> Result {
        check(working!(self, unsafe { ftl_sync() }))
    }
}

impl Chips {
    /// Like read(), to any place.
    pub fn copy(&mut self, page: u32, to: &mut [u8]) -> Result {
        to.copy_from_slice(&self.cached(page)?.0);
        Ok(())
    }

    /// Reads one page, several times if it fails: once must not be enough
    /// to stop the music. From then on the clock is always on.
    fn insist(&mut self, page: u32, to: *mut c_void) -> Result {
        let mut result = check(working!(self, unsafe { ftl_read(page, 1, to) }));
        for wait in [1000, 4000, 16_000] {
            if result.is_ok() {
                break;
            }
            self.stops = false;
            self.retries = self.retries.wrapping_add(1);
            crate::hw::delay_us(wait);
            result = check(working!(self, unsafe { ftl_read(page, 1, to) }));
        }
        result
    }

    fn cached(&mut self, page: u32) -> Result<&Page> {
        let place = page as usize % PLACES;
        // SAFETY: only used here and in write(), and `self` is unique.
        let (cache, cached) = unsafe { (&mut *(&raw mut CACHE), &mut *(&raw mut CACHED)) };
        if cached[place] != page {
            // Up to a multiple of AHEAD: their places are in a row too.
            let count = if page == self.next { AHEAD - place % AHEAD } else { 1 };
            cached[place..place + count].fill(u32::MAX);
            let to = cache[place..place + count].as_mut_ptr().cast();
            let read = if check(working!(self, unsafe { ftl_read(page, count as u32, to) })).is_ok() {
                count
            } else {
                // One of the others may be the wrong one, or not exist.
                self.insist(page, to)?;
                1
            };
            cached[place..place + read].iter_mut().zip(page..).for_each(|(at, page)| *at = page);
            self.next = page + read as u32;
        }
        Ok(&cache[place])
    }
}

impl Flash for Chips {
    fn write(&mut self, page: u32, data: &[u8]) -> Result {
        self.write_pages(page, data)
    }

    fn read(&mut self, page: u32, data: &mut Page) -> Result {
        self.copy(page, &mut data.0)
    }
}

/// The cache keeps nothing of a range: to use it by its other address.
#[cfg(target_arch = "arm")]
pub fn forget_cache(at: u32, size: usize) {
    commit_discard_dcache_range(at as *const c_void, size);
}

// ---- What the C code needs. Tests on a PC bring their own ----

#[cfg(target_arch = "arm")]
#[unsafe(no_mangle)]
extern "C" fn udelay(us: u32) {
    crate::hw::delay_us(us);
}

/// The tables on the chips can no longer be trusted: stop before doing harm.
#[cfg(target_arch = "arm")]
#[unsafe(no_mangle)]
extern "C" fn panicf(_: *const c_char) -> ! {
    crate::blink(7)
}

#[cfg(target_arch = "arm")]
const LINE: usize = 32;

/// Runs an operation of the data cache on every line of a range.
#[cfg(target_arch = "arm")]
macro_rules! cache_range {
    ($name:ident, $operation:literal) => {
        #[unsafe(no_mangle)]
        extern "C" fn $name(base: *const c_void, size: usize) {
            let start = base as usize & !(LINE - 1);
            for line in (start..base as usize + size).step_by(LINE) {
                // SAFETY: the callers own the range.
                unsafe { core::arch::asm!($operation, in(reg) line, options(nostack)) };
            }
            // SAFETY: only waits for the writes to end.
            unsafe { core::arch::asm!("mcr p15, 0, {}, c7, c10, 4", in(reg) 0, options(nostack)) };
        }
    };
}
#[cfg(target_arch = "arm")]
cache_range!(commit_dcache_range, "mcr p15, 0, {}, c7, c10, 1");
#[cfg(target_arch = "arm")]
cache_range!(commit_discard_dcache_range, "mcr p15, 0, {}, c7, c14, 1");
#[cfg(target_arch = "arm")]
cache_range!(discard_dcache_range, "mcr p15, 0, {}, c7, c6, 1");
