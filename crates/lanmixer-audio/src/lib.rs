//! Audio device backends for lanmixer: playback and capture per operating system, plus a mock.

pub mod mock;

#[cfg(target_os = "linux")]
pub mod linux_capture;
#[cfg(target_os = "macos")]
pub mod macos_capture;
#[cfg(target_os = "windows")]
pub mod win_capture;
#[cfg(target_os = "windows")]
pub mod win_playback;
