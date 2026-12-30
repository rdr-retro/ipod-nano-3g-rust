//! MP3 decoder: libmad, in C (see mad/README).

const FRAME: usize = 1152;
const STATE_WORDS: usize = 8192;

#[repr(C)]
struct Info {
    used: u32,
    frames: u32,
    rate: u32,
}

#[repr(C, align(32))]
struct State([u32; STATE_WORDS]);

unsafe extern "C" {
    fn mp3_size() -> u32;
    fn mp3_init(state: *mut State);
    fn mp3_decode(state: *mut State, input: *const u8, size: u32, out: *mut i16, info: *mut Info) -> i32;
}

/// Bytes that have to follow the input. Their value does not matter.
pub const GUARD: usize = 8;

/// It is big: meant for a static.
pub struct Decoder {
    state: State,
    samples: [[i16; 2]; FRAME],
}

pub enum Decoded<'a> {
    /// Pairs of samples, and how many of them there are in a second.
    Sound(&'a [[i16; 2]], u32),
    /// The input ends in the middle of a frame.
    NeedsMore,
    /// Something that is not sound, or damaged.
    Nothing,
    Failed,
}

impl Decoder {
    pub const fn new() -> Self {
        Decoder { state: State([0; STATE_WORDS]), samples: [[0; 2]; FRAME] }
    }

    /// To be called before each song.
    pub fn reset(&mut self) {
        // SAFETY: the size is checked, and any contents are fine.
        unsafe {
            assert!(mp3_size() as usize <= size_of::<State>());
            mp3_init(&mut self.state);
        }
    }

    /// Decodes the next frame of `input`, which includes GUARD more bytes.
    /// Returns how many bytes are not needed any more.
    pub fn decode(&mut self, input: &[u8]) -> (usize, Decoded<'_>) {
        let size = input.len().saturating_sub(GUARD);
        let mut info = Info { used: 0, frames: 0, rate: 0 };
        // SAFETY: the output has room for the longest frame.
        let result = unsafe {
            let out = self.samples.as_mut_ptr().cast();
            mp3_decode(&mut self.state, input.as_ptr(), size as u32, out, &mut info)
        };
        let used = (info.used as usize).min(size);
        let decoded = match result {
            0 => Decoded::Sound(&self.samples[..FRAME.min(info.frames as usize)], info.rate),
            1 => Decoded::NeedsMore,
            2 => Decoded::Nothing,
            _ => Decoded::Failed,
        };
        (used, decoded)
    }
}
