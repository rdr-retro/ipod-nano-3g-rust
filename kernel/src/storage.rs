//! The iPod's internal memory, read only: chip, translation layer and FAT32.

use crate::disk::{self, Pages};
use crate::fat::{Entry, Fat, File, Reader};
use crate::ftl::{Error, Ftl, Page};
use crate::nand::{self, Chips};
use crate::songs::{Song, Songs};

/// Memory reserved in linker.ld.
const RESERVED: usize = 0x12000;
const _: () = assert!(size_of::<Storage>() <= RESERVED);

#[repr(C)]
pub struct Storage {
    ftl: Ftl<Chips>,
    page: Page,
    songs: Songs,
}

/// What there is after mounting the memory.
pub struct Mounted {
    storage: &'static mut Storage,
    fat: Fat,
    /// The database of songs, once they have been read.
    database: Option<File>,
}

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
        nand::init()?;
        // SAFETY: reserved for this, and zeros are a valid value: it is all numbers.
        // Building it elsewhere and moving it would overflow the stack.
        let storage = unsafe {
            (&raw mut _storage).write_bytes(0, 1);
            &mut *(&raw mut _storage)
        };
        storage.ftl.mount(&mut storage.page).map_err(code)?;
        let fat = Fat::open(&mut storage.ftl, &mut storage.page).map_err(code)?;
        Ok(Mounted { storage, fat, database: None })
    }
}

impl Mounted {
    /// See Fat::find(). `None` if it does not exist.
    pub fn find(&mut self, path: &[&[u8]]) -> Result<Option<Entry>, Code> {
        let Storage { ftl, page, .. } = &mut *self.storage;
        match self.fat.find(ftl, path, page) {
            Ok(entry) => Ok(Some(entry)),
            Err(Error::NotFound) => Ok(None),
            Err(error) => Err(code(error)),
        }
    }

    /// Blocks of the disk that the computer sees.
    pub fn blocks(&self) -> u32 {
        (self.fat.partition.1.saturating_add(disk::GAP) / 2).max(1)
    }

    /// See Fat::list(). `None` is the root.
    pub fn files(&mut self, folder: Option<Entry>, skip: usize, out: &mut [Entry]) -> Result<usize, Code> {
        let Storage { ftl, page, .. } = &mut *self.storage;
        let folder = folder.map_or(self.fat.root, |folder| folder.cluster);
        self.fat.list(ftl, folder, skip, out, page).map_err(code)
    }

    /// See Songs::list(). The first time it goes through the whole database.
    pub fn songs(&mut self, skip: usize, out: &mut [Song]) -> Result<usize, Code> {
        let Storage { ftl, page, songs } = &mut *self.storage;
        let fat = &self.fat;
        if self.database.is_none() {
            let path: [&[u8]; 3] = [b"iPod_Control", b"iTunes", b"iTunesDB"];
            let mut file = File::new(&fat.find(ftl, &path, page).map_err(code)?);
            songs.load(&mut Reader::new(ftl, fat, &mut file, page)).map_err(code)?;
            self.database = Some(file);
        }
        let Some(file) = &mut self.database else { return Err(0) };
        songs.list(&mut Reader::new(ftl, fat, file, page), skip, out).map_err(code)
    }
}

impl Mounted {
    /// Opens the sound file of a song, by its place in the list.
    pub fn open_song(&mut self, index: usize) -> Result<File, Code> {
        let Storage { ftl, page, songs } = &mut *self.storage;
        let fat = &self.fat;
        let database = self.database.as_mut().ok_or(4u32)?;
        let path = songs.path(&mut Reader::new(ftl, fat, database, page), index).map_err(code)?;
        let mut folders: [&[u8]; 6] = [b""; 6];
        let mut count = 0;
        for name in path.get().split(|&c| c == b':').filter(|name| !name.is_empty()) {
            *folders.get_mut(count).ok_or(4u32)? = name;
            count += 1;
        }
        Ok(File::new(&fat.find(ftl, &folders[..count], page).map_err(code)?))
    }

    /// Reads from a file. Returns how many bytes there were.
    pub fn read(&mut self, file: &mut File, at: u32, out: &mut [u8]) -> Result<usize, Code> {
        let Storage { ftl, page, .. } = &mut *self.storage;
        Reader::new(ftl, &self.fat, file, page).read(at, out).map_err(code)
    }
}

fn code(error: Error) -> Code {
    match error {
        Error::Nand => 1,
        Error::WrongPage => 2,
        Error::OutOfRange => 3,
        Error::NotFound => 4,
        Error::NoVfl(bank) => 10 + bank,
        Error::BadContext(which) => 100 + which as u32,
    }
}

/// The whole disk, for the computer at the other side of the USB cable.
impl Pages for Mounted {
    fn read(&mut self, page: u32, out: &mut [u8]) -> bool {
        let Storage { ftl, page: buffer, .. } = &mut *self.storage;
        let (start, pages, kind) = self.fat.partition;
        if page < disk::GAP {
            disk::gap(page, pages, kind, out);
            return true;
        }
        let good = ftl.read(start.wrapping_add(page - disk::GAP), buffer).is_ok();
        out.copy_from_slice(&buffer.0);
        good
    }
}
