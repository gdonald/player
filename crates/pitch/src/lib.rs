//! Keeps the pitch of sped-up or slowed-down audio where it was. The player's
//! audio worklet loads this crate as a WebAssembly module and calls the two
//! exported functions once per block of audio.

mod fft;
pub mod shifter;

use std::sync::{LazyLock, Mutex};

use shifter::Shifter;

const CHANNELS: usize = 2;

/// The Web Audio render quantum: the most frames one call processes.
pub const BLOCK: usize = 128;

static SHIFTER: LazyLock<Mutex<Shifter>> =
    LazyLock::new(|| Mutex::new(Shifter::new(CHANNELS, BLOCK)));

/// Where the worklet writes a channel's input block and reads the output
/// back. The address stays the same for the life of the module.
#[allow(unsafe_code, reason = "the worklet calls this by its exported name")]
#[unsafe(no_mangle)]
pub extern "C" fn shifter_buffer(channel: usize) -> *mut f32 {
    SHIFTER
        .lock()
        .expect("the shifter lock is never poisoned")
        .buffers[channel]
        .as_mut_ptr()
}

/// Shifts the first `frames` samples of every channel's buffer for audio
/// played at `speed`.
#[allow(unsafe_code, reason = "the worklet calls this by its exported name")]
#[unsafe(no_mangle)]
pub extern "C" fn shifter_process(frames: usize, speed: f32) {
    SHIFTER
        .lock()
        .expect("the shifter lock is never poisoned")
        .process(frames.min(BLOCK), speed);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_channel_has_its_own_buffer() {
        assert_ne!(shifter_buffer(0), shifter_buffer(1));
    }

    #[test]
    fn processing_more_frames_than_a_block_stops_at_the_block() {
        shifter_process(BLOCK * 4, 1.5);

        let processed = SHIFTER.lock().unwrap().buffers[0].len();
        assert_eq!(processed, BLOCK);
    }
}
