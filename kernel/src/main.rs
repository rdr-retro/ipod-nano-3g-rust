//! Hola mundo for the iPod nano 3G (Samsung S5L8702, ARM926EJ-S).
//!
//! Runs from IRAM through wInd3x's haxed DFU and never touches NAND or NOR.
//! Hardware setup follows Rockbox (GPLv2 or later).
#![no_std]
#![no_main]

mod font;
mod panel;

use core::arch::global_asm;
use core::panic::PanicInfo;
use core::ptr::{read_volatile, write_volatile};
use panel::Step;

global_asm!(
    ".section .text.start,\"ax\",%progbits",
    ".global _start",
    ".arm",
    "_start:",
    "msr cpsr_c, #0xd3", // supervisor mode, IRQ and FIQ off
    "mrc p15, 0, r0, c1, c0, 0",
    "bic r0, r0, #0x1000", // icache off
    "bic r0, r0, #0x5",    // MMU and dcache off
    "mcr p15, 0, r0, c1, c0, 0",
    "1: mrc p15, 0, apsr_nzcv, c7, c10, 3", // clean dcache
    "bne 1b",
    "mov r0, #0",
    "mcr p15, 0, r0, c7, c10, 4", // drain write buffer
    "mcr p15, 0, r0, c7, c5, 0",  // invalidate icache
    "ldr sp, =_stack_top",
    "bl main",
    "2: b 2b",
    ".ltorg",
);

fn rd(addr: u32) -> u32 {
    unsafe { read_volatile(addr as *const u32) }
}
fn wr(addr: u32, val: u32) {
    unsafe { write_volatile(addr as *mut u32, val) }
}

/// A peripheral did not answer in time.
struct Timeout;
type Result<T = ()> = core::result::Result<T, Timeout>;

fn wait(cond: impl Fn() -> bool) -> Result {
    for _ in 0..1_000_000 {
        if cond() {
            return Ok(());
        }
    }
    Err(Timeout)
}

// ---- Clocks and timer ----

const CLK: u32 = 0x3C50_0000;
const PWRCON0: u32 = CLK + 0x48; // clock gates, 1 = off
const PWRCON1: u32 = CLK + 0x4C;
const TIMER_E: u32 = 0x3C70_00A0;

fn clocks_init() {
    // ECLK = 12 MHz crystal: used by the timer and by I2C.
    wr(CLK + 0x44, rd(CLK + 0x44) & !(1 << 8));
    wr(CLK + 0x10, rd(CLK + 0x10) & 0x0000_FFFF);

    wr(PWRCON0, rd(PWRCON0) & !(1 << 1)); // LCD
    wr(PWRCON1, rd(PWRCON1) & !(1 << 4 | 1 << 5 | 1 << 12)); // I2C0, timers, GPIO

    // Timer E: free-running microsecond counter.
    wr(TIMER_E, 4 << 8 | 1 << 6);
    wr(TIMER_E + 0x10, 12 - 1);
    wr(TIMER_E + 0x08, !0);
    wr(TIMER_E + 0x04, 0b11);
}

fn delay_us(us: u32) {
    let now = || rd(TIMER_E + 0x14);
    let start = now();
    while now().wrapping_sub(start) <= us {}
}
fn delay_ms(ms: u32) {
    delay_us(ms * 1000);
}

// ---- GPIO ----

const GPIO: u32 = 0x3CF0_0000;

fn gpio_init() {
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

// ---- I2C bus 0 and PMU (Dialog D1671) ----

const IIC: u32 = 0x3C60_0000;
const IICCON: u32 = IIC;
const IICSTAT: u32 = IIC + 0x04;
const IICDS: u32 = IIC + 0x0C;
const IICSTA2: u32 = IIC + 0x20;
const PMU: u8 = 0xE6;
const PMU_LEDCTL: u8 = 0x20;

/// Every I2C register write has to wait for the previous one to settle.
fn iic_ready() -> Result {
    wait(|| rd(IIC + 0x10) == 0)
}
fn iic_wr(reg: u32, val: u32) -> Result {
    iic_ready()?;
    wr(reg, val);
    Ok(())
}
fn iic_wait_io() -> Result {
    const DONE: u32 = 1 << 8 | 1 << 13;
    iic_ready()?;
    wait(|| rd(IICSTAT) & 1 << 5 == 0 || rd(IICSTA2) & DONE != 0)?;
    wr(IICSTA2, rd(IICSTA2) | DONE);
    Ok(())
}
fn iic_wait_ack() -> Result {
    iic_wait_io()?;
    if rd(IICSTAT) & 1 == 0 { Ok(()) } else { Err(Timeout) }
}

fn iic_init() -> Result {
    iic_wr(IIC + 0x08, 0x40)?;
    iic_wr(IIC + 0x14, 1)?; // source clock = ECLK
    iic_wr(IIC + 0x18, 0)?;
    iic_wr(IICSTAT, 0x80)?;
    iic_wr(IICCON, 0)?;
    iic_wr(IICSTA2, 0x3F00)?;
    iic_ready()
}
fn iic_start(read: bool) -> Result {
    let mode = if read { 0x80 } else { 0xC0 };
    iic_wr(IICCON, 1 << 7)?;
    iic_wr(IICSTAT, mode)?;
    iic_wr(IICDS, (PMU | read as u8) as u32)?;
    iic_wr(IICSTAT, mode | 0x30)?;
    iic_wait_ack()
}
fn iic_send(byte: u8) -> Result {
    iic_wr(IICDS, byte as u32)?;
    delay_us(5);
    iic_ready()?;
    wr(IICCON, rd(IICCON));
    iic_wait_ack()
}
fn iic_stop() -> Result {
    iic_ready()?;
    wr(IICSTAT, rd(IICSTAT) & !0x20);
    iic_wr(IICCON, 0x10)?;
    iic_wait_io()
}

fn pmu_write(reg: u8, val: u8) -> Result {
    let sent = iic_start(false)
        .and_then(|_| iic_send(reg))
        .and_then(|_| iic_send(val));
    iic_stop()?;
    sent
}
fn pmu_read(reg: u8) -> Result<u8> {
    let sent = iic_start(false).and_then(|_| iic_send(reg));
    iic_stop()?;
    sent?;
    let val = iic_start(true).and_then(|_| {
        iic_ready()?;
        wr(IICCON, rd(IICCON) & !0x80); // NAK: single byte
        iic_wait_io()?;
        Ok(rd(IICDS) as u8)
    });
    iic_stop()?;
    val
}

/// Supply rails, with the values Rockbox's bootloader uses.
fn pmu_init() -> Result {
    pmu_write(0x1B, 0x14)?;
    pmu_write(0x16, 0x14)?;
    pmu_write(0x15, 0x14)?;
    pmu_write(0x18, 0x18)?;
    pmu_write(0x10, pmu_read(0x10)? & 0xDF | 0x08)
}
fn backlight(on: bool) {
    // bit 7 = enable, bit 6 = set by Apple's firmware, bits 0..4 = level
    let _ = pmu_write(PMU_LEDCTL, if on { 0xC0 | 0x10 } else { 0x40 });
}

// ---- LCD ----

const LCD: u32 = 0x3830_0000;
const LCD_WCMD: u32 = LCD + 0x04;
const LCD_WDATA: u32 = LCD + 0x40;
const LCD_STATUS: u32 = LCD + 0x1C;
const MODE_CMD: u32 = 0x8000_0C20;
const MODE_RGB565: u32 = 0x8110_0DB8;
const WIDTH: u32 = 320;
const HEIGHT: u32 = 240;

fn lcd_mode(mode: u32) -> Result {
    wait(|| rd(LCD_STATUS) & 0x2 != 0)?;
    delay_us(1);
    wr(LCD, mode);
    Ok(())
}
fn lcd_wr(reg: u32, val: u32) -> Result {
    wait(|| rd(LCD_STATUS) & 0x10 == 0)?;
    wr(reg, val);
    Ok(())
}
fn lcd_cmd(cmd: u8, data: &[u8]) -> Result {
    lcd_wr(LCD_WCMD, cmd as u32)?;
    data.iter().try_for_each(|&d| lcd_wr(LCD_WDATA, d as u32))
}

fn lcd_read_id() -> Result<[u8; 4]> {
    lcd_mode(MODE_CMD)?;
    lcd_cmd(0x04, &[])?;
    let mut id = [0; 4];
    for byte in &mut id {
        wait(|| rd(LCD_STATUS) & 0x2 != 0)?;
        wr(LCD + 0x10, 0);
        wait(|| rd(LCD_STATUS) & 0x1 != 0)?;
        *byte = (rd(LCD + 0x14) >> 1) as u8;
    }
    Ok(id)
}

/// Sends a whole frame, asking `color` for each pixel.
fn lcd_draw(color: impl Fn(u32, u32) -> u16) -> Result {
    lcd_mode(MODE_CMD)?;
    let (x, y) = (WIDTH - 1, HEIGHT - 1);
    lcd_cmd(0x2A, &[0, 0, (x >> 8) as u8, x as u8])?;
    lcd_cmd(0x2B, &[0, 0, (y >> 8) as u8, y as u8])?;
    lcd_cmd(0x2C, &[])?;
    lcd_mode(MODE_RGB565)?;
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            lcd_wr(LCD_WDATA, color(x, y) as u32)?;
        }
    }
    Ok(())
}

// ---- Program ----

/// One centred line of text: is pixel (x, y) lit?
fn lit(text: &str, top: u32, scale: u32, x: u32, y: u32) -> bool {
    let cell = font::ADVANCE * scale;
    let left = (WIDTH - text.len() as u32 * cell) / 2;
    if x < left || y < top || y >= top + font::HEIGHT * scale {
        return false;
    }
    let (dx, dy) = (x - left, y - top);
    match text.as_bytes().get((dx / cell) as usize) {
        Some(&c) => font::pixel(c, dx % cell / scale, dy / scale),
        None => false,
    }
}

fn screen(x: u32, y: u32) -> u16 {
    if lit("HOLA MUNDO", 80, 5, x, y) {
        0xFFFF // white
    } else if lit("RUST EN IPOD NANO 3G", 140, 2, x, y) {
        0xFC00 // orange
    } else {
        0x0000
    }
}

/// Error report without a screen: `n` flashes, a pause, repeat.
fn blink(n: u32) -> ! {
    loop {
        for _ in 0..n {
            backlight(true);
            delay_ms(250);
            backlight(false);
            delay_ms(250);
        }
        delay_ms(1500);
    }
}

#[unsafe(no_mangle)]
extern "C" fn main() -> ! {
    clocks_init();
    gpio_init();
    // Without the PMU there is no backlight either, so nothing to report.
    let _ = iic_init();
    let _ = pmu_init();
    backlight(false);
    delay_ms(20);

    wr(LCD + 0x20, 0x33); // bus phase timing
    let Ok(id) = lcd_read_id() else { blink(2) };
    let Some(init) = panel::init_for(id) else { blink(3) };
    for step in init {
        match *step {
            Step::Cmd(cmd, data) => {
                if lcd_cmd(cmd, data).is_err() {
                    blink(4)
                }
            }
            Step::SleepMs(ms) => delay_ms(ms),
        }
    }
    if lcd_draw(screen).is_err() {
        blink(5)
    }
    backlight(true);
    loop {}
}

#[panic_handler]
fn panic(_: &PanicInfo) -> ! {
    blink(6)
}
