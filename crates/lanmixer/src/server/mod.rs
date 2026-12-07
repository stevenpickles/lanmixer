//! Server role: receives client streams and mixes them for playback.

pub mod burst_memory;
pub mod burst_state;
pub mod control_api;
pub mod mixer_state;
pub mod render_host;
pub mod runtime;
pub mod session;
pub mod telemetry;
