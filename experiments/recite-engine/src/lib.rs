//! On-device Quran recitation following: audio in, judged words out.
#[cfg(feature = "cli")]
pub mod audio_file;
pub mod fbank;
pub mod follow;
pub mod judge;
pub mod listener;
pub mod locate;
pub mod reference;
pub mod resample;
pub mod tracker;
