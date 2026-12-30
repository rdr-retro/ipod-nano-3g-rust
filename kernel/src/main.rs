//! Tiny operating system for the iPod nano 3G (Samsung S5L8702, ARM926EJ-S).
//!
//! Runs from IRAM through wInd3x's haxed DFU and never touches NAND or NOR.
//! Hardware setup follows Rockbox (GPLv2 or later).
#![no_std]
#![no_main]

mod audio;
mod battery;
mod canvas;
mod fat;
mod font;
mod ftl;
mod hw;
mod lcd;
mod mmu;
mod mp3;
mod nand;
mod panel;
mod player;
mod pmu;
mod songs;
mod storage;
mod ui;
mod wheel;

use core::arch::global_asm;
use core::panic::PanicInfo;
use canvas::{Canvas, PIXELS};
use hw::{delay_ms, now_us};
use player::{Player, Work};
use storage::{Mounted, Storage};
use ui::{Rows, State};
use wheel::Queue;

global_asm!(include_str!("boot.s"), options(raw));

unsafe extern "C" {
    static _size: u8; // these two are in linker.ld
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
        Ok(mounted) if page != ui::Page::Files => mounted.songs(list.first, &mut rows.songs),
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
    mmu::start();
    hw::clocks_init();
    hw::gpio_init();
    // Without the PMU there is no backlight either, so nothing to report.
    let _ = pmu::init();
    pmu::backlight(0);
    delay_ms(300); // let the rails and the panel settle

    let mut state = State::new(&raw const _size as u32);
    state.battery = pmu::battery().ok();
    let mut rows = Rows::EMPTY;
    show(&state, &rows);

    let mut queue = Queue::new();
    let mut held = false;
    let mut headphones = audio::headphones();
    let mut picture_pending = false;
    let (mut last_packet, mut last_hold, mut last_battery) = (now_us(), now_us(), now_us());
    let mut last_touch = now_us();
    let since = |start: u32| now_us().wrapping_sub(start);
    let mut storage: Option<Result<Mounted, u32>> = None;
    static mut WORK: Work = Work::new();
    // SAFETY: main() runs once and nobody else uses it.
    let work = unsafe { &mut *(&raw mut WORK) };
    let mut player: Option<Player> = None;
    wheel::start();
    loop {
        let old = state;
        state.plug(headphones);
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

        if let (Some(song), Some(Ok(memory)), false) = (&mut player, &mut storage, state.paused) {
            match song.work(work, memory) {
                Ok(true) => state.seconds = song.seconds(),
                Ok(false) => {
                    player = None;
                    state.song_over();
                }
                Err(code) => {
                    player = None;
                    state.playing = None;
                    state.play_error = Some(code);
                }
            }
        }
        if old.starts != state.starts {
            player = None; // silence before opening the next one
            if let (Some(index), Some(Ok(memory))) = (state.playing, &mut storage) {
                let file = memory.open_song(index);
                match file.and_then(|file| Player::new(file, state.volume, work, memory)) {
                    Ok(song) => player = Some(song),
                    Err(code) => {
                        state.playing = None;
                        state.play_error = Some(code);
                    }
                }
            }
        }
        if state.playing.is_none() {
            player = None;
        }
        if let Some(song) = &mut player {
            if old.paused != state.paused {
                song.pause(state.paused);
            }
            if old.volume != state.volume {
                song.set_volume(state.volume);
            }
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
        if old.beeps != state.beeps {
            audio::beep(&[(880, 80), (660, 120)]);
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
            headphones = audio::headphones();
        }
    }
}

#[panic_handler]
fn panic(_: &PanicInfo) -> ! {
    blink(6)
}
