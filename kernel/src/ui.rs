//! The desktop: its state, and how it is painted. No hardware
//! access, so it can also be compiled and checked on a PC.
//! Texts are Latin-1, like the font.

use crate::battery::Battery;
use crate::canvas::{Canvas, Rgb};
use crate::fat::Entry;
use crate::font;
use crate::songs::Song;
use crate::update::Found;
use crate::port::{MAX_PORTS, Name};
use crate::wheel::{self, Buttons, Event, RightFix};

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}
const fn rect(x: i32, y: i32, w: i32, h: i32) -> Rect {
    Rect { x, y, w, h }
}

// ---- State ----

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Page {
    Main,
    Settings,
    Music,
    Song,
    Files,
    Ports,
    Brightness,
    Update,
    About,
}

/// Installing another version of the system.
#[derive(Clone, Copy, PartialEq)]
pub enum Update {
    /// The file has not been looked for.
    Unknown,
    Found(Found),
    Working,
    Done,
    Failed(u32),
}

#[derive(Clone, Copy, PartialEq)]
enum Item {
    Music,
    Files,
    Ports,
    Settings,
    Brightness,
    Light,
    Wheel,
    Off,
    TurnOff,
    Update,
    About,
}

static MAIN: [Item; 5] = [Item::Music, Item::Files, Item::Ports, Item::Settings, Item::TurnOff];
static SETTINGS: [Item; 6] = [Item::Brightness, Item::Light, Item::Off, Item::Wheel, Item::Update, Item::About];

/// Choices of Item::Light, and the same in microseconds (0 = never).
static LIGHT: [&[u8]; 4] = [b"Siempre", b"10 s", b"30 s", b"1 min"];
static LIGHT_US: [u32; 4] = [0, 10_000_000, 30_000_000, 60_000_000];
/// Choices of Item::Off: how long without music or touches, to turn off alone.
static OFF: [&[u8]; 4] = [b"Nunca", b"5 min", b"10 min", b"30 min"];
static OFF_US: [u32; 4] = [0, 300_000_000, 600_000_000, 1_800_000_000];
/// Choices of Item::Wheel, and wheel clicks (96 per turn) to move one item.
static WHEEL: [&[u8]; 3] = [b"Lenta", b"Normal", b"R\xE1pida"];
static WHEEL_CLICKS: [i32; 3] = [12, 8, 5];

pub const MAX_BRIGHTNESS: i32 = 31;
/// As in audio.rs.
pub const MAX_VOLUME: i32 = 30;
const CLICKS_PER_LEVEL: i32 = 3;

impl Item {
    fn name(self) -> &'static [u8] {
        match self {
            Item::Music => b"M\xFAsica",
            Item::Files => b"Archivos",
            Item::Ports => b"Ports",
            Item::Settings => b"Ajustes",
            Item::Brightness => b"Brillo",
            Item::Light => b"Luz",
            Item::Wheel => b"Rueda",
            Item::Off => b"Apagado",
            Item::TurnOff => b"Apagar",
            Item::Update => b"Actualizar",
            Item::About => b"Acerca de",
        }
    }
}

impl Page {
    /// The items, if it is a list.
    fn items(self) -> Option<&'static [Item]> {
        match self {
            Page::Main => Some(&MAIN),
            Page::Settings => Some(&SETTINGS),
            _ => None,
        }
    }
    /// Where MENU goes.
    fn parent(self) -> Page {
        match self {
            Page::Brightness | Page::Update | Page::About => Page::Settings,
            Page::Song => Page::Music,
            _ => Page::Main,
        }
    }
    /// The main menu has no title.
    fn title(self) -> &'static [u8] {
        match self {
            Page::Main => b"",
            Page::Settings => Item::Settings.name(),
            Page::Music => Item::Music.name(),
            Page::Song => b"Canci\xF3n",
            Page::Files => Item::Files.name(),
            Page::Ports => Item::Ports.name(),
            Page::Brightness => Item::Brightness.name(),
            Page::Update => Item::Update.name(),
            Page::About => Item::About.name(),
        }
    }
}

/// Rows of the lists that fill the screen.
pub const ROWS: usize = 10;
const MAX_DEPTH: usize = 5;

/// What those lists show now. main.rs fills it in from the storage. It is
/// apart from State because that one is copied all the time.
pub struct Rows {
    pub files: [Entry; ROWS],
    pub songs: [Song; ROWS],
}

impl Rows {
    pub const EMPTY: Rows = Rows { files: [Entry::EMPTY; ROWS], songs: [Song::EMPTY; ROWS] };
}

/// A list that can be longer than the screen.
#[derive(Clone, Copy, PartialEq)]
pub struct List {
    /// Its rows have to be read again.
    pub stale: bool,
    /// Number to show if they could not be read.
    pub error: Option<u32>,
    /// Entry at the top of the screen, and how many there are.
    pub first: usize,
    pub total: usize,
    selected: usize,
    /// Changes every time the rows are read.
    version: u8,
}

impl List {
    const fn new(selected: usize) -> Self {
        let first = selected.saturating_sub(ROWS / 2);
        List { stale: true, error: None, first, total: 0, selected, version: 0 }
    }

    /// To be called after reading the rows, with the number of entries.
    pub fn loaded(&mut self, result: Result<usize, u32>) {
        self.stale = false;
        self.version = self.version.wrapping_add(1);
        match result {
            Ok(total) => self.total = total,
            Err(code) => self.error = Some(code),
        }
    }

    fn select(&mut self, selected: i32) {
        self.selected = selected.clamp(0, (self.total as i32 - 1).max(0)) as usize;
        let last = (self.selected + 1).saturating_sub(ROWS);
        let first = self.first.clamp(last, self.selected);
        self.stale |= first != self.first;
        self.first = first;
    }

    /// Row of the selected entry, if it can be used.
    fn chosen(&self) -> Option<usize> {
        (!self.stale && self.error.is_none() && self.selected < self.total)
            .then(|| self.selected - self.first)
    }

    /// Redraws only two rows if just the selection moved.
    fn changes(&self, new: &List) -> [Option<Rect>; 2] {
        if self == new {
            [None; 2]
        } else if (List { selected: self.selected, ..*new }) == *self {
            [self, new].map(|list| Some(wide_row(list.selected - list.first)))
        } else {
            [Some(SCREEN), None]
        }
    }
}

/// The file browser.
#[derive(Clone, Copy, PartialEq)]
pub struct Files {
    pub list: List,
    /// Folder being shown, `None` for the root.
    pub folder: Option<Entry>,
    /// Folders above this one, with their selected entries.
    above: [(Option<Entry>, usize); MAX_DEPTH],
    depth: usize,
}

impl Files {
    const fn new() -> Self {
        Files { list: List::new(0), folder: None, above: [(None, 0); MAX_DEPTH], depth: 0 }
    }

    fn enter(&mut self, rows: &Rows) {
        let Some(row) = self.list.chosen() else { return };
        let entry = rows.files[row];
        if entry.folder && self.depth < MAX_DEPTH {
            self.above[self.depth] = (self.folder, self.list.selected);
            self.depth += 1;
            self.folder = Some(entry);
            self.list = List::new(0);
        }
    }

    /// Goes to the folder above. False if there is none.
    fn leave(&mut self) -> bool {
        if self.depth == 0 {
            return false;
        }
        self.depth -= 1;
        let (folder, selected) = self.above[self.depth];
        self.folder = folder;
        self.list = List::new(selected);
        true
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct State {
    pub page: Page,
    /// Selected item of the current list.
    pub selected: i32,
    pub files: Files,
    pub songs: List,
    /// Selected item of the main menu, to come back to it.
    main_selected: i32,
    pub brightness: i32,
    light: u8,
    off: u8,
    /// The user wants it off.
    pub turn_off: bool,
    pub update: Update,
    wheel: u8,
    /// False while the light is off: the next touch only turns it on.
    pub awake: bool,
    /// `None` when the battery could not be read.
    pub battery: Option<Battery>,
    pub headphones: bool,
    /// A computer sees us as a disk.
    pub usb: bool,
    /// Song that is playing, by its place in the list.
    pub playing: Option<usize>,
    /// Changes every time a song has to start.
    pub starts: u8,
    pub paused: bool,
    /// Seconds played.
    pub seconds: u32,
    /// Times that the sound was late, since the start.
    pub late: u32,
    /// Part of the time spent decoding, in percent.
    pub load: u32,
    /// Longest time without attending to the sound, in milliseconds.
    pub gap: u32,
    /// Pieces of the song that could not be decoded.
    pub damaged: u32,
    pub fast: bool,
    /// Answers of the sound controller that made no sense.
    pub doubts: u32,
    /// Why it could not play.
    pub play_error: Option<u32>,
    pub volume: i32,
    /// Programs that came with the system, and the one to start.
    /// `None` until the folder has been read.
    pub ports: Option<Result<[Option<Name>; MAX_PORTS], u32>>,
    port: i32,
    pub launch: Option<usize>,
    /// How the last one went: screens each second, or why it stopped.
    pub port_result: Option<Result<u32, Name>>,
    /// Part of the last seconds that the processor was stopped, in percent.
    pub asleep: u8,
    /// Room of the disk and what is free, in KB. `None` until it is counted.
    pub space: Option<Result<(u32, u32), u32>>,
    /// How the last thing written to the disk went, if there has been any.
    pub saved: Option<Result<(), u32>>,
    /// Bytes taken by the whole system.
    size: u32,
    buttons: Buttons,
    finger: Option<u8>,
    residue: i32,
    right_fix: RightFix,
}

impl State {
    pub fn new(size: u32) -> Self {
        State {
            page: Page::Main,
            selected: 0,
            files: Files::new(),
            songs: List::new(0),
            main_selected: 0,
            brightness: 16,
            light: 2,
            off: 2,
            turn_off: false,
            update: Update::Unknown,
            wheel: 1,
            awake: true,
            battery: None,
            headphones: false,
            usb: false,
            playing: None,
            starts: 0,
            paused: false,
            seconds: 0,
            late: 0,
            load: 0,
            gap: 0,
            damaged: 0,
            fast: false,
            doubts: 0,
            play_error: None,
            volume: 12, // soft
            ports: None,
            port: 0,
            launch: None,
            port_result: None,
            asleep: 0,
            saved: None,
            space: None,
            size,
            buttons: Buttons(0),
            finger: None,
            residue: 0,
            right_fix: RightFix::new(),
        }
    }

    /// What stays after turning off.
    pub fn settings(&self) -> [u8; 8] {
        [1, self.brightness as u8, self.light, self.off, self.wheel, self.volume as u8, 0, 0]
    }

    /// Goes back to what settings() said. Anything strange is ignored.
    pub fn restore(&mut self, [version, brightness, light, off, wheel, volume, ..]: [u8; 8]) {
        if version == 1
            && (1..=MAX_BRIGHTNESS).contains(&(brightness as i32))
            && (light as usize) < LIGHT.len()
            && (off as usize) < OFF.len()
            && (wheel as usize) < WHEEL.len()
            && volume as i32 <= MAX_VOLUME
        {
            (self.brightness, self.volume) = (brightness as i32, volume as i32);
            (self.light, self.off, self.wheel) = (light, off, wheel);
        }
    }

    /// Backlight level for now, 0 = off.
    pub fn backlight(&self) -> u8 {
        if self.awake { self.brightness as u8 } else { 0 }
    }

    /// Is it time to turn the light off, `idle_us` after the last touch?
    pub fn should_sleep(&self, idle_us: u32) -> bool {
        let limit = LIGHT_US[self.light as usize];
        self.awake && limit != 0 && idle_us > limit
    }

    /// Is it time to turn off, `idle_us` after the last touch or music?
    pub fn should_turn_off(&self, idle_us: u32) -> bool {
        let limit = OFF_US[self.off as usize];
        limit != 0 && idle_us > limit
    }

    /// Losing the power halfway would leave it without a system.
    fn enough_battery(&self) -> bool {
        self.battery.is_some_and(|battery| battery.percent >= 20)
    }

    fn can_install(&self) -> bool {
        matches!(self.update, Update::Found(Found::Ready(_))) && self.enough_battery()
    }

    /// Holding it down turns the iPod off.
    pub fn play_held(&self) -> bool {
        self.buttons.has(Buttons::PLAY)
    }

    /// Forgets the finger and the buttons, when the wheel is switched off.
    pub fn release(&mut self) {
        self.buttons = Buttons(0);
        self.finger = None;
        self.residue = 0;
        self.right_fix = RightFix::new();
    }

    /// Handles a packet from the wheel. Returns whether the user did something.
    pub fn packet(&mut self, raw: u32, rows: &Rows) -> bool {
        let (buttons, finger) = match wheel::decode(raw) {
            Some(Event::Change(buttons, finger)) => (buttons, finger),
            Some(Event::Answer(buttons)) => (buttons, self.finger),
            None => return false,
        };
        let buttons = self.right_fix.apply(raw, buttons);
        let pressed = Buttons(buttons.0 & !self.buttons.0);
        let old_finger = self.finger;
        let active = buttons != self.buttons || finger != old_finger;
        self.buttons = buttons;
        self.finger = finger;
        if !self.awake {
            self.awake = active;
            self.residue = 0;
            return active;
        }

        if let (Some(old), Some(new)) = (old_finger, finger) {
            self.turn(wheel::delta(old, new));
        } else {
            self.residue = 0;
        }
        // `>>` enters too: a press of the centre can be taken for it.
        if pressed.has(Buttons::MENU) {
            if self.page != Page::Files || !self.files.leave() {
                self.open(self.page.parent());
            }
        } else if pressed.has(Buttons::PLAY) {
            self.paused = !self.paused && self.playing.is_some();
        } else if self.page == Page::Song && pressed.has(Buttons::RIGHT) {
            self.skip(1);
        } else if self.page == Page::Song && pressed.has(Buttons::LEFT) {
            self.skip(-1);
        } else if pressed.has(Buttons::SELECT | Buttons::RIGHT) {
            self.enter(rows);
        }
        active
    }

    /// Unplugging the headphones pauses the song.
    pub fn plug(&mut self, headphones: bool) {
        self.paused |= self.headphones && !headphones && self.playing.is_some();
        self.headphones = headphones;
    }

    /// Starts the selected song.
    fn play(&mut self) {
        self.playing = Some(self.songs.selected);
        self.starts = self.starts.wrapping_add(1);
        self.play_error = None;
        self.paused = false;
        self.seconds = 0;
    }

    fn skip(&mut self, songs: i32) {
        self.songs.select(self.songs.selected as i32 + songs);
        self.play();
    }

    /// To be called when a song ends: goes on with the next one.
    pub fn song_over(&mut self) {
        let Some(song) = self.playing.take() else { return };
        self.seconds = 0;
        if song + 1 < self.songs.total {
            // The list follows, if it was on the song that was playing.
            if self.songs.selected == song {
                self.songs.select(song as i32 + 1);
            }
            self.playing = Some(song + 1);
            self.starts = self.starts.wrapping_add(1);
        }
    }

    fn enter(&mut self, rows: &Rows) {
        match self.page {
            Page::Files => self.files.enter(rows),
            Page::Ports if matches!(self.ports, Some(Ok(ports)) if ports[self.port as usize].is_some()) => self.launch = Some(self.port as usize),
            Page::Music if self.songs.chosen().is_some() => {
                self.open(Page::Song);
                // Coming back to the song that is playing does not restart it.
                if self.playing != Some(self.songs.selected) {
                    self.play();
                }
            }
            Page::Song if self.playing != Some(self.songs.selected) => self.play(),
            Page::Song => self.paused = !self.paused,
            Page::Update if self.can_install() => self.update = Update::Working,
            _ => {}
        }
        let Some(items) = self.page.items() else { return };
        match items[self.selected as usize] {
            Item::Music => {
                // The list opens on the song that is playing.
                if let Some(song) = self.playing {
                    self.songs.select(song as i32);
                }
                self.open(Page::Music);
            }
            Item::Files => self.open(Page::Files),
            Item::Ports => self.open(Page::Ports),
            Item::Settings => self.open(Page::Settings),
            Item::Brightness => self.open(Page::Brightness),
            Item::About => self.open(Page::About),
            Item::Update => {
                self.update = Update::Unknown;
                self.open(Page::Update);
            }
            Item::Light => self.light = (self.light + 1) % LIGHT.len() as u8,
            Item::Off => self.off = (self.off + 1) % OFF.len() as u8,
            Item::TurnOff => self.turn_off = true,
            Item::Wheel => self.wheel = (self.wheel + 1) % WHEEL.len() as u8,
        }
    }

    fn open(&mut self, page: Page) {
        match (self.page, page) {
            (Page::Main, Page::Settings) => {
                self.main_selected = self.selected;
                self.selected = 0;
            }
            (Page::Settings, Page::Main) => self.selected = self.main_selected,
            _ => {}
        }
        self.page = page;
        self.residue = 0;
    }

    fn turn(&mut self, clicks: i32) {
        let step = WHEEL_CLICKS[self.wheel as usize];
        let residue = self.residue + clicks;
        if self.page == Page::Song {
            self.volume = (self.volume + residue / CLICKS_PER_LEVEL).clamp(0, MAX_VOLUME);
            self.residue = residue % CLICKS_PER_LEVEL;
            return;
        }
        if let Some(list) = self.long_list() {
            list.select(list.selected as i32 + residue / step);
            self.residue = residue % step;
            return;
        }
        let (value, min, max, step) = match (self.page, self.page.items()) {
            (_, Some(items)) => {
                (&mut self.selected, 0, items.len() as i32 - 1, step)
            }
            (Page::Ports, _) => {
                let count = self.ports.iter().flatten().flatten().flatten().count() as i32;
                (&mut self.port, 0, (count - 1).max(0), step)
            }
            (Page::Brightness, _) => (&mut self.brightness, 1, MAX_BRIGHTNESS, CLICKS_PER_LEVEL),
            _ => return,
        };
        self.residue += clicks;
        *value = (*value + self.residue / step).clamp(min, max);
        self.residue %= step;
    }

    /// The files on the disk have changed: everything has to be read again.
    pub fn refresh(&mut self) {
        self.playing = None;
        self.play_error = None;
        self.files = Files::new();
        self.songs = List::new(0);
        self.ports = None;
        self.launch = None;
        self.space = None;
        self.update = Update::Unknown;
        self.port = 0;
        if self.page == Page::Song {
            self.page = Page::Music;
        }
    }

    /// The list of this page, if it is of those that fill the screen.
    pub fn long_list(&mut self) -> Option<&mut List> {
        match self.page {
            Page::Files => Some(&mut self.files.list),
            Page::Music | Page::Song => Some(&mut self.songs),
            _ => None,
        }
    }

    /// The current choice of an item that has them.
    fn choice(&self, item: Item) -> Option<&'static [u8]> {
        match item {
            Item::Light => Some(LIGHT[self.light as usize]),
            Item::Wheel => Some(WHEEL[self.wheel as usize]),
            Item::Off => Some(OFF[self.off as usize]),
            _ => None,
        }
    }
}

// ---- Layout ----

pub const SCREEN: Rect = rect(0, 0, 320, 240);
/// Beside the lists: an icon of the selected item, on its colour.
pub const PICTURE: Rect = rect(LIST_WIDTH, BAR_HEIGHT, 320 - LIST_WIDTH, 240 - BAR_HEIGHT);
const ICON: Rect = rect(212, 102, 56, 56);
/// Width of the lists of items.
const LIST_WIDTH: i32 = 160;
const BAR_HEIGHT: i32 = 20;
const ROW_HEIGHT: i32 = 22;
const TEXT_LEFT: i32 = 8;

/// Battery icon: outline, then a terminal 2 pixels wide on its right.
const BATTERY: Rect = rect(287, 4, 27, 12);
const BODY: i32 = 25;
/// Width of the charge level when full: 2 pixels of margin on each side.
const FULL: i32 = BODY - 4;

const SLIDER: Rect = rect(65, 130, 190, 14);

const fn row(i: i32) -> Rect {
    rect(0, BAR_HEIGHT + i * ROW_HEIGHT, LIST_WIDTH, ROW_HEIGHT)
}
/// Row of a list that fills the screen.
const fn wide_row(i: usize) -> Rect {
    Rect { w: 320, ..row(i as i32) }
}
/// Rows of the About page that can change.
const BATTERY_ROW: usize = 6;
const ASLEEP_ROW: usize = 7;
const SAVED_ROW: usize = 8;
/// In the page of a song: time and progress, then the state below.
const TIME: Rect = rect(0, 145, 320, 38);
const HINT: Rect = rect(0, 195, 320, font::HEIGHT);
/// How the sound is doing, to find faults.
const HEALTH: Rect = rect(0, 220, 320, font::HEIGHT);
/// A song is playing, or waiting.
const PLAYING: Rect = rect(8, 4, 11, 12);
const HEADPHONES: Rect = rect(264, 4, 15, 12);
const USB: Rect = rect(240, 4, 17, 11);
/// Both of them.
const SIGNS: Rect = rect(240, 0, 39, BAR_HEIGHT);

/// What has to be redrawn at once to go from `old` to `new`. In the lists,
/// PICTURE has to be redrawn as well when the selection changes.
pub fn changes(old: &State, new: &State) -> [Option<Rect>; 9] {
    let mut out = [None; 9];
    if old.page != new.page {
        out[0] = Some(SCREEN);
        return out;
    }
    match new.page {
        Page::Files => out[..2].copy_from_slice(&old.files.list.changes(&new.files.list)),
        Page::Music => out[..2].copy_from_slice(&old.songs.changes(&new.songs)),
        _ => {}
    }
    if new.page == Page::Files && old.files.folder != new.files.folder {
        out[0] = Some(SCREEN);
    }
    if old.selected != new.selected {
        out[0] = Some(row(old.selected));
        out[1] = Some(row(new.selected));
    } else if (old.light, old.wheel, old.off) != (new.light, new.wheel, new.off) {
        out[1] = Some(row(new.selected));
    }
    if old.brightness != new.brightness {
        out[0] = Some(SLIDER);
    }
    if old.battery != new.battery {
        out[7] = Some(BATTERY);
        if new.page == Page::About {
            out[3] = Some(wide_row(BATTERY_ROW));
        }
    }
    if new.page == Page::About && old.saved != new.saved {
        out[6] = Some(wide_row(SAVED_ROW));
    }
    if new.page == Page::About && old.asleep != new.asleep {
        out[5] = Some(wide_row(ASLEEP_ROW));
    }
    let playing = |s: &State| (s.playing.is_some(), s.paused);
    if playing(old) != playing(new) {
        out[8] = Some(PLAYING);
    }
    if new.page == Page::Music && (old.playing, old.paused) != (new.playing, new.paused) {
        out[0] = Some(SCREEN); // the sign is in another row
    }
    if (old.headphones, old.usb) != (new.headphones, new.usb) {
        out[4] = Some(SIGNS);
    }
    if new.page == Page::Ports
        && (old.ports, old.port, old.launch, old.port_result) != (new.ports, new.port, new.launch, new.port_result)
    {
        out[0] = Some(SCREEN);
    }
    if new.page == Page::Update && old.update != new.update {
        out[0] = Some(SCREEN);
    }
    if new.page == Page::Song {
        if old.songs != new.songs {
            out[0] = Some(SCREEN);
        }
        if (old.playing, old.seconds) != (new.playing, new.seconds) {
            out[5] = Some(TIME);
        }
        let hint = |s: &State| (s.headphones, s.playing, s.paused, s.volume, s.play_error);
        if hint(old) != hint(new) {
            out[6] = Some(HINT);
        }
        let health = |s: &State| (s.late, s.load, s.gap, s.damaged, s.doubts);
        if health(old) != health(new) {
            out[2] = Some(HEALTH);
        }
    }
    out
}

// ---- Drawing ----

const BLACK: u16 = 0x0000;
const WHITE: u16 = 0xFFFF;
const GREEN: u16 = 0x3666;
const RED: u16 = 0xF9C6;
const DARK: u16 = 0x4208;
const LINE: u16 = 0x8C71;
const BLUE: u16 = 0x3C3D;
const TRACK: u16 = 0xD69A;
const GREY: u16 = 0x7BEF;
/// Background of the selected row, from top to bottom.
const SELECTED: (Rgb, Rgb) = ([106, 178, 240], [32, 104, 210]);

/// Paints the part of the screen that the canvas allows.
pub fn paint(s: &State, rows: &Rows, c: &mut Canvas) {
    bar(s, c);
    c.fill(rect(0, BAR_HEIGHT, 320, 240 - BAR_HEIGHT), WHITE);
    match s.page {
        Page::Main | Page::Settings => list(s, c),
        Page::Music => songs(s, rows, c),
        Page::Song => song(s, &rows.songs[s.songs.selected - s.songs.first], c),
        Page::Files => files(&s.files.list, rows, c),
        Page::Ports => ports(s, c),
        Page::Brightness => {
            c.centred(b"Gira la rueda", 100, BLACK);
            progress(SLIDER, s.brightness as u32, MAX_BRIGHTNESS as u32, c);
        }
        Page::Update => update(s, c),
        Page::About => about(s, c),
    }
}

/// A triangle, or two bars, in the size of PLAYING.
fn play_sign(r: Rect, paused: bool, ink: u16, c: &mut Canvas) {
    // In quarters of a pixel
    c.soft_shape(r, ink, |x, y| {
        if paused { x % 24 < 14 && x < 38 } else { 24 * x <= 43 * (24 - (y - 24).abs()) }
    });
}

fn bar(s: &State, c: &mut Canvas) {
    c.gradient(rect(0, 0, 320, BAR_HEIGHT - 1), [250, 250, 252], [186, 190, 198], 13);
    c.fill(rect(0, BAR_HEIGHT - 1, 320, 1), LINE);
    let title = match &s.files.folder {
        Some(folder) if s.page == Page::Files => cut(folder.name(), 220),
        _ => s.page.title(),
    };
    c.centred(title, 2, BLACK);
    battery(s.battery, c);
    if s.playing.is_some() {
        play_sign(PLAYING, s.paused, DARK, c);
    }
    if s.usb {
        // A line with an arrow, and two branches.
        c.shape(USB, DARK, |x, y| {
            let line = y == 5 && x <= 14 || (2..=3).contains(&(x - 11)) && (y - 5).abs() <= 16 - x - 1;
            let start = (x - 2) * (x - 2) + (y - 5) * (y - 5) <= 5;
            let up = x + y == 9 && y >= 1 && y <= 5 || y <= 1 && (8..=10).contains(&x);
            let down = y == x && (5..=9).contains(&x) || (8..=10).contains(&y) && (10..=12).contains(&x);
            line || start || up || down
        });
    }
    if s.headphones {
        // A band and two pads.
        c.shape(HEADPHONES, DARK, |x, y| {
            let (x, y) = (x - 7, y - 7);
            let band = y <= 0 && (26..=52).contains(&(x * x + y * y));
            band || (1..=4).contains(&y) && (4..=7).contains(&x.abs())
        });
    }
}

fn list(s: &State, c: &mut Canvas) {
    for (i, &item) in s.page.items().unwrap_or(&[]).iter().enumerate() {
        let r = row(i as i32);
        let selected = i as i32 == s.selected;
        let ink = if selected { WHITE } else { BLACK };
        if selected {
            c.gradient(r, SELECTED.0, SELECTED.1, 12);
            picture(item, c);
        }
        c.text(item.name(), TEXT_LEFT, r.y + 3, ink);
        // The current choice, or an arrow if it opens something.
        let right = s.choice(item).unwrap_or(if selected { b">" } else { b"" });
        c.text(right, r.w - TEXT_LEFT - font::width(right), r.y + 3, ink);
    }
}

fn failed(error: u32, c: &mut Canvas) {
    let mut text = Text::new();
    text.push(b"Error ");
    text.number(error);
    c.centred(b"No puedo leer la memoria", 105, BLACK);
    c.centred(text.bytes(), 130, BLACK);
}

/// Paints a list that fills the screen, or why it cannot. `row` gets the
/// place in `rows` and on the screen, and the colours for the two texts.
fn long_list(list: &List, c: &mut Canvas, mut row: impl FnMut(usize, Rect, u16, u16, &mut Canvas)) {
    if let Some(error) = list.error {
        return failed(error, c);
    }
    if list.total == 0 {
        return c.centred(if list.stale { b"Leyendo..." } else { b"Vac\xEDo" }, 115, BLACK);
    }
    for i in 0..ROWS.min(list.total - list.first) {
        let r = wide_row(i);
        if list.first + i == list.selected {
            c.gradient(r, SELECTED.0, SELECTED.1, 12);
            row(i, r, WHITE, WHITE, c);
        } else {
            row(i, r, BLACK, GREY, c);
        }
    }
}

/// A bar with round ends, filled up to `part` of `whole`.
fn progress(r: Rect, part: u32, whole: u32, c: &mut Canvas) {
    c.round_bar(r, TRACK);
    let done = r.w as u32 * part.min(whole) / whole.max(1);
    if done > 0 {
        // Never narrower than its two ends
        c.round_bar(Rect { w: (done as i32).max(r.h), ..r }, BLUE);
    }
}

fn at_right(text: &[u8], r: Rect, ink: u16, c: &mut Canvas) {
    c.text(text, r.w - TEXT_LEFT - font::width(text), r.y + 3, ink);
}

fn songs(s: &State, rows: &Rows, c: &mut Canvas) {
    let list = &s.songs;
    if list.total == 0 && !list.stale && list.error.is_none() {
        c.centred(b"No hay canciones", 105, BLACK);
        return c.centred(b"Copia archivos MP3 desde el ordenador", 130, GREY);
    }
    long_list(list, c, |i, r, ink, soft, c| {
        let song = &rows.songs[i];
        let mut left = TEXT_LEFT;
        if s.playing == Some(list.first + i) {
            let sign = Rect { x: left, y: r.y + 5, ..PLAYING };
            play_sign(sign, s.paused, if ink == WHITE { WHITE } else { BLUE }, c);
            left += 17;
        }
        c.text(cut(title(song), 198 - left), left, r.y + 3, ink);
        at_right(cut(song.artist.get(), 105), r, soft, c);
    });
}

fn title(song: &Song) -> &[u8] {
    if song.title.get().is_empty() { b"Sin t\xEDtulo" } else { song.title.get() }
}

fn song(s: &State, song: &Song, c: &mut Canvas) {
    c.centred(cut(title(song), 300), 65, BLACK);
    c.centred(cut(song.artist.get(), 300), 92, GREY);
    c.centred(cut(song.album.get(), 300), 114, GREY);

    let active = s.playing == Some(s.songs.selected);
    let mut time = Text::new();
    if active {
        time.time(s.seconds);
        time.push(b" / ");
    }
    time.time(song.seconds);
    c.centred(time.bytes(), TIME.y, BLACK);
    if active {
        let bar = rect(40, TIME.y + 26, 240, 6);
        progress(bar, s.seconds, song.seconds, c);
    }

    let mut hint = Text::new();
    if let Some(error) = s.play_error {
        hint.push(b"No puedo reproducirla: error ");
        hint.number(error);
    } else if active && s.paused {
        hint.push(b"En pausa");
    } else {
        hint.push(if s.headphones { b"Volumen " } else { b"Zumbador, volumen " });
        hint.number(s.volume as u32);
    }
    c.centred(hint.bytes(), HINT.y, GREY);

    let mut health = Text::new();
    for (label, value) in [
        (&b"A"[..], s.late),
        (b" B", s.load),
        (b" C", s.gap),
        (b" D", s.damaged),
        (b" E", s.fast as u32),
        (b" F", s.doubts),
    ] {
        health.push(label);
        health.number(value);
    }
    c.centred(health.bytes(), HEALTH.y, GREY);
}

fn files(list: &List, rows: &Rows, c: &mut Canvas) {
    long_list(list, c, |i, r, ink, soft, c| {
        let entry = &rows.files[i];
        let mut right = Text::new();
        match entry.size {
            _ if entry.folder => right.push(b">"),
            size @ 0..1024 => {
                right.number(size);
                right.push(b" B");
            }
            size @ 1024..0x10_0000 => {
                right.number(size >> 10);
                right.push(b" KB");
            }
            size => {
                right.number(size >> 20);
                right.push(b" MB");
            }
        }
        c.text(cut(entry.name(), 230), TEXT_LEFT, r.y + 3, ink);
        at_right(right.bytes(), r, soft, c);
    });
}

/// Name of a port or its message, without what fills it up.
fn trimmed(name: &Name) -> &[u8] {
    &name[..name.iter().position(|&b| b == 0).unwrap_or(name.len())]
}

fn ports(s: &State, c: &mut Canvas) {
    let ports = match s.ports {
        None => return c.centred(b"Leyendo...", 115, BLACK),
        Some(Err(error)) => return failed(error, c),
        Some(Ok([None, ..])) => {
            c.centred(b"No hay ninguno", 105, BLACK);
            return c.centred(b"Van en la carpeta Ports del iPod", 130, GREY);
        }
        Some(Ok(ports)) => ports,
    };
    for (i, name) in ports.iter().flatten().enumerate() {
        let r = wide_row(i);
        let selected = i as i32 == s.port;
        if selected {
            c.gradient(r, SELECTED.0, SELECTED.1, 12);
        }
        let ink = if selected { WHITE } else { BLACK };
        c.text(trimmed(name), TEXT_LEFT, r.y + 3, ink);
        at_right(b">", r, ink, c);
    }
    let mut result = Text::new();
    match s.port_result {
        _ if s.launch.is_some() => result.push(b"Cargando..."),
        Some(Ok(screens)) => {
            result.number(screens);
            result.push(b" im\xE1genes por segundo");
        }
        Some(Err(text)) => {
            c.centred(b"Se ha parado:", 170, BLACK);
            result.push(trimmed(&text));
        }
        None => c.centred(b"MENU 3 segundos para salir", HINT.y, GREY),
    }
    c.centred(result.bytes(), HINT.y, GREY);
}

/// The start of a text that fits in `width`.
fn cut(text: &[u8], width: i32) -> &[u8] {
    let mut end = text.len();
    while font::width(&text[..end]) > width {
        end -= 1;
    }
    &text[..end]
}

fn picture(item: Item, c: &mut Canvas) {
    let color = match item {
        Item::Music => 0xCA50,
        Item::Files => 0xD3C8,
        Item::Ports => 0x8258,
        Item::Settings => 0x7C32,
        Item::Brightness => 0xF4C5,
        Item::Light => 0x6AD6,
        Item::Wheel => 0x4530,
        Item::Off | Item::TurnOff => 0xB228,
        Item::About => 0x5438,
        Item::Update => 0x4C96,
    };
    c.fill(PICTURE, color);
    // The drawing, from its centre, in halves of a pixel.
    c.half_shape(ICON, WHITE, |x, y| {
        let (x, y) = (x - 56, y - 56);
        let d2 = x * x + y * y;
        // Eight arms, `n` pixels to each side of their axis.
        let arms = |n: i32| {
            let (a, b) = (x.abs(), y.abs());
            a <= n || b <= n || 2 * (a - b).abs() <= 3 * n
        };
        match item {
            Item::Music => {
                let head = |cx: i32, cy: i32| {
                    let (dx, dy) = (x - cx, y - cy);
                    dx * dx + 2 * dy * dy <= 15 * 15
                };
                let top = -36 - (x + 20) / 7;
                let stem = (-20..=-15).contains(&x) && y <= 34 || (34..=39).contains(&x) && y <= 26;
                let beam = (-20..=39).contains(&x) && y < top + 14;
                head(-29, 34) || head(25, 26) || y >= top && (stem || beam)
            }
            Item::Files => {
                // A folder: tab, gap and body.
                let tab = (-48..=-8).contains(&x) && (-36..=-24).contains(&y);
                let back = (-48..=48).contains(&x) && (-28..=-20).contains(&y);
                tab || back || (-48..=48).contains(&x) && (-15..=36).contains(&y)
            }
            Item::Ports => {
                // A gamepad: body, with a cross and two buttons cut out.
                let ends = |r: i32| {
                    let (dx, dy) = (x.abs() - 28, y - 4);
                    dx * dx + dy * dy <= r * r
                };
                let body = ends(24) || x.abs() <= 28 && (-20..=16).contains(&y);
                let (cx, cy) = ((x + 28).abs(), (y - 2).abs());
                let cross = cx <= 3 && cy <= 11 || cy <= 3 && cx <= 11;
                let button = |bx: i32, by: i32| (x - bx) * (x - bx) + (y - by) * (y - by) <= 5 * 5;
                body && !cross && !button(35, -3) && !button(23, 8)
            }
            Item::Settings => {
                (d2 <= 34 * 34 || arms(7) && d2 <= 48 * 48) && d2 > 15 * 15
            }
            Item::Brightness => d2 <= 26 * 26 || arms(3) && (36 * 36..=52 * 52).contains(&d2),
            Item::Light => {
                let hands = x.abs() <= 3 && (-34..=3).contains(&y)
                    || y.abs() <= 3 && (-3..=24).contains(&x);
                (43 * 43..=50 * 50).contains(&d2) || hands
            }
            Item::Wheel => (21 * 21..=52 * 52).contains(&d2) || d2 <= 16 * 16,
            Item::Off | Item::TurnOff => {
                // A ring open at the top, with a line there.
                let line = x.abs() <= 4 && (-50..=-4).contains(&y);
                line || (34 * 34..=44 * 44).contains(&d2) && (y > 0 || x.abs() > 14)
            }
            Item::Update => {
                // An arrow that goes down to a tray.
                let arrow = x.abs() <= 8 && (-46..=0).contains(&y) || y >= -4 && y + x.abs() <= 22;
                let tray = (26..=44).contains(&y) && x.abs() <= 46 && (y >= 36 || x.abs() >= 38);
                arrow || tray
            }
            Item::About => {
                let dot = x * x + (y + 24) * (y + 24) <= 7 * 7;
                let letter = dot || x.abs() <= 5 && (-10..=30).contains(&y);
                d2 <= 48 * 48 && !letter
            }
        }
    });
}

/// Texts of that page: what to do, two while it works, and the end.
const INSTALL: [&[u8]; 4] = if cfg!(feature = "format") {
    [b"Pulsa el centro para BORRAR TODO", b"Borrando...", b"Tarda unos minutos. No lo apagues", b"Borrado"]
} else {
    [b"Pulsa el centro para instalarla", b"Instalando...", b"No lo apagues ni toques nada", b"Instalada"]
};

fn update(s: &State, c: &mut Canvas) {
    let mut lines = |above: &[u8], below: &[u8]| {
        c.centred(above, 105, BLACK);
        c.centred(below, 130, GREY);
    };
    match &s.update {
        Update::Unknown => lines(b"Comprobando...", b""),
        Update::Found(Found::Nothing) => lines(b"No hay ninguna versi\xF3n nueva", b"Copia Sistema.n3g al disco del iPod"),
        Update::Found(Found::Same(name)) => lines(trimmed(name), b"Ya est\xE1 instalada"),
        Update::Found(Found::Ready(name)) => {
            lines(trimmed(name), b"Preparada");
            let text: &[u8] =
                if s.enough_battery() { INSTALL[0] } else { b"Hace falta un 20 % de bater\xEDa" };
            c.centred(text, HINT.y, BLACK);
        }
        Update::Working => lines(INSTALL[1], INSTALL[2]),
        Update::Done => lines(INSTALL[3], b"El iPod se va a reiniciar"),
        Update::Failed(code) => {
            let mut text = Text::new();
            text.push(b"Error ");
            text.number(*code);
            lines(b"No se puede instalar", text.bytes());
            // See nor::Fault: this is the only one that leaves nothing.
            if *code == 35 {
                c.centred(b"NO LO APAGUES", HINT.y, RED);
            }
        }
    }
}

/// The system, the disk, and how it is working.
fn about(s: &State, c: &mut Canvas) {
    let mut row = |i: usize, name: &[u8], value: &[u8], ink: u16| {
        let r = wide_row(i);
        c.text(name, TEXT_LEFT, r.y + 3, BLACK);
        at_right(value, r, ink, c);
    };
    let number = |n: u32, unit: &[u8]| {
        let mut text = Text::new();
        text.number(n);
        text.push(unit);
        text
    };
    row(0, b"Modelo", b"iPod nano 3G", GREY);
    row(1, b"Versi\xF3n", env!("CARGO_PKG_VERSION").as_bytes(), GREY);
    row(2, b"Sistema", number(s.size / 1000, b" KB").bytes(), GREY);

    let (total, free) = match s.space {
        None => (b"Contando..."[..].into(), b"Contando..."[..].into()),
        Some(Err(code)) => (number(code, b" (error)"), number(code, b" (error)")),
        Some(Ok((total, free))) => (room(total), room(free)),
    };
    row(3, b"Capacidad", total.bytes(), GREY);
    row(4, b"Libre", free.bytes(), GREY);

    let battery = s.battery.map(|level| number(level.percent as u32, b" %"));
    row(BATTERY_ROW, b"Bater\xEDa", battery.as_ref().map_or(b"?", |text| text.bytes()), GREY);
    row(ASLEEP_ROW, b"Procesador en reposo", number(s.asleep as u32, b" %").bytes(), GREY);
    match s.saved {
        None => row(SAVED_ROW, b"\xDAltimo guardado", b"Nada todav\xEDa", GREY),
        Some(Ok(())) => row(SAVED_ROW, b"\xDAltimo guardado", b"Bien", GREY),
        Some(Err(code)) => row(SAVED_ROW, b"\xDAltimo guardado", number(code, b" (error)").bytes(), RED),
    }

    // How full the disk is, and a line between the groups
    let place = wide_row(5);
    let bar = rect(TEXT_LEFT, place.y + 5, 320 - 2 * TEXT_LEFT, 8);
    let (total, free) = s.space.and_then(Result::ok).unwrap_or((0, 0));
    progress(bar, total.saturating_sub(free) / 1024, total / 1024, c);
    c.fill(rect(TEXT_LEFT, wide_row(3).y, bar.w, 1), TRACK);
}

/// An amount of KB, in the units that disks are sold in.
fn room(kb: u32) -> Text {
    let mb = kb / 125 * 16 / 125; // 1024 / 1000000, without overflow
    let mut text = Text::new();
    if mb >= 1000 {
        text.number(mb / 1000);
        text.push(b",");
        text.push(&[b'0' + (mb / 100 % 10) as u8, b'0' + (mb / 10 % 10) as u8]);
        text.push(b" GB");
    } else {
        text.number(mb);
        text.push(b" MB");
    }
    text
}

/// Lightning bolt, 7 x 8, drawn over the battery while charging.
static BOLT: [u8; 8] = [
    0b0000110, 0b0001100, 0b0011000, 0b0111111, 0b1111110, 0b0001100, 0b0011000, 0b0110000,
];

fn battery(battery: Option<Battery>, c: &mut Canvas) {
    let Rect { x, y, h, .. } = BATTERY;
    // Outline with rounded corners, terminal and inside.
    c.fill(rect(x + 1, y, BODY - 2, h), DARK);
    c.fill(rect(x, y + 1, BODY, h - 2), DARK);
    c.fill(rect(x + BODY, y + 4, BATTERY.w - BODY, h - 8), DARK);
    c.fill(rect(x + 1, y + 1, BODY - 2, h - 2), WHITE);
    let Some(Battery { percent, charging }) = battery else { return };
    // Always at least one pixel, so that it does not look unreadable.
    let level = (percent as i32 * FULL / 100).max(1);
    let color = if percent <= 20 && !charging { RED } else { GREEN };
    c.fill(rect(x + 2, y + 2, level, h - 4), color);
    if charging {
        c.shape(rect(x + 9, y + 2, 7, 8), BLACK, |x, y| BOLT[y as usize] >> (6 - x) & 1 != 0);
    }
}

/// A short text built piece by piece. What does not fit is dropped.
struct Text {
    buffer: [u8; 32],
    len: usize,
}

impl From<&[u8]> for Text {
    fn from(bytes: &[u8]) -> Self {
        let mut text = Text::new();
        text.push(bytes);
        text
    }
}

impl Text {
    fn new() -> Self {
        Text { buffer: [0; 32], len: 0 }
    }
    fn push(&mut self, bytes: &[u8]) {
        for &b in bytes {
            if let Some(slot) = self.buffer.get_mut(self.len) {
                *slot = b;
                self.len += 1;
            }
        }
    }
    fn number(&mut self, n: u32) {
        if n >= 10 {
            self.number(n / 10);
        }
        self.push(&[b'0' + (n % 10) as u8]);
    }
    /// Minutes and seconds.
    fn time(&mut self, seconds: u32) {
        self.number(seconds / 60);
        self.push(b":");
        self.push(&[b'0' + (seconds % 60 / 10) as u8, b'0' + (seconds % 10) as u8]);
    }
    fn bytes(&self) -> &[u8] {
        &self.buffer[..self.len]
    }
}
