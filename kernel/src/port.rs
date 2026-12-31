//! Ports: programs that are not part of the system. They are files made by
//! tools/port/blob.py in the folder `Ports` of the iPod's disk, and here they
//! get what they need from the hardware. The other side of `Host` is
//! tools/port/port.h.

use crate::audio::{self, MAX_VOLUME, Output};
use crate::canvas::PIXELS;
use crate::fat::{Entry, File};
use crate::hw::*;
use crate::mmu::UNCACHED;
use crate::saved::{Short, crc32};
use crate::nap::Naps;
use crate::storage::{Code, Mounted};
use crate::wheel::{self, Buttons, Event, RightFix};
use crate::{lcd, pmu, ui};

// Memory map: the system is below, and its stack and sound above. Files up to 8 MB.
const LOADED: u32 = 0x0840_0000;
const PROGRAM: u32 = 0x08C0_0000; // also in tools/port/port.ld
const MEMORY: u32 = 0x08E0_0000;
const MEMORY_END: u32 = 0x09D0_0000;
const SAVES: u32 = 0x083F_0000;
const SAVES_SIZE: usize = 0x1_0000;
/// Room to read them again. The end of MEMORY is lower for this.
const SAVES_OLD: u32 = 0x083C_0000;
/// Blocks for the DMA controller, to send the screen.
const BLOCKS: u32 = 0x083E_0000;

unsafe extern "C" {
    static mut _image: [u16; PIXELS]; // linker.ld. It has no cache.
}

const HEAD: u32 = 64;
const MARK: u32 = u32::from_le_bytes(*b"PORT");
const RATE: u32 = 22050;
/// Pairs of samples to have ready: 0.16 s.
const AHEAD: i32 = 3500;

pub const MAX_PORTS: usize = 4;
pub type Name = [u8; 32];

/// What the folder has. The extension is `.port`.
pub fn list(memory: &mut Mounted, out: &mut [Entry; MAX_PORTS]) -> core::result::Result<[Option<Name>; MAX_PORTS], Code> {
    *out = [Entry::EMPTY; MAX_PORTS];
    let mut names = [None; MAX_PORTS];
    // No folder is the same as an empty one.
    let Some(folder) = memory.find(&[b"Ports"])?.filter(|entry| entry.folder) else { return Ok(names) };
    let mut count = 0;
    for skip in 0..50 {
        let mut entry = [Entry::EMPTY];
        if skip >= memory.files(Some(folder), skip, &mut entry)? || count == MAX_PORTS {
            break;
        }
        // The Mac leaves files that start with a dot.
        let [entry] = entry;
        if let Some(name) = entry.name().strip_suffix(b".port")
            && !entry.folder
            && name.first().is_some_and(|&c| c != b'.')
        {
            out[count] = entry;
            names[count] = Some(text(name));
            count += 1;
        }
    }
    Ok(names)
}

fn text(text: &[u8]) -> Name {
    let mut name = [0; 32];
    name.iter_mut().zip(text).for_each(|(to, &b)| *to = b);
    name
}

/// Brings a port from the disk to LOADED and returns its two sizes.
fn load(memory: &mut Mounted, entry: &Entry) -> core::result::Result<(u32, u32), Name> {
    if entry.size < HEAD || entry.size > PROGRAM - LOADED {
        return Err(text(b"el archivo no vale"));
    }
    // SAFETY: nothing else uses this memory.
    let place = unsafe { core::slice::from_raw_parts_mut(LOADED as *mut u8, entry.size as usize) };
    let count = memory.read(&mut File::new(entry), 0, place).map_err(|_| text(b"no puedo leer el archivo"))?;
    let (code, data) = (rd(LOADED + 8), rd(LOADED + 12));
    let body = entry.size - HEAD;
    if count != place.len()
        || rd(LOADED) != MARK
        || code > MEMORY - PROGRAM
        || code > body
        || data != body - code
        || crc32(&place[HEAD as usize..]) != rd(LOADED + 4)
    {
        return Err(text(b"el archivo esta mal copiado"));
    }
    Ok((code, data))
}

#[repr(C)]
struct Host {
    version: u32,
    ms: extern "C" fn() -> u32,
    wait: extern "C" fn(i32),
    show: extern "C" fn(*const [u16; PIXELS]),
    sound_room: extern "C" fn() -> i32,
    sound: extern "C" fn(*const [i16; 2], i32),
    buttons: extern "C" fn(*mut i32) -> i32,
    saves: u32,
    memory: u32,
    memory_size: u32,
    data: u32,
}

struct Running {
    output: Option<Output>,
    headphones: bool,
    volume: i32,
    buttons: Buttons,
    finger: Option<u8>,
    right_fix: RightFix,
    /// Those of the main loop: they outlive the port.
    naps: *mut Naps,
    /// Level of the backlight.
    light: u8,
    last_packet: u32,
    last_look: u32,
    /// The time in microseconds, that needs more than 32 bits.
    time: u64,
    last: u32,
    screens: u32,
    /// The screen is sent in the background.
    background: bool,
    saves: Saves,
}

/// What the port wants to keep, and its file.
struct Saves {
    memory: *mut Mounted,
    file: Short,
    /// Sum of what is on the disk.
    sum: u32,
    last_look: u32,
}

impl Saves {
    /// Brings them from the disk. A new port starts with zeros.
    fn load(memory: &mut Mounted, file: Short) -> Saves {
        let saves = saves();
        if !memory.load(true, &file, saves) {
            saves.fill(0);
        }
        Saves { memory, file, sum: crc32(saves), last_look: now_us() }
    }

    fn store(&mut self) {
        self.last_look = now_us();
        let sum = crc32(saves());
        if sum != self.sum {
            // If it fails, it is not tried again until they change.
            self.sum = sum;
            // SAFETY: memory apart, and run() has the disk while the port runs.
            unsafe {
                let old = core::slice::from_raw_parts_mut(SAVES_OLD as *mut u8, SAVES_SIZE);
                let _ = (*self.memory).store(true, &self.file, saves(), old);
            }
        }
    }
}

fn saves() -> &'static mut [u8] {
    // SAFETY: reserved for this. The port does not run at the same time.
    unsafe { core::slice::from_raw_parts_mut(SAVES as *mut u8, SAVES_SIZE) }
}

/// "Draky.port" keeps its things in "DRAKY.SAV".
fn save_name(name: &[u8]) -> Short {
    let mut file = *b"        SAV";
    let letters = name.strip_suffix(b".port").unwrap_or(name).iter().filter(|c| c.is_ascii_alphanumeric());
    file[..8].iter_mut().zip(letters).for_each(|(to, c)| *to = c.to_ascii_uppercase());
    file
}

static mut RUNNING: Option<Running> = None;

fn running() -> &'static mut Running {
    // SAFETY: there are no threads, and no function keeps it while calling
    // another one that asks for it. run() sets it before the port starts.
    unsafe { (*(&raw mut RUNNING)).as_mut().unwrap_unchecked() }
}

impl Running {
    fn now(&mut self) -> u64 {
        let now = now_us();
        self.time += now.wrapping_sub(self.last) as u64;
        self.last = now;
        self.time
    }

    fn connect(&mut self) {
        self.output = None; // first, turn the other one off
        self.output = Output::start(self.headphones, RATE, self.volume).ok();
    }

    /// Attends to the wheel.
    fn listen(&mut self) {
        while let Some(raw) = wheel::poll() {
            self.last_packet = now_us();
            let buttons = match wheel::decode(raw) {
                Some(Event::Change(buttons, finger)) => {
                    self.finger = finger;
                    buttons
                }
                Some(Event::Answer(buttons)) => buttons,
                None => continue,
            };
            self.buttons = self.right_fix.apply(raw, buttons);
        }
        if now_us().wrapping_sub(self.last_packet) > 30_000 {
            self.last_packet = now_us();
            wheel::ask();
        }
    }

    /// Attends to the headphones. True if the hold switch has been locked.
    fn look(&mut self) -> bool {
        if now_us().wrapping_sub(self.last_look) < 200_000 {
            return false;
        }
        self.last_look = now_us();
        if now_us().wrapping_sub(self.saves.last_look) > 5_000_000 {
            self.saves.store();
        }
        let headphones = audio::headphones();
        if headphones != self.headphones {
            self.headphones = headphones;
            self.connect();
        }
        pmu::hold().unwrap_or(false)
    }
}

extern "C" fn ms() -> u32 {
    (running().now() / 1000) as u32
}

/// Stops the processor for a moment; the sound and the screen go on.
fn rest(us: u32) {
    // SAFETY: run() has them while the port runs, and nobody else uses them.
    unsafe { (*running().naps).nap(us) };
}

extern "C" fn wait(ms: i32) {
    let start = now_us();
    let ms = ms.max(0) as u32;
    loop {
        running().listen();
        let left = (ms * 1000).saturating_sub(now_us().wrapping_sub(start));
        match left {
            0 => return,
            1500.. => rest(1000),
            _ => {}
        }
    }
}

/// Waits until the last screen has been sent. If that never ends, the next
/// ones go the slow way.
fn sent() {
    let start = now_us();
    while running().background && lcd::background::busy() {
        running().listen();
        rest(300);
        if now_us().wrapping_sub(start) > 200_000 {
            lcd::background::stop();
            running().background = false;
        }
    }
}

extern "C" fn show(image: *const [u16; PIXELS]) {
    running().screens += 1;
    sent();
    if running().background {
        // SAFETY: the port gives a whole screen, and nobody draws meanwhile.
        let copy = unsafe {
            core::ptr::copy_nonoverlapping(image, &raw mut _image, 1);
            &raw const _image as u32
        };
        if lcd::background::start(copy, BLOCKS, UNCACHED).is_ok() {
            return;
        }
        running().background = false;
    }
    // SAFETY: the port gives a whole screen.
    let _ = lcd::send(unsafe { &*image }, ui::SCREEN, || running().listen());
}

extern "C" fn sound_room() -> i32 {
    running().output.as_mut().map_or(0, |output| {
        (AHEAD - output.waiting() as i32).clamp(0, output.free() as i32)
    })
}

extern "C" fn sound(pairs: *const [i16; 2], count: i32) {
    if let Some(output) = &mut running().output {
        // SAFETY: the port gives as many as it says.
        output.write(unsafe { core::slice::from_raw_parts(pairs, count.max(0) as usize) });
    }
}

/// With the hold switch locked the game stops and the screen goes off. For
/// the game no time passes.
fn pause() {
    sent();
    wheel::stop();
    let state = running();
    state.saves.store();
    state.output = None;
    pmu::backlight(0);
    let _ = lcd::sleep();
    // After a while it turns off: what the game had saved is on the disk.
    let start = now_us();
    while pmu::hold().unwrap_or(true) {
        rest(100_000);
        delay_ms(1);
        if now_us().wrapping_sub(start) > 1_800_000_000 {
            // SAFETY: as in Saves::store().
            let _ = unsafe { (*state.saves.memory).finish() };
            pmu::power_off();
        }
    }
    let _ = lcd::init();
    pmu::backlight(state.light);
    wheel::start();
    state.buttons = Buttons(0);
    state.finger = None;
    state.right_fix = RightFix::new();
    state.connect();
    state.last = now_us();
}

extern "C" fn buttons(finger: *mut i32) -> i32 {
    let running = running();
    running.listen();
    if running.look() {
        pause();
    }
    let running = self::running();
    // SAFETY: the port gives the place for it.
    unsafe { *finger = running.finger.map_or(-1, |finger| finger as i32) };
    running.buttons.0 as i32
}

/// Runs a port until it ends. Returns the screens that it showed each second,
/// or what went wrong. The wheel has to be on, and the sound off.
pub fn run(memory: &mut Mounted, entry: &Entry, volume: i32, light: u8, naps: &mut Naps) -> core::result::Result<u32, Name> {
    let (size, _) = load(memory, entry)?;
    let code = LOADED + HEAD;
    let mut state = Running {
        output: None,
        headphones: audio::headphones(),
        volume: (volume + 3).min(MAX_VOLUME),
        buttons: Buttons(0),
        finger: None,
        right_fix: RightFix::new(),
        light,
        naps,
        last_packet: now_us(),
        last_look: now_us(),
        time: 0,
        last: now_us(),
        screens: 0,
        background: true,
        saves: Saves::load(memory, save_name(entry.name())),
    };
    state.connect();
    let host = Host {
        version: 1,
        ms,
        wait,
        show,
        sound_room,
        sound,
        buttons,
        saves: SAVES,
        memory: MEMORY,
        memory_size: MEMORY_END - MEMORY,
        data: code + size,
    };
    // SAFETY: a fresh copy each time, in memory that nothing else uses. Then
    // the caches are put in order, because it has been written as data.
    let error = unsafe {
        *(&raw mut RUNNING) = Some(state);
        core::ptr::copy_nonoverlapping(code as *const u8, PROGRAM as *mut u8, size as usize);
        core::arch::asm!(
            "2: mrc p15, 0, apsr_nzcv, c7, c10, 3", // clean the data cache
            "bne 2b",
            "mcr p15, 0, {zero}, c7, c10, 4", // drain the write buffer
            "mcr p15, 0, {zero}, c7, c5, 0",  // invalidate the instruction cache
            zero = in(reg) 0,
        );
        let start: extern "C" fn(&Host) -> *const u8 = core::mem::transmute(PROGRAM);
        start(&host)
    };
    sent();
    let state = running();
    state.saves.store();
    let seconds = (state.now() / 1_000_000).max(1) as u32;
    let result = if error.is_null() {
        Ok((state.screens + seconds / 2) / seconds)
    } else {
        // SAFETY: a text that ends in 0, in the memory of the port.
        Err(text(unsafe { core::ffi::CStr::from_ptr(error.cast()) }.to_bytes()))
    };
    // SAFETY: nobody has it now. Turns the sound off.
    unsafe { *(&raw mut RUNNING) = None };
    result
}
