//! The iPod's internal memory, read only: chip, translation layer and FAT32.

use crate::fat::{Entry, Fat};
use crate::ftl::{Error, Ftl, Page};
use crate::nand::{self, Chips};

/// Memory reserved in linker.ld.
const RESERVED: usize = 0xE000;
const _: () = assert!(size_of::<Storage>() <= RESERVED);

#[repr(C)]
pub struct Storage {
    ftl: Ftl<Chips>,
    page: Page,
}

/// What to show when it fails.
pub type Code = u32;

impl Storage {
    /// Starts the chip and works out its tables. It takes a moment.
    /// To be called only once.
    pub fn mount() -> Result<(&'static mut Storage, Fat), Code> {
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
        Ok((storage, fat))
    }

    /// See Fat::list().
    pub fn list(&mut self, fat: &Fat, folder: u32, skip: usize, out: &mut [Entry]) -> Result<usize, Code> {
        fat.list(&mut self.ftl, folder, skip, out, &mut self.page).map_err(code)
    }
}

fn code(error: Error) -> Code {
    match error {
        Error::Nand => 1,
        Error::WrongPage => 2,
        Error::OutOfRange => 3,
        Error::NoVfl(bank) => 10 + bank,
        Error::BadContext(which) => 100 + which as u32,
    }
}
