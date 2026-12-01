//! Wire protocol for lanmixer: UDP audio packets, TCP control plane and discovery.

#![forbid(unsafe_code)]
#![warn(clippy::unwrap_used)]

pub mod control;
pub mod discovery;
pub mod packet;
