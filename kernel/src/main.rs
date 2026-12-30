//! Tiny operating system for the iPod nano 3G (Samsung S5L8702, ARM926EJ-S).
//!
//! Runs from IRAM through wInd3x's haxed DFU and never touches NAND or NOR.
//! Hardware setup follows Rockbox (GPLv2 or later).
#![no_std]
#![no_main]

mod battery;
mod canvas;
mod fat;
mod font;
mod ftl;
mod hw;
mod lcd;
mod nand;
mod panel;
mod pmu;
mod songs;
mod storage;
mod ui;
mod wheel;

use core::arch::global_asm;
use core::panic::PanicInfo;
use canvas::{Canvas, PIXELS};
use hw::{delay_ms, now_us};
use storage::{Mounted, Storage};
use ui::{Rows, State};
use wheel::Queue;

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

unsafe extern "C" {
    static _start: u8;
    static _end: u8; // linker.ld, like the next one
    static mut _image: [u16; PIXELS];
}

/// Error report without a screen: `n` flashes, a pause, repeat.
fn blink(n: u32) -> ! {
    loop {
        for _ in 0..n {
            pmu::backlight(16);
            delay_ms(250);
            pmu::backlight(0);
            delay_ms(250);
        }
        delay_ms(1500);
    }
}

/// Initialises the panel and draws the whole screen.
fn show(state: &State, rows: &Rows) {
    pmu::backlight(0);
    if let Err(flashes) = lcd::init() {
        blink(flashes)
    }
    draw(ui::SCREEN, state, rows, &mut Queue::new());
    pmu::backlight(state.backlight());
}

/// Reads what the list on the screen needs. The memory is mounted the first
/// time, and only then.
#[inline(never)] // keeps the stack of main() small
fn load_rows(state: &mut State, rows: &mut Rows, storage: &mut Option<Result<Mounted, u32>>) {
    let folder = state.files.folder;
    let page = state.page;
    let Some(list) = state.long_list() else { return };
    list.loaded(match storage.get_or_insert_with(Storage::mount) {
        Ok(mounted) if page == ui::Page::Music => mounted.songs(list.first, &mut rows.songs),
        Ok(mounted) => mounted.files(folder, list.first, &mut rows.files),
        Err(code) => Err(*code),
    });
}

/// Paints an area in memory and sends it to the panel. Packets that arrive meanwhile go to `queue`.
fn draw(area: ui::Rect, state: &State, rows: &Rows, queue: &mut Queue) {
    let idle = || {
        if let Some(raw) = wheel::poll() {
            queue.push(raw)
        }
    };
    // SAFETY: reserved in linker.ld, only used here, and draw() is not reentrant.
    let image = unsafe { &mut *(&raw mut _image) };
    ui::paint(state, rows, &mut Canvas::new(image, area));
    if lcd::send(image, area, idle).is_err() {
        blink(5)
    }
}

#[unsafe(no_mangle)]
extern "C" fn main() -> ! {
    hw::clocks_init();
    hw::gpio_init();
    // Without the PMU there is no backlight either, so nothing to report.
    let _ = pmu::init();
    pmu::backlight(0);
    delay_ms(300); // let the rails and the panel settle

    let mut state = State::new((&raw const _end as u32) - (&raw const _start as u32));
    state.battery = pmu::battery().ok();
    let mut rows = Rows::EMPTY;
    show(&state, &rows);

    let mut queue = Queue::new();
    let mut held = false;
    let mut picture_pending = false;
    let (mut last_packet, mut last_hold, mut last_battery) = (now_us(), now_us(), now_us());
    let mut last_touch = now_us();
    let since = |start: u32| now_us().wrapping_sub(start);
    let mut storage = None;
    wheel::start();
    loop {
        let old = state;
        if let Some(raw) = wheel::poll() {
            queue.push(raw);
        }
        // Handle everything that is waiting, then draw only the final state.
        while let Some(raw) = queue.pop() {
            last_packet = now_us();
            if state.packet(raw, &rows) {
                last_touch = now_us();
            }
        }
        let quiet = since(last_packet) > 30_000;
        if quiet && !held {
            // Ask, in case a button change was missed.
            last_packet = now_us();
            wheel::ask();
        }
        if since(last_battery) > 5_000_000 {
            last_battery = now_us();
            state.battery = pmu::battery().ok();
        }

        if state.should_sleep(since(last_touch)) {
            state.awake = false;
        }
        if old.backlight() != state.backlight() {
            pmu::backlight(state.backlight());
        }
        // Scrolling is fast: read first and draw once. The first time it can
        // take a while: draw first, so that the screen says it is reading.
        let stale = |state: &mut State| state.long_list().map(|list| (list.stale, list.total));
        if matches!(stale(&mut state), Some((true, 1..))) {
            load_rows(&mut state, &mut rows, &mut storage);
        }
        for area in ui::changes(&old, &state).into_iter().flatten() {
            draw(area, &state, &rows, &mut queue);
        }
        if matches!(stale(&mut state), Some((true, _))) {
            load_rows(&mut state, &mut rows, &mut storage);
            draw(ui::SCREEN, &state, &rows, &mut queue);
        }
        // The picture is big: draw it once the wheel stops.
        if old.page != state.page {
            picture_pending = false;
        } else if old.selected != state.selected {
            picture_pending = true;
        } else if picture_pending && quiet {
            picture_pending = false;
            draw(ui::PICTURE, &state, &rows, &mut queue);
        }

        if since(last_hold) > 100_000 {
            last_hold = now_us();
            let hold = pmu::hold().unwrap_or(held);
            if hold && !held {
                wheel::stop();
                state.release();
            } else if held && !hold {
                state.awake = true;
                last_touch = now_us();
                show(&state, &rows); // also recovers a panel gone wrong
                wheel::start();
            }
            held = hold;
        }
    }
}

#[panic_handler]
fn panic(_: &PanicInfo) -> ! {
    blink(6)
}
