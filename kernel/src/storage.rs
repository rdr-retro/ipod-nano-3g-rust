//! The iPod's internal memory: chips, translation layer and FAT32.

use crate::disk::{self, Pages};
use crate::fat::{Entry, Fat, File, Reader};
use crate::flash::{self, Chips, Error, Flash, Page};
use crate::hw::now_us;
use crate::saved::{self, Short};
use crate::songs::{Song, Songs};

/// Memory reserved in linker.ld.
const RESERVED: usize = 0x12000;
const _: () = assert!(size_of::<Storage>() <= RESERVED);

#[repr(C)]
pub struct Storage {
    page: Page,
}

/// What there is after mounting the memory.
pub struct Mounted {
    storage: &'static mut Storage,
    chips: Chips,
    fat: Fat,
    songs: &'static mut Songs,
    /// The songs have been looked for.
    listed: bool,
    /// When the computer wrote for the last time, if the tables are not up to date.
    written: Option<u32>,
    changed: bool,
}

/// Without writing for this long, the computer has finished. In microseconds.
const QUIET: u32 = 2_000_000;

/// What to show when it fails.
pub type Code = u32;

impl Storage {
    /// Starts the chip and works out its tables. It takes a moment.
    /// To be called only once.
    pub fn mount() -> Result<Mounted, Code> {
        #[allow(improper_ctypes)] // only Rust uses it
        unsafe extern "C" {
            static mut _storage: Storage;
        }
        let mut chips = Chips::mount()?;
        // SAFETY: reserved for this, and zeros are a valid value: it is all numbers.
        // Building it elsewhere and moving it would overflow the stack.
        let storage = unsafe {
            (&raw mut _storage).write_bytes(0, 1);
            &mut *(&raw mut _storage)
        };
        let fat = Fat::open(&mut chips, &mut storage.page).map_err(code)?;
        static mut SONGS: Songs = Songs::new();
        // SAFETY: only here, and once.
        let songs = unsafe { &mut *(&raw mut SONGS) };
        Ok(Mounted { storage, chips, fat, songs, listed: false, written: None, changed: false })
    }
}

impl Mounted {
    /// See Fat::find(). `None` if it does not exist.
    pub fn find(&mut self, path: &[&[u8]]) -> Result<Option<Entry>, Code> {
        let Storage { page, .. } = &mut *self.storage;
        let ftl = &mut self.chips;
        match self.fat.find(ftl, path, page) {
            Ok(entry) => Ok(Some(entry)),
            Err(Error::NotFound) => Ok(None),
            Err(error) => Err(code(error)),
        }
    }

    /// Closes what the computer wrote, once it is quiet or right `now`. True
    /// if there may be other files since the last time.
    pub fn settle(&mut self, now: bool) -> bool {
        if self.written.is_some_and(|at| now || now_us().wrapping_sub(at) > QUIET) {
            self.close();
        }
        if !self.changed || self.written.is_some() {
            return false;
        }
        self.changed = false;
        self.listed = false;
        if let Ok(fat) = Fat::open(&mut self.chips, &mut self.storage.page) {
            self.fat = fat;
        }
        true
    }

    #[cfg(feature = "format")]
    pub fn format(&mut self) -> Result<(), Code> {
        crate::format::format(&mut self.chips, &mut self.storage.page).map_err(code)
    }

    fn close(&mut self) -> bool {
        self.written = None;
        self.chips.sync().is_ok()
    }

    /// Folder for things to keep: that of the ports or the main one.
    fn keeper(&mut self, ports: bool) -> Option<u32> {
        if !ports {
            return Some(self.fat.root);
        }
        self.find(&[b"Ports"]).ok().flatten().filter(|entry| entry.folder).map(|entry| entry.cluster)
    }

    /// See saved::load().
    pub fn load(&mut self, ports: bool, name: &Short, out: &mut [u8]) -> bool {
        self.keeper(ports).is_some_and(|folder| {
            saved::load(&mut self.chips, &self.fat, folder, name, out, &mut self.storage.page)
        })
    }

    /// See saved::store(). The computer must not be using the disk.
    pub fn store(&mut self, ports: bool, name: &Short, data: &[u8], old: &mut [u8]) -> Result<(), Code> {
        self.store_open(ports, name, data, old)?;
        self.finish()
    }

    /// Before turning off, after store_open().
    pub fn finish(&mut self) -> Result<(), Code> {
        self.chips.sync().map_err(code)
    }

    /// Like store(), but leaves the tables open: less work each time. What
    /// is written is just as safe.
    pub fn store_open(&mut self, ports: bool, name: &Short, data: &[u8], old: &mut [u8]) -> Result<(), Code> {
        if !flash::WRITE {
            return Err(29);
        }
        let folder = self.keeper(ports).ok_or(4u32)?;
        let page = &mut self.storage.page;
        saved::store(&mut self.chips, &self.fat, folder, name, data, old, page).map_err(code)
    }

    /// See Fat::space(). It reads the whole table: some tenths of a second.
    pub fn space(&mut self) -> Result<(u32, u32), Code> {
        self.fat.space(&mut self.chips, &mut self.storage.page).map_err(code)
    }

    /// Times that something had to be read again.
    pub fn retries(&self) -> u32 {
        self.chips.retries
    }

    /// Blocks of the disk that the computer sees.
    pub fn blocks(&self) -> u32 {
        (self.fat.partition.1.saturating_add(disk::GAP) / 2).max(1)
    }

    /// See Fat::list(). `None` is the root.
    pub fn files(&mut self, folder: Option<Entry>, skip: usize, out: &mut [Entry]) -> Result<usize, Code> {
        let Storage { page, .. } = &mut *self.storage;
        let ftl = &mut self.chips;
        let folder = folder.map_or(self.fat.root, |folder| folder.cluster);
        self.fat.list(ftl, folder, skip, out, page).map_err(code)
    }

    /// See Songs::list(). The first time it goes through the whole disk.
    pub fn songs(&mut self, skip: usize, out: &mut [Song]) -> Result<usize, Code> {
        if !self.listed {
            self.songs.load(&mut self.chips, &self.fat, &mut self.storage.page).map_err(code)?;
            self.listed = true;
        }
        Ok(self.songs.list(skip, out))
    }
}

impl Mounted {
    /// See Song::mark(). Right after settle() it is still that of the old list.
    pub fn song_mark(&self, index: usize) -> Option<(u32, u32)> {
        self.songs.get(index).map(|song| song.mark())
    }

    /// Place of a song in the list as it is now, and how many there are.
    pub fn find_song(&mut self, mark: (u32, u32)) -> Option<(usize, usize)> {
        let total = self.songs(0, &mut []).ok()?;
        self.songs.find(mark).map(|index| (index, total))
    }

    /// Opens the sound file of a song, by its place in the list.
    pub fn open_song(&mut self, index: usize) -> Result<File, Code> {
        Ok(self.songs.get(index).ok_or(4u32)?.file())
    }

    /// Reads from a file. Returns how many bytes there were.
    pub fn read(&mut self, file: &mut File, at: u32, out: &mut [u8]) -> Result<usize, Code> {
        let Storage { page, .. } = &mut *self.storage;
        let ftl = &mut self.chips;
        Reader::new(ftl, &self.fat, file, page).read(at, out).map_err(code)
    }
}

fn code(error: Error) -> Code {
    match error {
        Error::Flash(code) => 2000 + code.unsigned_abs(),
        Error::OutOfRange => 3,
        Error::NotFound => 4,
        Error::BadContext(which) => 100 + which as u32,
    }
}

/// The whole disk, for the computer at the other side of the USB cable.
impl Pages for Mounted {
    fn read(&mut self, page: u32, out: &mut [u8]) -> bool {
        let (start, pages, kind) = self.fat.partition;
        if page < disk::GAP {
            disk::gap(page, pages, kind, out);
            return true;
        }
        self.chips.copy(start.wrapping_add(page - disk::GAP), out).is_ok()
    }

    fn writable(&self) -> bool {
        flash::WRITE
    }

    fn write(&mut self, page: u32, data: &[u8]) -> bool {
        let (start, pages, kind) = self.fat.partition;
        let (mut page, mut data) = (page, data);
        // Our table of partitions is not on the chips: it can only stay as it is.
        while page < disk::GAP && !data.is_empty() {
            let (first, rest) = data.split_at(flash::PAGE);
            let buffer = &mut self.storage.page.0;
            disk::gap(page, pages, kind, buffer);
            if first != buffer {
                return false;
            }
            (page, data) = (page + 1, rest);
        }
        if data.is_empty() {
            return true;
        }
        // Never outside the partition: Apple's system is there.
        let at = page - disk::GAP;
        let count = (data.len() / flash::PAGE) as u32;
        if at.checked_add(count).is_none_or(|end| end > pages) {
            return false;
        }
        self.changed = true;
        let good = self.chips.write(start.wrapping_add(at), data).is_ok();
        self.written = Some(now_us());
        good
    }

    fn sync(&mut self) -> bool {
        self.written.is_none() || self.close()
    }
}
