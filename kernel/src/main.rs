//! Tiny operating system for the iPod nano 3G (Samsung S5L8702, ARM926EJ-S).
//!
//! Runs from RAM through wInd3x's haxed DFU. It writes to the NAND
//! and the NOR only in builds with the feature `write`.
//! Hardware setup follows Rockbox (GPLv2 or later).
#![no_std]
#![no_main]

mod audio;
mod battery;
mod buzzer;
mod canvas;
mod disk;
mod fat;
mod flash;
mod font;
#[cfg(feature = "format")]
mod format;
mod history;
mod hw;
mod lcd;
mod mmu;
mod mp3;
mod nap;
mod nor;
mod panel;
mod player;
mod pmu;
mod port;
mod saved;
mod songs;
mod storage;
mod ui;
mod update;
mod usb;
mod wheel;

use core::arch::global_asm;
use core::panic::PanicInfo;
use canvas::{Canvas, PIXELS};
use hw::{delay_ms, now_us};
use player::{Player, Work};
use storage::{Mounted, Storage};
use ui::{Rows, State, Update};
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

/// How long the apple is seen at least, in microseconds.
const SPLASH: u32 = 3_000_000;

/// Initialises the panel and shows the apple.
fn splash(light: u8) {
    if let Err(flashes) = lcd::init() {
        blink(flashes)
    }
    // SAFETY: as in draw(), which is not running.
    let image = unsafe { &mut *(&raw mut _image) };
    ui::splash(&mut Canvas::new(image, ui::SCREEN));
    if lcd::send(image, ui::SCREEN, || {}).is_err() {
        blink(5)
    }
    pmu::backlight(light);
}

/// Reads what the list on the screen needs. The memory is mounted the first
/// time, and only then.
#[inline(never)] // keeps the stack of main() small
fn load_rows(state: &mut State, rows: &mut Rows, storage: &mut Option<Result<Mounted, u32>>) {
    let Some(list) = state.long_list() else { return };
    list.loaded(match storage.get_or_insert_with(Storage::mount) {
        Ok(mounted) => mounted.songs(list.first, &mut rows.songs),
        Err(code) => Err(*code),
    });
}

const SETTINGS: &saved::Short = b"AJUSTES N3G";

/// Writes the settings to the disk, if they are not the ones there. With
/// music the tables stay open, as closing them can take too long.
fn keep(state: &mut State, kept: &mut [u8; 8], storage: &mut Option<Result<Mounted, u32>>) {
    let settings = state.settings();
    if settings != *kept && let Some(Ok(memory)) = storage {
        // If it fails, it is not tried again until they change.
        *kept = settings;
        state.saved = Some(if state.playing.is_some() && !state.paused {
            memory.store_open(false, SETTINGS, &settings, &mut [0; 8])
        } else {
            memory.store(false, SETTINGS, &settings, &mut [0; 8])
        });
    }
}

/// The files may be others: everything is read again. The song that is
/// playing goes on if it is still there. False if it had to stop.
fn renew(state: &mut State, memory: &mut Mounted) -> bool {
    let Some(playing) = state.playing else {
        state.refresh();
        return true;
    };
    match memory.song_mark(playing).and_then(|mark| memory.find_song(mark)) {
        Some((index, total)) => state.refresh_playing(index, total),
        None => state.refresh(),
    }
    state.playing.is_some()
}

/// Turns the iPod off. Everything must be closed. Comes back if it could not.
fn turn_off() {
    pmu::backlight(0);
    let _ = lcd::sleep();
    // The button that asked for it would turn it on again: wait for it.
    let start = now_us();
    let mut free = 0;
    while free < 5 && now_us().wrapping_sub(start) < 10_000_000 {
        while wheel::poll().is_some() {}
        wheel::ask();
        delay_ms(30);
        match wheel::poll().and_then(wheel::decode) {
            Some(wheel::Event::Answer(buttons) | wheel::Event::Change(buttons, _)) if buttons.0 != 0 => free = 0,
            _ => free += 1,
        }
    }
    wheel::stop();
    let _ = pmu::allow_500_ma(false);
    pmu::power_off();
}

/// Paints an area in memory and sends it to the panel. Packets that arrive meanwhile go to `queue`.
fn draw(area: ui::Rect, state: &State, rows: &Rows, queue: &mut Queue) {
    if !state.awake {
        return; // everything is drawn when the panel wakes up
    }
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
    splash(state.backlight());
    let shown = now_us();
    // The settings are on the disk: look at them before showing the menu.
    let mut storage = Some(Storage::mount());
    let mut kept = [0; 8];
    if let Some(Ok(memory)) = &mut storage && memory.load(false, SETTINGS, &mut kept) {
        state.restore(kept);
        pmu::backlight(state.backlight());
    }
    kept = state.settings();
    let mut rows = Rows::EMPTY;
    let mut ports = [fat::Entry::EMPTY; port::MAX_PORTS];
    while now_us().wrapping_sub(shown) < SPLASH {}
    draw(ui::SCREEN, &state, &rows, &mut Queue::new());

    let mut queue = Queue::new();
    let mut held = false;
    let mut headphones = audio::headphones();
    let mut last_plugged = now_us();
    let mut picture_pending = false;
    let (mut last_packet, mut last_hold, mut last_battery) = (now_us(), now_us(), now_us());
    let mut last_touch = now_us();
    let mut last_packet_in = now_us();
    let mut last_sound = now_us();
    let mut last_play = now_us(); // without the PLAY button down
    let mut last_idle = now_us(); // without music or cable
    let mut empty = 0;
    let since = |start: u32| now_us().wrapping_sub(start);
    static mut WORK: Work = Work::new();
    // SAFETY: main() runs once and nobody else uses it.
    let work = unsafe { &mut *(&raw mut WORK) };
    let mut player: Option<Player> = None;
    static mut USB: usb::Usb = usb::Usb::new();
    // SAFETY: as before.
    let usb = unsafe { &mut *(&raw mut USB) };
    let mut cable = false;
    let mut allowed = false; // to take 500 mA from it
    let mut plugged_in = now_us();
    let mut wall = *b"nano 3G Rust    "; // how it went with a charger
    static mut HISTORY: history::History = history::History::new();
    // SAFETY: as before.
    let history = unsafe { &mut *(&raw mut HISTORY) };
    if let Some(Ok(memory)) = &mut storage {
        history.load(memory);
    }
    // Time since it was turned on, and until the next record, in seconds.
    let (mut second, mut seconds, mut next_record) = (now_us(), 0u32, 60);
    let mut first_record = true;
    // See history::why. The last two: the song was not chosen by the user,
    // and how many in a row could not be played.
    let (mut why, mut retries) = (0u8, 0);
    let (mut automatic, mut failures) = (false, 0);
    let mut naps = nap::Naps::new();
    let (mut nap_mark, mut nap_time) = (0, now_us());
    wheel::start();
    loop {
        // With a computer there is always something to do, and power.
        if !cable {
            // Short ones while the wheel is being used.
            naps.nap(match (state.awake, since(last_packet_in) < 500_000) {
                _ if held => 50_000, // only the switch matters
                (false, _) => 20_000,
                (true, true) => 2000,
                (true, false) => 8000,
            });
        }
        if since(second) > 1_000_000 {
            second = second.wrapping_add(1_000_000);
            seconds += 1;
            if seconds % 5 == 0 {
                state.asleep = (naps.slept.wrapping_sub(nap_mark) / (since(nap_time) / 100).max(1)).min(100) as u8;
                (nap_mark, nap_time) = (naps.slept, now_us());
            }
        }
        if seconds >= next_record && !cable && let (Some(Ok(memory)), Ok(level)) = (&mut storage, pmu::battery_mv()) {
            next_record = seconds + 600;
            let flags = [(state.backlight() > 0, history::LIGHT), (player.is_some() && !state.paused, history::MUSIC), (first_record, history::START)];
            let flags = flags.into_iter().filter(|flag| flag.0).fold(0, |all, flag| all | flag.1);
            state.saved = Some(history.add(memory, seconds / 60, level, state.asleep, flags, why));
            first_record = false;
            why = 0;
        }
        state.random = now_us();
        let old = state;
        if let Some(Ok(memory)) = &mut storage {
            usb.poll(memory);
            if memory.settle(false) && !renew(&mut state, memory) {
                why |= history::why::COMPUTER;
            }
        }
        state.usb = usb.connected();
        // A cable where nobody asks anything for a while is a charger.
        let charger = cable && !usb.host() && since(plugged_in) > 10_000_000;
        if (state.usb || charger) != allowed {
            allowed = !allowed;
            let _ = pmu::allow_500_ma(allowed);
        }
        state.plug(headphones);
        if let Some(raw) = wheel::poll() {
            queue.push(raw);
        }
        // Handle everything that is waiting, then draw only the final state.
        while let Some(raw) = queue.pop() {
            last_packet = now_us();
            if state.packet(raw) {
                last_packet_in = now_us();
                last_touch = now_us();
            }
        }
        if state.paused && !old.paused {
            why |= if old.headphones && !state.headphones { history::why::UNPLUGGED } else { history::why::BUTTON };
        }
        if old.starts != state.starts {
            (automatic, failures) = (false, 0);
        }
        let quiet = since(last_packet) > 30_000;
        if quiet && !held {
            // Ask, in case a button change was missed.
            last_packet = now_us();
            wheel::ask();
        }
        if since(last_battery) > if state.awake { 5_000_000 } else { 30_000_000 } {
            last_battery = now_us();
            state.battery = pmu::battery().ok();
            if charger {
                wall = pmu::charger_report();
            }
            // Turning off in time closes the files; three times, to be sure.
            let flat = matches!(state.battery, Some(battery) if battery.percent == 0) && !cable;
            empty = if flat { empty + 1 } else { 0 };
        }

        if let (Some(song), Some(Ok(memory)), false) = (&mut player, &mut storage, state.paused) {
            let result = song.work(work, memory);
            match result {
                Ok(true) => {
                    state.seconds = song.seconds();
                    if core::mem::take(&mut song.restarted) {
                        why |= history::why::SOUND_STUCK;
                    }
                    if state.seconds > 5 {
                        failures = 0;
                    }
                }
                Ok(false) => {
                    player = None;
                    state.song_over();
                    automatic = true;
                    if state.playing.is_none() {
                        why |= history::why::LIST_OVER;
                    }
                }
                // Go on with the next one, unless it is the one just chosen.
                Err(_) if (automatic || state.seconds > 0) && failures < 3 => {
                    why |= history::why::UNREADABLE;
                    failures += 1;
                    player = None;
                    state.song_over();
                    automatic = true;
                }
                Err(code) => {
                    why |= history::why::UNREADABLE;
                    player = None;
                    state.playing = None;
                    state.play_error = Some(code);
                }
            }
            if memory.retries() != retries {
                retries = memory.retries();
                why |= history::why::READ_AGAIN;
            }
        }
        let mut start = old.starts != state.starts;
        while start {
            start = false;
            player = None; // silence before opening the next one
            if let (Some(index), Some(Ok(memory))) = (state.playing, &mut storage) {
                let file = memory.open_song(index);
                match file.and_then(|file| Player::new(file, state.headphones, state.volume, work, memory)) {
                    Ok(song) => player = Some(song),
                    Err(_) if automatic && failures < 3 => {
                        why |= history::why::UNREADABLE;
                        failures += 1;
                        state.song_over();
                        start = state.playing.is_some();
                    }
                    Err(code) => {
                        why |= history::why::UNREADABLE;
                        state.playing = None;
                        state.play_error = Some(code);
                    }
                }
            }
        }
        if state.playing.is_none() {
            player = None;
        }
        // Write soon what was not the user, before it is lost.
        if why & !history::why::BUTTON != 0 {
            next_record = next_record.min(seconds + 30);
        }
        if let Some(song) = &mut player {
            if old.paused != state.paused {
                song.pause(state.paused);
            }
            if old.headphones != state.headphones {
                song.plug(state.headphones, work);
            }
            if old.volume != state.volume {
                song.set_volume(state.volume);
            }
        }

        if !state.paused {
            last_sound = now_us();
        } else if since(last_sound) > 20_000_000 && let Some(song) = &mut player {
            song.rest(work);
        }

        // If the files have just changed, the program may be somewhere else.
        if state.launch.is_some()
            && let Some(Ok(memory)) = &mut storage
            && memory.settle(true)
        {
            state.refresh();
        }
        if let Some(index) = state.launch {
            // Silence, and the screen says that it is loading.
            player = None;
            (state.playing, state.paused) = (None, false);
            draw(ui::SCREEN, &state, &rows, &mut queue);
            // Nobody answers the computer meanwhile: go away and come back.
            usb.stop();
            (state.usb, cable) = (false, false);
            state.port_result = match &mut storage {
                Some(Ok(memory)) => Some(port::run(memory, &ports[index], state.volume, state.brightness as u8, &mut naps)),
                _ => None,
            };
            state.launch = None;
            state.release();
            queue = Queue::new();
            last_touch = now_us();
            draw(ui::SCREEN, &state, &rows, &mut queue);
        }

        if !state.play_held() {
            last_play = now_us();
        }
        if state.playing.is_some() && !state.paused || cable {
            last_idle = now_us();
        }
        let idle = since(last_touch).min(since(last_idle));
        if state.turn_off || since(last_play) > 2_500_000 || state.should_turn_off(idle) || empty >= 3 {
            player = None; // and with it the sound chip
            state.playing = None;
            usb.stop();
            (state.usb, cable) = (false, false);
            if let Some(Ok(memory)) = &mut storage && memory.settle(true) {
                state.refresh();
            }
            keep(&mut state, &mut kept, &mut storage);
            if let Some(Ok(memory)) = &mut storage {
                let _ = memory.finish();
            }
            turn_off();
            // Still here: go on as before.
            (state.turn_off, state.awake, empty) = (false, true, 0);
            state.release();
            queue = Queue::new();
            show(&state, &rows);
            wheel::start();
            (last_touch, last_play, last_idle) = (now_us(), now_us(), now_us());
        }
        // Not while a computer has the disk: it would not know of the change.
        if since(last_touch) > 3_000_000 && !cable {
            keep(&mut state, &mut kept, &mut storage);
        }
        if state.should_sleep(since(last_touch)) {
            state.awake = false;
        }
        // Nothing to show any more.
        if state.glancing() && state.playing.is_none() {
            state.end_glance();
            state.awake = false;
        }
        if old.awake != state.awake {
            if state.awake {
                if lcd::wake().is_err() {
                    show(&state, &rows);
                }
                draw(ui::SCREEN, &state, &rows, &mut queue);
            } else {
                pmu::backlight(0);
                let _ = lcd::sleep();
            }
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
        // With the panel off nothing is drawn: it is all drawn when it wakes up.
        for area in ui::changes(&old, &state).into_iter().flatten().filter(|_| state.awake) {
            draw(area, &state, &rows, &mut queue);
        }
        if matches!(stale(&mut state), Some((true, _))) {
            load_rows(&mut state, &mut rows, &mut storage);
            draw(ui::SCREEN, &state, &rows, &mut queue);
        }
        if state.page == ui::Page::Update {
            match state.update {
                Update::Unknown => {
                    player = None; // the sound shares memory and time
                    state.playing = None;
                    state.update = match storage.get_or_insert_with(Storage::mount) {
                        #[cfg(feature = "format")]
                        Ok(_) => Update::Found(update::Found::Ready(*b"Borrar TODO, Apple incluido\0\0\0\0\0")),
                        #[cfg(not(feature = "format"))]
                        Ok(memory) => match update::find(memory) {
                            Ok(found) => Update::Found(found),
                            Err(code) => Update::Failed(code),
                        },
                        Err(code) => Update::Failed(*code),
                    };
                    draw(ui::SCREEN, &state, &rows, &mut queue);
                }
                // It is already on the screen.
                Update::Working => {
                    player = None;
                    usb.stop();
                    (state.usb, cable) = (false, false);
                    // If the files have changed, look at them again.
                    if let Some(Ok(memory)) = &mut storage && memory.settle(true) {
                        state.refresh();
                        continue;
                    }
                    // Not lost with the restart: nobody else has the disk now.
                    #[cfg(not(feature = "format"))]
                    if let Some(Ok(memory)) = &mut storage {
                        if why != 0 && let Ok(level) = pmu::battery_mv() {
                            let _ = history.add(memory, seconds / 60, level, state.asleep, history::LIGHT, why);
                            why = 0;
                        }
                        let _ = memory.finish();
                    }
                    #[cfg(feature = "format")]
                    let result = match &mut storage {
                        Some(Ok(memory)) => memory.format(),
                        _ => Err(0),
                    };
                    #[cfg(not(feature = "format"))]
                    let result = update::install();
                    state.update = match result {
                        Ok(()) => Update::Done,
                        Err(code) => Update::Failed(code),
                    };
                    draw(ui::SCREEN, &state, &rows, &mut queue);
                    if state.update == Update::Done {
                        delay_ms(2500);
                        pmu::backlight(0);
                        hw::restart();
                    }
                    (last_touch, last_idle) = (now_us(), now_us());
                }
                _ => {}
            }
        }
        if state.page == ui::Page::About && state.space.is_none() {
            state.space = Some(match storage.get_or_insert_with(Storage::mount) {
                Ok(memory) => memory.space(),
                Err(code) => Err(*code),
            });
            draw(ui::SCREEN, &state, &rows, &mut queue);
        }
        if state.page == ui::Page::Ports && state.ports.is_none() {
            state.ports = Some(match storage.get_or_insert_with(Storage::mount) {
                Ok(memory) => port::list(memory, &mut ports),
                Err(code) => Err(*code),
            });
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

        if since(last_hold) > if state.awake && !held { 100_000 } else { 200_000 } {
            last_hold = now_us();
            let hold = pmu::hold().unwrap_or(held);
            if hold && !held {
                // The screen goes off, or shows the song without light. The
                // music goes on.
                wheel::stop();
                state.release();
                queue = Queue::new();
                if state.glance() {
                    if state.songs.stale {
                        load_rows(&mut state, &mut rows, &mut storage);
                    }
                    pmu::backlight(0);
                    if state.awake {
                        draw(ui::SCREEN, &state, &rows, &mut queue);
                    } else {
                        state.awake = true;
                        show(&state, &rows);
                    }
                } else if state.awake {
                    state.awake = false;
                    pmu::backlight(0);
                    let _ = lcd::sleep();
                }
            } else if held && !hold {
                state.end_glance();
                state.awake = true;
                last_touch = now_us();
                show(&state, &rows); // also recovers a panel gone wrong
                wheel::start();
            }
            held = hold;
            // Out for a while, so that a bad contact does not stop the music.
            if audio::headphones() {
                headphones = true;
                last_plugged = now_us();
            } else if since(last_plugged) > 900_000 {
                headphones = false;
            }
            let plugged = pmu::cable().unwrap_or(cable);
            if plugged != cable {
                cable = plugged;
                plugged_in = now_us();
                usb.stop();
                if let Some(Ok(memory)) = &mut storage && memory.settle(true) && !renew(&mut state, memory) {
                    why |= history::why::COMPUTER;
                }
                if cable && let Ok(memory) = storage.get_or_insert_with(Storage::mount) {
                    usb.model = wall;
                    usb.maker.copy_from_slice(&pmu::charger_report()[..8]);
                    let _ = usb.start(memory.blocks());
                }
            }
        }
    }
}

#[panic_handler]
fn panic(_: &PanicInfo) -> ! {
    blink(6)
}
