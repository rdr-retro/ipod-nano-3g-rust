//! Click wheel and button test for the iPod nano 3G (Samsung S5L8702, ARM926EJ-S).
//!
//! Runs from IRAM through wInd3x's haxed DFU and never touches NAND or NOR.
//! Hardware setup follows Rockbox (GPLv2 or later).
#![no_std]
#![no_main]

mod font;
mod hw;
mod lcd;
mod panel;
mod pmu;
mod ui;
mod wheel;

use core::arch::global_asm;
use core::panic::PanicInfo;
use hw::{delay_ms, now_us};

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
fn show(state: &mut ui::State) {
    pmu::backlight(false);
    match lcd::init() {
        Ok(id) => state.panel = id,
        Err(flashes) => blink(flashes),
    }
    if lcd::draw(ui::SCREEN, |x, y| ui::pixel(state, x, y), || {}).is_err() {
        blink(5)
    }
    pmu::backlight(true);
}

#[unsafe(no_mangle)]
extern "C" fn main() -> ! {
    hw::clocks_init();
    hw::gpio_init();
    // Without the PMU there is no backlight either, so nothing to report.
    let _ = pmu::init();
    pmu::backlight(false);
    delay_ms(300); // let the rails and the panel settle

    let mut state = ui::State::new();
    show(&mut state);

    let mut queue = wheel::Queue::new();
    wheel::start();
    let mut hold_checked = now_us();
    let mut last_packet = now_us();
    loop {
        let old = state;
        if let Some(raw) = wheel::poll() {
            queue.push(raw);
        }
        // Handle everything that is waiting, then draw only the final state.
        while let Some(raw) = queue.pop() {
            last_packet = now_us();
            state.packet(raw);
        }
        if !state.hold && now_us().wrapping_sub(last_packet) > 30_000 {
            // Quiet wheel: ask, in case a button change was missed.
            last_packet = now_us();
            wheel::ask();
        }
        if now_us().wrapping_sub(hold_checked) > 100_000 {
            hold_checked = now_us();
            if let Ok(hold) = pmu::hold() {
                if hold != state.hold {
                    state.set_hold(hold);
                    if hold {
                        wheel::stop();
                    } else {
                        show(&mut state); // also recovers a panel gone wrong
                        wheel::start();
                    }
                }
            }
        }
        for area in ui::changes(&old, &state).into_iter().flatten() {
            let drawn = lcd::draw(area, |x, y| ui::pixel(&state, x, y), || {
                if let Some(raw) = wheel::poll() {
                    queue.push(raw)
                }
            });
            if drawn.is_err() {
                blink(5)
            }
        }
    }
}

#[panic_handler]
fn panic(_: &PanicInfo) -> ! {
    blink(6)
}
