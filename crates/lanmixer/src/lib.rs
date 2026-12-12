//! lanmixer application library: configuration, server and client roles,
//! and the DSCP marking both use.

#![forbid(unsafe_code)]
#![warn(clippy::unwrap_used)]

pub mod client;
pub mod config;
pub mod dscp;
pub(crate) mod reopen_log;
pub mod server;
