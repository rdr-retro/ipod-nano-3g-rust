//! Tiny operating system for the iPod nano 3G (Samsung S5L8702, ARM926EJ-S).
//!
//! Runs from IRAM through wInd3x's haxed DFU and never touches NAND or NOR.
//! Hardware setup follows Rockbox (GPLv2 or later).
#![no_std]
#![no_main]

mod battery;
#[allow(dead_code)] // not used by the desktop yet
mod font;
mod hw;
mod lcd;
mod panel;
mod pmu;
mod ui;
#[allow(dead_code, unused_imports)] // not used by the desktop yet
mod wheel;

use core::arch::global_asm;
use core::panic::PanicInfo;
use battery::Battery;
use hw::delay_ms;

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
    "mrc p15, 0, r0, c1, c0, 0",
    "orr r0, r0, #0x1000", // icache back on
    "mcr p15, 0, r0, c1, c0, 0",
    "ldr sp, =_stack_top",
    "bl main",
    "2: b 2b",
    ".ltorg",
);

/// Error report without a screen: `n` flashes, a pause, repeat.
fn blink(n: u32) -> ! {
    loop {
        for _ in 0..n {
            pmu::backlight(true);
            delay_ms(250);
            pmu::backlight(false);
            delay_ms(250);
        }
        delay_ms(1500);
    }
}

/// Initialises the panel and draws the whole screen.
fn show(battery: Option<Battery>) {
    pmu::backlight(false);
    if let Err(flashes) = lcd::init() {
        blink(flashes)
    }
    draw(ui::SCREEN, battery);
    pmu::backlight(true);
}

fn draw(area: ui::Rect, battery: Option<Battery>) {
    if lcd::draw(area, |x, y| ui::pixel(battery, x, y), || {}).is_err() {
        blink(5)
    }
}

#[unsafe(no_mangle)]
extern "C" fn main() -> ! {
    hw::clocks_init();
    hw::gpio_init();
    // Without the PMU there is no backlight either, so nothing to report.
    let _ = pmu::init();
    pmu::backlight(false);
    delay_ms(300); // let the rails and the panel settle

    let mut battery = pmu::battery().ok();
    show(battery);

    let mut held = false;
    let mut ticks = 0u32;
    loop {
        delay_ms(100);
        ticks += 1;
        if ticks == 50 {
            ticks = 0;
            let now = pmu::battery().ok();
            if now != battery {
                battery = now;
                draw(ui::BATTERY, battery);
            }
        }
        // Releasing Hold initialises the panel again, in case it went wrong.
        if let Ok(hold) = pmu::hold() {
            if held && !hold {
                show(battery);
            }
            held = hold;
        }
    }
}

#[panic_handler]
fn panic(_: &PanicInfo) -> ! {
    blink(6)
}
