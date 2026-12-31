//! Register access, clocks, microsecond timer and GPIO.

use core::ptr::{read_volatile, write_volatile};

// Controllers read and write the memory on their own. The barriers are for the
// compiler: what is written before starting one must be there by then, and
// what is read after waiting for it must not be from before.
fn barrier() {
    // SAFETY: no instructions. For all that the compiler knows it uses any memory.
    unsafe { core::arch::asm!("", options(nostack, preserves_flags)) };
}
pub fn rd(addr: u32) -> u32 {
    let val = unsafe { read_volatile(addr as *const u32) };
    barrier();
    val
}
pub fn wr(addr: u32, val: u32) {
    barrier();
    unsafe { write_volatile(addr as *mut u32, val) }
}

/// A peripheral did not answer in time.
pub struct Timeout;
pub type Result<T = ()> = core::result::Result<T, Timeout>;

pub fn wait(cond: impl Fn() -> bool) -> Result {
    for _ in 0..1_000_000 {
        if cond() {
            return Ok(());
        }
    }
    Err(Timeout)
}

// ---- Clocks and timer ----

pub const CLK: u32 = 0x3C50_0000;
pub const PWRCON0: u32 = CLK + 0x48; // clock gates, 1 = off
pub const PWRCON1: u32 = CLK + 0x4C;
const TIMER_E: u32 = 0x3C70_00A0;

/// The processor is at 216 MHz, not at 108.
pub fn fast() -> bool {
    rd(CLK) >> 12 & 3 == 3
}

pub fn clocks_init() {
    // The click wheel settings are meant for PCLK = 54 MHz. boot.s leaves it so,
    // unless the fast clock failed: then divide by 2 instead of 4.
    if !fast() {
        let divisors = 1 << 22 | 1 << 14; // HCLK / 2, PCLK / 2, HCLK:PCLK = 1
        wr(CLK + 0x04, divisors);
        let _ = wait(|| rd(CLK + 0x04) >> 8 == divisors >> 8);
    }

    // ECLK = 12 MHz crystal: used by the timer and by I2C.
    wr(CLK + 0x44, rd(CLK + 0x44) & !(1 << 8));
    wr(CLK + 0x10, rd(CLK + 0x10) & 0x0000_FFFF);

    // Everything off but the memories, the timers and the pins, as Rockbox
    // does. From here on each part turns on what it needs.
    wr(PWRCON0, !(1 << 3 | 1 << 4));
    wr(PWRCON1, !(1 << 5 | 1 << 12));
    wr(PWRCON1, rd(PWRCON1) & !(1 << 4 | 1 << 5 | 1 << 12)); // I2C0, timers, GPIO

    // Timer E: free-running microsecond counter.
    wr(TIMER_E, 4 << 8 | 1 << 6);
    wr(TIMER_E + 0x10, 12 - 1);
    wr(TIMER_E + 0x08, !0);
    wr(TIMER_E + 0x04, 0b11);

    // Clocks and PLLs that nobody uses. The processor is on PLL 2, and the
    // rest on the crystal; that of the sound is turned on by audio.rs.
    if fast() {
        wr(CLK + 0x08, rd(CLK + 0x08) | 0x8000_8000);
        wr(CLK + 0x0C, rd(CLK + 0x0C) | 0x8000_8000);
        wr(CLK + 0x10, rd(CLK + 0x10) | 0x8000);
        wr(CLK + 0x14, rd(CLK + 0x14) | 0x8000);
        wr(CLK + 0x44, rd(CLK + 0x44) & !(1 << 16 | 1 << 17));
        delay_us(50);
        wr(CLK + 0x44, rd(CLK + 0x44) & !(1 << 0 | 1 << 1));
    }
}

/// Slows the processor and the buses down to a quarter and a half, or puts
/// them back. These are the steps and the speeds that Rockbox uses.
pub fn slow(on: bool) {
    const FAST: u32 = 0x0040_4101; // 216, 108 and 54 MHz
    const MIDDLE: u32 = 0x4040_4101; // 108, 108 and 54
    const SLOW: u32 = 0x4141_4301; // 54, 54 and 27
    let register = CLK + 0x04;
    let (from, to) = if on { (FAST, SLOW) } else { (SLOW, FAST) };
    if !fast() || rd(register) >> 8 != from >> 8 {
        return; // not as we know it: leave it alone
    }
    for step in [MIDDLE, to] {
        wr(register, step);
        let _ = wait(|| rd(register) >> 8 == step >> 8);
    }
}

pub fn now_us() -> u32 {
    rd(TIMER_E + 0x14)
}
pub fn delay_us(us: u32) {
    let start = now_us();
    while now_us().wrapping_sub(start) <= us {}
}
pub fn delay_ms(ms: u32) {
    delay_us(ms * 1000);
}

/// Starts everything again, as after turning on.
pub fn restart() -> ! {
    wr(0x3C80_0000, 0x10_0000);
    loop {}
}

// ---- GPIO ----

pub const GPIO: u32 = 0x3CF0_0000;

pub fn gpio_init() {
    const PCON: [u32; 16] = [
        0xE322222F, 0xEEEEEE00, 0x2332EEEE, 0x3333E222, 0xEEE33333, 0x3EE0EEEE, 0x0F00EE33,
        0xEEEEEEE0, 0x22222222, 0x22222222, 0x33322222, 0xEEEEEEEE, 0xEEEEEEEE, 0xEEEEEEEE,
        0xEE2222EE, 0xEEEE0EEE,
    ];
    let mut port = GPIO;
    for pcon in PCON {
        wr(port, pcon);
        wr(port + 0x0C, 0);
        wr(port + 0x10, 0);
        port += 0x20;
    }
}
