//! The desktop: its state, and how it is painted. No hardware
//! access, so it can also be compiled and checked on a PC.
//! Texts are Latin-1, like the font.

use crate::battery::Battery;
use crate::canvas::{Canvas, Rgb};
use crate::fat::Entry;
use crate::font;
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
    Files,
    Brightness,
    About,
}

#[derive(Clone, Copy, PartialEq)]
enum Item {
    Music,
    Files,
    Settings,
    Brightness,
    Light,
    Wheel,
    About,
}

static MAIN: [Item; 3] = [Item::Music, Item::Files, Item::Settings];
static SETTINGS: [Item; 4] = [Item::Brightness, Item::Light, Item::Wheel, Item::About];

/// Choices of Item::Light, and the same in microseconds (0 = never).
static LIGHT: [&[u8]; 4] = [b"Siempre", b"10 s", b"30 s", b"1 min"];
static LIGHT_US: [u32; 4] = [0, 10_000_000, 30_000_000, 60_000_000];
/// Choices of Item::Wheel, and wheel clicks (96 per turn) to move one item.
static WHEEL: [&[u8]; 3] = [b"Lenta", b"Normal", b"R\xE1pida"];
static WHEEL_CLICKS: [i32; 3] = [12, 8, 5];

pub const MAX_BRIGHTNESS: i32 = 31;
const CLICKS_PER_LEVEL: i32 = 3;

impl Item {
    fn name(self) -> &'static [u8] {
        match self {
            Item::Music => b"M\xFAsica",
            Item::Files => b"Archivos",
            Item::Settings => b"Ajustes",
            Item::Brightness => b"Brillo",
            Item::Light => b"Luz",
            Item::Wheel => b"Rueda",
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
            Page::Brightness | Page::About => Page::Settings,
            _ => Page::Main,
        }
    }
    /// The main menu has no title.
    fn title(self) -> &'static [u8] {
        match self {
            Page::Main => b"",
            Page::Settings => Item::Settings.name(),
            Page::Music => Item::Music.name(),
            Page::Files => Item::Files.name(),
            Page::Brightness => Item::Brightness.name(),
            Page::About => Item::About.name(),
        }
    }
}

const FILE_ROWS: usize = 10;
const MAX_DEPTH: usize = 5;

/// The file browser. main.rs fills it in from the storage when `stale`.
#[derive(Clone, Copy, PartialEq)]
pub struct Files {
    pub stale: bool,
    /// Number to show if the memory could not be read.
    pub error: Option<u32>,
    /// Folder being shown, `None` for the root.
    pub folder: Option<Entry>,
    /// Entry at the top of the screen, and how many there are.
    pub first: usize,
    pub total: usize,
    pub rows: [Entry; FILE_ROWS],
    selected: usize,
    /// Folders above this one, with their selected entries.
    above: [(Option<Entry>, usize); MAX_DEPTH],
    depth: usize,
}

impl Files {
    const fn new() -> Self {
        Files {
            stale: true,
            error: None,
            folder: None,
            first: 0,
            total: 0,
            rows: [Entry::EMPTY; FILE_ROWS],
            selected: 0,
            above: [(None, 0); MAX_DEPTH],
            depth: 0,
        }
    }

    fn select(&mut self, selected: i32) {
        self.selected = selected.clamp(0, (self.total as i32 - 1).max(0)) as usize;
        let last = (self.selected + 1).saturating_sub(FILE_ROWS);
        let first = self.first.clamp(last, self.selected);
        self.stale |= first != self.first;
        self.first = first;
    }

    fn show(&mut self, folder: Option<Entry>, selected: usize) {
        (self.folder, self.selected) = (folder, selected);
        self.first = selected.saturating_sub(FILE_ROWS / 2);
        self.total = 0;
        self.stale = true;
    }

    fn enter(&mut self) {
        if self.stale || self.selected >= self.total || self.depth == MAX_DEPTH {
            return;
        }
        let entry = self.rows[self.selected - self.first];
        if entry.folder {
            self.above[self.depth] = (self.folder, self.selected);
            self.depth += 1;
            self.show(Some(entry), 0);
        }
    }

    /// Goes to the folder above. False if there is none.
    fn leave(&mut self) -> bool {
        if self.depth == 0 {
            return false;
        }
        self.depth -= 1;
        let (folder, selected) = self.above[self.depth];
        self.show(folder, selected);
        true
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct State {
    pub page: Page,
    /// Selected item of the current list.
    pub selected: i32,
    pub files: Files,
    /// Selected item of the main menu, to come back to it.
    main_selected: i32,
    pub brightness: i32,
    light: u8,
    wheel: u8,
    /// False while the light is off: the next touch only turns it on.
    pub awake: bool,
    /// `None` when the battery could not be read.
    pub battery: Option<Battery>,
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
            main_selected: 0,
            brightness: 16,
            light: 0,
            wheel: 1,
            awake: true,
            battery: None,
            size,
            buttons: Buttons(0),
            finger: None,
            residue: 0,
            right_fix: RightFix::new(),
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

    /// Forgets the finger and the buttons, when the wheel is switched off.
    pub fn release(&mut self) {
        self.buttons = Buttons(0);
        self.finger = None;
        self.residue = 0;
        self.right_fix = RightFix::new();
    }

    /// Handles a packet from the wheel. Returns whether the user did something.
    pub fn packet(&mut self, raw: u32) -> bool {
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
        } else if pressed.has(Buttons::SELECT | Buttons::RIGHT) {
            self.enter();
        }
        active
    }

    fn enter(&mut self) {
        if self.page == Page::Files {
            self.files.enter();
        }
        let Some(items) = self.page.items() else { return };
        match items[self.selected as usize] {
            Item::Music => self.open(Page::Music),
            Item::Files => self.open(Page::Files),
            Item::Settings => self.open(Page::Settings),
            Item::Brightness => self.open(Page::Brightness),
            Item::About => self.open(Page::About),
            Item::Light => self.light = (self.light + 1) % LIGHT.len() as u8,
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
        if self.page == Page::Files {
            let step = WHEEL_CLICKS[self.wheel as usize];
            self.residue += clicks;
            self.files.select(self.files.selected as i32 + self.residue / step);
            self.residue %= step;
            return;
        }
        let (value, min, max, step) = match (self.page, self.page.items()) {
            (_, Some(items)) => {
                (&mut self.selected, 0, items.len() as i32 - 1, WHEEL_CLICKS[self.wheel as usize])
            }
            (Page::Brightness, _) => (&mut self.brightness, 1, MAX_BRIGHTNESS, CLICKS_PER_LEVEL),
            _ => return,
        };
        self.residue += clicks;
        *value = (*value + self.residue / step).clamp(min, max);
        self.residue %= step;
    }

    /// The current choice of an item that has them.
    fn choice(&self, item: Item) -> Option<&'static [u8]> {
        match item {
            Item::Light => Some(LIGHT[self.light as usize]),
            Item::Wheel => Some(WHEEL[self.wheel as usize]),
            _ => None,
        }
    }
}

// ---- Layout ----

pub const SCREEN: Rect = rect(0, 0, 320, 240);
/// Right half of the lists: a picture of the selected item.
pub const PICTURE: Rect = rect(160, BAR_HEIGHT, 160, 240 - BAR_HEIGHT);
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
    rect(0, BAR_HEIGHT + i * ROW_HEIGHT, PICTURE.x, ROW_HEIGHT)
}
/// The file browser has no picture.
const fn file_row(i: usize) -> Rect {
    Rect { w: 320, ..row(i as i32) }
}
/// Lines of text of the About page.
const fn line(i: i32) -> Rect {
    rect(0, 60 + i * 30, 320, font::HEIGHT)
}
const BATTERY_LINE: i32 = 1;

/// What has to be redrawn at once to go from `old` to `new`. In the lists,
/// PICTURE has to be redrawn as well when the selection changes.
pub fn changes(old: &State, new: &State) -> [Option<Rect>; 4] {
    let mut out = [None; 4];
    if old.page != new.page {
        out[0] = Some(SCREEN);
        return out;
    }
    let (from, to) = (&old.files, &new.files);
    if new.page == Page::Files && from != to {
        let same = from.first == to.first
            && (from.total, from.stale, from.error) == (to.total, to.stale, to.error)
            && from.folder == to.folder
            && from.rows == to.rows;
        if same {
            out[0] = Some(file_row(from.selected - from.first));
            out[1] = Some(file_row(to.selected - to.first));
        } else {
            out[0] = Some(SCREEN);
            return out;
        }
    }
    if old.selected != new.selected {
        out[0] = Some(row(old.selected));
        out[1] = Some(row(new.selected));
    } else if (old.light, old.wheel) != (new.light, new.wheel) {
        out[1] = Some(row(new.selected));
    }
    if old.brightness != new.brightness {
        out[0] = Some(SLIDER);
    }
    if old.battery != new.battery {
        out[2] = Some(BATTERY);
        if new.page == Page::About {
            out[3] = Some(line(BATTERY_LINE));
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
/// Background of the selected row, from top to bottom.
const SELECTED: (Rgb, Rgb) = ([106, 178, 240], [32, 104, 210]);

/// Paints the part of the screen that the canvas allows.
pub fn paint(s: &State, c: &mut Canvas) {
    bar(s, c);
    c.fill(rect(0, BAR_HEIGHT, 320, 240 - BAR_HEIGHT), WHITE);
    match s.page {
        Page::Main | Page::Settings => list(s, c),
        Page::Music => {
            c.centred(b"Pr\xF3ximamente", 105, BLACK);
            c.centred(b"A\xFAn no s\xE9 reproducir", 130, BLACK);
        }
        Page::Files => files(&s.files, c),
        Page::Brightness => {
            c.centred(b"Gira la rueda", 100, BLACK);
            c.fill(SLIDER, TRACK);
            c.fill(Rect { w: s.brightness * SLIDER.w / MAX_BRIGHTNESS, ..SLIDER }, BLUE);
        }
        Page::About => about(s, c),
    }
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

fn files(files: &Files, c: &mut Canvas) {
    if let Some(error) = files.error {
        let mut text = Text::new();
        text.push(b"Error ");
        text.number(error);
        c.centred(b"No puedo leer la memoria", 105, BLACK);
        return c.centred(text.bytes(), 130, BLACK);
    }
    if files.total == 0 {
        return c.centred(if files.stale { b"Leyendo..." } else { b"Vac\xEDa" }, 115, BLACK);
    }
    for (i, entry) in files.rows.iter().enumerate().take(files.total - files.first) {
        let r = file_row(i);
        let mut ink = BLACK;
        if files.first + i == files.selected {
            ink = WHITE;
            c.gradient(r, SELECTED.0, SELECTED.1, 12);
        }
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
        let x = r.w - TEXT_LEFT - font::width(right.bytes());
        c.text(right.bytes(), x, r.y + 3, ink);
    }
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
    let (top, bottom) = match item {
        Item::Music => ([250, 120, 160], [150, 30, 110]),
        Item::Files => ([250, 170, 90], [180, 70, 40]),
        Item::Settings => ([170, 176, 188], [84, 90, 104]),
        Item::Brightness => ([255, 200, 70], [230, 110, 20]),
        Item::Light => ([150, 130, 220], [70, 50, 140]),
        Item::Wheel => ([110, 210, 160], [20, 120, 100]),
        Item::About => ([130, 190, 235], [40, 80, 150]),
    };
    c.gradient(PICTURE, top, bottom, 1);

    // The icon, in coordinates relative to the centre of the picture.
    c.shape(rect(240 - 56, 130 - 56, 113, 113), WHITE, |x, y| {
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
            Item::About => {
                let dot = x * x + (y + 24) * (y + 24) <= 7 * 7;
                let letter = dot || x.abs() <= 5 && (-10..=30).contains(&y);
                d2 <= 48 * 48 && !letter
            }
        }
    });
}

fn about(s: &State, c: &mut Canvas) {
    let mut battery = Text::new();
    battery.push(b"Bater\xEDa: ");
    match s.battery {
        Some(level) => {
            battery.number(level.percent as u32);
            battery.push(b" %");
        }
        None => battery.push(b"?"),
    }
    let mut size = Text::new();
    size.push(b"Sistema: ");
    size.number(s.size);
    size.push(b" bytes");

    c.centred(b"iPod nano 3G", line(0).y, BLACK);
    c.centred(battery.bytes(), line(BATTERY_LINE).y, BLACK);
    let mut version = Text::new();
    version.push(b"Versi\xF3n ");
    version.push(env!("CARGO_PKG_VERSION").as_bytes());
    c.centred(version.bytes(), line(2).y, BLACK);
    c.centred(size.bytes(), line(3).y, BLACK);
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
    fn bytes(&self) -> &[u8] {
        &self.buffer[..self.len]
    }
}
