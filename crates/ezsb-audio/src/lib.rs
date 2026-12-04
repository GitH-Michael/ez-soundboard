//! ez-soundboard's audio engine: decode, cache, mixer, output and routing backends.
//!
//! [`Engine`] is the entry point: it plays files on an [`Output`] through a [`Mixer`] with
//! two buses: local goes to the output device, mic to the [`virtual_mic`] through a [`MicTap`].

mod cache;
pub mod decode;
pub mod engine;
mod mic_tap;
pub mod mixer;
pub mod output;
mod resample;
mod source;
pub mod virtual_mic;

pub use engine::{Engine, PlayError};
pub use mic_tap::{MicTap, Pulled, MIC_RATE};
pub use mixer::{Gains, Mixer, VoiceId, Waker, CHANNELS};
pub use output::{
    DeviceOutput, NullOutput, OfflineHandle, OfflineOutput, Output, OutputError, Rendered,
};
